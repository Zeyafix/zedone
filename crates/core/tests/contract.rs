use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{OpenApi, ToSchema};
use zedone_core::{
    ApiDoc,
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{Execution, StateVersion, canonical_json},
    wire::{CommandRequest, CommandResponse, decode_request},
};

const ERRORS: [(ErrorCode, &str); 9] = [
    (ErrorCode::InvalidRequest, "invalid_request"),
    (ErrorCode::IncompatibleSync, "incompatible_sync"),
    (ErrorCode::AccessDenied, "access_denied"),
    (ErrorCode::NotFound, "not_found"),
    (ErrorCode::StaleState, "stale_state"),
    (ErrorCode::Conflict, "conflict"),
    (ErrorCode::CommandMismatch, "command_mismatch"),
    (ErrorCode::Unavailable, "unavailable"),
    (ErrorCode::OutcomeUnknown, "outcome_unknown"),
];

#[test]
fn legacy_tag_receipt_result_does_not_gain_a_deletion_flag_on_replay() {
    let original = json!({
        "space":"1".repeat(32), "tag":"2".repeat(32), "names":["Work"],
        "state":"active", "version":vec![7;32],
    });
    let snapshot: zedone_core::tags::TagSnapshot =
        serde_json::from_value(original.clone()).unwrap();
    assert!(!snapshot.deletion_conflict);
    assert_eq!(serde_json::to_value(snapshot).unwrap(), original);
}

#[test]
fn errors_have_distinct_strict_machine_readable_codes() {
    for (error, code) in ERRORS {
        let error = CommandError { code: error };
        let wire = json!({"code": code});
        assert_eq!(serde_json::to_value(error).unwrap(), wire);
        assert_eq!(serde_json::from_value::<CommandError>(wire).unwrap(), error);
        assert!(
            serde_json::from_value::<CommandError>(json!({
                "code": code, "details": "private storage path or credentials"
            }))
            .is_err()
        );
    }
    for wire in [
        json!({}),
        json!({"code": "future_error"}),
        json!({"code": null}),
    ] {
        assert!(serde_json::from_value::<CommandError>(wire).is_err());
    }
}

#[test]
fn openapi_matches_serialized_errors_and_exposes_no_unimplemented_operations() {
    let document = serde_json::to_value(ApiDoc::openapi()).unwrap();
    assert_eq!(document["openapi"], "3.1.0");
    assert_eq!(
        document["x-command-response-timeout-ms"],
        zedone_core::wire::COMMAND_RESPONSE_TIMEOUT_MS
    );
    assert_eq!(
        document["x-request-limits"]["default_bytes"],
        zedone_core::wire::MAX_REQUEST_BYTES
    );
    let limit_overrides = document["x-request-limits"]["operations"]
        .as_object()
        .unwrap();
    for path in document["paths"].as_object().unwrap().keys() {
        let operation = path.strip_prefix("/v1/commands/").unwrap();
        let expected_limit = zedone_core::wire::request_limit(operation);
        let declared_limit = limit_overrides
            .get(operation)
            .and_then(Value::as_u64)
            .map(|value| value as usize)
            .unwrap_or(zedone_core::wire::MAX_REQUEST_BYTES);
        assert_eq!(declared_limit, expected_limit, "{operation}");
    }
    assert_eq!(document["paths"].as_object().unwrap().len(), 99);
    for operation in [
        "installation.setup",
        "installation.cleanup",
        "updates.execute",
        "space.backups.inspect",
        "space.backups.retry",
        "space.backups.delete",
        "space.backups.read",
        "sync.inspect",
        "sync.select",
        "sync.pause",
        "sync.catalog",
        "sync.pull",
        "sync.push",
        "pairing.confirm",
        "pairing.reject",
        "pairing.unlink",
        "pairing.inspect",
        "pairing.cancel",
        "pairing.list",
        "invitation.create",
        "invitation.inspect",
        "invitation.cancel",
        "invitation.list",
        "access.issue",
        "access.replace",
        "access.list",
        "trash.inspect",
        "trash.purge",
        "history.inspect",
        "history.clear",
        "space.create",
        "space.export",
        "space.import",
        "archive.upload.write",
        "archive.upload.abort",
        "space.recovery.inspect",
        "space.recovery.restore",
        "space.recovery.read_backup",
        "space.recovery.pause",
        "space.recovery.inspect_missing",
        "space.recovery.restore_missing",
        "space.read",
        "space.list",
        "space.rename",
        "space.resolve_name",
        "space.trash",
        "space.restore",
        "column.create",
        "column.inspect_positions",
        "column.resolve_position",
        "column.read",
        "column.list",
        "column.rename",
        "column.resolve_name",
        "column.trash",
        "column.restore",
        "card.create",
        "card.read",
        "card.history",
        "card.list",
        "card.search",
        "card.edit",
        "card.begin_editing",
        "card.autosave",
        "card.finish_editing",
        "card.restore_text",
        "card.set_completed",
        "card.move",
        "column.move",
        "card.trash",
        "card.restore",
        "card.resolve_deletion",
        "tag.create",
        "tag.read",
        "tag.list",
        "tag.rename",
        "tag.delete",
        "card.set_tag",
        "card.inspect_tags",
        "card.resolve_tag",
        "tag.resolve_names",
        "tag.resolve_deletion",
    ] {
        assert!(document["paths"][format!("/v1/commands/{operation}")]["post"].is_object());
    }
    assert!(document["paths"]["/v1/commands/access.inspect"]["post"].is_object());
    assert!(document["paths"]["/v1/commands/access.revoke"]["post"].is_object());
    for name in [
        "AdministrationScope",
        "SpacesScope",
        "AdministrationAndSpacesScope",
        "SearchSpaceScope",
        "SearchAllScope",
    ] {
        assert_eq!(
            document["components"]["schemas"][name]["additionalProperties"],
            false
        );
    }
    let schema = &document["components"]["schemas"]["CommandError"];
    assert_eq!(schema["required"], json!(["code"]));
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["code"]["$ref"],
        "#/components/schemas/ErrorCode"
    );
    let mut codes: Vec<_> = document["components"]["schemas"]["ErrorCode"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    let mut expected: Vec<_> = ERRORS.iter().map(|(_, code)| *code).collect();
    codes.sort_unstable();
    expected.sort_unstable();
    assert_eq!(codes, expected);
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct ReadFixture {
    title: String,
}

impl Command for ReadFixture {
    const NAME: &'static str = "read_fixture";
    type Output = String;
}

#[test]
fn typed_command_contract_preserves_text_and_its_associated_output() {
    fn handle(request: ReadFixture) -> CommandResult<<ReadFixture as Command>::Output> {
        Ok(request.title)
    }
    let wire = json!({"title": "Ёж, cafe\u{301}, 😀\n\"текст\""});
    let request: ReadFixture = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(ReadFixture::NAME, "read_fixture");
    let output: String = handle(request).unwrap();
    assert_eq!(Value::String(output), wire["title"]);
    assert!(serde_json::from_value::<ReadFixture>(json!({"title": "x", "admin": true})).is_err());
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct WireFixture {
    title: String,
    expected: StateVersion,
}

impl Command for WireFixture {
    const NAME: &'static str = "fixture.change.v1";
    type Output = String;
}

fn wire_request() -> Value {
    json!({
        "id": vec![255; 16], "operation": WireFixture::NAME,
        "parameters": {"title": "Ёж, cafe\u{301}, 😀\n\"текст\"", "expected": vec![255; 32]}
    })
}

#[test]
fn wire_roundtrip_preserves_intention_and_original_conditions() {
    let wire = wire_request();
    let request: CommandRequest<WireFixture> =
        decode_request(&serde_json::to_vec(&wire).unwrap()).unwrap();
    assert_eq!(request.id, [255; 16]);
    assert_eq!(request.parameters.expected, StateVersion([255; 32]));
    assert_eq!(request.parameters.title, wire["parameters"]["title"]);
    assert_eq!(serde_json::to_value(&request).unwrap(), wire);
    let delivered: CommandRequest<WireFixture> =
        decode_request(&serde_json::to_vec(&request).unwrap()).unwrap();
    assert_eq!(delivered.id, request.id);
    assert_eq!(
        canonical_json(&delivered.parameters),
        canonical_json(&request.parameters)
    );
}

#[test]
fn malformed_requests_and_attempts_to_supply_trusted_context_are_rejected() {
    let wire = wire_request();
    let mut cases = vec![json!(null), json!([]), json!({})];
    for field in ["id", "operation", "parameters"] {
        let mut changed = wire.clone();
        changed.as_object_mut().unwrap().remove(field);
        cases.push(changed);
    }
    for field in ["subject", "credential", "grants", "admin", "replayed"] {
        let mut changed = wire.clone();
        changed[field] = json!(true);
        cases.push(changed);
    }
    for id in [
        json!(vec![0; 16]),
        json!(vec![1; 15]),
        json!(vec![1; 17]),
        json!(vec![256; 16]),
        json!(vec![-1; 16]),
        json!(vec![1.5; 16]),
        json!("00112233445566778899aabbccddeeff"),
        json!(null),
    ] {
        let mut changed = wire.clone();
        changed["id"] = id;
        cases.push(changed);
    }
    for version in [
        json!(vec![0; 31]),
        json!(vec![0; 33]),
        json!(vec![256; 32]),
        json!(vec![-1; 32]),
        json!(null),
    ] {
        let mut changed = wire.clone();
        changed["parameters"]["expected"] = version;
        cases.push(changed);
    }
    for operation in [json!(""), json!("other.operation"), json!(42), json!(null)] {
        let mut changed = wire.clone();
        changed["operation"] = operation;
        cases.push(changed);
    }
    let mut changed = wire.clone();
    changed["parameters"]["admin"] = json!(true);
    cases.push(changed);
    for input in cases {
        assert_eq!(
            decode_request::<WireFixture>(&serde_json::to_vec(&input).unwrap())
                .unwrap_err()
                .code,
            ErrorCode::InvalidRequest,
            "{input}"
        );
    }
    let raw = wire.to_string();
    for input in [
        format!("{raw} trailing"),
        format!("{raw}{raw}"),
        raw.replacen("{", "{\"operation\":\"fixture.change.v1\",", 1),
        raw.replace("\"title\":", "\"title\":\"duplicate\",\"title\":"),
        "{".into(),
    ] {
        assert_eq!(
            decode_request::<WireFixture>(input.as_bytes())
                .unwrap_err()
                .code,
            ErrorCode::InvalidRequest
        );
    }
}

#[test]
fn wire_responses_distinguish_original_completion_replay_and_unknown_outcome() {
    for replayed in [false, true] {
        let response = CommandResponse::from(Ok(Execution {
            result: json!(null),
            replayed,
        }));
        let wire = json!({"status": "ok", "result": null, "replayed": replayed});
        assert_eq!(serde_json::to_value(&response).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<CommandResponse<Value>>(wire).unwrap(),
            response
        );
    }
    for (code, name) in ERRORS {
        let response = CommandResponse::<Value>::from(Err(CommandError { code }));
        let wire = json!({"status": "error", "error": {"code": name}});
        assert_eq!(serde_json::to_value(&response).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<CommandResponse<Value>>(wire).unwrap(),
            response
        );
    }
    for wire in [
        json!({"Ok": "old rust representation"}),
        json!({"status": "ok", "replayed": false}),
        json!({"status": "ok", "result": null}),
        json!({"status": "ok", "result": null, "replayed": false, "error": {"code":"outcome_unknown"}}),
        json!({"status": "error", "error": {"code": "unavailable"}, "result": null}),
        json!({"status": "error", "error": {"code": "unavailable", "details": "secret"}}),
    ] {
        assert!(
            serde_json::from_value::<CommandResponse<Value>>(wire.clone()).is_err(),
            "{wire}"
        );
    }
}

#[test]
fn wire_schemas_match_fixed_byte_arrays_and_strict_response_variants() {
    let doc = serde_json::to_value(ApiDoc::openapi()).unwrap();
    let schemas = &doc["components"]["schemas"];
    for (schema, length) in [
        (&schemas["CommandRequest_Value"]["properties"]["id"], 16),
        (&schemas["StateVersion"], 32),
        (&schemas["KeyVerifier"], 32),
        (&schemas["InvitationVerifier"], 32),
    ] {
        assert_eq!(schema["minItems"], length);
        assert_eq!(schema["maxItems"], length);
        assert_eq!(schema["items"]["type"], "integer");
        assert_eq!(schema["items"]["minimum"], 0);
        assert_eq!(schema["items"]["maximum"], 255);
    }
    for name in [
        "CommandRequest_Value",
        "CommandSuccess_Value",
        "CommandFailure",
        "InspectDailyBackups",
        "RetryDailyBackup",
        "DeleteDailyBackup",
        "ReadDailyBackup",
        "DailyBackups",
        "DailyCopy",
        "InspectMissingRecovery",
        "RestoreMissingSnapshot",
        "MissingRecoveryState",
        "IssueAccess",
        "ReplaceAccess",
        "ListAccess",
        "AccessList",
        "CreateInvitation",
        "InspectInvitation",
        "CancelInvitation",
        "ListInvitations",
        "InvitationSnapshot",
        "InvitationList",
        "RequestPairing",
        "InspectPairing",
        "CancelPairing",
        "ConfirmPairing",
        "RejectPairing",
        "UnlinkPairing",
        "ListPairings",
        "PairingSnapshot",
        "PairingList",
    ] {
        assert_eq!(schemas[name]["additionalProperties"], false, "{name}");
    }
    assert_eq!(
        schemas["AccessList"]["properties"]["entries"]["maxItems"],
        50
    );
    for name in ["IssueAccess", "ReplaceAccess"] {
        assert_eq!(
            schemas[name]["properties"]["expires_at_unix_ms"]["minimum"],
            0
        );
        assert_eq!(
            schemas[name]["properties"]["expires_at_unix_ms"]["maximum"],
            zedone_core::access_commands::MAX_EXPIRY_UNIX_MS
        );
    }
    assert_eq!(
        schemas["InvitationList"]["properties"]["entries"]["maxItems"],
        50
    );
    assert_eq!(doc["paths"].as_object().unwrap().len(), 99);
    fn check_refs(value: &Value, schemas: &Value) {
        match value {
            Value::Object(fields) => {
                if let Some(Value::String(reference)) = fields.get("$ref")
                    && let Some(name) = reference.strip_prefix("#/components/schemas/")
                {
                    assert!(schemas.get(name).is_some(), "Unresolved Rust schema {name}");
                }
                for child in fields.values() {
                    check_refs(child, schemas);
                }
            }
            Value::Array(values) => {
                for child in values {
                    check_refs(child, schemas);
                }
            }
            _ => {}
        }
    }
    check_refs(&doc, schemas);
}

mod issue_211_regressions {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use zedone_core::{
        access::{
            AccessTransaction, Clock, Credential, Grant, GrantScope, ResolvedAccess,
            SpacePermission,
        },
        access_commands::{AccessList, AccessScope, AccessSnapshot, AccessStore, KeyVerifier},
        backup_catalog::{
            self, BackupCatalog, BackupDeleted, BackupFolders, BackupLocation, CatalogDelete,
            CatalogFolder, CatalogRead, CatalogStore, ChangeBackupLocation, CleanupBackupLocation,
            ForgetBackupFolder, InspectBackupFolders, InspectBackupLocation,
        },
        card_history::AutosaveCard,
        cards::{CardHistory, CardSnapshot, CardStore, CreateCard, EditCard},
        columns::{ColumnSnapshot, ColumnStore},
        command::{Command, CommandResult},
        error::{CommandError, ErrorCode},
        invitations::{InvitationRecord, InvitationStore, InvitationVerifier},
        ordering::{self, CardPlacement, MoveCard, OrderStore, Rank},
        pairing::{
            PairingRecord, PairingSnapshot, PairingStatus, PairingStore, PendingVerifier,
            RequestPairing,
        },
        replay::{RecordedCommand, ReplayTransaction, StateVersion},
        snapshots::SpaceArchive,
        spaces::{SpaceSnapshot, SpaceState, SpaceStore},
        sync::{
            self, CatalogSync, Heads, InspectSync, PauseSync, SelectSync, SyncControl, SyncPage,
            SyncStore,
        },
        tag_assignments::TagAssignment,
        tag_names::TagNameChoice,
        tags::{self, CreateTag, SetCardTag, TagSnapshot, TagStore},
        wire::CommandRequest,
    };

    struct SequenceClock {
        times: Vec<SystemTime>,
        index: AtomicUsize,
    }

    impl SequenceClock {
        fn new(millis: &[u64]) -> Self {
            Self {
                times: millis
                    .iter()
                    .map(|ms| UNIX_EPOCH + Duration::from_millis(*ms))
                    .collect(),
                index: AtomicUsize::new(0),
            }
        }
    }

    impl Clock for SequenceClock {
        fn now(&self) -> CommandResult<SystemTime> {
            let idx = self.index.fetch_add(1, Ordering::SeqCst);
            Ok(*self
                .times
                .get(idx)
                .unwrap_or_else(|| self.times.last().unwrap()))
        }
    }

    struct MockTx {
        access: ResolvedAccess,
        resolve_access_calls: usize,
        sync_control_calls: usize,
        authorize_folder_calls: usize,
        folder_authorized: bool,
        space_exists: bool,
        recorded: BTreeMap<Vec<u8>, RecordedCommand>,
        card_columns: Vec<String>,
        catalog_spaces: Vec<SpaceSnapshot>,
    }

    impl MockTx {
        fn new(subject: &str, scope: GrantScope, expires_at: Option<SystemTime>) -> Self {
            Self {
                access: ResolvedAccess {
                    subject: subject.into(),
                    grant: Grant {
                        subject: subject.into(),
                        scope,
                        expires_at,
                        revoked: false,
                    },
                },
                resolve_access_calls: 0,
                sync_control_calls: 0,
                authorize_folder_calls: 0,
                folder_authorized: true,
                space_exists: true,
                recorded: BTreeMap::new(),
                card_columns: Vec::new(),
                catalog_spaces: Vec::new(),
            }
        }
    }

    fn hex_id(n: u8) -> String {
        format!("{n:032x}")
    }

    fn req<C: Command>(id: u8, parameters: C) -> CommandRequest<C> {
        CommandRequest {
            id: [id; 16],
            operation: C::NAME.into(),
            parameters,
        }
    }

    fn dummy_control(space: &str, pairing: &str) -> SyncControl {
        SyncControl {
            space: space.into(),
            pairing: pairing.into(),
            selected: true,
            paused: false,
            selection_version: StateVersion([1; 32]),
            pause_version: StateVersion([2; 32]),
        }
    }

    fn dummy_location() -> BackupLocation {
        BackupLocation {
            folder: "default".into(),
            version: StateVersion([3; 32]),
            is_default: true,
            cleanup_pending: false,
        }
    }

    impl AccessTransaction for MockTx {
        fn resolve_access(&mut self, _: &Credential<'_>) -> CommandResult<Option<ResolvedAccess>> {
            self.resolve_access_calls += 1;
            Ok(Some(self.access.clone()))
        }
    }

    impl ReplayTransaction for MockTx {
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

    impl AccessStore for MockTx {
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

    impl InvitationStore for MockTx {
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

    impl PairingStore for MockTx {
        fn pairing(&mut self, id: &str) -> CommandResult<Option<PairingRecord>> {
            Ok(Some(PairingRecord {
                snapshot: PairingSnapshot {
                    request: id.into(),
                    invitation: hex_id(9),
                    label: "Peer".into(),
                    created_at_unix_ms: 1,
                    status: PairingStatus::Confirmed,
                    subject: Some(id.into()),
                    version: StateVersion([4; 32]),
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

    impl SpaceStore for MockTx {
        fn create_space(&mut self, _: &str, _: &str, _: &str) -> CommandResult<SpaceSnapshot> {
            unreachable!()
        }
        fn space_snapshot(&mut self, space: &str) -> CommandResult<SpaceSnapshot> {
            Ok(SpaceSnapshot {
                space: space.into(),
                names: vec!["Board".into()],
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                empty: false,
                contents: None,
                version: StateVersion([5; 32]),
            })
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

    impl ColumnStore for MockTx {
        fn create_column(&mut self, _: &str, _: &str, _: &str) -> CommandResult<ColumnSnapshot> {
            unreachable!()
        }
        fn column_snapshot(&mut self, space: &str, column: &str) -> CommandResult<ColumnSnapshot> {
            Ok(ColumnSnapshot {
                space: space.into(),
                column: column.into(),
                names: vec!["Col".into()],
                positions: vec![Rank::Legacy(0)],
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                empty: false,
                contents: None,
                version: StateVersion([6; 32]),
            })
        }
        fn columns(&mut self, _: &str) -> CommandResult<Vec<ColumnSnapshot>> {
            unreachable!()
        }
        fn rename_column(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_column_lifecycle(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl CardStore for MockTx {
        fn begin_card_editing(&mut self, _: &str, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn autosave_card(
            &mut self,
            _: &AutosaveCard,
            _: &str,
            _: &str,
            _: i64,
        ) -> CommandResult<()> {
            unreachable!()
        }
        fn finish_card_editing(&mut self, _: &str, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn settle_card_history(&mut self, _: &str, _: &str, _: i64) -> CommandResult<()> {
            unreachable!()
        }
        fn restore_card_text(
            &mut self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> CommandResult<()> {
            unreachable!()
        }
        fn create_card(&mut self, _: &CreateCard, _: &str, _: &str) -> CommandResult<CardSnapshot> {
            unreachable!()
        }
        fn card_snapshot(&mut self, space: &str, card: &str) -> CommandResult<CardSnapshot> {
            Ok(CardSnapshot {
                space: space.into(),
                card: card.into(),
                titles: vec!["Card".into()],
                descriptions: vec![String::new()],
                columns: self.card_columns.clone(),
                positions: vec![Rank::Legacy(0)],
                placements: Vec::new(),
                completed: vec![false],
                tags: Vec::new(),
                state: SpaceState::Active,
                deletion_conflict: false,
                deletion_groups: Vec::new(),
                version: StateVersion([7; 32]),
            })
        }
        fn card_in_container_group(&mut self, _: &CardSnapshot) -> CommandResult<bool> {
            unreachable!()
        }
        fn cards(&mut self, _: &str) -> CommandResult<Vec<CardSnapshot>> {
            unreachable!()
        }
        fn card_history(&mut self, _: &str, _: &str) -> CommandResult<CardHistory> {
            unreachable!()
        }
        fn card_histories(&mut self, _: &str, _: &[String]) -> CommandResult<Vec<CardHistory>> {
            unreachable!()
        }
        fn edit_card(&mut self, _: &EditCard, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_card_lifecycle(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_card_completed(&mut self, _: &str, _: &str, _: bool) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl OrderStore for MockTx {
        fn place_card(&mut self, _: &str, _: &str, _: &CardPlacement) -> CommandResult<()> {
            unreachable!()
        }
        fn place_column(&mut self, _: &str, _: &str, _: &Rank) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl TagStore for MockTx {
        fn resolve_tag_deletion(&mut self, _: &str, _: &str, _: bool) -> CommandResult<()> {
            unreachable!()
        }
        fn tag_name_group(&mut self, _: &str, _: &str) -> CommandResult<Vec<TagSnapshot>> {
            unreachable!()
        }
        fn resolve_tag_names(&mut self, _: &str, _: &[TagNameChoice]) -> CommandResult<()> {
            unreachable!()
        }
        fn card_tag_assignments(&mut self, _: &str, _: &str) -> CommandResult<Vec<TagAssignment>> {
            unreachable!()
        }
        fn create_tag(&mut self, _: &CreateTag) -> CommandResult<TagSnapshot> {
            unreachable!()
        }
        fn tag_snapshot(&mut self, _: &str, _: &str) -> CommandResult<TagSnapshot> {
            unreachable!()
        }
        fn tags(&mut self, _: &str) -> CommandResult<Vec<TagSnapshot>> {
            unreachable!()
        }
        fn rename_tag(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn delete_tag(&mut self, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_card_tag(&mut self, _: &SetCardTag) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl SyncStore for MockTx {
        fn sync_catalog_spaces(&mut self, _: &str) -> CommandResult<Vec<SpaceSnapshot>> {
            Ok(self.catalog_spaces.clone())
        }
        fn sync_control(&mut self, space: &str, pairing: &str) -> CommandResult<SyncControl> {
            self.sync_control_calls += 1;
            Ok(dummy_control(space, pairing))
        }
        fn select_sync(&mut self, p: &SelectSync) -> CommandResult<SyncControl> {
            Ok(dummy_control(&p.space, &p.pairing))
        }
        fn pause_sync(&mut self, p: &PauseSync) -> CommandResult<SyncControl> {
            Ok(dummy_control(&p.space, &p.pairing))
        }
        fn sync_space_exists(&mut self, _: &str) -> CommandResult<bool> {
            Ok(self.space_exists)
        }
        fn pull_sync(&mut self, _: &str, _: &str, _: &Heads) -> CommandResult<SyncPage> {
            unreachable!()
        }
        fn push_sync(
            &mut self,
            _: &str,
            _: &str,
            _: &Heads,
            _: &[String],
        ) -> CommandResult<SyncPage> {
            unreachable!()
        }
    }

    impl CatalogStore for MockTx {
        fn backup_forget(
            &mut self,
            _: &str,
            _: &ForgetBackupFolder,
        ) -> CommandResult<BackupFolders> {
            unreachable!()
        }
        fn authorize_folder(&mut self, _: &str, _: &str, _: bool) -> CommandResult<()> {
            self.authorize_folder_calls += 1;
            if self.folder_authorized {
                Ok(())
            } else {
                Err(CommandError {
                    code: ErrorCode::AccessDenied,
                })
            }
        }
        fn backup_folders(
            &mut self,
            _: &str,
            _: &InspectBackupFolders,
        ) -> CommandResult<BackupFolders> {
            unreachable!()
        }
        fn backup_location(
            &mut self,
            _: &str,
            _: &InspectBackupLocation,
        ) -> CommandResult<BackupLocation> {
            unreachable!()
        }
        fn backup_catalog(&mut self, _: &str, _: &CatalogFolder) -> CommandResult<BackupCatalog> {
            unreachable!()
        }
        fn backup_read(&mut self, _: &str, _: &CatalogRead) -> CommandResult<SpaceArchive> {
            unreachable!()
        }
        fn backup_delete(&mut self, _: &str, _: &CatalogDelete) -> CommandResult<BackupDeleted> {
            Ok(BackupDeleted {
                deleted: true,
                cleanup_pending: false,
            })
        }
        fn backup_change(
            &mut self,
            _: &str,
            _: &ChangeBackupLocation,
        ) -> CommandResult<BackupLocation> {
            Ok(dummy_location())
        }
        fn backup_cleanup(
            &mut self,
            _: &str,
            _: &CleanupBackupLocation,
        ) -> CommandResult<BackupLocation> {
            Ok(dummy_location())
        }
    }

    #[test]
    fn sync_inspect_enforces_post_handler_expiry_inside_with_authorized() {
        let space = hex_id(1);
        let pairing = hex_id(2);
        let scope = GrantScope::AdministrationAndSpaces(BTreeMap::from([(
            space.clone(),
            SpacePermission::ReadWrite,
        )]));
        let mut tx = MockTx::new(
            &hex_id(10),
            scope,
            Some(UNIX_EPOCH + Duration::from_millis(100)),
        );
        let clock = SequenceClock::new(&[50, 150]);
        let err = sync::inspect(
            &mut tx,
            &Credential(&[9; 32]),
            &clock,
            &req(1, InspectSync { space, pairing }),
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::AccessDenied);
        assert_eq!(tx.resolve_access_calls, 1);
        assert_eq!(tx.sync_control_calls, 1);
    }

    #[test]
    fn sync_select_pause_and_catalog_resolve_access_once() {
        let rw_space = hex_id(1);
        let ro_space = hex_id(2);
        let pairing = hex_id(3);
        let scope = GrantScope::AdministrationAndSpaces(BTreeMap::from([
            (rw_space.clone(), SpacePermission::ReadWrite),
            (ro_space.clone(), SpacePermission::Read),
        ]));
        let clock = SequenceClock::new(&[50]);
        let cred = Credential(&[7; 32]);

        let mut tx = MockTx::new(&pairing, scope.clone(), None);
        sync::select(
            &mut tx,
            &cred,
            &clock,
            &req(
                1,
                SelectSync {
                    space: rw_space.clone(),
                    pairing: pairing.clone(),
                    selected: true,
                    expected: StateVersion([1; 32]),
                },
            ),
        )
        .unwrap();
        assert_eq!(tx.resolve_access_calls, 1);

        let mut tx = MockTx::new(&pairing, scope.clone(), None);
        sync::pause(
            &mut tx,
            &cred,
            &clock,
            &req(
                2,
                PauseSync {
                    space: rw_space.clone(),
                    pairing: pairing.clone(),
                    paused: true,
                    expected: StateVersion([2; 32]),
                },
            ),
        )
        .unwrap();
        assert_eq!(tx.resolve_access_calls, 1);

        let mut tx = MockTx::new(&pairing, scope, None);
        tx.catalog_spaces = vec![
            SpaceSnapshot {
                space: rw_space.clone(),
                names: vec!["Writable".into()],
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                empty: true,
                contents: None,
                version: StateVersion([1; 32]),
            },
            SpaceSnapshot {
                space: ro_space.clone(),
                names: vec!["ReadOnly".into()],
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                empty: true,
                contents: None,
                version: StateVersion([2; 32]),
            },
        ];
        let catalog = sync::catalog(&mut tx, &cred, &clock, &req(3, CatalogSync {}))
            .unwrap()
            .result;
        assert_eq!(tx.resolve_access_calls, 1);
        assert_eq!(catalog.spaces.len(), 2);
        assert!(catalog.spaces[0].writable);
        assert!(!catalog.spaces[1].writable);
    }

    #[test]
    fn backup_catalog_mutations_resolve_access_once_and_enforce_folder_auth_on_replay() {
        let clock = SequenceClock::new(&[50]);
        let cred = Credential(&[8; 32]);
        let mut tx = MockTx::new(&hex_id(10), GrantScope::Administration, None);

        let delete_req = req(
            1,
            CatalogDelete {
                folder: "default".into(),
                copy: "copy-1".into(),
                expected: StateVersion([1; 32]),
            },
        );
        let first = backup_catalog::delete(&mut tx, &cred, &clock, &delete_req).unwrap();
        assert!(!first.replayed);
        assert_eq!(tx.resolve_access_calls, 1);
        assert_eq!(tx.authorize_folder_calls, 1);

        let replay = backup_catalog::delete(&mut tx, &cred, &clock, &delete_req).unwrap();
        assert!(replay.replayed);
        assert_eq!(tx.resolve_access_calls, 2);
        assert_eq!(tx.authorize_folder_calls, 2);

        tx.folder_authorized = false;
        assert_eq!(
            backup_catalog::delete(&mut tx, &cred, &clock, &delete_req)
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
        assert_eq!(tx.resolve_access_calls, 3);
        assert_eq!(tx.authorize_folder_calls, 3);

        tx.folder_authorized = true;
        let change_req = req(
            2,
            ChangeBackupLocation {
                folder: "default".into(),
                expected: StateVersion([3; 32]),
            },
        );
        let changed = backup_catalog::change(&mut tx, &cred, &clock, &change_req).unwrap();
        assert!(!changed.replayed);
        assert_eq!(tx.resolve_access_calls, 4);
        assert_eq!(tx.authorize_folder_calls, 4);

        let change_replay = backup_catalog::change(&mut tx, &cred, &clock, &change_req).unwrap();
        assert!(change_replay.replayed);
        assert_eq!(tx.resolve_access_calls, 5);
        assert_eq!(tx.authorize_folder_calls, 5);

        let cleanup_req = req(
            3,
            CleanupBackupLocation {
                expected: StateVersion([3; 32]),
            },
        );
        let cleaned = backup_catalog::cleanup(&mut tx, &cred, &clock, &cleanup_req).unwrap();
        assert!(!cleaned.replayed);
        assert_eq!(tx.resolve_access_calls, 6);
    }

    #[test]
    fn move_card_and_set_card_tag_reject_empty_or_conflicted_columns_without_panicking() {
        let space = hex_id(1);
        let col_a = hex_id(2);
        let col_b = hex_id(3);
        let card = hex_id(4);
        let tag = hex_id(5);
        let scope = GrantScope::Spaces(BTreeMap::from([(
            space.clone(),
            SpacePermission::ReadWrite,
        )]));
        let clock = SequenceClock::new(&[50]);
        let cred = Credential(&[6; 32]);

        for (columns, expected_error) in [
            (Vec::new(), ErrorCode::InvalidRequest),
            (vec![col_a.clone(), col_b.clone()], ErrorCode::Conflict),
        ] {
            let mut tx = MockTx::new(&hex_id(10), scope.clone(), None);
            tx.card_columns = columns.clone();
            let move_err = ordering::move_card(
                &mut tx,
                &cred,
                &clock,
                &req(
                    1,
                    MoveCard {
                        space: space.clone(),
                        card: card.clone(),
                        column: col_a.clone(),
                        before: None,
                        expected: StateVersion([7; 32]),
                    },
                ),
            )
            .unwrap_err();
            assert_eq!(move_err.code, expected_error);

            let mut tx = MockTx::new(&hex_id(10), scope.clone(), None);
            tx.card_columns = columns;
            let tag_err = tags::set_card_tag(
                &mut tx,
                &cred,
                &clock,
                &req(
                    2,
                    SetCardTag {
                        space: space.clone(),
                        card: card.clone(),
                        tag: tag.clone(),
                        present: true,
                        expected: StateVersion([7; 32]),
                        expected_tag: StateVersion([8; 32]),
                    },
                ),
            )
            .unwrap_err();
            assert_eq!(tag_err.code, expected_error);
        }
    }
}
