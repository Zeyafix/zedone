use crate::{
    access::{
        Clock, Credential, RequiredAccess, SpacePermission, with_authorized, with_authorized_access,
    },
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    pairing::{PairingStatus, PairingStore},
    replay::{self, Execution, StateVersion},
    spaces::{SpaceState, SpaceStore},
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub type Heads = Vec<[u8; 32]>;
fn heads_schema() -> utoipa::openapi::schema::Array {
    utoipa::openapi::schema::ArrayBuilder::new()
        .items(
            utoipa::openapi::RefOr::<utoipa::openapi::schema::Schema>::from(
                crate::replay::byte_array_schema::<32>(),
            ),
        )
        .max_items(Some(1024))
        .build()
}
pub const PROTOCOL: u32 = 1;
pub const FORMAT: u32 = 1;
pub const PAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncControl {
    pub space: String,
    pub pairing: String,
    pub selected: bool,
    pub paused: bool,
    pub selection_version: StateVersion,
    pub pause_version: StateVersion,
}
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncEntry {
    pub space: String,
    pub names: Vec<String>,
    pub writable: bool,
    pub selected: bool,
    pub paused: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncCatalog {
    pub protocol: u32,
    pub format: u32,
    pub pairing: String,
    pub spaces: Vec<SyncEntry>,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectSync {
    pub space: String,
    pub pairing: String,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectSync {
    pub space: String,
    pub pairing: String,
    pub selected: bool,
    pub expected: StateVersion,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PauseSync {
    pub space: String,
    pub pairing: String,
    pub paused: bool,
    pub expected: StateVersion,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CatalogSync {}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PullSync {
    pub protocol: u32,
    pub space: String,
    #[schema(schema_with = heads_schema)]
    pub known: Heads,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSync {
    pub protocol: u32,
    pub space: String,
    #[schema(schema_with = heads_schema)]
    pub base: Heads,
    pub changes: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncPage {
    pub protocol: u32,
    pub space: String,
    #[schema(schema_with = heads_schema)]
    pub base: Heads,
    #[schema(schema_with = heads_schema)]
    pub heads: Heads,
    pub changes: Vec<String>,
    pub complete: bool,
}
macro_rules! command {
    ($t:ty,$name:literal,$out:ty) => {
        impl Command for $t {
            const NAME: &'static str = $name;
            type Output = $out;
        }
    };
}
command!(InspectSync, "sync.inspect", SyncControl);
command!(SelectSync, "sync.select", SyncControl);
command!(PauseSync, "sync.pause", SyncControl);
command!(CatalogSync, "sync.catalog", SyncCatalog);
command!(PullSync, "sync.pull", SyncPage);
command!(PushSync, "sync.push", SyncPage);

pub trait SyncStore: SpaceStore + PairingStore {
    fn sync_catalog_spaces(
        &mut self,
        subject: &str,
    ) -> CommandResult<Vec<crate::spaces::SpaceSnapshot>>;
    fn sync_control(&mut self, space: &str, pairing: &str) -> CommandResult<SyncControl>;
    fn select_sync(&mut self, p: &SelectSync) -> CommandResult<SyncControl>;
    fn pause_sync(&mut self, p: &PauseSync) -> CommandResult<SyncControl>;
    fn sync_space_exists(&mut self, space: &str) -> CommandResult<bool>;
    fn pull_sync(&mut self, space: &str, pairing: &str, known: &Heads) -> CommandResult<SyncPage>;
    fn push_sync(
        &mut self,
        space: &str,
        pairing: &str,
        base: &Heads,
        changes: &[String],
    ) -> CommandResult<SyncPage>;
}
fn error(code: ErrorCode) -> CommandError {
    CommandError { code }
}
fn validate<C: Command>(r: &CommandRequest<C>) -> CommandResult<()> {
    if r.operation != C::NAME || r.id == [0; 16] {
        Err(error(ErrorCode::InvalidRequest))
    } else {
        Ok(())
    }
}
fn target(space: &str, pairing: &str) -> CommandResult<()> {
    if !crate::spaces::valid_id(space) || !crate::spaces::valid_id(pairing) {
        Err(error(ErrorCode::InvalidRequest))
    } else {
        Ok(())
    }
}
fn paired(tx: &mut impl SyncStore, subject: &str) -> CommandResult<()> {
    if tx
        .pairing(subject)?
        .is_none_or(|r| r.snapshot.status != PairingStatus::Confirmed)
    {
        return Err(error(ErrorCode::AccessDenied));
    }
    Ok(())
}
fn management_requirements<'a>(
    tx: &mut impl SyncStore,
    space: &'a str,
) -> CommandResult<Vec<RequiredAccess<'a>>> {
    let mut required = vec![RequiredAccess::ManageDevices];
    if tx.sync_space_exists(space)? {
        required.push(RequiredAccess::Space {
            id: space,
            permission: SpacePermission::ReadWrite,
        });
    }
    Ok(required)
}

#[utoipa::path(post,path="/v1/commands/sync.inspect",operation_id="sync_inspect",request_body=CommandRequest<InspectSync>,responses((status=200,body=CommandResponse<SyncControl>)),security(("access_key"=[])))]
pub fn inspect(
    tx: &mut impl SyncStore,
    key: &Credential<'_>,
    clock: &impl Clock,
    r: &CommandRequest<InspectSync>,
) -> CommandResult<Execution<SyncControl>> {
    validate(r)?;
    target(&r.parameters.space, &r.parameters.pairing)?;
    let required = management_requirements(tx, &r.parameters.space)?;
    with_authorized(tx, key, &required, clock, |tx, _| {
        Ok(Execution {
            result: tx.sync_control(&r.parameters.space, &r.parameters.pairing)?,
            replayed: false,
        })
    })
}
#[utoipa::path(post,path="/v1/commands/sync.select",operation_id="sync_select",request_body=CommandRequest<SelectSync>,responses((status=200,body=CommandResponse<SyncControl>)),security(("access_key"=[])))]
pub fn select(
    tx: &mut impl SyncStore,
    key: &Credential<'_>,
    clock: &impl Clock,
    r: &CommandRequest<SelectSync>,
) -> CommandResult<Execution<SyncControl>> {
    validate(r)?;
    target(&r.parameters.space, &r.parameters.pairing)?;
    let required = management_requirements(tx, &r.parameters.space)?;
    replay::execute(tx, key, clock, &required, r.id, &r.parameters, |tx| {
        tx.select_sync(&r.parameters)
    })
}
#[utoipa::path(post,path="/v1/commands/sync.pause",operation_id="sync_pause",request_body=CommandRequest<PauseSync>,responses((status=200,body=CommandResponse<SyncControl>)),security(("access_key"=[])))]
pub fn pause(
    tx: &mut impl SyncStore,
    key: &Credential<'_>,
    clock: &impl Clock,
    r: &CommandRequest<PauseSync>,
) -> CommandResult<Execution<SyncControl>> {
    validate(r)?;
    target(&r.parameters.space, &r.parameters.pairing)?;
    let required = management_requirements(tx, &r.parameters.space)?;
    replay::execute(tx, key, clock, &required, r.id, &r.parameters, |tx| {
        tx.pause_sync(&r.parameters)
    })
}
#[utoipa::path(post,path="/v1/commands/sync.catalog",operation_id="sync_catalog",request_body=CommandRequest<CatalogSync>,responses((status=200,body=CommandResponse<SyncCatalog>)),security(("access_key"=[])))]
pub fn catalog(
    tx: &mut impl SyncStore,
    key: &Credential<'_>,
    clock: &impl Clock,
    r: &CommandRequest<CatalogSync>,
) -> CommandResult<Execution<SyncCatalog>> {
    validate(r)?;
    with_authorized_access(
        tx,
        key,
        &[RequiredAccess::ActiveGrant],
        clock,
        |tx, access| {
            let subject = access.subject.as_str();
            paired(tx, subject)?;
            let mut spaces = Vec::new();
            for s in tx.sync_catalog_spaces(subject)? {
                let control = tx.sync_control(&s.space, subject)?;
                if s.state != SpaceState::Active && !control.selected {
                    continue;
                }
                let writable = access.grant.scope.spaces().and_then(|m| m.get(&s.space))
                    == Some(&SpacePermission::ReadWrite);
                spaces.push(SyncEntry {
                    space: s.space,
                    names: s.names,
                    writable,
                    selected: control.selected,
                    paused: control.paused,
                });
            }
            Ok(Execution {
                result: SyncCatalog {
                    protocol: PROTOCOL,
                    format: FORMAT,
                    pairing: subject.into(),
                    spaces,
                },
                replayed: false,
            })
        },
    )
}
fn admitted<T: SyncStore, R>(
    tx: &mut T,
    key: &Credential<'_>,
    clock: &impl Clock,
    space: &str,
    write: bool,
    work: impl FnOnce(&mut T, &str) -> CommandResult<R>,
) -> CommandResult<Execution<R>> {
    with_authorized(
        tx,
        key,
        &[RequiredAccess::Space {
            id: space,
            permission: if write {
                SpacePermission::ReadWrite
            } else {
                SpacePermission::Read
            },
        }],
        clock,
        |tx, subject| {
            paired(tx, subject)?;
            let c = tx.sync_control(space, subject)?;
            if !c.selected || c.paused {
                return Err(error(ErrorCode::Conflict));
            }
            Ok(Execution {
                result: work(tx, subject)?,
                replayed: false,
            })
        },
    )
}
#[utoipa::path(post,path="/v1/commands/sync.pull",operation_id="sync_pull",request_body=CommandRequest<PullSync>,responses((status=200,body=CommandResponse<SyncPage>)),security(("access_key"=[])))]
pub fn pull(
    tx: &mut impl SyncStore,
    key: &Credential<'_>,
    clock: &impl Clock,
    r: &CommandRequest<PullSync>,
) -> CommandResult<Execution<SyncPage>> {
    validate(r)?;
    if !crate::spaces::valid_id(&r.parameters.space) || r.parameters.known.len() > 1024 {
        return Err(error(ErrorCode::InvalidRequest));
    }
    admitted(tx, key, clock, &r.parameters.space, false, |tx, subject| {
        if r.parameters.protocol != PROTOCOL {
            return Err(error(ErrorCode::IncompatibleSync));
        }
        tx.pull_sync(&r.parameters.space, subject, &r.parameters.known)
    })
}
#[utoipa::path(post,path="/v1/commands/sync.push",operation_id="sync_push",request_body=CommandRequest<PushSync>,responses((status=200,body=CommandResponse<SyncPage>)),security(("access_key"=[])))]
pub fn push(
    tx: &mut impl SyncStore,
    key: &Credential<'_>,
    clock: &impl Clock,
    r: &CommandRequest<PushSync>,
) -> CommandResult<Execution<SyncPage>> {
    validate(r)?;
    if !crate::spaces::valid_id(&r.parameters.space) || r.parameters.base.len() > 1024 {
        return Err(error(ErrorCode::InvalidRequest));
    }
    admitted(
        tx,
        key,
        clock,
        &r.parameters.space,
        !r.parameters.changes.is_empty(),
        |tx, subject| {
            if r.parameters.protocol != PROTOCOL {
                return Err(error(ErrorCode::IncompatibleSync));
            }
            tx.push_sync(
                &r.parameters.space,
                subject,
                &r.parameters.base,
                &r.parameters.changes,
            )
        },
    )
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
        access_commands::{AccessList, AccessScope, AccessSnapshot, AccessStore, KeyVerifier},
        invitations::{InvitationRecord, InvitationStore, InvitationVerifier},
        pairing::{PairingRecord, PairingSnapshot, PendingVerifier, RequestPairing},
        replay::{RecordedCommand, ReplayTransaction},
        spaces::SpaceSnapshot,
    };

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> CommandResult<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_secs(100))
        }
    }

    struct MockSyncTx {
        subject: String,
        space: String,
        permission: SpacePermission,
        push_calls: usize,
    }

    impl AccessTransaction for MockSyncTx {
        fn resolve_access(&mut self, _: &Credential<'_>) -> CommandResult<Option<ResolvedAccess>> {
            Ok(Some(ResolvedAccess {
                subject: self.subject.clone(),
                grant: Grant {
                    subject: self.subject.clone(),
                    scope: GrantScope::Spaces(BTreeMap::from([(
                        self.space.clone(),
                        self.permission,
                    )])),
                    expires_at: None,
                    revoked: false,
                },
            }))
        }
    }

    impl ReplayTransaction for MockSyncTx {
        fn recorded(&mut self, _: &[u8]) -> CommandResult<Option<RecordedCommand>> {
            Ok(None)
        }
        fn record(&mut self, _: &[u8], _: &RecordedCommand) -> CommandResult<()> {
            Ok(())
        }
        fn digest_bytes(&self, _: &[u8]) -> [u8; 32] {
            [0; 32]
        }
    }

    impl SpaceStore for MockSyncTx {
        fn create_space(&mut self, _: &str, _: &str, _: &str) -> CommandResult<SpaceSnapshot> {
            unreachable!()
        }
        fn space_snapshot(&mut self, _: &str) -> CommandResult<SpaceSnapshot> {
            unreachable!()
        }
        fn spaces_for_subject(&mut self, _: &str) -> CommandResult<Vec<SpaceSnapshot>> {
            unreachable!()
        }
        fn rename_space(&mut self, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_space_lifecycle(&mut self, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl AccessStore for MockSyncTx {
        fn access_snapshot(&mut self, _: &str) -> CommandResult<Option<AccessSnapshot>> {
            unreachable!()
        }
        fn revoke_subject(&mut self, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn issue_subject(
            &mut self,
            _: &str,
            _: KeyVerifier,
            _: &AccessScope,
            _: Option<SystemTime>,
        ) -> CommandResult<()> {
            unreachable!()
        }
        fn replace_subject(
            &mut self,
            _: &str,
            _: KeyVerifier,
            _: &AccessScope,
            _: Option<SystemTime>,
        ) -> CommandResult<()> {
            unreachable!()
        }
        fn list_access(&mut self, _: Option<&str>) -> CommandResult<AccessList> {
            unreachable!()
        }
    }

    impl InvitationStore for MockSyncTx {
        fn invitation(&mut self, _: &str) -> CommandResult<Option<InvitationRecord>> {
            unreachable!()
        }
        fn insert_invitation(
            &mut self,
            _: &str,
            _: InvitationVerifier,
            _: i64,
            _: i64,
        ) -> CommandResult<()> {
            unreachable!()
        }
        fn cancel_invitation(&mut self, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn invitations(&mut self, _: Option<&str>) -> CommandResult<Vec<InvitationRecord>> {
            unreachable!()
        }
    }

    impl PairingStore for MockSyncTx {
        fn pairing(&mut self, id: &str) -> CommandResult<Option<PairingRecord>> {
            Ok(Some(PairingRecord {
                snapshot: PairingSnapshot {
                    request: id.into(),
                    invitation: format!("{:032x}", 3),
                    label: "Peer".into(),
                    created_at_unix_ms: 1,
                    status: PairingStatus::Confirmed,
                    subject: Some(id.into()),
                    version: StateVersion([1; 32]),
                },
                verifier: PendingVerifier([0; 32]),
                access_verifier: KeyVerifier([0; 32]),
            }))
        }
        fn insert_pairing(
            &mut self,
            _: &RequestPairing,
            _: PendingVerifier,
            _: i64,
        ) -> CommandResult<()> {
            unreachable!()
        }
        fn fail_invitation(&mut self, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn cancel_pairing(&mut self, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn decide_pairing(&mut self, _: &str, _: bool) -> CommandResult<()> {
            unreachable!()
        }
        fn pairings(&mut self, _: Option<&str>) -> CommandResult<Vec<PairingSnapshot>> {
            unreachable!()
        }
        fn verifier_matches(&self, _: &[u8; 32], _: &[u8; 32]) -> bool {
            unreachable!()
        }
    }

    impl SyncStore for MockSyncTx {
        fn sync_catalog_spaces(&mut self, _: &str) -> CommandResult<Vec<SpaceSnapshot>> {
            unreachable!()
        }
        fn sync_control(&mut self, space: &str, pairing: &str) -> CommandResult<SyncControl> {
            Ok(SyncControl {
                space: space.into(),
                pairing: pairing.into(),
                selected: true,
                paused: false,
                selection_version: StateVersion([2; 32]),
                pause_version: StateVersion([3; 32]),
            })
        }
        fn select_sync(&mut self, _: &SelectSync) -> CommandResult<SyncControl> {
            unreachable!()
        }
        fn pause_sync(&mut self, _: &PauseSync) -> CommandResult<SyncControl> {
            unreachable!()
        }
        fn sync_space_exists(&mut self, _: &str) -> CommandResult<bool> {
            Ok(true)
        }
        fn pull_sync(&mut self, _: &str, _: &str, _: &Heads) -> CommandResult<SyncPage> {
            unreachable!()
        }
        fn push_sync(
            &mut self,
            space: &str,
            _: &str,
            base: &Heads,
            _: &[String],
        ) -> CommandResult<SyncPage> {
            self.push_calls += 1;
            Ok(SyncPage {
                protocol: PROTOCOL,
                space: space.into(),
                base: base.clone(),
                heads: Vec::new(),
                changes: Vec::new(),
                complete: true,
            })
        }
    }

    #[test]
    fn push_with_empty_changes_requires_read_while_non_empty_requires_read_write() {
        let space = format!("{:032x}", 1);
        let mut tx = MockSyncTx {
            subject: format!("{:032x}", 9),
            space: space.clone(),
            permission: SpacePermission::Read,
            push_calls: 0,
        };
        let cred = Credential(&[4; 32]);
        let empty = CommandRequest {
            id: [1; 16],
            operation: PushSync::NAME.into(),
            parameters: PushSync {
                protocol: PROTOCOL,
                space: space.clone(),
                base: Vec::new(),
                changes: Vec::new(),
            },
        };
        let page = push(&mut tx, &cred, &FixedClock, &empty).unwrap();
        assert!(!page.replayed);
        assert!(page.result.complete);
        assert_eq!(tx.push_calls, 1);

        let non_empty = CommandRequest {
            id: [2; 16],
            operation: PushSync::NAME.into(),
            parameters: PushSync {
                protocol: PROTOCOL,
                space: space.clone(),
                base: Vec::new(),
                changes: vec!["aa".into()],
            },
        };
        assert_eq!(
            push(&mut tx, &cred, &FixedClock, &non_empty)
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(tx.push_calls, 1);

        let wrong_protocol = CommandRequest {
            id: [3; 16],
            operation: PushSync::NAME.into(),
            parameters: PushSync {
                protocol: PROTOCOL + 1,
                space,
                base: Vec::new(),
                changes: Vec::new(),
            },
        };
        assert_eq!(
            push(&mut tx, &cred, &FixedClock, &wrong_protocol)
                .unwrap_err()
                .code,
            ErrorCode::IncompatibleSync
        );

        tx.permission = SpacePermission::ReadWrite;
        push(&mut tx, &cred, &FixedClock, &non_empty).unwrap();
        assert_eq!(tx.push_calls, 2);
    }
}
