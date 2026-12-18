use crate::{Storage, StorageError, StorageResult, WriteContext};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use zedone_core::{
    access::{Clock, Credential, RequiredAccess, with_authorized},
    replay::{self, Execution, StateVersion, require_current},
    updates::*,
    wire::CommandRequest,
};

pub(crate) const KEY: &[u8] = b"\0zedone/internal/update-checks/v1";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    revision: u64,
    disabled: bool,
    channel: UpdateChannel,
    attempt: Option<u64>,
    success: Option<u64>,
    running: Option<u64>,
    claimed_at: Option<u64>,
    failure: Option<UpdateFailure>,
    stable: Option<UpdateRelease>,
    nightly: Option<UpdateRelease>,
    etag: Option<String>,
    retry_after: u64,
}

#[derive(Debug, Clone)]
pub struct UpdateBuild {
    pub version: String,
    pub channel: String,
}
impl Default for UpdateBuild {
    fn default() -> Self {
        Self {
            version: "0.0.0.0".into(),
            channel: "development".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct UpdateAttempt {
    pub started_ms: u64,
    pub etag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpdateFeed {
    pub stable: Option<UpdateRelease>,
    pub nightly: Option<UpdateRelease>,
    pub etag: Option<String>,
    pub unchanged: bool,
}

fn unavailable() -> StorageError {
    StorageError::Unavailable
}
fn now(clock: &impl Clock) -> StorageResult<u64> {
    Ok(crate::clock::millis(clock.now()?)? as u64)
}
fn load(ctx: &WriteContext<'_>) -> StorageResult<State> {
    let row: Option<(Vec<u8>, Vec<u8>)> = ctx
        .connection()
        .query_row(
            "SELECT substr(request,1,128),substr(result,1,8193) FROM command_results WHERE key=?1",
            [KEY],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        Some((request, b)) if request == KEY && b.len() <= 8192 => {
            serde_json::from_slice(&b).map_err(|_| StorageError::InvalidDatabase)
        }
        Some(_) => Err(StorageError::InvalidDatabase),
        None => Ok(State::default()),
    }
}
fn save(ctx: &WriteContext<'_>, s: &State) -> StorageResult<()> {
    let bytes = serde_json::to_vec(s).map_err(|_| unavailable())?;
    if bytes.len() > 8192 {
        return Err(unavailable());
    }
    ctx.connection().execute("INSERT INTO command_results VALUES (?1,?1,?2) ON CONFLICT(key) DO UPDATE SET result=excluded.result", (KEY, bytes))?;
    Ok(())
}
fn version(s: &State) -> StateVersion {
    crate::state_version(&"updates.config.v1", &s.revision).expect("fixed integer serialization")
}
fn view(s: &State, build: &UpdateBuild) -> UpdateView {
    let current = parse_version(&build.version).unwrap_or([u16::MAX; 4]);
    let release = s
        .stable
        .iter()
        .chain(
            s.nightly
                .iter()
                .filter(|_| s.channel == UpdateChannel::Nightly),
        )
        .filter(|r| parse_version(&r.version).is_some_and(|v| v > current))
        .max_by_key(|r| {
            (
                parse_version(&r.version),
                r.channel == UpdateChannel::Stable,
            )
        })
        .cloned();
    let status = if s.running.is_some() {
        UpdateStatus::Checking
    } else if s.failure.is_some() {
        UpdateStatus::Failed
    } else if s.success.is_none() {
        UpdateStatus::Never
    } else if release.is_some() {
        UpdateStatus::Available
    } else {
        UpdateStatus::Current
    };
    UpdateView {
        version: version(s),
        automatic: !s.disabled,
        channel: s.channel,
        installed_version: build.version.clone(),
        installation_channel: build.channel.clone(),
        status,
        failure: s.failure.clone(),
        last_attempt_ms: s.attempt,
        last_success_ms: s.success,
        next_automatic_ms: (!s.disabled).then_some(
            s.attempt
                .map_or(0, |t| t.saturating_add(DAY_MS))
                .max(s.retry_after),
        ),
        manual_after_ms: s
            .attempt
            .map_or(0, |t| t.saturating_add(MANUAL_DELAY_MS))
            .max(s.retry_after),
        release,
    }
}
fn admit(s: &mut State, time: u64, manual: bool) -> bool {
    if s.running.is_some() || time < s.retry_after || !manual && s.disabled {
        return false;
    }
    if s.attempt
        .is_some_and(|t| time < t.saturating_add(if manual { MANUAL_DELAY_MS } else { DAY_MS }))
    {
        return false;
    }
    s.attempt = Some(time);
    s.running = Some(time);
    s.claimed_at = None;
    s.failure = None;
    true
}

impl Storage {
    pub async fn update_in_progress(&self) -> StorageResult<bool> {
        self.transact(|ctx| Ok(load(ctx)?.running.is_some())).await
    }
    pub async fn update_command(
        &self,
        secret: Vec<u8>,
        request: CommandRequest<UpdateCommand>,
        build: UpdateBuild,
    ) -> StorageResult<Execution<UpdateView>> {
        self.timed_transact(move |ctx, clock| {
            if matches!(request.parameters, UpdateCommand::Inspect {}) {
                return Ok(with_authorized(
                    ctx,
                    &Credential(&secret),
                    &[RequiredAccess::ManageAccess],
                    clock,
                    |ctx, _| {
                        Ok(Execution {
                            result: view(&load(ctx)?, &build),
                            replayed: false,
                        })
                    },
                )?);
            }
            Ok(replay::execute(
                ctx,
                &Credential(&secret),
                clock,
                &[RequiredAccess::ManageAccess],
                request.id,
                &request.parameters,
                |ctx| {
                    let mut s = load(ctx)?;
                    match request.parameters {
                        UpdateCommand::Configure {
                            automatic,
                            channel,
                            expected,
                        } => {
                            require_current(expected, version(&s))?;
                            s.revision = s.revision.checked_add(1).ok_or_else(unavailable)?;
                            s.disabled = !automatic;
                            s.channel = channel;
                        }
                        UpdateCommand::Check {} => {
                            admit(&mut s, now(clock)?, true);
                        }
                        UpdateCommand::Inspect {} => unreachable!(),
                    }
                    save(ctx, &s)?;
                    Ok(view(&s, &build))
                },
            )?)
        })
        .await
    }

    pub async fn update_tick(&self) -> StorageResult<Option<UpdateAttempt>> {
        self.background_timed_transact(|ctx, clock| {
            let mut s = load(ctx)?;
            if s.claimed_at
                .is_some_and(|t| now(clock).is_ok_and(|time| time >= t.saturating_add(30_000)))
            {
                s.running = None;
                s.claimed_at = None;
                s.failure = Some(UpdateFailure::Interrupted);
                save(ctx, &s)?;
            }
            if s.running.is_some() && s.claimed_at.is_some() {
                return Ok(None);
            }
            if s.running.is_none() && !admit(&mut s, now(clock)?, false) {
                return Ok(None);
            }
            s.claimed_at = Some(now(clock)?);
            save(ctx, &s)?;
            Ok(s.running.map(|started_ms| UpdateAttempt {
                started_ms,
                etag: s.etag,
            }))
        })
        .await
    }

    pub async fn update_finish(
        &self,
        attempt: UpdateAttempt,
        result: Result<UpdateFeed, (UpdateFailure, u64)>,
    ) -> StorageResult<()> {
        self.background_timed_transact(move |ctx, clock| {
            let mut s = load(ctx)?;
            if s.running != Some(attempt.started_ms) {
                return Err(unavailable());
            }
            s.running = None;
            s.claimed_at = None;
            match result {
                Ok(feed) => {
                    if !feed.unchanged {
                        s.stable = feed.stable;
                        s.nightly = feed.nightly;
                        s.etag = feed.etag;
                    }
                    s.success = Some(now(clock)?);
                    s.failure = None;
                    s.retry_after = 0;
                }
                Err((failure, delay)) => {
                    s.failure = Some(failure);
                    s.retry_after = now(clock)?.saturating_add(delay);
                }
            }
            save(ctx, &s)
        })
        .await
    }
}

#[cfg(test)]
mod tests;
