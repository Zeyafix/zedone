#![forbid(unsafe_code)]

mod common;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    process::{Command as ProcessCommand, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::Request,
};
use serde::Serialize;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use zedone_adapters::{
    CommandClient, LocalCommand, MAINTENANCE_OPERATIONS, MAX_ARCHIVE_UPLOAD_JSON_BYTES,
    MAX_EXCHANGE_BYTES, MAX_REQUEST_BYTES, REGISTERED_OPERATIONS, SERVICE_OPERATIONS, Service,
    http, is_maintenance_command, maintenance::Maintenance, response_limit,
};
use zedone_core::{
    access::Credential,
    access_commands::{
        AccessMode, AccessScope, InspectAccess, IssueAccess, ListAccess, ReplaceAccess,
        RevokeAccess,
    },
    backup_catalog::{
        CatalogDelete, CatalogFolder, CatalogRead, ChangeBackupLocation, CleanupBackupLocation,
        ForgetBackupFolder, InspectBackupFolders, InspectBackupLocation,
    },
    backups::{DeleteDailyBackup, InspectDailyBackups, ReadDailyBackup, RetryDailyBackup},
    card_history::{
        AutosaveCard, BeginCardEditing, FinishCardEditing, ReadCardHistory, RestoreCardText,
    },
    cards::{
        self as core_cards, CardSnapshot, CardStore, CreateCard, EditCard, ListCards, ReadCard,
        ResolveCardDeletion, ResolveCardText, RestoreCard, SetCardCompleted, TrashCard,
    },
    cleanup::{
        ClearHistory, InspectHistory, InspectTrash, PurgeTrash, ResolvePurge, TrashSelection,
    },
    column_positions::{InspectColumnPositions, ResolveColumnPosition},
    columns::{
        ColumnStore, CreateColumn, ListColumns, ReadColumn, RenameColumn, ResolveColumnDeletion,
        ResolveColumnName, RestoreColumn, TrashColumn,
    },
    command::Command,
    error::ErrorCode,
    installation_cleanup::CleanupCommand,
    installation_setup::SetupCommand,
    invitations::{
        CancelInvitation, CreateInvitation, InspectInvitation, InvitationVerifier, ListInvitations,
    },
    maintenance::MaintenanceCommand,
    ordering::{CardPlacement, MoveCard, MoveColumn, OrderStore, Rank},
    pairing::{
        CancelPairing, ConfirmPairing, InspectPairing, ListPairings, RejectPairing, UnlinkPairing,
    },
    placements::{InspectCardPlacements, ResolveCardPlacement},
    recovery::{
        InspectRecovery, ReadSafetyBackup, RecoveryPause, RestoreSnapshot,
        missing::{InspectMissingRecovery, RestoreMissingSnapshot},
    },
    replay::{CommandId, StateVersion},
    search::{self as core_search, SearchCards, SearchScope},
    snapshots::{
        self as core_snapshots, AbortArchiveUpload, ExportSpace, ImportSpace, WriteArchiveUpload,
    },
    spaces::{
        self as core_spaces, CreateSpace, ListSpaces, ReadSpace, RenameSpace, ResolveSpaceDeletion,
        ResolveSpaceName, RestoreSpace, SpaceSnapshot, SpaceState, SpaceStore, TrashSpace,
    },
    sync::{CatalogSync, InspectSync, PROTOCOL, PauseSync, PullSync, PushSync, SelectSync},
    tag_assignments::{InspectCardTags, ResolveCardTag},
    tag_deletion::ResolveTagDeletion,
    tag_names::{ResolveTagNames, TagNameChoice},
    tags::{CreateTag, DeleteTag, ListTags, ReadTag, RenameTag, SetCardTag},
    updates::UpdateCommand,
    wire::{COMMAND_RESPONSE_TIMEOUT_MS, CommandRequest, CommandResponse},
};
use zedone_storage::{Storage, access::PendingAccess};

fn hex_key(access: &PendingAccess) -> String {
    access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn id32(n: u64) -> String {
    format!("{n:032x}")
}

fn cmd_id(n: u64) -> CommandId {
    let mut bytes = [0u8; 16];
    bytes[0] = 0x7c;
    bytes[8..16].copy_from_slice(&n.to_be_bytes());
    bytes
}

struct Seq(u64);
impl Seq {
    fn next(&mut self) -> CommandId {
        self.0 += 1;
        cmd_id(self.0)
    }
}

fn openapi_operations() -> BTreeSet<String> {
    let doc = zedone_core::openapi_document();
    doc["paths"]
        .as_object()
        .unwrap()
        .keys()
        .map(|path| path.strip_prefix("/v1/commands/").unwrap().to_owned())
        .collect()
}

async fn post_router(router: &Router, operation: &str, body: Vec<u8>, key: &str) -> Value {
    let response = router
        .clone()
        .oneshot(
            Request::post(format!("/v1/commands/{operation}"))
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {key}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    serde_json::from_slice(
        &to_bytes(response.into_body(), response_limit(operation))
            .await
            .unwrap(),
    )
    .unwrap()
}

fn wire_bytes<C: Command>(id: CommandId, parameters: &C) -> Vec<u8> {
    serde_json::to_vec(&CommandRequest {
        id,
        operation: C::NAME.to_owned(),
        parameters,
    })
    .unwrap()
}

struct ParityHarness {
    exercised: BTreeSet<String>,
    client: CommandClient,
    router: Router,
    seq: Seq,
}

impl ParityHarness {
    fn new(client: CommandClient, router: Router) -> Self {
        Self {
            exercised: BTreeSet::new(),
            client,
            router,
            seq: Seq(0),
        }
    }

    async fn check<C: LocalCommand>(
        &mut self,
        id: CommandId,
        key: &str,
        parameters: C,
        expected_error: Option<&str>,
    ) -> Value {
        self.exercised.insert(C::NAME.to_owned());
        let body = wire_bytes(id, &parameters);
        let typed = serde_json::to_value(self.client.execute(id, parameters, key).await).unwrap();
        match expected_error {
            None => assert_eq!(typed["status"], "ok", "{} failed: {typed}", C::NAME),
            Some(code) => assert_eq!(
                typed["error"]["code"],
                code,
                "{} unexpected response: {typed}",
                C::NAME
            ),
        }
        let http = post_router(&self.router, C::NAME, body, key).await;
        assert_eq!(http["status"], typed["status"], "{}", C::NAME);
        if typed["status"] == "ok" {
            if C::NAME == ExportSpace::NAME {
                let decode_archive = |hex: &str| -> (Value, Vec<u8>) {
                    let raw: Vec<u8> = (0..hex.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                        .collect();
                    assert!(raw.starts_with(b"ZEDSPACE"));
                    let header_len =
                        usize::try_from(u64::from_le_bytes(raw[12..20].try_into().unwrap()))
                            .unwrap();
                    let header: Value = serde_json::from_slice(&raw[28..28 + header_len]).unwrap();
                    let payload_end = raw.len() - 32;
                    (header, raw[28 + header_len..payload_end].to_vec())
                };
                let (typed_hdr, typed_body) =
                    decode_archive(typed["result"]["archive"].as_str().unwrap());
                let (http_hdr, http_body) =
                    decode_archive(http["result"]["archive"].as_str().unwrap());
                assert_eq!(typed_hdr["space"], http_hdr["space"]);
                assert_eq!(typed_body, http_body);
            } else {
                assert_eq!(http["result"], typed["result"], "{}", C::NAME);
            }
        } else {
            assert_eq!(http["error"], typed["error"], "{}", C::NAME);
        }
        typed
    }

    async fn ok<C: LocalCommand>(&mut self, key: &str, parameters: C) -> Value {
        let id = self.seq.next();
        self.check(id, key, parameters, None).await
    }

    async fn ok_with_id<C: LocalCommand>(
        &mut self,
        id: CommandId,
        key: &str,
        parameters: C,
    ) -> Value {
        self.check(id, key, parameters, None).await
    }

    async fn err<C: LocalCommand>(&mut self, key: &str, parameters: C, code: &str) -> Value {
        let id = self.seq.next();
        self.check(id, key, parameters, Some(code)).await
    }
}

fn version_of(value: &Value) -> StateVersion {
    serde_json::from_value(value["result"]["version"].clone()).unwrap()
}

fn normalized_card(card: &CardSnapshot) -> Value {
    json!({
        "space": card.space,
        "card": card.card,
        "columns": card.columns,
        "titles": card.titles,
        "descriptions": card.descriptions,
        "completed": card.completed,
        "tags": card.tags,
        "state": card.state,
        "deletion_conflict": card.deletion_conflict,
    })
}

fn normalized_space(space: &SpaceSnapshot) -> Value {
    json!({
        "space": space.space,
        "names": space.names,
        "state": space.state,
        "empty": space.empty,
    })
}

#[test]
fn registered_operations_match_openapi_without_drift() {
    let openapi = openapi_operations();
    let registered: BTreeSet<String> = REGISTERED_OPERATIONS
        .iter()
        .map(|op| (*op).to_owned())
        .collect();
    assert_eq!(registered.len(), REGISTERED_OPERATIONS.len());
    assert_eq!(registered, openapi);

    let service: BTreeSet<String> = SERVICE_OPERATIONS
        .iter()
        .map(|op| (*op).to_owned())
        .collect();
    let maintenance: BTreeSet<String> = MAINTENANCE_OPERATIONS
        .iter()
        .map(|op| (*op).to_owned())
        .collect();
    assert_eq!(service.len(), SERVICE_OPERATIONS.len());
    assert_eq!(maintenance.len(), MAINTENANCE_OPERATIONS.len());
    assert!(service.is_disjoint(&maintenance));
    let union: BTreeSet<String> = service.union(&maintenance).cloned().collect();
    assert_eq!(union, registered);
    for op in &maintenance {
        assert!(is_maintenance_command(op), "{op}");
    }
    for op in &service {
        assert!(!is_maintenance_command(op), "{op}");
    }
    assert!(!is_maintenance_command("unknown.operation"));
}

#[tokio::test]
async fn all_registered_operations_execute_through_typed_and_http_dispatch() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("zedone.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let a = admin.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&a))
        .await
        .unwrap();
    let service = Service::new(storage.clone());
    let maintenance = Maintenance::open(db_path, Some(service.clone()), None)
        .await
        .unwrap();
    let admin_key = hex_key(&admin);
    let owner_key = maintenance.local_session().unwrap().key;
    let mut h = ParityHarness::new(
        CommandClient::maintenance(maintenance.clone()),
        http::maintenance_router(maintenance.clone()),
    );

    let (s1, c1, c2, k1, k2, t1) = (id32(1), id32(10), id32(11), id32(20), id32(21), id32(30));
    let zero_ver = StateVersion([0; 32]);

    h.ok(&owner_key, SetupCommand::Inspect {}).await;
    h.ok(&owner_key, CleanupCommand::Inspect {}).await;
    h.ok(&owner_key, MaintenanceCommand::Inspect {}).await;
    h.ok(&admin_key, UpdateCommand::Inspect {}).await;

    let mut space_ver = version_of(
        &h.ok(
            &admin_key,
            CreateSpace {
                space: s1.clone(),
                name: "Alpha".into(),
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        ReadSpace {
            space: s1.clone(),
            include_column_contents: Some(true),
        },
    )
    .await;
    h.ok(
        &admin_key,
        ListSpaces {
            include_trashed: true,
            include_contents: Some(false),
        },
    )
    .await;
    space_ver = version_of(
        &h.ok(
            &admin_key,
            RenameSpace {
                space: s1.clone(),
                name: "Alpha Renamed".into(),
                expected: space_ver,
            },
        )
        .await,
    );
    h.err(
        &admin_key,
        ResolveSpaceName {
            space: s1.clone(),
            name: "Resolved".into(),
            expected: space_ver,
        },
        "conflict",
    )
    .await;
    h.err(
        &admin_key,
        ResolveSpaceDeletion {
            space: s1.clone(),
            expected: space_ver,
            keep: true,
        },
        "conflict",
    )
    .await;
    let trashed_space_ver = version_of(
        &h.ok(
            &admin_key,
            TrashSpace {
                space: s1.clone(),
                expected: space_ver,
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        RestoreSpace {
            space: s1.clone(),
            expected: trashed_space_ver,
        },
    )
    .await;

    let mut col1_ver = version_of(
        &h.ok(
            &admin_key,
            CreateColumn {
                space: s1.clone(),
                column: c1.clone(),
                name: "Todo".into(),
            },
        )
        .await,
    );
    let mut col2_ver = version_of(
        &h.ok(
            &admin_key,
            CreateColumn {
                space: s1.clone(),
                column: c2.clone(),
                name: "Done".into(),
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        ReadColumn {
            space: s1.clone(),
            column: c1.clone(),
        },
    )
    .await;
    h.ok(
        &admin_key,
        ListColumns {
            space: s1.clone(),
            include_trashed: true,
        },
    )
    .await;
    col1_ver = version_of(
        &h.ok(
            &admin_key,
            RenameColumn {
                space: s1.clone(),
                column: c1.clone(),
                name: "Backlog".into(),
                expected: col1_ver,
            },
        )
        .await,
    );
    h.err(
        &admin_key,
        ResolveColumnName {
            space: s1.clone(),
            column: c1.clone(),
            name: "Backlog".into(),
            expected: col1_ver,
        },
        "conflict",
    )
    .await;
    h.err(
        &admin_key,
        ResolveColumnDeletion {
            space: s1.clone(),
            column: c1.clone(),
            expected: col1_ver,
            keep: true,
        },
        "conflict",
    )
    .await;
    col2_ver = version_of(
        &h.ok(
            &admin_key,
            MoveColumn {
                space: s1.clone(),
                column: c2.clone(),
                before: Some(c1.clone()),
                expected: col2_ver,
            },
        )
        .await,
    );
    let trashed_col_ver = version_of(
        &h.ok(
            &admin_key,
            TrashColumn {
                space: s1.clone(),
                column: c2.clone(),
                expected: col2_ver,
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        RestoreColumn {
            space: s1.clone(),
            column: c2.clone(),
            expected: trashed_col_ver,
        },
    )
    .await;
    let col_pos = h
        .ok(
            &admin_key,
            InspectColumnPositions {
                space: s1.clone(),
                column: c1.clone(),
            },
        )
        .await;
    let col_pos_ver: StateVersion =
        serde_json::from_value(col_pos["result"]["column"]["version"].clone()).unwrap();
    h.err(
        &admin_key,
        ResolveColumnPosition {
            space: s1.clone(),
            column: c1.clone(),
            position: Rank::Legacy(1),
            expected: col_pos_ver,
        },
        "conflict",
    )
    .await;

    let mut k1_ver = version_of(
        &h.ok(
            &admin_key,
            CreateCard {
                space: s1.clone(),
                card: k1.clone(),
                column: c1.clone(),
                title: "First card".into(),
                description: "Body".into(),
            },
        )
        .await,
    );
    let k2_ver = version_of(
        &h.ok(
            &admin_key,
            CreateCard {
                space: s1.clone(),
                card: k2.clone(),
                column: c1.clone(),
                title: "Second card".into(),
                description: "Trash me".into(),
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        ReadCard {
            space: s1.clone(),
            card: k1.clone(),
        },
    )
    .await;
    h.ok(
        &admin_key,
        ListCards {
            space: s1.clone(),
            include_trashed: true,
        },
    )
    .await;
    h.ok(
        &admin_key,
        SearchCards {
            query: "First".into(),
            scope: SearchScope::space(s1.clone()),
        },
    )
    .await;

    let begin_id = h.seq.next();
    let session_id: String = begin_id.iter().map(|b| format!("{b:02x}")).collect();
    k1_ver = version_of(
        &h.ok_with_id(
            begin_id,
            &admin_key,
            BeginCardEditing {
                space: s1.clone(),
                card: k1.clone(),
                expected: k1_ver,
            },
        )
        .await,
    );
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            AutosaveCard {
                space: s1.clone(),
                card: k1.clone(),
                session: session_id.clone(),
                title: "First card autosaved".into(),
                description: "Draft".into(),
                expected: k1_ver,
            },
        )
        .await,
    );
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            FinishCardEditing {
                space: s1.clone(),
                card: k1.clone(),
                session: session_id,
                expected: k1_ver,
            },
        )
        .await,
    );
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            EditCard {
                space: s1.clone(),
                card: k1.clone(),
                title: "First card edited".into(),
                description: "Updated".into(),
                expected: k1_ver,
            },
        )
        .await,
    );
    let history = h
        .ok(
            &admin_key,
            ReadCardHistory {
                space: s1.clone(),
                card: k1.clone(),
                after: None,
                limit: 20,
                expected: None,
            },
        )
        .await;
    let first_text_ver = history["result"]["versions"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            RestoreCardText {
                space: s1.clone(),
                card: k1.clone(),
                text_version: first_text_ver,
                expected: k1_ver,
            },
        )
        .await,
    );
    h.err(
        &admin_key,
        ResolveCardText {
            space: s1.clone(),
            card: k1.clone(),
            title: "Resolved".into(),
            description: "Text".into(),
            expected: k1_ver,
        },
        "conflict",
    )
    .await;
    h.err(
        &admin_key,
        ResolveCardDeletion {
            space: s1.clone(),
            card: k1.clone(),
            expected: k1_ver,
            keep: true,
        },
        "conflict",
    )
    .await;
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            SetCardCompleted {
                space: s1.clone(),
                card: k1.clone(),
                completed: true,
                expected: k1_ver,
            },
        )
        .await,
    );
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            MoveCard {
                space: s1.clone(),
                card: k1.clone(),
                column: c2.clone(),
                before: None,
                expected: k1_ver,
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        InspectCardPlacements {
            space: s1.clone(),
            card: k1.clone(),
        },
    )
    .await;
    h.err(
        &admin_key,
        ResolveCardPlacement {
            space: s1.clone(),
            card: k1.clone(),
            placement: CardPlacement {
                column: c2.clone(),
                rank: Rank::Legacy(1),
            },
            expected: k1_ver,
        },
        "conflict",
    )
    .await;
    let trashed_k1_ver = version_of(
        &h.ok(
            &admin_key,
            TrashCard {
                space: s1.clone(),
                card: k1.clone(),
                expected: k1_ver,
            },
        )
        .await,
    );
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            RestoreCard {
                space: s1.clone(),
                card: k1.clone(),
                expected: trashed_k1_ver,
                column: None,
                expected_column: None,
            },
        )
        .await,
    );

    let mut t1_ver = version_of(
        &h.ok(
            &admin_key,
            CreateTag {
                space: s1.clone(),
                tag: t1.clone(),
                name: "Core".into(),
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        ReadTag {
            space: s1.clone(),
            tag: t1.clone(),
        },
    )
    .await;
    h.ok(
        &admin_key,
        ListTags {
            space: s1.clone(),
            include_deleted: true,
        },
    )
    .await;
    t1_ver = version_of(
        &h.ok(
            &admin_key,
            RenameTag {
                space: s1.clone(),
                tag: t1.clone(),
                name: "Urgent".into(),
                expected: t1_ver,
            },
        )
        .await,
    );
    k1_ver = version_of(
        &h.ok(
            &admin_key,
            SetCardTag {
                space: s1.clone(),
                card: k1.clone(),
                tag: t1.clone(),
                present: true,
                expected: k1_ver,
                expected_tag: t1_ver,
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        InspectCardTags {
            space: s1.clone(),
            card: k1.clone(),
        },
    )
    .await;
    t1_ver = version_of(
        &h.ok(
            &admin_key,
            ReadTag {
                space: s1.clone(),
                tag: t1.clone(),
            },
        )
        .await,
    );
    h.err(
        &admin_key,
        ResolveCardTag {
            space: s1.clone(),
            card: k1.clone(),
            tag: t1.clone(),
            present: true,
            expected: k1_ver,
            expected_tag: t1_ver,
        },
        "conflict",
    )
    .await;
    h.err(
        &admin_key,
        ResolveTagNames {
            space: s1.clone(),
            tag: t1.clone(),
            names: vec![TagNameChoice {
                tag: t1.clone(),
                name: "Urgent".into(),
                expected: t1_ver,
            }],
        },
        "conflict",
    )
    .await;
    h.err(
        &admin_key,
        ResolveTagDeletion {
            space: s1.clone(),
            tag: t1.clone(),
            keep: true,
            expected: t1_ver,
        },
        "conflict",
    )
    .await;
    h.ok(
        &admin_key,
        DeleteTag {
            space: s1.clone(),
            tag: t1.clone(),
            expected: t1_ver,
        },
    )
    .await;

    h.ok(
        &admin_key,
        TrashCard {
            space: s1.clone(),
            card: k2.clone(),
            expected: k2_ver,
        },
    )
    .await;
    let trash_ver = version_of(
        &h.ok(
            &admin_key,
            InspectTrash {
                space: s1.clone(),
                selection: TrashSelection::All,
            },
        )
        .await,
    );
    h.err(
        &admin_key,
        ResolvePurge {
            space: s1.clone(),
            selection: TrashSelection::All,
            expected: trash_ver,
            keep: false,
        },
        "conflict",
    )
    .await;
    h.ok(
        &admin_key,
        PurgeTrash {
            space: s1.clone(),
            selection: TrashSelection::All,
            expected: trash_ver,
        },
    )
    .await;
    let hist_ver = version_of(
        &h.ok(
            &admin_key,
            InspectHistory {
                space: s1.clone(),
                card: Some(k1.clone()),
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        ClearHistory {
            space: s1.clone(),
            card: Some(k1.clone()),
            expected: hist_ver,
        },
    )
    .await;

    let exported = h.ok(&admin_key, ExportSpace { space: s1.clone() }).await;
    let archive_hex = exported["result"]["archive"].as_str().unwrap().to_owned();
    let (upload_local, upload_http) = (id32(40), id32(41));
    h.exercised.insert(WriteArchiveUpload::NAME.to_owned());
    let local_upload = serde_json::to_value(
        h.client
            .execute(
                h.seq.next(),
                WriteArchiveUpload {
                    upload: upload_local.clone(),
                    offset: 0,
                    chunk: "deadbeef".into(),
                    finish: false,
                },
                &admin_key,
            )
            .await,
    )
    .unwrap();
    let http_upload = post_router(
        &h.router,
        WriteArchiveUpload::NAME,
        wire_bytes(
            h.seq.next(),
            &WriteArchiveUpload {
                upload: upload_http.clone(),
                offset: 0,
                chunk: "deadbeef".into(),
                finish: false,
            },
        ),
        &admin_key,
    )
    .await;
    assert_eq!(local_upload["status"], "ok");
    assert_eq!(http_upload["status"], "ok");
    assert_eq!(
        local_upload["result"]["bytes"],
        http_upload["result"]["bytes"]
    );
    assert_eq!(
        local_upload["result"]["finalized"],
        http_upload["result"]["finalized"]
    );
    h.exercised.insert(AbortArchiveUpload::NAME.to_owned());
    let local_abort = serde_json::to_value(
        h.client
            .execute(
                h.seq.next(),
                AbortArchiveUpload {
                    upload: upload_local,
                },
                &admin_key,
            )
            .await,
    )
    .unwrap();
    let http_abort = post_router(
        &h.router,
        AbortArchiveUpload::NAME,
        wire_bytes(
            h.seq.next(),
            &AbortArchiveUpload {
                upload: upload_http,
            },
        ),
        &admin_key,
    )
    .await;
    assert_eq!(local_abort["status"], "ok");
    assert_eq!(http_abort["status"], "ok");
    assert_eq!(
        local_abort["result"]["deleted"],
        http_abort["result"]["deleted"]
    );
    h.ok(
        &admin_key,
        ImportSpace {
            archive: Some(archive_hex.clone()),
            upload: None,
        },
    )
    .await;

    let rec = h
        .ok(&admin_key, InspectRecovery { space: s1.clone() })
        .await;
    let rec_pause_ver: StateVersion =
        serde_json::from_value(rec["result"]["pause_version"].clone()).unwrap();
    h.ok(
        &admin_key,
        RecoveryPause {
            space: s1.clone(),
            paused: true,
            expected: rec_pause_ver,
        },
    )
    .await;
    let rec_ver = version_of(
        &h.ok(&admin_key, InspectRecovery { space: s1.clone() })
            .await,
    );
    let restored_snap = h
        .ok(
            &admin_key,
            RestoreSnapshot {
                space: s1.clone(),
                archive: archive_hex.clone(),
                expected: rec_ver,
            },
        )
        .await;
    let safety_id = restored_snap["result"]["safety"]
        .as_str()
        .unwrap()
        .to_owned();
    h.ok(
        &admin_key,
        ReadSafetyBackup {
            space: s1.clone(),
            safety: safety_id,
        },
    )
    .await;
    h.err(
        &admin_key,
        InspectMissingRecovery {
            archive: archive_hex.clone(),
        },
        "stale_state",
    )
    .await;
    h.err(
        &admin_key,
        RestoreMissingSnapshot {
            space: s1.clone(),
            archive: archive_hex,
            expected: zero_ver,
        },
        "stale_state",
    )
    .await;

    storage.daily_tick(true).await.unwrap();
    let daily = h
        .ok(&admin_key, InspectDailyBackups { space: s1.clone() })
        .await;
    let copy_id = daily["result"]["copies"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    h.ok(
        &admin_key,
        ReadDailyBackup {
            space: s1.clone(),
            copy: copy_id.clone(),
        },
    )
    .await;
    h.ok(
        &admin_key,
        RetryDailyBackup {
            space: s1.clone(),
            failed_sequence: 1,
        },
    )
    .await;

    let default_folder = service
        .select_backup_folder(&admin_key, None, true)
        .await
        .unwrap()
        .id;
    let folders = h.ok(&admin_key, InspectBackupFolders {}).await;
    assert!(!folders["result"]["folders"].as_array().unwrap().is_empty());
    let loc_ver = version_of(&h.ok(&admin_key, InspectBackupLocation {}).await);
    let catalog = h
        .ok(
            &admin_key,
            CatalogFolder {
                folder: default_folder.clone(),
            },
        )
        .await;
    let catalog_copy_id = catalog["result"]["copies"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let catalog_copy_digest: StateVersion =
        serde_json::from_value(catalog["result"]["copies"][0]["digest"].clone()).unwrap();
    h.ok(
        &admin_key,
        CatalogRead {
            folder: default_folder.clone(),
            copy: catalog_copy_id.clone(),
            expected: catalog_copy_digest,
        },
    )
    .await;
    h.ok(
        &admin_key,
        DeleteDailyBackup {
            space: s1.clone(),
            copy: copy_id,
        },
    )
    .await;
    h.err(
        &admin_key,
        CatalogDelete {
            folder: default_folder.clone(),
            copy: catalog_copy_id,
            expected: catalog_copy_digest,
        },
        "unavailable",
    )
    .await;
    h.ok(
        &admin_key,
        ChangeBackupLocation {
            folder: default_folder.clone(),
            expected: loc_ver,
        },
    )
    .await;
    h.ok(&admin_key, CleanupBackupLocation { expected: loc_ver })
        .await;
    h.ok(
        &admin_key,
        ForgetBackupFolder {
            folder: default_folder,
        },
    )
    .await;

    let extra = PendingAccess::generate().unwrap();
    let extra_ver = version_of(
        &h.ok(
            &admin_key,
            IssueAccess {
                subject: extra.subject().to_owned(),
                verifier: extra.registration_verifier(),
                scope: AccessScope::spaces(BTreeMap::from([(s1.clone(), AccessMode::Read)])),
                expires_at_unix_ms: None,
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        InspectAccess {
            subject: extra.subject().to_owned(),
        },
    )
    .await;
    h.ok(&admin_key, ListAccess { after: None }).await;
    let extra2 = PendingAccess::generate().unwrap();
    let replaced_ver = version_of(
        &h.ok(
            &admin_key,
            ReplaceAccess {
                subject: extra.subject().to_owned(),
                verifier: extra2.registration_verifier(),
                scope: AccessScope::spaces(BTreeMap::from([(s1.clone(), AccessMode::ReadWrite)])),
                expires_at_unix_ms: None,
                expected: extra_ver,
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        RevokeAccess {
            subject: extra.subject().to_owned(),
            expected: replaced_ver,
        },
    )
    .await;

    let inv_id = id32(50);
    let inv_ver = version_of(
        &h.ok(
            &admin_key,
            CreateInvitation {
                invitation: inv_id.clone(),
                verifier: InvitationVerifier([9; 32]),
            },
        )
        .await,
    );
    h.ok(
        &admin_key,
        InspectInvitation {
            invitation: inv_id.clone(),
        },
    )
    .await;
    h.ok(&admin_key, ListInvitations { after: None }).await;
    h.ok(
        &admin_key,
        CancelInvitation {
            invitation: inv_id,
            expected: inv_ver,
        },
    )
    .await;

    let missing_pairing = id32(60);
    h.ok(&admin_key, ListPairings { after: None }).await;
    h.err(
        &admin_key,
        InspectPairing {
            request: missing_pairing.clone(),
        },
        "not_found",
    )
    .await;
    h.err(
        &admin_key,
        CancelPairing {
            request: missing_pairing.clone(),
            expected: zero_ver,
        },
        "not_found",
    )
    .await;
    h.err(
        &admin_key,
        ConfirmPairing {
            request: missing_pairing.clone(),
            expected: zero_ver,
            scope: AccessScope::spaces(BTreeMap::from([(s1.clone(), AccessMode::Read)])),
            expires_at_unix_ms: None,
        },
        "not_found",
    )
    .await;
    h.err(
        &admin_key,
        RejectPairing {
            request: missing_pairing.clone(),
            expected: zero_ver,
        },
        "not_found",
    )
    .await;
    h.err(
        &admin_key,
        UnlinkPairing {
            request: missing_pairing.clone(),
            expected: zero_ver,
        },
        "not_found",
    )
    .await;

    let sync_state = h
        .ok(
            &admin_key,
            InspectSync {
                space: s1.clone(),
                pairing: missing_pairing.clone(),
            },
        )
        .await;
    let selection_ver: StateVersion =
        serde_json::from_value(sync_state["result"]["selection_version"].clone()).unwrap();
    let pause_ver: StateVersion =
        serde_json::from_value(sync_state["result"]["pause_version"].clone()).unwrap();
    h.ok(
        &admin_key,
        SelectSync {
            space: s1.clone(),
            pairing: missing_pairing.clone(),
            selected: true,
            expected: selection_ver,
        },
    )
    .await;
    h.ok(
        &admin_key,
        PauseSync {
            space: s1.clone(),
            pairing: missing_pairing,
            paused: true,
            expected: pause_ver,
        },
    )
    .await;
    h.err(&admin_key, CatalogSync {}, "access_denied").await;
    h.err(
        &admin_key,
        PullSync {
            protocol: PROTOCOL,
            space: s1.clone(),
            known: Vec::new(),
        },
        "access_denied",
    )
    .await;
    h.err(
        &admin_key,
        PushSync {
            protocol: PROTOCOL,
            space: s1,
            base: Vec::new(),
            changes: Vec::new(),
        },
        "access_denied",
    )
    .await;

    assert_eq!(h.exercised, openapi_operations());
    maintenance.shutdown().await.unwrap();
}

async fn prepare_conflicted_seed(path: &std::path::Path, admin: &Arc<PendingAccess>) {
    let storage = Storage::open(path).await.unwrap();
    let (init_owner, remote_owner, local_owner) = (admin.clone(), admin.clone(), admin.clone());
    common::seed_sync_conflict(
        &storage,
        admin,
        &id32(100),
        &id32(199),
        move |tx| {
            tx.bootstrap_access(&init_owner)?;
            tx.create_space(&id32(100), "Shared Space", init_owner.subject())?;
            tx.create_column(&id32(100), &id32(101), "Col A")?;
            tx.create_column(&id32(100), &id32(102), "Col B")?;
            tx.create_card(
                &CreateCard {
                    space: id32(100),
                    column: id32(101),
                    card: id32(103),
                    title: "Base Title".into(),
                    description: "Base Desc".into(),
                },
                init_owner.subject(),
                &id32(104),
            )?;
            Ok(())
        },
        move |tx| {
            tx.rename_space(&id32(100), "Remote Space")?;
            tx.rename_column(&id32(100), &id32(101), "Remote Col")?;
            let before = tx.card_snapshot(&id32(100), &id32(103))?;
            tx.edit_card(
                &EditCard {
                    space: id32(100),
                    card: id32(103),
                    title: "Remote Title".into(),
                    description: "Remote Desc".into(),
                    expected: before.version,
                },
                remote_owner.subject(),
                &id32(105),
            )?;
            tx.place_card(
                &id32(100),
                &id32(103),
                &CardPlacement {
                    column: id32(102),
                    rank: Rank::Legacy(1),
                },
            )?;
            Ok(())
        },
        move |tx| {
            tx.rename_space(&id32(100), "Local Space")?;
            tx.rename_column(&id32(100), &id32(101), "Local Col")?;
            let before = tx.card_snapshot(&id32(100), &id32(103))?;
            tx.edit_card(
                &EditCard {
                    space: id32(100),
                    card: id32(103),
                    title: "Local Title".into(),
                    description: "Local Desc".into(),
                    expected: before.version,
                },
                local_owner.subject(),
                &id32(106),
            )?;
            tx.place_card(
                &id32(100),
                &id32(103),
                &CardPlacement {
                    column: id32(101),
                    rank: Rank::Legacy(1),
                },
            )?;
            Ok(())
        },
    )
    .await;
    storage.shutdown().await.unwrap();
}

async fn execute_isolated<C: LocalCommand>(
    client: &CommandClient,
    router: &Router,
    id: CommandId,
    local_cmd: C,
    http_cmd: C,
    secret: &str,
) -> (C::Output, C::Output)
where
    C::Output: serde::de::DeserializeOwned,
{
    let http = post_router(router, C::NAME, wire_bytes(id, &http_cmd), secret).await;
    assert_eq!(http["status"], "ok", "http {} failed: {http}", C::NAME);
    let CommandResponse::Ok(local) = client.execute(id, local_cmd, secret).await else {
        panic!("local {} failed", C::NAME);
    };
    let http_out: C::Output = serde_json::from_value(http["result"].clone()).unwrap();
    (local.result, http_out)
}

#[tokio::test]
async fn isolated_fixtures_match_across_crud_stale_and_conflict_resolution() {
    let seed_dir = TempDir::new().unwrap();
    let seed_path = seed_dir.path().join("seed.sqlite");
    let admin = Arc::new(PendingAccess::generate().unwrap());
    prepare_conflicted_seed(&seed_path, &admin).await;
    let secret = hex_key(&admin);

    let local_dir = TempDir::new().unwrap();
    let http_dir = TempDir::new().unwrap();
    let local_path = local_dir.path().join("zedone.sqlite");
    let http_path = http_dir.path().join("zedone.sqlite");
    std::fs::copy(&seed_path, &local_path).unwrap();
    std::fs::copy(&seed_path, &http_path).unwrap();

    let local_storage = Storage::open(&local_path).await.unwrap();
    let http_storage = Storage::open(&http_path).await.unwrap();
    let local_client = CommandClient::service(Service::new(local_storage.clone()));
    let http_router = http::router(Service::new(http_storage.clone()));

    let mut seq = Seq(200);
    let (new_space, new_col, new_card) = (id32(201), id32(202), id32(203));

    let (l_space, h_space) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        CreateSpace {
            space: new_space.clone(),
            name: "Parity Board".into(),
        },
        CreateSpace {
            space: new_space.clone(),
            name: "Parity Board".into(),
        },
        &secret,
    )
    .await;
    assert_eq!(normalized_space(&l_space), normalized_space(&h_space));

    let (l_col, h_col) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        CreateColumn {
            space: new_space.clone(),
            column: new_col.clone(),
            name: "Inbox".into(),
        },
        CreateColumn {
            space: new_space.clone(),
            column: new_col.clone(),
            name: "Inbox".into(),
        },
        &secret,
    )
    .await;
    assert_eq!(l_col.names, h_col.names);

    let (l_card, h_card) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        CreateCard {
            space: new_space.clone(),
            column: new_col.clone(),
            card: new_card.clone(),
            title: "Task One".into(),
            description: "Initial body".into(),
        },
        CreateCard {
            space: new_space.clone(),
            column: new_col.clone(),
            card: new_card.clone(),
            title: "Task One".into(),
            description: "Initial body".into(),
        },
        &secret,
    )
    .await;
    assert_eq!(normalized_card(&l_card), normalized_card(&h_card));

    let (l_edited, h_edited) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        EditCard {
            space: new_space.clone(),
            card: new_card.clone(),
            title: "Task One Edited".into(),
            description: "Revised body".into(),
            expected: l_card.version,
        },
        EditCard {
            space: new_space.clone(),
            card: new_card.clone(),
            title: "Task One Edited".into(),
            description: "Revised body".into(),
            expected: h_card.version,
        },
        &secret,
    )
    .await;
    assert_eq!(normalized_card(&l_edited), normalized_card(&h_edited));

    let stale_id = seq.next();
    let l_stale = local_client
        .execute(
            stale_id,
            EditCard {
                space: new_space.clone(),
                card: new_card.clone(),
                title: "Stale".into(),
                description: "Stale".into(),
                expected: l_card.version,
            },
            &secret,
        )
        .await;
    let h_stale = post_router(
        &http_router,
        EditCard::NAME,
        wire_bytes(
            stale_id,
            &EditCard {
                space: new_space.clone(),
                card: new_card.clone(),
                title: "Stale".into(),
                description: "Stale".into(),
                expected: h_card.version,
            },
        ),
        &secret,
    )
    .await;
    assert_eq!(serde_json::to_value(&l_stale).unwrap(), h_stale);
    assert_eq!(h_stale["error"]["code"], "stale_state");

    let (l_trashed, h_trashed) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        TrashCard {
            space: new_space.clone(),
            card: new_card.clone(),
            expected: l_edited.version,
        },
        TrashCard {
            space: new_space.clone(),
            card: new_card.clone(),
            expected: h_edited.version,
        },
        &secret,
    )
    .await;
    assert_eq!(l_trashed.state, SpaceState::Trashed);
    assert_eq!(normalized_card(&l_trashed), normalized_card(&h_trashed));

    let (l_restored, h_restored) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        RestoreCard {
            space: new_space.clone(),
            card: new_card.clone(),
            expected: l_trashed.version,
            column: None,
            expected_column: None,
        },
        RestoreCard {
            space: new_space,
            card: new_card,
            expected: h_trashed.version,
            column: None,
            expected_column: None,
        },
        &secret,
    )
    .await;
    assert_eq!(l_restored.state, SpaceState::Active);
    assert_eq!(normalized_card(&l_restored), normalized_card(&h_restored));

    let (conflict_space, conflict_col, conflict_card) = (id32(100), id32(101), id32(103));
    let (l_cs, h_cs) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ReadSpace {
            space: conflict_space.clone(),
            include_column_contents: None,
        },
        ReadSpace {
            space: conflict_space.clone(),
            include_column_contents: None,
        },
        &secret,
    )
    .await;
    assert_eq!(l_cs.names.len(), 2);
    assert_eq!(normalized_space(&l_cs), normalized_space(&h_cs));

    let blocked_id = seq.next();
    let blocked_rename = RenameSpace {
        space: conflict_space.clone(),
        name: "Should Conflict".into(),
        expected: l_cs.version,
    };
    let h_blocked = post_router(
        &http_router,
        RenameSpace::NAME,
        wire_bytes(blocked_id, &blocked_rename),
        &secret,
    )
    .await;
    let l_blocked = local_client
        .execute(blocked_id, blocked_rename, &secret)
        .await;
    assert_eq!(serde_json::to_value(&l_blocked).unwrap(), h_blocked);
    assert_eq!(h_blocked["error"]["code"], "conflict");

    let (l_rs, h_rs) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ResolveSpaceName {
            space: conflict_space.clone(),
            name: "Merged Space".into(),
            expected: l_cs.version,
        },
        ResolveSpaceName {
            space: conflict_space.clone(),
            name: "Merged Space".into(),
            expected: h_cs.version,
        },
        &secret,
    )
    .await;
    assert_eq!(normalized_space(&l_rs), normalized_space(&h_rs));
    assert_eq!(l_rs.names, vec!["Merged Space"]);

    let (l_cc, h_cc) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ReadColumn {
            space: conflict_space.clone(),
            column: conflict_col.clone(),
        },
        ReadColumn {
            space: conflict_space.clone(),
            column: conflict_col.clone(),
        },
        &secret,
    )
    .await;
    let (l_rc, h_rc) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ResolveColumnName {
            space: conflict_space.clone(),
            column: conflict_col.clone(),
            name: "Merged Col".into(),
            expected: l_cc.version,
        },
        ResolveColumnName {
            space: conflict_space.clone(),
            column: conflict_col,
            name: "Merged Col".into(),
            expected: h_cc.version,
        },
        &secret,
    )
    .await;
    assert_eq!(l_rc.names, vec!["Merged Col"]);
    assert_eq!(h_rc.names, vec!["Merged Col"]);

    let (l_ck, h_ck) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ReadCard {
            space: conflict_space.clone(),
            card: conflict_card.clone(),
        },
        ReadCard {
            space: conflict_space.clone(),
            card: conflict_card.clone(),
        },
        &secret,
    )
    .await;
    let (l_rt, h_rt) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ResolveCardText {
            space: conflict_space.clone(),
            card: conflict_card.clone(),
            title: "Merged Title".into(),
            description: "Merged Desc".into(),
            expected: l_ck.version,
        },
        ResolveCardText {
            space: conflict_space.clone(),
            card: conflict_card.clone(),
            title: "Merged Title".into(),
            description: "Merged Desc".into(),
            expected: h_ck.version,
        },
        &secret,
    )
    .await;
    assert_eq!(normalized_card(&l_rt), normalized_card(&h_rt));

    let chosen_placement = l_rt.placements[0].clone();
    let (l_rp, h_rp) = execute_isolated(
        &local_client,
        &http_router,
        seq.next(),
        ResolveCardPlacement {
            space: conflict_space.clone(),
            card: conflict_card.clone(),
            placement: chosen_placement.clone(),
            expected: l_rt.version,
        },
        ResolveCardPlacement {
            space: conflict_space,
            card: conflict_card,
            placement: chosen_placement,
            expected: h_rt.version,
        },
        &secret,
    )
    .await;
    assert_eq!(normalized_card(&l_rp), normalized_card(&h_rp));
    assert_eq!(l_rp.placements.len(), 1);
    assert_eq!(l_rp.titles, vec!["Merged Title"]);

    local_storage.shutdown().await.unwrap();
    http_storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn typed_dispatch_guardrails_limits_replay_and_timeout_match_http() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("zedone.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let a = admin.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&a))
        .await
        .unwrap();
    let service = Service::new(storage.clone());
    let maintenance = Maintenance::open(db_path, Some(service.clone()), None)
        .await
        .unwrap();
    let client = CommandClient::maintenance(maintenance.clone());
    assert_eq!(
        client.timeout(),
        Duration::from_millis(COMMAND_RESPONSE_TIMEOUT_MS)
    );
    let router = http::maintenance_router(maintenance.clone());
    let admin_key = hex_key(&admin);
    let owner_key = maintenance.local_session().unwrap().key;
    let mut seq = Seq(400);

    let (s1, c1) = (id32(401), id32(403));
    assert!(matches!(
        client
            .execute(
                seq.next(),
                CreateSpace {
                    space: s1.clone(),
                    name: "One".into()
                },
                &admin_key
            )
            .await,
        CommandResponse::Ok(_)
    ));
    assert!(matches!(
        client
            .execute(
                seq.next(),
                CreateColumn {
                    space: s1.clone(),
                    column: c1.clone(),
                    name: "Col".into()
                },
                &admin_key
            )
            .await,
        CommandResponse::Ok(_)
    ));

    for (label, local_res, http_res) in [
        {
            let id = seq.next();
            let cmd = MaintenanceCommand::Inspect {};
            let body = wire_bytes(id, &cmd);
            (
                "business_key_on_maintenance",
                serde_json::to_value(client.execute(id, cmd, &admin_key).await).unwrap(),
                post_router(&router, MaintenanceCommand::NAME, body, &admin_key).await,
            )
        },
        {
            let id = seq.next();
            let cmd = ListSpaces {
                include_trashed: false,
                include_contents: None,
            };
            let body = wire_bytes(id, &cmd);
            (
                "owner_key_on_service",
                serde_json::to_value(client.execute(id, cmd, &owner_key).await).unwrap(),
                post_router(&router, ListSpaces::NAME, body, &owner_key).await,
            )
        },
    ] {
        assert_eq!(local_res["error"]["code"], "access_denied", "{label}");
        assert_eq!(local_res, http_res, "{label}");
    }

    let zero_cmd = ReadSpace {
        space: s1.clone(),
        include_column_contents: None,
    };
    let zero_body = wire_bytes([0; 16], &zero_cmd);
    let local_zero =
        serde_json::to_value(client.execute([0; 16], zero_cmd, &admin_key).await).unwrap();
    let http_zero = post_router(&router, ReadSpace::NAME, zero_body, &admin_key).await;
    assert_eq!(local_zero["error"]["code"], "invalid_request");
    assert_eq!(local_zero, http_zero);

    let wrong_op = CommandRequest {
        id: seq.next(),
        operation: CreateSpace::NAME.to_owned(),
        parameters: ReadSpace {
            space: s1.clone(),
            include_column_contents: None,
        },
    };
    let wrong_op_body = serde_json::to_vec(&wrong_op).unwrap();
    let local_wrong_op =
        serde_json::to_value(client.execute_request(wrong_op, &admin_key).await).unwrap();
    let http_wrong_op = post_router(&router, ReadSpace::NAME, wrong_op_body, &admin_key).await;
    assert_eq!(local_wrong_op["error"]["code"], "invalid_request");
    assert_eq!(local_wrong_op, http_wrong_op);

    let service_only_client = CommandClient::service(service.clone());
    let service_only_router = http::router(service);
    let m_id = seq.next();
    let m_cmd = SetupCommand::Inspect {};
    let m_body = wire_bytes(m_id, &m_cmd);
    let local_m =
        serde_json::to_value(service_only_client.execute(m_id, m_cmd, &owner_key).await).unwrap();
    let http_m = post_router(&service_only_router, SetupCommand::NAME, m_body, &owner_key).await;
    assert_eq!(local_m["error"]["code"], "invalid_request");
    assert_eq!(local_m, http_m);

    for (label, description) in [
        ("ascii_over_64k", "x".repeat(MAX_REQUEST_BYTES)),
        (
            "escaped_quotes_over_64k",
            "\"".repeat(MAX_REQUEST_BYTES / 2 + 100),
        ),
    ] {
        let id = seq.next();
        let big = CreateCard {
            space: s1.clone(),
            card: id32(413),
            column: c1.clone(),
            title: "Oversized".into(),
            description,
        };
        let body = wire_bytes(id, &big);
        assert!(body.len() > MAX_REQUEST_BYTES, "{label}");
        let local_big = serde_json::to_value(client.execute(id, big, &admin_key).await).unwrap();
        let http_big = post_router(&router, CreateCard::NAME, body, &admin_key).await;
        assert_eq!(local_big["error"]["code"], "invalid_request", "{label}");
        assert_eq!(local_big, http_big, "{label}");
    }

    let ok_big_id = seq.next();
    let ok_big = CreateCard {
        space: s1.clone(),
        card: id32(414),
        column: c1.clone(),
        title: "Near Limit".into(),
        description: "a".repeat(MAX_REQUEST_BYTES - 512),
    };
    let ok_big_body = wire_bytes(ok_big_id, &ok_big);
    assert!(ok_big_body.len() <= MAX_REQUEST_BYTES);
    let local_ok_big =
        serde_json::to_value(client.execute(ok_big_id, ok_big, &admin_key).await).unwrap();
    assert_eq!(local_ok_big["status"], "ok");
    let http_ok_big = post_router(&router, CreateCard::NAME, ok_big_body, &admin_key).await;
    assert_eq!(http_ok_big["status"], "ok");
    assert_eq!(http_ok_big["replayed"], true);
    assert_eq!(http_ok_big["result"], local_ok_big["result"]);

    let big_sync_id = seq.next();
    let big_sync = PushSync {
        protocol: PROTOCOL,
        space: s1.clone(),
        base: Vec::new(),
        changes: vec!["aa".repeat(MAX_EXCHANGE_BYTES / 2 + 1024)],
    };
    let big_sync_body = wire_bytes(big_sync_id, &big_sync);
    assert!(big_sync_body.len() > MAX_EXCHANGE_BYTES);
    let local_big_sync =
        serde_json::to_value(client.execute(big_sync_id, big_sync, &admin_key).await).unwrap();
    let http_big_sync = post_router(&router, PushSync::NAME, big_sync_body, &admin_key).await;
    assert_eq!(local_big_sync["error"]["code"], "invalid_request");
    assert_eq!(local_big_sync, http_big_sync);

    let big_upload_id = seq.next();
    let big_upload = WriteArchiveUpload {
        upload: id32(415),
        offset: 0,
        chunk: "ab".repeat(MAX_ARCHIVE_UPLOAD_JSON_BYTES / 2 + 1024),
        finish: false,
    };
    let big_upload_body = wire_bytes(big_upload_id, &big_upload);
    assert!(big_upload_body.len() > MAX_ARCHIVE_UPLOAD_JSON_BYTES);
    let local_big_upload =
        serde_json::to_value(client.execute(big_upload_id, big_upload, &admin_key).await).unwrap();
    let http_big_upload = post_router(
        &router,
        WriteArchiveUpload::NAME,
        big_upload_body,
        &admin_key,
    )
    .await;
    assert_eq!(local_big_upload["error"]["code"], "invalid_request");
    assert_eq!(local_big_upload, http_big_upload);

    let dup_id = seq.next();
    let dup_cmd = CreateCard {
        space: s1.clone(),
        card: id32(416),
        column: c1.clone(),
        title: "Idempotent".into(),
        description: "Original".into(),
    };
    let dup_body = wire_bytes(dup_id, &dup_cmd);
    let CommandResponse::Ok(first) = client.execute(dup_id, dup_cmd, &admin_key).await else {
        panic!("first create");
    };
    assert!(!first.replayed);
    let http_replay = post_router(&router, CreateCard::NAME, dup_body, &admin_key).await;
    assert_eq!(http_replay["replayed"], true);
    assert_eq!(
        http_replay["result"],
        serde_json::to_value(&first.result).unwrap()
    );
    let mismatch_cmd = CreateCard {
        space: s1.clone(),
        card: id32(416),
        column: c1.clone(),
        title: "Different Title".into(),
        description: "Original".into(),
    };
    let mismatch_body = wire_bytes(dup_id, &mismatch_cmd);
    let local_mismatch =
        serde_json::to_value(client.execute(dup_id, mismatch_cmd, &admin_key).await).unwrap();
    let http_mismatch = post_router(&router, CreateCard::NAME, mismatch_body, &admin_key).await;
    assert_eq!(local_mismatch["error"]["code"], "command_mismatch");
    assert_eq!(local_mismatch, http_mismatch);

    let http_first_id = seq.next();
    let http_first_cmd = CreateCard {
        space: s1.clone(),
        card: id32(417),
        column: c1.clone(),
        title: "HTTP First".into(),
        description: "Body".into(),
    };
    let http_first = post_router(
        &router,
        CreateCard::NAME,
        wire_bytes(http_first_id, &http_first_cmd),
        &admin_key,
    )
    .await;
    assert_eq!(http_first["replayed"], false);
    let CommandResponse::Ok(local_after_http) = client
        .execute(http_first_id, http_first_cmd, &admin_key)
        .await
    else {
        panic!("local replay after http");
    };
    assert!(local_after_http.replayed);
    assert_eq!(
        serde_json::to_value(&local_after_http.result).unwrap(),
        http_first["result"]
    );

    let (entered, waiting) = tokio::sync::oneshot::channel();
    let (release, held) = std::sync::mpsc::channel();
    let blocker_storage = storage.clone();
    let blocker = tokio::spawn(async move {
        blocker_storage
            .transact(move |_| {
                entered.send(()).unwrap();
                held.recv().unwrap();
                Ok(())
            })
            .await
    });
    waiting.await.unwrap();

    let timeout_id = seq.next();
    let timed_client = client.clone().with_timeout(Duration::from_millis(40));
    let timeout_cmd = CreateCard {
        space: s1.clone(),
        card: id32(418),
        column: c1.clone(),
        title: "After Timeout".into(),
        description: "Committed atomically".into(),
    };
    let timeout_body = wire_bytes(timeout_id, &timeout_cmd);
    let timed_out = timed_client
        .execute(timeout_id, timeout_cmd, &admin_key)
        .await;
    assert!(matches!(
        timed_out,
        CommandResponse::Error(err) if err.error.code == ErrorCode::OutcomeUnknown
    ));

    release.send(()).unwrap();
    blocker.await.unwrap().unwrap();

    let CommandResponse::Ok(confirmed_local) = client
        .execute(
            timeout_id,
            CreateCard {
                space: s1,
                card: id32(418),
                column: c1,
                title: "After Timeout".into(),
                description: "Committed atomically".into(),
            },
            &admin_key,
        )
        .await
    else {
        panic!("retry after timeout");
    };
    assert!(confirmed_local.replayed);
    assert_eq!(confirmed_local.result.titles, vec!["After Timeout"]);
    let confirmed_http = post_router(&router, CreateCard::NAME, timeout_body, &admin_key).await;
    assert_eq!(confirmed_http["replayed"], true);
    assert_eq!(
        confirmed_http["result"],
        serde_json::to_value(&confirmed_local.result).unwrap()
    );

    let CommandResponse::Ok(m_before) = client
        .execute(seq.next(), MaintenanceCommand::Inspect {}, &owner_key)
        .await
    else {
        panic!("inspect maintenance");
    };
    assert!(matches!(
        client
            .execute(
                seq.next(),
                MaintenanceCommand::Enter {
                    expected: m_before.result.version
                },
                &owner_key
            )
            .await,
        CommandResponse::Ok(_)
    ));
    let unavail_id = seq.next();
    let unavail_cmd = ListSpaces {
        include_trashed: false,
        include_contents: None,
    };
    let unavail_body = wire_bytes(unavail_id, &unavail_cmd);
    let local_unavail =
        serde_json::to_value(client.execute(unavail_id, unavail_cmd, &admin_key).await).unwrap();
    let http_unavail = post_router(&router, ListSpaces::NAME, unavail_body, &admin_key).await;
    assert_eq!(local_unavail["error"]["code"], "unavailable");
    assert_eq!(local_unavail, http_unavail);

    maintenance.shutdown().await.unwrap();
}

fn run_cli(
    db_path: &std::path::Path,
    key_path: &std::path::Path,
    operation: &str,
    body: &[u8],
) -> Value {
    let mut child = ProcessCommand::new(
        std::env::var("ZEDONE_TEST_CLI").unwrap_or_else(|_| env!("CARGO_BIN_EXE_zedone").into()),
    )
    .arg("--database")
    .arg(db_path)
    .arg("--key-file")
    .arg(key_path)
    .args(["--operation", operation])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    child.stdin.take().unwrap().write_all(body).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.success(), response["status"] == "ok");
    response
}

#[tokio::test]
async fn agent_cli_operates_with_ui_closed_and_shares_receipts_with_local_client() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("agent.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let (s1, c1, k1) = (id32(601), id32(602), id32(603));
    let (a, s_seed, c_seed) = (admin.clone(), s1.clone(), c1.clone());
    storage
        .transact(move |tx| {
            tx.bootstrap_access(&a)?;
            tx.create_space(&s_seed, "CLI Space", a.subject())?;
            tx.create_column(&s_seed, &c_seed, "CLI Column")?;
            Ok(())
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();

    let secret = hex_key(&admin);
    let key_path = dir.path().join("agent.key");
    std::fs::write(&key_path, &secret).unwrap();

    let mut seq = Seq(600);
    let card_id = seq.next();
    let create_card = CreateCard {
        space: s1.clone(),
        column: c1,
        card: k1.clone(),
        title: "Created Offline".into(),
        description: "No UI process".into(),
    };
    let cli_card = run_cli(
        &db_path,
        &key_path,
        CreateCard::NAME,
        &wire_bytes(card_id, &create_card),
    );
    assert_eq!(cli_card["status"], "ok");
    assert_eq!(cli_card["replayed"], false);

    let storage = Storage::open(&db_path).await.unwrap();
    let client = CommandClient::service(Service::new(storage.clone()));
    let CommandResponse::Ok(replayed_local) = client.execute(card_id, create_card, &secret).await
    else {
        panic!("expected replayed card");
    };
    assert!(replayed_local.replayed);
    assert_eq!(
        serde_json::to_value(&replayed_local.result).unwrap(),
        cli_card["result"]
    );

    let edit_id = seq.next();
    let edit_cmd = EditCard {
        space: s1,
        card: k1,
        title: "Edited In Rust".into(),
        description: "Shared receipt".into(),
        expected: replayed_local.result.version,
    };
    let edit_body = wire_bytes(edit_id, &edit_cmd);
    let CommandResponse::Ok(edited_local) = client.execute(edit_id, edit_cmd, &secret).await else {
        panic!("expected local edit");
    };
    assert!(!edited_local.replayed);
    storage.shutdown().await.unwrap();

    let cli_replay = run_cli(&db_path, &key_path, EditCard::NAME, &edit_body);
    assert_eq!(cli_replay["replayed"], true);
    assert_eq!(
        cli_replay["result"],
        serde_json::to_value(&edited_local.result).unwrap()
    );
}

#[derive(Serialize)]
struct StatsUs {
    min_us: f64,
    median_us: f64,
    max_us: f64,
}

#[derive(Serialize)]
struct OperationOverhead {
    storage_only: StatsUs,
    local_typed: StatsUs,
    wire_json: StatsUs,
    http_loopback: StatsUs,
    wire_codec_only: StatsUs,
    local_overhead_median_us: f64,
    wire_json_overhead_median_us: f64,
    http_overhead_median_us: f64,
    response_json_bytes: usize,
}

#[derive(Serialize)]
struct WorkloadOverhead {
    cards: usize,
    iterations: usize,
    space_read: OperationOverhead,
    card_list: OperationOverhead,
    card_search: OperationOverhead,
    card_edit: OperationOverhead,
    space_export: OperationOverhead,
}

#[derive(Serialize)]
struct DispatchBenchReport {
    schema_version: u32,
    small: WorkloadOverhead,
    k1: WorkloadOverhead,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn stats_us(mut samples: Vec<f64>) -> StatsUs {
    samples.sort_by(|a, b| a.total_cmp(b));
    let mid = samples.len() / 2;
    let median = (samples[mid] + samples[samples.len() - 1 - mid]) / 2.0;
    StatsUs {
        min_us: round2(samples[0]),
        median_us: round2(median),
        max_us: round2(*samples.last().unwrap()),
    }
}

async fn http_post_live(
    address: std::net::SocketAddr,
    operation: &str,
    key: &str,
    body: Vec<u8>,
) -> Vec<u8> {
    use http_body_util::{BodyExt, Full};
    use hyper_util::rt::TokioIo;
    let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
        .await
        .unwrap();
    let conn = tokio::spawn(async move {
        let _ = connection.await;
    });
    let req = hyper::Request::builder()
        .method("POST")
        .uri(format!("/v1/commands/{operation}"))
        .header("host", address.to_string())
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(axum::body::Bytes::from(body)))
        .unwrap();
    let response = sender.send_request(req).await.unwrap();
    assert_eq!(response.status(), hyper::StatusCode::OK);
    let collected = response.into_body().collect().await.unwrap().to_bytes();
    let _ = conn.await;
    collected.to_vec()
}

async fn measure_workload(cards: usize, iterations: usize) -> WorkloadOverhead {
    let dir = TempDir::new().unwrap();
    let storage = Storage::open(dir.path().join("bench.sqlite"))
        .await
        .unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let a = admin.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&a))
        .await
        .unwrap();
    let secret_bytes: [u8; 32] = admin.credential().0.try_into().unwrap();
    let secret_hex = hex_key(&admin);
    let service = Service::new(storage.clone());
    let client = CommandClient::service(service.clone());

    let space = id32(1);
    let cols: Vec<String> = (0..10).map(|i| id32(100 + i)).collect();
    let mut seq = Seq(10_000);
    assert!(matches!(
        client
            .execute(
                seq.next(),
                CreateSpace {
                    space: space.clone(),
                    name: format!("Bench {cards}"),
                },
                &secret_hex,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    for (idx, col) in cols.iter().enumerate() {
        assert!(matches!(
            client
                .execute(
                    seq.next(),
                    CreateColumn {
                        space: space.clone(),
                        column: col.clone(),
                        name: format!("Column {}", idx + 1),
                    },
                    &secret_hex,
                )
                .await,
            CommandResponse::Ok(_)
        ));
    }
    let first_card = id32(1000);
    let owner = admin.clone();
    let space_seed = space.clone();
    let cols_seed = cols.clone();
    storage
        .transact(move |tx| {
            for i in 0..cards {
                let long = i % 10 == 0;
                let description = if long {
                    (0..200)
                        .map(|line| format!("Line {line:03} marker-{i:04}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    format!("Card body {i:04} with marker-{i:04}")
                };
                tx.create_card(
                    &CreateCard {
                        space: space_seed.clone(),
                        column: cols_seed[i % cols_seed.len()].clone(),
                        card: id32(1000 + i as u64),
                        title: format!("Card {i:04}"),
                        description,
                    },
                    owner.subject(),
                    &id32(50_000 + i as u64),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server_service = service.clone();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, http::router(server_service)).await;
    });

    let space_read = {
        let mut storage_s = Vec::with_capacity(iterations);
        let mut local_s = Vec::with_capacity(iterations);
        let mut wire_s = Vec::with_capacity(iterations);
        let mut http_s = Vec::with_capacity(iterations);
        let mut codec_s = Vec::with_capacity(iterations);
        let mut resp_bytes = 0usize;
        for iter in 0..(iterations + 2) {
            let req = CommandRequest {
                id: seq.next(),
                operation: ReadSpace::NAME.to_owned(),
                parameters: ReadSpace {
                    space: space.clone(),
                    include_column_contents: Some(true),
                },
            };
            let t0 = Instant::now();
            let exec = storage
                .timed_transact(move |ctx, clock| {
                    Ok(core_spaces::read(
                        ctx,
                        &Credential(&secret_bytes),
                        clock,
                        &req,
                    )?)
                })
                .await
                .unwrap();
            let dt_storage = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ReadSpace {
                    space: space.clone(),
                    include_column_contents: Some(true),
                },
            );
            let _decoded = zedone_core::wire::decode_request::<ReadSpace>(&body).unwrap();
            let wire_resp = serde_json::to_string(&CommandResponse::from(Ok(exec))).unwrap();
            let _parsed: CommandResponse<SpaceSnapshot> = serde_json::from_str(&wire_resp).unwrap();
            let dt_codec = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let res = client
                .execute(
                    seq.next(),
                    ReadSpace {
                        space: space.clone(),
                        include_column_contents: Some(true),
                    },
                    &secret_hex,
                )
                .await;
            assert!(matches!(res, CommandResponse::Ok(_)));
            let dt_local = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ReadSpace {
                    space: space.clone(),
                    include_column_contents: Some(true),
                },
            );
            let raw = service
                .dispatch_json_owned(ReadSpace::NAME, body, &secret_hex)
                .await;
            resp_bytes = raw.len();
            let parsed: CommandResponse<SpaceSnapshot> = serde_json::from_str(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_wire = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ReadSpace {
                    space: space.clone(),
                    include_column_contents: Some(true),
                },
            );
            let raw = http_post_live(address, ReadSpace::NAME, &secret_hex, body).await;
            let parsed: CommandResponse<SpaceSnapshot> = serde_json::from_slice(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_http = t0.elapsed().as_secs_f64() * 1e6;

            if iter >= 2 {
                storage_s.push(dt_storage);
                codec_s.push(dt_codec);
                local_s.push(dt_local);
                wire_s.push(dt_wire);
                http_s.push(dt_http);
            }
        }
        let s = stats_us(storage_s);
        let l = stats_us(local_s);
        let w = stats_us(wire_s);
        let h = stats_us(http_s);
        OperationOverhead {
            local_overhead_median_us: round2(l.median_us - s.median_us),
            wire_json_overhead_median_us: round2(w.median_us - s.median_us),
            http_overhead_median_us: round2(h.median_us - s.median_us),
            storage_only: s,
            local_typed: l,
            wire_json: w,
            http_loopback: h,
            wire_codec_only: stats_us(codec_s),
            response_json_bytes: resp_bytes,
        }
    };

    let card_list = {
        let mut storage_s = Vec::with_capacity(iterations);
        let mut local_s = Vec::with_capacity(iterations);
        let mut wire_s = Vec::with_capacity(iterations);
        let mut http_s = Vec::with_capacity(iterations);
        let mut codec_s = Vec::with_capacity(iterations);
        let mut resp_bytes = 0usize;
        for iter in 0..(iterations + 2) {
            let req = CommandRequest {
                id: seq.next(),
                operation: ListCards::NAME.to_owned(),
                parameters: ListCards {
                    space: space.clone(),
                    include_trashed: false,
                },
            };
            let t0 = Instant::now();
            let exec = storage
                .timed_transact(move |ctx, clock| {
                    Ok(core_cards::list(
                        ctx,
                        &Credential(&secret_bytes),
                        clock,
                        &req,
                    )?)
                })
                .await
                .unwrap();
            let dt_storage = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ListCards {
                    space: space.clone(),
                    include_trashed: false,
                },
            );
            let _decoded = zedone_core::wire::decode_request::<ListCards>(&body).unwrap();
            let wire_resp = serde_json::to_string(&CommandResponse::from(Ok(exec))).unwrap();
            let _parsed: CommandResponse<core_cards::CardList> =
                serde_json::from_str(&wire_resp).unwrap();
            let dt_codec = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let res = client
                .execute(
                    seq.next(),
                    ListCards {
                        space: space.clone(),
                        include_trashed: false,
                    },
                    &secret_hex,
                )
                .await;
            assert!(matches!(res, CommandResponse::Ok(_)));
            let dt_local = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ListCards {
                    space: space.clone(),
                    include_trashed: false,
                },
            );
            let raw = service
                .dispatch_json_owned(ListCards::NAME, body, &secret_hex)
                .await;
            resp_bytes = raw.len();
            let parsed: CommandResponse<core_cards::CardList> = serde_json::from_str(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_wire = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ListCards {
                    space: space.clone(),
                    include_trashed: false,
                },
            );
            let raw = http_post_live(address, ListCards::NAME, &secret_hex, body).await;
            let parsed: CommandResponse<core_cards::CardList> =
                serde_json::from_slice(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_http = t0.elapsed().as_secs_f64() * 1e6;

            if iter >= 2 {
                storage_s.push(dt_storage);
                codec_s.push(dt_codec);
                local_s.push(dt_local);
                wire_s.push(dt_wire);
                http_s.push(dt_http);
            }
        }
        let s = stats_us(storage_s);
        let l = stats_us(local_s);
        let w = stats_us(wire_s);
        let h = stats_us(http_s);
        OperationOverhead {
            local_overhead_median_us: round2(l.median_us - s.median_us),
            wire_json_overhead_median_us: round2(w.median_us - s.median_us),
            http_overhead_median_us: round2(h.median_us - s.median_us),
            storage_only: s,
            local_typed: l,
            wire_json: w,
            http_loopback: h,
            wire_codec_only: stats_us(codec_s),
            response_json_bytes: resp_bytes,
        }
    };

    let card_search = {
        let mut storage_s = Vec::with_capacity(iterations);
        let mut local_s = Vec::with_capacity(iterations);
        let mut wire_s = Vec::with_capacity(iterations);
        let mut http_s = Vec::with_capacity(iterations);
        let mut codec_s = Vec::with_capacity(iterations);
        let mut resp_bytes = 0usize;
        for iter in 0..(iterations + 2) {
            let req = CommandRequest {
                id: seq.next(),
                operation: SearchCards::NAME.to_owned(),
                parameters: SearchCards {
                    query: "marker-000".into(),
                    scope: SearchScope::space(space.clone()),
                },
            };
            let t0 = Instant::now();
            let exec = storage
                .timed_transact(move |ctx, clock| {
                    Ok(core_search::search(
                        ctx,
                        &Credential(&secret_bytes),
                        clock,
                        &req,
                    )?)
                })
                .await
                .unwrap();
            let dt_storage = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &SearchCards {
                    query: "marker-000".into(),
                    scope: SearchScope::space(space.clone()),
                },
            );
            let _decoded = zedone_core::wire::decode_request::<SearchCards>(&body).unwrap();
            let wire_resp = serde_json::to_string(&CommandResponse::from(Ok(exec))).unwrap();
            let _parsed: CommandResponse<core_search::SearchResults> =
                serde_json::from_str(&wire_resp).unwrap();
            let dt_codec = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let res = client
                .execute(
                    seq.next(),
                    SearchCards {
                        query: "marker-000".into(),
                        scope: SearchScope::space(space.clone()),
                    },
                    &secret_hex,
                )
                .await;
            assert!(matches!(res, CommandResponse::Ok(_)));
            let dt_local = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &SearchCards {
                    query: "marker-000".into(),
                    scope: SearchScope::space(space.clone()),
                },
            );
            let raw = service
                .dispatch_json_owned(SearchCards::NAME, body, &secret_hex)
                .await;
            resp_bytes = raw.len();
            let parsed: CommandResponse<core_search::SearchResults> =
                serde_json::from_str(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_wire = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &SearchCards {
                    query: "marker-000".into(),
                    scope: SearchScope::space(space.clone()),
                },
            );
            let raw = http_post_live(address, SearchCards::NAME, &secret_hex, body).await;
            let parsed: CommandResponse<core_search::SearchResults> =
                serde_json::from_slice(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_http = t0.elapsed().as_secs_f64() * 1e6;

            if iter >= 2 {
                storage_s.push(dt_storage);
                codec_s.push(dt_codec);
                local_s.push(dt_local);
                wire_s.push(dt_wire);
                http_s.push(dt_http);
            }
        }
        let s = stats_us(storage_s);
        let l = stats_us(local_s);
        let w = stats_us(wire_s);
        let h = stats_us(http_s);
        OperationOverhead {
            local_overhead_median_us: round2(l.median_us - s.median_us),
            wire_json_overhead_median_us: round2(w.median_us - s.median_us),
            http_overhead_median_us: round2(h.median_us - s.median_us),
            storage_only: s,
            local_typed: l,
            wire_json: w,
            http_loopback: h,
            wire_codec_only: stats_us(codec_s),
            response_json_bytes: resp_bytes,
        }
    };

    let card_edit = {
        let mut storage_s = Vec::with_capacity(iterations);
        let mut local_s = Vec::with_capacity(iterations);
        let mut wire_s = Vec::with_capacity(iterations);
        let mut http_s = Vec::with_capacity(iterations);
        let mut codec_s = Vec::with_capacity(iterations);
        let mut resp_bytes = 0usize;
        let CommandResponse::Ok(initial) = client
            .execute(
                seq.next(),
                ReadCard {
                    space: space.clone(),
                    card: first_card.clone(),
                },
                &secret_hex,
            )
            .await
        else {
            panic!("read first card");
        };
        let mut ver = initial.result.version;
        for step in 0..(iterations + 2) {
            let req = CommandRequest {
                id: seq.next(),
                operation: EditCard::NAME.to_owned(),
                parameters: EditCard {
                    space: space.clone(),
                    card: first_card.clone(),
                    title: format!("Edit storage {step}"),
                    description: format!("Body storage {step}"),
                    expected: ver,
                },
            };
            let t0 = Instant::now();
            let out = storage
                .timed_transact(move |ctx, clock| {
                    Ok(core_cards::edit(
                        ctx,
                        &Credential(&secret_bytes),
                        clock,
                        &req,
                    )?)
                })
                .await
                .unwrap();
            let dt_storage = t0.elapsed().as_secs_f64() * 1e6;
            ver = out.result.version;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &EditCard {
                    space: space.clone(),
                    card: first_card.clone(),
                    title: format!("Edit storage {step}"),
                    description: format!("Body storage {step}"),
                    expected: ver,
                },
            );
            let _decoded = zedone_core::wire::decode_request::<EditCard>(&body).unwrap();
            let wire_resp = serde_json::to_string(&CommandResponse::from(Ok(out))).unwrap();
            let _parsed: CommandResponse<CardSnapshot> = serde_json::from_str(&wire_resp).unwrap();
            let dt_codec = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let CommandResponse::Ok(out) = client
                .execute(
                    seq.next(),
                    EditCard {
                        space: space.clone(),
                        card: first_card.clone(),
                        title: format!("Edit local {step}"),
                        description: format!("Body local {step}"),
                        expected: ver,
                    },
                    &secret_hex,
                )
                .await
            else {
                panic!("edit local");
            };
            let dt_local = t0.elapsed().as_secs_f64() * 1e6;
            ver = out.result.version;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &EditCard {
                    space: space.clone(),
                    card: first_card.clone(),
                    title: format!("Edit wire {step}"),
                    description: format!("Body wire {step}"),
                    expected: ver,
                },
            );
            let raw = service
                .dispatch_json_owned(EditCard::NAME, body, &secret_hex)
                .await;
            resp_bytes = raw.len();
            let CommandResponse::Ok(out) =
                serde_json::from_str::<CommandResponse<CardSnapshot>>(&raw).unwrap()
            else {
                panic!("edit wire");
            };
            let dt_wire = t0.elapsed().as_secs_f64() * 1e6;
            ver = out.result.version;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &EditCard {
                    space: space.clone(),
                    card: first_card.clone(),
                    title: format!("Edit http {step}"),
                    description: format!("Body http {step}"),
                    expected: ver,
                },
            );
            let raw = http_post_live(address, EditCard::NAME, &secret_hex, body).await;
            let CommandResponse::Ok(out) =
                serde_json::from_slice::<CommandResponse<CardSnapshot>>(&raw).unwrap()
            else {
                panic!("edit http");
            };
            let dt_http = t0.elapsed().as_secs_f64() * 1e6;
            ver = out.result.version;

            if step >= 2 {
                storage_s.push(dt_storage);
                codec_s.push(dt_codec);
                local_s.push(dt_local);
                wire_s.push(dt_wire);
                http_s.push(dt_http);
            }
        }
        let s = stats_us(storage_s);
        let l = stats_us(local_s);
        let w = stats_us(wire_s);
        let h = stats_us(http_s);
        OperationOverhead {
            local_overhead_median_us: round2(l.median_us - s.median_us),
            wire_json_overhead_median_us: round2(w.median_us - s.median_us),
            http_overhead_median_us: round2(h.median_us - s.median_us),
            storage_only: s,
            local_typed: l,
            wire_json: w,
            http_loopback: h,
            wire_codec_only: stats_us(codec_s),
            response_json_bytes: resp_bytes,
        }
    };

    let space_export = {
        let mut storage_s = Vec::with_capacity(iterations);
        let mut local_s = Vec::with_capacity(iterations);
        let mut wire_s = Vec::with_capacity(iterations);
        let mut http_s = Vec::with_capacity(iterations);
        let mut codec_s = Vec::with_capacity(iterations);
        let mut resp_bytes = 0usize;
        for iter in 0..(iterations + 2) {
            let req = CommandRequest {
                id: seq.next(),
                operation: ExportSpace::NAME.to_owned(),
                parameters: ExportSpace {
                    space: space.clone(),
                },
            };
            let t0 = Instant::now();
            let exec = storage
                .timed_transact(move |ctx, clock| {
                    Ok(core_snapshots::export(
                        ctx,
                        &Credential(&secret_bytes),
                        clock,
                        &req,
                    )?)
                })
                .await
                .unwrap();
            let dt_storage = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ExportSpace {
                    space: space.clone(),
                },
            );
            let _decoded = zedone_core::wire::decode_request::<ExportSpace>(&body).unwrap();
            let wire_resp = serde_json::to_string(&CommandResponse::from(Ok(exec))).unwrap();
            let _parsed: CommandResponse<core_snapshots::SpaceArchive> =
                serde_json::from_str(&wire_resp).unwrap();
            let dt_codec = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let res = client
                .execute(
                    seq.next(),
                    ExportSpace {
                        space: space.clone(),
                    },
                    &secret_hex,
                )
                .await;
            assert!(matches!(res, CommandResponse::Ok(_)));
            let dt_local = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ExportSpace {
                    space: space.clone(),
                },
            );
            let raw = service
                .dispatch_json_owned(ExportSpace::NAME, body, &secret_hex)
                .await;
            resp_bytes = raw.len();
            let parsed: CommandResponse<core_snapshots::SpaceArchive> =
                serde_json::from_str(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_wire = t0.elapsed().as_secs_f64() * 1e6;

            let t0 = Instant::now();
            let body = wire_bytes(
                seq.next(),
                &ExportSpace {
                    space: space.clone(),
                },
            );
            let raw = http_post_live(address, ExportSpace::NAME, &secret_hex, body).await;
            let parsed: CommandResponse<core_snapshots::SpaceArchive> =
                serde_json::from_slice(&raw).unwrap();
            assert!(matches!(parsed, CommandResponse::Ok(_)));
            let dt_http = t0.elapsed().as_secs_f64() * 1e6;

            if iter >= 2 {
                storage_s.push(dt_storage);
                codec_s.push(dt_codec);
                local_s.push(dt_local);
                wire_s.push(dt_wire);
                http_s.push(dt_http);
            }
        }
        let s = stats_us(storage_s);
        let l = stats_us(local_s);
        let w = stats_us(wire_s);
        let h = stats_us(http_s);
        OperationOverhead {
            local_overhead_median_us: round2(l.median_us - s.median_us),
            wire_json_overhead_median_us: round2(w.median_us - s.median_us),
            http_overhead_median_us: round2(h.median_us - s.median_us),
            storage_only: s,
            local_typed: l,
            wire_json: w,
            http_loopback: h,
            wire_codec_only: stats_us(codec_s),
            response_json_bytes: resp_bytes,
        }
    };

    server.abort();
    let _ = server.await;
    storage.shutdown().await.unwrap();

    WorkloadOverhead {
        cards,
        iterations,
        space_read,
        card_list,
        card_search,
        card_edit,
        space_export,
    }
}

#[tokio::test]
#[ignore = "invoked by scripts/bench-dispatch.mjs"]
async fn measure_dispatch_and_encoding_overhead() {
    let report = DispatchBenchReport {
        schema_version: 1,
        small: measure_workload(10, 15).await,
        k1: measure_workload(1000, 7).await,
    };
    println!(
        "ZEDONE_DISPATCH_BENCH_JSON:{}",
        serde_json::to_string(&report).unwrap()
    );
}
