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
