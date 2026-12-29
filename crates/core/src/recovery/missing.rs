use crate::{
    access::{Clock, Credential, RequiredAccess, SpacePermission, with_authorized},
    command::{Command, CommandResult},
    error::CommandError,
    replay::{self, Execution, ReplayTransaction, StateVersion},
    snapshots::{ImportedSpace, MAX_ARCHIVE_BYTES},
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectMissingRecovery {
    #[schema(schema_with = crate::snapshots::archive_schema)]
    pub archive: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MissingRecoveryState {
    pub space: String,
    pub names: Vec<String>,
    pub version: StateVersion,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreMissingSnapshot {
    pub space: String,
    #[schema(schema_with = crate::snapshots::archive_schema)]
    pub archive: String,
    pub expected: StateVersion,
}

impl Command for InspectMissingRecovery {
    const NAME: &'static str = "space.recovery.inspect_missing";
    type Output = MissingRecoveryState;
}

impl Command for RestoreMissingSnapshot {
    const NAME: &'static str = "space.recovery.restore_missing";
    type Output = ImportedSpace;
}

pub trait MissingRecoveryStore: ReplayTransaction {
    fn missing_recovery_state(&mut self, archive: &str) -> CommandResult<MissingRecoveryState>;
    fn restore_missing_snapshot(
        &mut self,
        request: &RestoreMissingSnapshot,
        subject: &str,
    ) -> CommandResult<ImportedSpace>;
}

fn valid_archive(archive: &str) -> bool {
    !archive.is_empty()
        && archive.len() <= MAX_ARCHIVE_BYTES * 2
        && archive.len().is_multiple_of(2)
        && archive
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[utoipa::path(post, path = "/v1/commands/space.recovery.inspect_missing", operation_id = "space_recovery_inspect_missing", request_body = CommandRequest<InspectMissingRecovery>, responses((status = 200, body = CommandResponse<MissingRecoveryState>)), security(("access_key" = [])))]
pub fn inspect(
    tx: &mut impl MissingRecoveryStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<InspectMissingRecovery>,
) -> CommandResult<Execution<MissingRecoveryState>> {
    if request.operation != InspectMissingRecovery::NAME
        || request.id == [0; 16]
        || !valid_archive(&request.parameters.archive)
    {
        return Err(CommandError::invalid());
    }
    with_authorized(
        tx,
        credential,
        &[RequiredAccess::ActiveGrant],
        clock,
        |tx, _| {
            Ok(Execution {
                result: tx.missing_recovery_state(&request.parameters.archive)?,
                replayed: false,
            })
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/space.recovery.restore_missing", operation_id = "space_recovery_restore_missing", request_body = CommandRequest<RestoreMissingSnapshot>, responses((status = 200, body = CommandResponse<ImportedSpace>)), security(("access_key" = [])))]
pub fn restore(
    tx: &mut impl MissingRecoveryStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RestoreMissingSnapshot>,
) -> CommandResult<Execution<ImportedSpace>> {
    let p = &request.parameters;
    if request.operation != RestoreMissingSnapshot::NAME
        || !crate::spaces::valid_id(&p.space)
        || !valid_archive(&p.archive)
    {
        return Err(CommandError::invalid());
    }
    let fingerprint = (
        &p.space,
        p.expected,
        replay::hex_digest(tx.digest_bytes(p.archive.as_bytes())),
    );
    let execution = replay::execute_as_with_fingerprint(
        tx,
        credential,
        clock,
        &[RequiredAccess::ActiveGrant],
        request.id,
        (p, &fingerprint),
        |tx, subject| tx.restore_missing_snapshot(p, subject),
    )?;
    with_authorized(
        tx,
        credential,
        &[RequiredAccess::Space {
            id: &execution.result.space,
            permission: SpacePermission::ReadWrite,
        }],
        clock,
        |_, _| Ok(()),
    )?;
    Ok(execution)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use super::*;
    use crate::{
        access::{AccessTransaction, Grant, GrantScope, ResolvedAccess},
        error::ErrorCode,
        replay::RecordedCommand,
    };

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> CommandResult<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_secs(100))
        }
    }

    struct MockMissingTx {
        subject: String,
        space: String,
        grant_spaces: BTreeMap<String, SpacePermission>,
        recorded: BTreeMap<Vec<u8>, RecordedCommand>,
        restore_calls: usize,
    }

    impl AccessTransaction for MockMissingTx {
        fn resolve_access(&mut self, _: &Credential<'_>) -> CommandResult<Option<ResolvedAccess>> {
            Ok(Some(ResolvedAccess {
                subject: self.subject.clone(),
                grant: Grant {
                    subject: self.subject.clone(),
                    scope: GrantScope::Spaces(self.grant_spaces.clone()),
                    expires_at: None,
                    revoked: false,
                },
            }))
        }
    }

    impl ReplayTransaction for MockMissingTx {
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

        fn digest_bytes(&self, bytes: &[u8]) -> [u8; 32] {
            let mut out = [0u8; 32];
            for (index, byte) in bytes.iter().enumerate() {
                out[index % 32] ^= *byte;
            }
            out
        }
    }

    impl MissingRecoveryStore for MockMissingTx {
        fn missing_recovery_state(&mut self, _: &str) -> CommandResult<MissingRecoveryState> {
            unreachable!()
        }

        fn restore_missing_snapshot(
            &mut self,
            _: &RestoreMissingSnapshot,
            _: &str,
        ) -> CommandResult<ImportedSpace> {
            self.restore_calls += 1;
            self.grant_spaces
                .insert(self.space.clone(), SpacePermission::ReadWrite);
            Ok(ImportedSpace {
                space: self.space.clone(),
            })
        }
    }

    #[test]
    fn restore_missing_replay_enforces_post_replay_space_read_write_access() {
        let space = format!("{:032x}", 1);
        let other = format!("{:032x}", 2);
        let mut tx = MockMissingTx {
            subject: format!("{:032x}", 9),
            space: space.clone(),
            grant_spaces: BTreeMap::from([(other, SpacePermission::Read)]),
            recorded: BTreeMap::new(),
            restore_calls: 0,
        };
        let cred = Credential(&[5; 32]);
        let request = CommandRequest {
            id: [8; 16],
            operation: RestoreMissingSnapshot::NAME.into(),
            parameters: RestoreMissingSnapshot {
                space: space.clone(),
                archive: "cafebabe".into(),
                expected: StateVersion([1; 32]),
            },
        };

        let first = restore(&mut tx, &cred, &FixedClock, &request).unwrap();
        assert!(!first.replayed);
        assert_eq!(tx.restore_calls, 1);

        let replayed = restore(&mut tx, &cred, &FixedClock, &request).unwrap();
        assert!(replayed.replayed);
        assert_eq!(tx.restore_calls, 1);

        tx.grant_spaces.insert(space.clone(), SpacePermission::Read);
        assert_eq!(
            restore(&mut tx, &cred, &FixedClock, &request)
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );

        tx.grant_spaces.remove(&space);
        assert_eq!(
            restore(&mut tx, &cred, &FixedClock, &request)
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(tx.restore_calls, 1);
    }
}
