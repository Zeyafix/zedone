use std::{
    cell::Cell,
    panic::AssertUnwindSafe,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use zedone_core::{
    access::Clock,
    command::CommandResult,
    error::{CommandError, ErrorCode},
    replay::{self, CommandId},
};

use crate::{Storage, StorageError, StorageResult, WriteContext};

#[cfg(test)]
mod tests;

fn unavailable() -> CommandError {
    CommandError {
        code: ErrorCode::Unavailable,
    }
}

pub(crate) fn millis(time: SystemTime) -> CommandResult<i64> {
    i64::try_from(
        time.duration_since(UNIX_EPOCH)
            .map_err(|_| unavailable())?
            .as_millis(),
    )
    .map_err(|_| unavailable())
}

pub(crate) fn seed(tx: &rusqlite::Transaction<'_>) -> StorageResult<()> {
    tx.execute("INSERT INTO access_clock VALUES (1, 0, 0)", [])?;
    Ok(())
}

pub(crate) fn validate(connection: &Connection) -> StorageResult<()> {
    crate::access::validate(connection)?;
    crate::pairing::validate(connection)?;
    validate_clock(connection)
}

fn validate_clock(connection: &Connection) -> StorageResult<()> {
    let count: i64 = connection.query_row(
        "SELECT count(*) FROM access_clock
         WHERE singleton = 1 AND calendar_ms >= 0 AND effective_ms >= calendar_ms",
        [],
        |r| r.get(0),
    )?;
    if count != 1 {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(())
}

pub(crate) fn preflight_active_command(
    connection: &Connection,
    clock_anchor: &std::sync::Mutex<Option<(Instant, i64)>>,
    credential: &[u8; 32],
    command_id: CommandId,
) -> Option<String> {
    if command_id == [0; 16] {
        return None;
    }
    let (subject, expires_ms) = connection
        .query_row(
            "SELECT p.subject, p.expires_ms
             FROM access_keys k
             JOIN access_principals p ON p.subject = k.subject
             WHERE k.verifier = ?1 AND k.active = 1 AND p.revoked = 0",
            [crate::access::verifier(credential).as_slice()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
        )
        .optional()
        .ok()??;
    let (calendar_ms, effective_ms) = connection
        .query_row(
            "SELECT calendar_ms, effective_ms FROM access_clock WHERE singleton = 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .ok()?;
    let wall_ms = millis(SystemTime::now()).ok()?;
    if wall_ms < calendar_ms {
        return None;
    }
    let projected = match clock_anchor.lock().ok().and_then(|g| *g) {
        Some((start, anchor)) => Instant::now()
            .checked_duration_since(start)
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .and_then(|e| anchor.checked_add(e))
            .unwrap_or(i64::MAX),
        None => wall_ms,
    };
    let now_ms = wall_ms.max(projected).max(effective_ms);
    if expires_ms.is_some_and(|exp| now_ms >= exp) {
        return None;
    }
    let key = replay::canonical_json(&("zedone.command.v1", subject.as_str(), command_id)).ok()?;
    let recorded = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM command_results WHERE key = ?1)",
            [key.as_slice()],
            |r| r.get::<_, bool>(0),
        )
        .ok()?;
    if recorded {
        return None;
    }
    Some(subject)
}

pub struct TransactionClock<'a> {
    source: &'a dyn Fn() -> CommandResult<SystemTime>,
    timeline: &'a std::sync::Mutex<Option<(Instant, i64)>>,
    calendar: Cell<i64>,
    effective: Cell<i64>,
    deadline: Cell<Option<SystemTime>>,
}

impl Clock for TransactionClock<'_> {
    fn now(&self) -> CommandResult<SystemTime> {
        let wall = millis((self.source)()?)?;
        if wall < self.calendar.get() {
            #[cfg(debug_assertions)]
            if std::env::var_os("ZEDONE_CLOCK_DIAGNOSTICS").as_deref()
                == Some(std::ffi::OsStr::new("1"))
            {
                use std::io::Write;
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "Trusted clock rejected calendar: wall_ms={wall} calendar_ms={} effective_ms={}",
                    self.calendar.get(),
                    self.effective.get()
                );
            }
            return Err(unavailable());
        }
        let instant = Instant::now();
        let mut timeline = self.timeline.lock().map_err(|_| unavailable())?;
        let projected = match *timeline {
            Some((start, anchor)) => {
                let elapsed = i64::try_from(
                    instant
                        .checked_duration_since(start)
                        .ok_or_else(unavailable)?
                        .as_millis(),
                )
                .map_err(|_| unavailable())?;
                anchor.checked_add(elapsed).ok_or_else(unavailable)?
            }
            None => wall,
        };
        let now = wall.max(projected).max(self.effective.get());
        if timeline.is_none() || now > projected {
            *timeline = Some((instant, now));
        }
        self.calendar.set(wall);
        self.effective.set(now);
        UNIX_EPOCH
            .checked_add(Duration::from_millis(now as u64))
            .ok_or_else(unavailable)
    }

    fn check_expiry(&self, end: Option<SystemTime>) -> CommandResult<()> {
        if let Some(end) = end {
            self.deadline
                .set(Some(self.deadline.get().map_or(end, |old| old.min(end))));
        }
        let now = self.now()?;
        if self.deadline.get().is_some_and(|end| now >= end) {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        }
        Ok(())
    }
}

impl Storage {
    pub async fn timed_transact<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>, &TransactionClock<'_>) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        self.timed_with_source_priority(false, || Ok(SystemTime::now()), work)
            .await
    }

    pub(crate) async fn background_timed_transact<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>, &TransactionClock<'_>) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        self.timed_with_source_priority(true, || Ok(SystemTime::now()), work)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn timed_with_source<R: Send + 'static>(
        &self,
        source: impl Fn() -> CommandResult<SystemTime> + Send + 'static,
        work: impl FnOnce(&mut WriteContext<'_>, &TransactionClock<'_>) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        self.timed_with_source_priority(false, source, work).await
    }

    async fn timed_with_source_priority<R: Send + 'static>(
        &self,
        background: bool,
        source: impl Fn() -> CommandResult<SystemTime> + Send + 'static,
        work: impl FnOnce(&mut WriteContext<'_>, &TransactionClock<'_>) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        let registry = self.registry;
        let anchor = self.clock_anchor.clone();
        let sender = self.sender.clone();
        self.run_cached_priority(background, move |connection, cache| {
            let mut rollback_clock = None;
            let outcome =
                crate::commit_write_tx(connection, cache, registry, &sender, |tx, cache| {
                    let (calendar, effective): (i64, i64) = tx.query_row(
                        "SELECT calendar_ms, effective_ms FROM access_clock WHERE singleton = 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    let clock = TransactionClock {
                        source: &source,
                        timeline: &anchor,
                        calendar: Cell::new(calendar),
                        effective: Cell::new(effective),
                        deadline: Cell::new(None),
                    };
                    clock.now()?;
                    let (outcome, panicked) =
                        match std::panic::catch_unwind(AssertUnwindSafe(|| {
                            let mut context = WriteContext::new(tx, Some(cache));
                            let result = work(&mut context, &clock)?;
                            let flushed = context.flush()?;
                            clock.check_expiry(None)?;
                            Ok((result, flushed))
                        })) {
                            Ok(res) => (res, false),
                            Err(_) => (Err(StorageError::OutcomeUnknown), true),
                        };
                    if panicked {
                        cache.clear();
                    }
                    let clock_advanced =
                        clock.calendar.get() > calendar || clock.effective.get() > effective;
                    match outcome {
                        Ok((result, flushed)) => {
                            if clock_advanced {
                                tx.execute(
                                    "UPDATE access_clock SET calendar_ms = max(calendar_ms, ?1),
                                        effective_ms = max(effective_ms, ?2) WHERE singleton = 1",
                                    [clock.calendar.get(), clock.effective.get()],
                                )?;
                            }
                            Ok((result, flushed))
                        }
                        Err(error) => {
                            if clock_advanced {
                                rollback_clock =
                                    Some((clock.calendar.get(), clock.effective.get()));
                            }
                            Err(error)
                        }
                    }
                });
            if let Some((calendar_ms, effective_ms)) = rollback_clock {
                let clock_tx =
                    connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                clock_tx.execute(
                    "UPDATE access_clock SET calendar_ms = max(calendar_ms, ?1),
                        effective_ms = max(effective_ms, ?2) WHERE singleton = 1",
                    [calendar_ms, effective_ms],
                )?;
                clock_tx.commit()?;
            }
            outcome
        })
        .await
    }
}
