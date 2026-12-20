use serde::{Deserialize, Serialize, de::DeserializeOwned};
use utoipa::ToSchema;

use crate::{
    access::{AccessTransaction, Clock, Credential, RequiredAccess, with_authorized},
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
};

pub type CommandId = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StateVersion(pub [u8; 32]);

impl utoipa::PartialSchema for StateVersion {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        byte_array_schema::<32>().into()
    }
}
impl ToSchema for StateVersion {}

pub(crate) fn byte_array_schema<const N: usize>() -> utoipa::openapi::schema::Array {
    use utoipa::openapi::schema::{ArrayBuilder, ObjectBuilder, Type};
    ArrayBuilder::new()
        .items(
            ObjectBuilder::new()
                .schema_type(Type::Integer)
                .minimum(Some(0))
                .maximum(Some(255)),
        )
        .min_items(Some(N))
        .max_items(Some(N))
        .build()
}

pub fn require_current(expected: StateVersion, current: StateVersion) -> CommandResult<()> {
    if expected == current {
        Ok(())
    } else {
        Err(CommandError::new(ErrorCode::StaleState))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RecordedCommand {
    pub request: Vec<u8>,
    pub result: Vec<u8>,
}

pub trait ReplayTransaction: AccessTransaction {
    fn recorded(&mut self, key: &[u8]) -> CommandResult<Option<RecordedCommand>>;
    fn record(&mut self, key: &[u8], command: &RecordedCommand) -> CommandResult<()>;
    fn digest_bytes(&self, bytes: &[u8]) -> [u8; 32];
}

#[derive(Debug, PartialEq, Eq)]
pub struct Execution<T> {
    pub result: T,
    pub replayed: bool,
}

pub fn canonical_json(value: &impl Serialize) -> CommandResult<Vec<u8>> {
    let value = serde_json::to_value(value).map_err(|_| CommandError::invalid())?;
    serde_json::to_vec(&value).map_err(|_| CommandError::invalid())
}

pub fn hex_digest(digest: [u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

pub fn execute_with_fingerprint<C, T, F>(
    transaction: &mut T,
    credential: &Credential<'_>,
    clock: &impl Clock,
    required: &[RequiredAccess<'_>],
    id: CommandId,
    target: (&C, &F),
    operation: impl FnOnce(&mut T) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    C::Output: DeserializeOwned,
    T: ReplayTransaction,
    F: Serialize,
{
    execute_as_with_fingerprint(
        transaction,
        credential,
        clock,
        required,
        id,
        target,
        |tx, _| operation(tx),
    )
}

pub fn execute_as_with_fingerprint<C, T, F>(
    transaction: &mut T,
    credential: &Credential<'_>,
    clock: &impl Clock,
    required: &[RequiredAccess<'_>],
    id: CommandId,
    target: (&C, &F),
    operation: impl FnOnce(&mut T, &str) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    C::Output: DeserializeOwned,
    T: ReplayTransaction,
    F: Serialize,
{
    let (command, fingerprint) = target;
    if id == [0; 16] || C::NAME.is_empty() {
        return Err(CommandError::invalid());
    }
    let compact = canonical_json(&(2, C::NAME, fingerprint))?;
    with_authorized(transaction, credential, required, clock, |tx, subject| {
        let key = canonical_json(&("zedone.command.v1", subject, id))?;
        if let Some(recorded) = tx.recorded(&key)? {
            let matched = if recorded.request == compact {
                true
            } else if recorded.request.starts_with(b"[1,") {
                canonical_json(&(1, C::NAME, command))? == recorded.request
            } else {
                false
            };
            if !matched {
                return Err(CommandError::new(ErrorCode::CommandMismatch));
            }
            let result = serde_json::from_slice(&recorded.result)
                .map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
            return Ok(Execution {
                result,
                replayed: true,
            });
        }
        let result = operation(tx, subject)?;
        let bytes =
            serde_json::to_vec(&result).map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
        tx.record(
            &key,
            &RecordedCommand {
                request: compact,
                result: bytes,
            },
        )?;
        Ok(Execution {
            result,
            replayed: false,
        })
    })
}

pub fn execute<C, T>(
    transaction: &mut T,
    credential: &Credential<'_>,
    clock: &impl Clock,
    required: &[RequiredAccess<'_>],
    id: CommandId,
    command: &C,
    operation: impl FnOnce(&mut T) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    C::Output: DeserializeOwned,
    T: ReplayTransaction,
{
    execute_as(
        transaction,
        credential,
        clock,
        required,
        id,
        command,
        |tx, _| operation(tx),
    )
}

pub fn execute_authorized<C, T>(
    transaction: &mut T,
    subject: &str,
    id: CommandId,
    command: &C,
    operation: impl FnOnce(&mut T) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    C::Output: DeserializeOwned,
    T: ReplayTransaction,
{
    if id == [0; 16] || C::NAME.is_empty() {
        return Err(CommandError::invalid());
    }
    let request = canonical_json(&(1, C::NAME, command))?;
    let key = canonical_json(&("zedone.command.v1", subject, id))?;
    if let Some(recorded) = transaction.recorded(&key)? {
        if recorded.request != request {
            return Err(CommandError::new(ErrorCode::CommandMismatch));
        }
        let result = serde_json::from_slice(&recorded.result)
            .map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
        return Ok(Execution {
            result,
            replayed: true,
        });
    }
    let result = operation(transaction)?;
    let bytes =
        serde_json::to_vec(&result).map_err(|_| CommandError::new(ErrorCode::Unavailable))?;
    transaction.record(
        &key,
        &RecordedCommand {
            request,
            result: bytes,
        },
    )?;
    Ok(Execution {
        result,
        replayed: false,
    })
}

pub fn execute_as<C, T>(
    transaction: &mut T,
    credential: &Credential<'_>,
    clock: &impl Clock,
    required: &[RequiredAccess<'_>],
    id: CommandId,
    command: &C,
    operation: impl FnOnce(&mut T, &str) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    C::Output: DeserializeOwned,
    T: ReplayTransaction,
{
    if id == [0; 16] || C::NAME.is_empty() {
        return Err(CommandError::invalid());
    }
    with_authorized(transaction, credential, required, clock, |tx, subject| {
        execute_authorized(tx, subject, id, command, |tx| operation(tx, subject))
    })
}

pub fn execute_read<C, T>(
    transaction: &mut T,
    credential: &Credential<'_>,
    clock: &impl Clock,
    required: &[RequiredAccess<'_>],
    id: CommandId,
    operation: impl FnOnce(&mut T) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    T: AccessTransaction,
{
    execute_read_as::<C, T>(transaction, credential, clock, required, id, |tx, _| {
        operation(tx)
    })
}

pub fn execute_read_as<C, T>(
    transaction: &mut T,
    credential: &Credential<'_>,
    clock: &impl Clock,
    required: &[RequiredAccess<'_>],
    id: CommandId,
    operation: impl FnOnce(&mut T, &str) -> CommandResult<C::Output>,
) -> CommandResult<Execution<C::Output>>
where
    C: Command,
    T: AccessTransaction,
{
    if id == [0; 16] || C::NAME.is_empty() {
        return Err(CommandError::invalid());
    }
    with_authorized(transaction, credential, required, clock, |tx, subject| {
        let result = operation(tx, subject)?;
        Ok(Execution {
            result,
            replayed: false,
        })
    })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use serde::{Deserialize, Serialize};
    use utoipa::ToSchema;

    use super::*;
    use crate::access::{Grant, GrantScope, ResolvedAccess};

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> CommandResult<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_secs(100))
        }
    }

    #[derive(Debug, Serialize, Deserialize, ToSchema)]
    #[serde(deny_unknown_fields)]
    struct FingerprintCommand {
        payload: String,
    }

    impl Command for FingerprintCommand {
        const NAME: &'static str = "fixture.fingerprint";
        type Output = String;
    }

    struct MockReplayTx {
        subject: String,
        recorded: BTreeMap<Vec<u8>, RecordedCommand>,
        executions: usize,
    }

    impl AccessTransaction for MockReplayTx {
        fn resolve_access(&mut self, _: &Credential<'_>) -> CommandResult<Option<ResolvedAccess>> {
            Ok(Some(ResolvedAccess {
                subject: self.subject.clone(),
                grant: Grant {
                    subject: self.subject.clone(),
                    scope: GrantScope::Administration,
                    expires_at: None,
                    revoked: false,
                },
            }))
        }
    }

    impl ReplayTransaction for MockReplayTx {
        fn recorded(&mut self, key: &[u8]) -> CommandResult<Option<RecordedCommand>> {
            Ok(self.recorded.get(key).map(|item| RecordedCommand {
                request: item.request.clone(),
                result: item.result.clone(),
            }))
        }

        fn record(&mut self, key: &[u8], command: &RecordedCommand) -> CommandResult<()> {
            self.recorded.insert(
                key.to_vec(),
                RecordedCommand {
                    request: command.request.clone(),
                    result: command.result.clone(),
                },
            );
            Ok(())
        }

        fn digest_bytes(&self, _: &[u8]) -> [u8; 32] {
            [0; 32]
        }
    }

    #[test]
    fn fingerprinted_execution_replays_v2_and_legacy_v1_recordings_and_rejects_mismatches() {
        let subject = format!("{:032x}", 1);
        let cred = Credential(&[9; 32]);
        let mut tx = MockReplayTx {
            subject: subject.clone(),
            recorded: BTreeMap::new(),
            executions: 0,
        };
        let command = FingerprintCommand {
            payload: "alpha".into(),
        };
        let fingerprint = "digest-alpha";

        assert_eq!(
            execute_with_fingerprint(
                &mut tx,
                &cred,
                &FixedClock,
                &[RequiredAccess::ActiveGrant],
                [0; 16],
                (&command, &fingerprint),
                |_| Ok("never".into()),
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidRequest
        );

        let first = execute_with_fingerprint(
            &mut tx,
            &cred,
            &FixedClock,
            &[RequiredAccess::ActiveGrant],
            [1; 16],
            (&command, &fingerprint),
            |tx| {
                tx.executions += 1;
                Ok("ok-v2".into())
            },
        )
        .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.result, "ok-v2");
        assert_eq!(tx.executions, 1);

        let replayed = execute_with_fingerprint(
            &mut tx,
            &cred,
            &FixedClock,
            &[RequiredAccess::ActiveGrant],
            [1; 16],
            (&command, &fingerprint),
            |tx| {
                tx.executions += 1;
                Ok("should-not-run".into())
            },
        )
        .unwrap();
        assert!(replayed.replayed);
        assert_eq!(replayed.result, "ok-v2");
        assert_eq!(tx.executions, 1);

        assert_eq!(
            execute_with_fingerprint(
                &mut tx,
                &cred,
                &FixedClock,
                &[RequiredAccess::ActiveGrant],
                [1; 16],
                (&command, &"digest-beta"),
                |_| Ok("never".into()),
            )
            .unwrap_err()
            .code,
            ErrorCode::CommandMismatch
        );

        let legacy_id = [2; 16];
        let legacy_key =
            canonical_json(&("zedone.command.v1", subject.as_str(), legacy_id)).unwrap();
        tx.recorded.insert(
            legacy_key,
            RecordedCommand {
                request: canonical_json(&(1, FingerprintCommand::NAME, &command)).unwrap(),
                result: serde_json::to_vec("ok-legacy-v1").unwrap(),
            },
        );
        let legacy_replayed = execute_with_fingerprint(
            &mut tx,
            &cred,
            &FixedClock,
            &[RequiredAccess::ActiveGrant],
            legacy_id,
            (&command, &"digest-alpha"),
            |tx| {
                tx.executions += 1;
                Ok("should-not-run".into())
            },
        )
        .unwrap();
        assert!(legacy_replayed.replayed);
        assert_eq!(legacy_replayed.result, "ok-legacy-v1");
        assert_eq!(tx.executions, 1);

        let different = FingerprintCommand {
            payload: "beta".into(),
        };
        assert_eq!(
            execute_with_fingerprint(
                &mut tx,
                &cred,
                &FixedClock,
                &[RequiredAccess::ActiveGrant],
                legacy_id,
                (&different, &"digest-beta"),
                |_| Ok("never".into()),
            )
            .unwrap_err()
            .code,
            ErrorCode::CommandMismatch
        );
    }
}
