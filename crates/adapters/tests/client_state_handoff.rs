#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    sync::{Arc, Barrier},
};

use serde_json::{Value, json};
use zedone_adapters::{
    CommandClient, DraftCommitOutcome, LocalClientState, PendingDelivery, Service,
    maintenance::Maintenance,
};
use zedone_core::{
    access_commands::{AccessMode, AccessScope, IssueAccess, SpacesKind, SpacesScope},
    cards::{CardSnapshot, CreateCard, EditCard, ReadCard},
    columns::CreateColumn,
    command::Command,
    installation_cleanup::{CleanupCommand, CleanupPhase, CleanupSelection},
    replay::StateVersion,
    snapshots::{ImportSpace, StagedArchive, WriteArchiveUpload},
    spaces::{CreateSpace, ListSpaces, SpaceSnapshot},
    wire::{CommandRequest, CommandResponse},
};
use zedone_storage::{
    Storage,
    access::PendingAccess,
    client_state::{
        BUNDLE_FORMAT, CLEANUP_EPOCH_KEY, ClientScope, ClientStateBundle, ClientStateError,
        ClientStateStore, DRAFT_KEY_PREFIX, EditorDraft, HandoffPhase, HandoffSource,
        HandoffSourceKind, LEGACY_PENDING_KEY_PREFIX, LegacyWebStoreSnapshot, PendingIntention,
        path_for,
    },
};

struct Harness {
    _dir: tempfile::TempDir,
    db_path: std::path::PathBuf,
    maintenance: Arc<Maintenance>,
    client: CommandClient,
    store: ClientStateStore,
    local: LocalClientState,
    subject: String,
    key: String,
    owner_key: String,
    scope: ClientScope,
}

fn hex_key(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_id(bytes: [u8; 16]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn wire_body<C: Command + serde::Serialize>(id: [u8; 16], parameters: &C) -> String {
    serde_json::to_string(&CommandRequest {
        id,
        operation: C::NAME.to_owned(),
        parameters,
    })
    .unwrap()
}

async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("zedone.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let access = PendingAccess::generate().unwrap();
    let subject = access.subject().to_owned();
    let key = hex_key(access.credential().0);
    storage
        .transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    let service = Service::new(storage);
    let maintenance = Maintenance::open(db_path.clone(), Some(service.clone()), None)
        .await
        .unwrap();
    let owner_key = maintenance.local_session().unwrap().key;
    let installation = maintenance.installation_identity().unwrap();
    let store = ClientStateStore::open_for_database(&db_path).unwrap();
    let client = CommandClient::new(Some(service), Some(maintenance.clone()));
    let local = LocalClientState::new(store.clone(), client.clone());
    let scope = ClientScope {
        installation,
        channel: "development".to_owned(),
        subject: subject.clone(),
    };
    Harness {
        _dir: dir,
        db_path,
        maintenance,
        client,
        store,
        local,
        subject,
        key,
        owner_key,
        scope,
    }
}

async fn seed_card(
    client: &CommandClient,
    key: &str,
    space: &str,
    column: &str,
    card: &str,
) -> CardSnapshot {
    assert!(matches!(
        client
            .execute(
                [1; 16],
                CreateSpace {
                    space: space.to_owned(),
                    name: "Board".to_owned(),
                },
                key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    assert!(matches!(
        client
            .execute(
                [2; 16],
                CreateColumn {
                    space: space.to_owned(),
                    column: column.to_owned(),
                    name: "Todo".to_owned(),
                },
                key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    match client
        .execute(
            [3; 16],
            CreateCard {
                space: space.to_owned(),
                column: column.to_owned(),
                card: card.to_owned(),
                title: "Initial title".to_owned(),
                description: "Initial description".to_owned(),
            },
            key,
        )
        .await
    {
        CommandResponse::Ok(success) => success.result,
        CommandResponse::Error(err) => panic!("seed card failed: {err:?}"),
    }
}

#[tokio::test]
async fn windows_browser_and_android_webview_export_import_resume_discard_and_retry() {
    for (source_kind, origin) in [
        (
            HandoffSourceKind::WindowsBrowser,
            Some("http://127.0.0.1:41234".to_owned()),
        ),
        (
            HandoffSourceKind::AndroidWebView,
            Some("https://tauri.localhost".to_owned()),
        ),
    ] {
        let env = harness().await;
        let space = "11".repeat(16);
        let column = "22".repeat(16);
        let card_a = "33".repeat(16);
        let card_b = "44".repeat(16);
        let snap_a = seed_card(&env.client, &env.key, &space, &column, &card_a).await;
        let snap_b = match env
            .client
            .execute(
                [4; 16],
                CreateCard {
                    space: space.clone(),
                    column: column.clone(),
                    card: card_b.clone(),
                    title: "Discard target".to_owned(),
                    description: "Base".to_owned(),
                },
                &env.key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => panic!("second card failed: {err:?}"),
        };

        let upload_id = "55".repeat(16);
        assert!(matches!(
            env.client
                .execute(
                    [5; 16],
                    WriteArchiveUpload {
                        upload: upload_id.clone(),
                        offset: 0,
                        chunk: "00112233".to_owned(),
                        finish: false,
                    },
                    &env.key,
                )
                .await,
            CommandResponse::Ok(_)
        ));

        let draft_a_id = "aa".repeat(16);
        let draft_b_id = "bb".repeat(16);
        let draft_a = EditorDraft {
            id: draft_a_id.clone(),
            subject: env.subject.clone(),
            space: space.clone(),
            card: card_a.clone(),
            version: snap_a.version,
            title: "Черновик — редактирую 🚀".to_owned(),
            description: "Строка 1\nСтрока 2".to_owned(),
            saved_title: "Initial title".to_owned(),
            saved_description: "Initial description".to_owned(),
        };
        let draft_b = EditorDraft {
            id: draft_b_id.clone(),
            subject: env.subject.clone(),
            space: space.clone(),
            card: card_b.clone(),
            version: snap_b.version,
            title: "Will be discarded".to_owned(),
            description: "Temporary text".to_owned(),
            saved_title: "Discard target".to_owned(),
            saved_description: "Base".to_owned(),
        };

        let retry_space_id = "66".repeat(16);
        let retry_cmd_bytes = [0x61; 16];
        let retry_cmd_id = hex_id(retry_cmd_bytes);
        let retry_body = wire_body(
            retry_cmd_bytes,
            &CreateSpace {
                space: retry_space_id.clone(),
                name: "Recovered Space".to_owned(),
            },
        );

        let import_cmd_bytes = [0x62; 16];
        let import_cmd_id = hex_id(import_cmd_bytes);
        let import_body = wire_body(
            import_cmd_bytes,
            &ImportSpace {
                archive: None,
                upload: Some(StagedArchive {
                    upload: upload_id.clone(),
                    bytes: 4,
                    sha256: "77".repeat(32),
                }),
            },
        );

        let mut legacy = LegacyWebStoreSnapshot::default();
        legacy
            .local_storage
            .insert(CLEANUP_EPOCH_KEY.to_owned(), "epoch-001".to_owned());
        legacy
            .local_storage
            .insert("unrelated-setting".to_owned(), "keep-me".to_owned());
        legacy.local_storage.insert(
            format!("{DRAFT_KEY_PREFIX}{draft_a_id}"),
            serde_json::to_string(&draft_a).unwrap(),
        );
        legacy.local_storage.insert(
            format!("{DRAFT_KEY_PREFIX}{draft_b_id}"),
            serde_json::to_string(&draft_b).unwrap(),
        );
        legacy.indexed_db.insert(
            format!("shell.{retry_cmd_id}"),
            json!({
                "subject": env.subject,
                "operation": "space.create",
                "body": retry_body,
            }),
        );
        legacy.indexed_db.insert(
            format!("shell.{import_cmd_id}"),
            json!({
                "subject": env.subject,
                "operation": "space.import",
                "body": import_body,
            }),
        );
        let original_source = legacy.clone();

        let bundle = ClientStateBundle::from_legacy_snapshot(
            env.scope.clone(),
            source_kind,
            origin.clone(),
            &legacy,
        )
        .unwrap();
        assert_eq!(legacy, original_source);
        assert_eq!(bundle.drafts.len(), 2);
        assert_eq!(bundle.intentions.len(), 2);

        let receipt = env.store.import_bundle(&env.scope, &bundle).unwrap();
        assert!(!receipt.replayed);
        assert!(receipt.verified);
        assert!(!receipt.source_cleaned);
        assert_eq!(receipt.drafts_imported, 2);
        assert_eq!(receipt.intentions_imported, 2);
        assert_eq!(legacy, original_source);

        let status = env.store.handoff_status(&env.scope).unwrap();
        assert_eq!(status.phase, HandoffPhase::Imported);
        assert_eq!(status.source_kind, Some(source_kind));
        assert_eq!(
            status.bundle_sha256.as_deref(),
            Some(bundle.sha256.as_str())
        );
        assert!(!status.source_cleaned);

        let resumed = env
            .local
            .resume_draft(&env.scope, &draft_a_id, "native-window-1", &env.key)
            .await
            .unwrap();
        assert!(resumed.version_matches);
        assert_eq!(resumed.draft, draft_a);

        let mut edited = resumed.draft.clone();
        edited.title = "Черновик — дописано после миграции 🚀".to_owned();
        env.store
            .save_draft(&env.scope, &edited, Some("native-window-1"))
            .unwrap();

        let commit = env
            .local
            .commit_draft_edit(
                &env.scope,
                &draft_a_id,
                "native-window-1",
                [0x63; 16],
                &env.subject,
                &env.key,
            )
            .await
            .unwrap();
        match commit {
            DraftCommitOutcome::Saved {
                draft,
                card,
                replayed,
            } => {
                assert!(!replayed);
                assert_eq!(card.titles, vec![edited.title.clone()]);
                assert_eq!(draft.saved_title, edited.title);
                assert_eq!(draft.version, card.version);
            }
            other => panic!("expected saved draft commit, got {other:?}"),
        }
        env.local
            .release_draft_lock(&env.scope, &draft_a_id, "native-window-1")
            .unwrap();

        assert!(
            env.local
                .discard_draft(&env.scope, &draft_b_id, "native-window-1")
                .unwrap()
        );
        assert_eq!(env.store.load_draft(&env.scope, &draft_b_id).unwrap(), None);

        let delivered = env
            .local
            .deliver_pending(&env.scope, "shell", &retry_cmd_id, &env.subject, &env.key)
            .await
            .unwrap();
        match delivered {
            PendingDelivery::Completed { result, replayed } => {
                assert!(!replayed);
                let created: SpaceSnapshot = serde_json::from_value(result).unwrap();
                assert_eq!(created.space, retry_space_id);
                assert_eq!(created.names, vec!["Recovered Space"]);
            }
            other => panic!("expected completed pending delivery, got {other:?}"),
        }
        assert_eq!(
            env.store
                .load_intention(&env.scope, "shell", &retry_cmd_id)
                .unwrap(),
            None
        );
        match env
            .client
            .execute(
                [0x64; 16],
                ListSpaces {
                    include_trashed: false,
                    include_contents: None,
                },
                &env.key,
            )
            .await
        {
            CommandResponse::Ok(ok) => assert_eq!(ok.result.spaces.len(), 2),
            CommandResponse::Error(err) => panic!("list spaces failed: {err:?}"),
        }

        assert!(
            env.local
                .discard_pending(&env.scope, "shell", &import_cmd_id, Some(&env.key))
                .await
                .unwrap()
        );
        assert_eq!(
            env.store
                .load_intention(&env.scope, "shell", &import_cmd_id)
                .unwrap(),
            None
        );

        let verify = env.store.verify_import(&env.scope, &bundle.sha256).unwrap();
        assert!(verify.verified);
        assert_eq!(verify.drafts_imported, 2);
        assert_eq!(verify.drafts_present, 1);
        assert_eq!(verify.drafts_modified_after_import, 1);
        assert_eq!(verify.intentions_imported, 2);
        assert_eq!(verify.intentions_present, 0);
        assert!(!verify.source_cleaned);

        env.store
            .mark_source_cleaned(&env.scope, &bundle.sha256)
            .unwrap();
        let cleaned = env.store.verify_import(&env.scope, &bundle.sha256).unwrap();
        assert!(cleaned.source_cleaned);

        env.maintenance.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn interruption_before_and_after_commit_and_repeated_import_have_no_loss_or_duplication() {
    let env = harness().await;
    let draft = EditorDraft {
        id: "12".repeat(16),
        subject: env.subject.clone(),
        space: "13".repeat(16),
        card: "14".repeat(16),
        version: StateVersion([7; 32]),
        title: "Atomic draft".to_owned(),
        description: "Body".to_owned(),
        saved_title: "Saved".to_owned(),
        saved_description: "Saved body".to_owned(),
    };
    let cmd_bytes = [0x15; 16];
    let cmd_id = hex_id(cmd_bytes);
    let intention = PendingIntention {
        namespace: "shell".to_owned(),
        id: cmd_id.clone(),
        subject: env.subject.clone(),
        operation: "space.create".to_owned(),
        body: wire_body(
            cmd_bytes,
            &CreateSpace {
                space: "16".repeat(16),
                name: "Interrupted Space".to_owned(),
            },
        ),
    };
    let bundle = ClientStateBundle::build(
        env.scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::WindowsBrowser,
            origin: Some("http://127.0.0.1:41234".to_owned()),
            cleanup_epoch: None,
        },
        vec![draft.clone()],
        vec![intention.clone()],
    )
    .unwrap();

    let failed_before = env.store.import_bundle_with_hooks(
        &env.scope,
        &bundle,
        || Err(ClientStateError::Interrupted),
        || Ok(()),
    );
    assert_eq!(failed_before, Err(ClientStateError::Interrupted));
    assert!(env.store.list_drafts(&env.scope).unwrap().is_empty());
    assert!(
        env.store
            .list_intentions(&env.scope, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        env.store.handoff_status(&env.scope).unwrap().phase,
        HandoffPhase::NotAttempted
    );
    assert_eq!(
        env.store.verify_import(&env.scope, &bundle.sha256),
        Err(ClientStateError::ImportNotVerified)
    );

    let failed_after = env.store.import_bundle_with_hooks(
        &env.scope,
        &bundle,
        || Ok(()),
        || Err(ClientStateError::Interrupted),
    );
    assert_eq!(failed_after, Err(ClientStateError::Interrupted));
    assert_eq!(
        env.store.list_drafts(&env.scope).unwrap(),
        vec![draft.clone()]
    );
    assert_eq!(
        env.store.list_intentions(&env.scope, None).unwrap(),
        vec![intention.clone()]
    );
    assert_eq!(
        env.store.handoff_status(&env.scope).unwrap().phase,
        HandoffPhase::Imported
    );
    assert!(
        env.store
            .verify_import(&env.scope, &bundle.sha256)
            .unwrap()
            .verified
    );

    let replayed = env.store.import_bundle(&env.scope, &bundle).unwrap();
    assert!(replayed.replayed);
    assert!(replayed.verified);
    assert_eq!(replayed.drafts_imported, 1);
    assert_eq!(replayed.intentions_imported, 1);
    assert_eq!(env.store.list_drafts(&env.scope).unwrap().len(), 1);
    assert_eq!(
        env.store.list_intentions(&env.scope, None).unwrap().len(),
        1
    );

    let mut conflicting_draft = draft.clone();
    conflicting_draft.title = "Different draft text".to_owned();
    let conflicting_draft_bundle = ClientStateBundle::build(
        env.scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::UserExport,
            origin: None,
            cleanup_epoch: None,
        },
        vec![conflicting_draft],
        vec![],
    )
    .unwrap();
    assert_eq!(
        env.store
            .import_bundle(&env.scope, &conflicting_draft_bundle),
        Err(ClientStateError::DraftConflict)
    );
    assert_eq!(env.store.list_drafts(&env.scope).unwrap(), vec![draft]);

    let conflicting_intention = PendingIntention {
        namespace: "shell".to_owned(),
        id: cmd_id,
        subject: env.subject.clone(),
        operation: "space.create".to_owned(),
        body: wire_body(
            cmd_bytes,
            &CreateSpace {
                space: "16".repeat(16),
                name: "Mutated payload".to_owned(),
            },
        ),
    };
    let conflicting_intention_bundle = ClientStateBundle::build(
        env.scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::UserExport,
            origin: None,
            cleanup_epoch: None,
        },
        vec![],
        vec![conflicting_intention],
    )
    .unwrap();
    assert_eq!(
        env.store
            .import_bundle(&env.scope, &conflicting_intention_bundle),
        Err(ClientStateError::IntentionMismatch)
    );
    assert_eq!(
        env.store.list_intentions(&env.scope, None).unwrap(),
        vec![intention]
    );

    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn concurrent_clients_corrupt_data_changed_identity_and_insufficient_space() {
    let env = harness().await;
    let space = "21".repeat(16);
    let column = "22".repeat(16);
    let card = "23".repeat(16);
    let snap = seed_card(&env.client, &env.key, &space, &column, &card).await;

    let draft_id = "24".repeat(16);
    let draft = EditorDraft {
        id: draft_id.clone(),
        subject: env.subject.clone(),
        space: space.clone(),
        card: card.clone(),
        version: snap.version,
        title: "Shared draft".to_owned(),
        description: "Text".to_owned(),
        saved_title: "Initial title".to_owned(),
        saved_description: "Initial description".to_owned(),
    };
    env.store.save_draft(&env.scope, &draft, None).unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let store_a = env.store.clone();
    let scope_a = env.scope.clone();
    let id_a = draft_id.clone();
    let b_a = barrier.clone();
    let thread_a = std::thread::spawn(move || {
        b_a.wait();
        store_a.acquire_draft_lock(&scope_a, &id_a, "client-a")
    });
    let store_b = env.store.clone();
    let scope_b = env.scope.clone();
    let id_b = draft_id.clone();
    let b_b = barrier;
    let thread_b = std::thread::spawn(move || {
        b_b.wait();
        store_b.acquire_draft_lock(&scope_b, &id_b, "client-b")
    });
    let res_a = thread_a.join().unwrap();
    let res_b = thread_b.join().unwrap();
    let winner = match (res_a, res_b) {
        (Ok(()), Err(ClientStateError::DraftLocked)) => "client-a",
        (Err(ClientStateError::DraftLocked), Ok(())) => "client-b",
        other => panic!("expected exactly one lock winner, got {other:?}"),
    };
    let loser = if winner == "client-a" {
        "client-b"
    } else {
        "client-a"
    };

    assert_eq!(
        env.store.save_draft(&env.scope, &draft, Some(loser)),
        Err(ClientStateError::DraftLocked)
    );
    assert_eq!(
        env.store.save_draft(&env.scope, &draft, None),
        Err(ClientStateError::DraftLocked)
    );
    assert_eq!(
        env.store.discard_draft(&env.scope, &draft_id, loser),
        Err(ClientStateError::DraftLocked)
    );
    assert_eq!(
        env.local
            .resume_draft(&env.scope, &draft_id, loser, &env.key)
            .await
            .unwrap_err()
            .0,
        ClientStateError::DraftLocked
    );
    env.local
        .release_draft_lock(&env.scope, &draft_id, winner)
        .unwrap();
    assert!(
        env.local
            .resume_draft(&env.scope, &draft_id, loser, &env.key)
            .await
            .is_ok()
    );
    env.local
        .release_draft_lock(&env.scope, &draft_id, loser)
        .unwrap();

    let secret_marker = "SUPER_SECRET_BEARER_TOKEN_999";
    let valid_bundle = ClientStateBundle::build(
        env.scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::WindowsBrowser,
            origin: Some("http://127.0.0.1:41234".to_owned()),
            cleanup_epoch: None,
        },
        vec![draft.clone()],
        vec![],
    )
    .unwrap();
    let mut bad_sha = valid_bundle.clone();
    bad_sha.sha256 = "0".repeat(64);
    assert_eq!(
        env.store.import_bundle(&env.scope, &bad_sha),
        Err(ClientStateError::CorruptData)
    );

    let corrupt_payloads = [
        "{".to_owned(),
        json!({
            "format": BUNDLE_FORMAT,
            "scope": env.scope,
            "source": { "kind": "windows_browser", "origin": null, "cleanup_epoch": null },
            "drafts": [],
            "intentions": [],
            "sha256": valid_bundle.sha256,
            "secret": secret_marker,
        })
        .to_string(),
    ];
    for raw in corrupt_payloads {
        let err = ClientStateBundle::from_json_bytes(raw.as_bytes()).unwrap_err();
        assert_eq!(err, ClientStateError::CorruptData);
        assert!(!err.to_string().contains(secret_marker));
        assert!(!serde_json::to_string(&err).unwrap().contains(secret_marker));
    }

    let bad_intentions = [
        PendingIntention {
            namespace: "UPPER".to_owned(),
            id: "31".repeat(16),
            subject: env.subject.clone(),
            operation: "space.create".to_owned(),
            body: wire_body(
                [0x31; 16],
                &CreateSpace {
                    space: "32".repeat(16),
                    name: "Bad".to_owned(),
                },
            ),
        },
        PendingIntention {
            namespace: "shell".to_owned(),
            id: "00".repeat(16),
            subject: env.subject.clone(),
            operation: "space.create".to_owned(),
            body: wire_body(
                [0x00; 16],
                &CreateSpace {
                    space: "32".repeat(16),
                    name: "Zero".to_owned(),
                },
            ),
        },
        PendingIntention {
            namespace: "shell".to_owned(),
            id: "33".repeat(16),
            subject: env.subject.clone(),
            operation: "space.nonexistent".to_owned(),
            body: json!({
                "id": vec![0x33; 16],
                "operation": "space.nonexistent",
                "parameters": {}
            })
            .to_string(),
        },
        PendingIntention {
            namespace: "shell".to_owned(),
            id: "34".repeat(16),
            subject: env.subject.clone(),
            operation: "space.create".to_owned(),
            body: wire_body(
                [0x35; 16],
                &CreateSpace {
                    space: "32".repeat(16),
                    name: "Mismatched id".to_owned(),
                },
            ),
        },
        PendingIntention {
            namespace: "shell".to_owned(),
            id: "36".repeat(16),
            subject: env.subject.clone(),
            operation: "space.create".to_owned(),
            body: json!({
                "id": vec![0x36; 16],
                "operation": "space.create",
                "parameters": { "space": "32".repeat(16), "name": "Extra" },
                "authorization": secret_marker
            })
            .to_string(),
        },
        PendingIntention {
            namespace: "shell".to_owned(),
            id: "37".repeat(16),
            subject: env.subject.clone(),
            operation: "space.create".to_owned(),
            body: wire_body(
                [0x37; 16],
                &CreateSpace {
                    space: "32".repeat(16),
                    name: "x".repeat(70_000),
                },
            ),
        },
    ];
    for bad in bad_intentions {
        let err = env.store.save_intention(&env.scope, &bad).unwrap_err();
        assert_eq!(err, ClientStateError::InvalidIntention);
        assert!(!err.to_string().contains(secret_marker));
    }

    let other_access = PendingAccess::generate().unwrap();
    let other_subject = other_access.subject().to_owned();
    let other_key = hex_key(other_access.credential().0);
    let mut spaces_map = BTreeMap::new();
    spaces_map.insert(space.clone(), AccessMode::ReadWrite);
    assert!(matches!(
        env.client
            .execute(
                [0x40; 16],
                IssueAccess {
                    subject: other_subject.clone(),
                    verifier: other_access.registration_verifier(),
                    scope: AccessScope::Spaces(SpacesScope {
                        kind: SpacesKind::Spaces,
                        spaces: spaces_map,
                    }),
                    expires_at_unix_ms: None,
                },
                &env.key,
            )
            .await,
        CommandResponse::Ok(_)
    ));

    let wrong_installation = ClientScope {
        installation: "fe".repeat(16),
        ..env.scope.clone()
    };
    assert_eq!(
        env.store.import_bundle(&wrong_installation, &valid_bundle),
        Err(ClientStateError::ScopeMismatch)
    );
    let wrong_channel = ClientScope {
        channel: "nightly".to_owned(),
        ..env.scope.clone()
    };
    assert_eq!(
        env.store.import_bundle(&wrong_channel, &valid_bundle),
        Err(ClientStateError::ScopeMismatch)
    );
    let other_scope = ClientScope {
        subject: other_subject.clone(),
        ..env.scope.clone()
    };
    assert_eq!(
        env.store.import_bundle(&other_scope, &valid_bundle),
        Err(ClientStateError::IdentityChanged)
    );

    let pending_cmd = env
        .local
        .prepare_command(
            &env.scope,
            "shell",
            [0x41; 16],
            &EditCard {
                space: space.clone(),
                card: card.clone(),
                title: "Never under other identity".to_owned(),
                description: "No replay".to_owned(),
                expected: snap.version,
            },
        )
        .unwrap();
    assert_eq!(
        env.local
            .deliver_pending(
                &env.scope,
                "shell",
                &pending_cmd.id,
                &other_subject,
                &other_key,
            )
            .await
            .unwrap(),
        PendingDelivery::IdentityChanged
    );
    assert!(
        env.store
            .load_intention(&env.scope, "shell", &pending_cmd.id)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        env.local
            .commit_draft_edit(
                &env.scope,
                &draft_id,
                "other-client",
                [0x42; 16],
                &other_subject,
                &other_key,
            )
            .await
            .unwrap(),
        DraftCommitOutcome::IdentityChanged
    );
    match env
        .client
        .execute(
            [0x43; 16],
            ReadCard {
                space: space.clone(),
                card: card.clone(),
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => assert_eq!(ok.result.titles, vec!["Initial title"]),
        CommandResponse::Error(err) => panic!("read card failed: {err:?}"),
    }

    let tight_dir = tempfile::tempdir().unwrap();
    let tight_store =
        ClientStateStore::open_with_max_bytes(tight_dir.path().join("tight.client-state"), 450)
            .unwrap();
    let small_draft = EditorDraft {
        id: "51".repeat(16),
        subject: env.subject.clone(),
        space: space.clone(),
        card: card.clone(),
        version: snap.version,
        title: "A".to_owned(),
        description: "B".to_owned(),
        saved_title: "A".to_owned(),
        saved_description: "B".to_owned(),
    };
    tight_store
        .save_draft(&env.scope, &small_draft, None)
        .unwrap();

    let oversized_draft = EditorDraft {
        id: "52".repeat(16),
        subject: env.subject.clone(),
        space: space.clone(),
        card: card.clone(),
        version: snap.version,
        title: "Too large".to_owned(),
        description: "z".repeat(400),
        saved_title: "A".to_owned(),
        saved_description: "B".to_owned(),
    };
    assert_eq!(
        tight_store.save_draft(&env.scope, &oversized_draft, None),
        Err(ClientStateError::InsufficientSpace)
    );
    let oversized_bundle = ClientStateBundle::build(
        env.scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::WindowsBrowser,
            origin: None,
            cleanup_epoch: None,
        },
        vec![oversized_draft],
        vec![],
    )
    .unwrap();
    assert_eq!(
        tight_store.import_bundle(&env.scope, &oversized_bundle),
        Err(ClientStateError::InsufficientSpace)
    );
    assert_eq!(
        tight_store.list_drafts(&env.scope).unwrap(),
        vec![small_draft]
    );
    assert_eq!(
        tight_store.handoff_status(&env.scope).unwrap().phase,
        HandoffPhase::NotAttempted
    );

    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn unavailable_profiles_explicit_skip_and_skipped_intermediate_release_recovery() {
    let env = harness().await;

    let win_unavail = env
        .store
        .record_source_unavailable(
            &env.scope,
            HandoffSourceKind::WindowsBrowser,
            "browser_profile_unavailable",
        )
        .unwrap();
    assert_eq!(win_unavail.phase, HandoffPhase::SourceUnavailable);
    assert_eq!(
        win_unavail.source_kind,
        Some(HandoffSourceKind::WindowsBrowser)
    );
    assert_eq!(win_unavail.bundle_sha256, None);
    assert_eq!(win_unavail.drafts_imported, 0);
    assert_eq!(win_unavail.intentions_imported, 0);
    assert!(!win_unavail.source_cleaned);

    let android_unavail = env
        .store
        .record_source_unavailable(
            &env.scope,
            HandoffSourceKind::AndroidWebView,
            "webview_storage_inaccessible",
        )
        .unwrap();
    assert_eq!(android_unavail.phase, HandoffPhase::SourceUnavailable);
    assert_eq!(
        android_unavail.source_kind,
        Some(HandoffSourceKind::AndroidWebView)
    );

    let skipped = env
        .store
        .record_explicit_skip(&env.scope, "deferred_by_user")
        .unwrap();
    assert_eq!(skipped.phase, HandoffPhase::ExplicitlySkipped);
    assert_eq!(skipped.bundle_sha256, None);

    let draft_id = "61".repeat(16);
    let draft = EditorDraft {
        id: draft_id.clone(),
        subject: env.subject.clone(),
        space: "62".repeat(16),
        card: "63".repeat(16),
        version: StateVersion([9; 32]),
        title: "Skipped release draft".to_owned(),
        description: "Preserved from v1 localStorage".to_owned(),
        saved_title: "Old".to_owned(),
        saved_description: "Old desc".to_owned(),
    };
    let cmd_bytes = [0x64; 16];
    let cmd_id = hex_id(cmd_bytes);
    let cmd_body = wire_body(
        cmd_bytes,
        &CreateSpace {
            space: "65".repeat(16),
            name: "Legacy v1 Space".to_owned(),
        },
    );

    let mut skipped_release_snapshot = LegacyWebStoreSnapshot::default();
    skipped_release_snapshot.local_storage.insert(
        format!("{DRAFT_KEY_PREFIX}{draft_id}"),
        serde_json::to_string(&draft).unwrap(),
    );
    skipped_release_snapshot.local_storage.insert(
        format!("{LEGACY_PENDING_KEY_PREFIX}shell.{cmd_id}"),
        json!({
            "subject": env.subject,
            "operation": "space.create",
            "body": cmd_body,
        })
        .to_string(),
    );

    let bundle_v1_only = ClientStateBundle::from_legacy_snapshot(
        env.scope.clone(),
        HandoffSourceKind::LegacyLocalStorage,
        Some("http://127.0.0.1:41234".to_owned()),
        &skipped_release_snapshot,
    )
    .unwrap();
    assert_eq!(bundle_v1_only.drafts.len(), 1);
    assert_eq!(bundle_v1_only.intentions.len(), 1);

    let mut mixed_dedup = skipped_release_snapshot.clone();
    mixed_dedup.indexed_db.insert(
        format!("shell.{cmd_id}"),
        json!({
            "subject": env.subject,
            "operation": "space.create",
            "body": cmd_body,
        }),
    );
    let dedup_bundle = ClientStateBundle::from_legacy_snapshot(
        env.scope.clone(),
        HandoffSourceKind::WindowsBrowser,
        None,
        &mixed_dedup,
    )
    .unwrap();
    assert_eq!(dedup_bundle.intentions.len(), 1);

    let mut mixed_conflict = skipped_release_snapshot;
    mixed_conflict.indexed_db.insert(
        format!("shell.{cmd_id}"),
        json!({
            "subject": env.subject,
            "operation": "space.create",
            "body": wire_body(
                cmd_bytes,
                &CreateSpace {
                    space: "65".repeat(16),
                    name: "Conflicting v2 Space".to_owned(),
                },
            ),
        }),
    );
    assert_eq!(
        ClientStateBundle::from_legacy_snapshot(
            env.scope.clone(),
            HandoffSourceKind::WindowsBrowser,
            None,
            &mixed_conflict,
        ),
        Err(ClientStateError::IntentionMismatch)
    );

    let transfer_dir = tempfile::tempdir().unwrap();
    let transfer_file = transfer_dir.path().join("recovery-handoff.json");
    std::fs::write(&transfer_file, bundle_v1_only.to_json_bytes().unwrap()).unwrap();

    let recovered = env
        .store
        .import_bundle_file(&env.scope, &transfer_file)
        .unwrap();
    assert!(recovered.verified);
    assert!(!recovered.replayed);
    assert_eq!(recovered.drafts_imported, 1);
    assert_eq!(recovered.intentions_imported, 1);

    let status_after = env.store.handoff_status(&env.scope).unwrap();
    assert_eq!(status_after.phase, HandoffPhase::Imported);
    assert_eq!(
        status_after.bundle_sha256.as_deref(),
        Some(bundle_v1_only.sha256.as_str())
    );

    let unchanged_unavail = env
        .store
        .record_source_unavailable(&env.scope, HandoffSourceKind::WindowsBrowser, "late_probe")
        .unwrap();
    assert_eq!(unchanged_unavail.phase, HandoffPhase::Imported);
    let unchanged_skip = env
        .store
        .record_explicit_skip(&env.scope, "late_skip")
        .unwrap();
    assert_eq!(unchanged_skip.phase, HandoffPhase::Imported);

    let delivered = env
        .local
        .deliver_pending(&env.scope, "shell", &cmd_id, &env.subject, &env.key)
        .await
        .unwrap();
    assert!(matches!(
        delivered,
        PendingDelivery::Completed {
            replayed: false,
            ..
        }
    ));

    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn cleanup_and_rollback_with_post_migration_draft_edit_and_lost_ack_command() {
    let env = harness().await;
    let space = "71".repeat(16);
    let column = "72".repeat(16);
    let card = "73".repeat(16);
    let snap = seed_card(&env.client, &env.key, &space, &column, &card).await;

    let lost_ack_bytes = [0x74; 16];
    let lost_ack_id = hex_id(lost_ack_bytes);
    let lost_ack_space = "75".repeat(16);
    let lost_ack_body = wire_body(
        lost_ack_bytes,
        &CreateSpace {
            space: lost_ack_space.clone(),
            name: "Applied Before Ack Lost".to_owned(),
        },
    );
    let original_applied: SpaceSnapshot = match env
        .client
        .execute(
            lost_ack_bytes,
            CreateSpace {
                space: lost_ack_space.clone(),
                name: "Applied Before Ack Lost".to_owned(),
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => {
            assert!(!ok.replayed);
            ok.result
        }
        CommandResponse::Error(err) => panic!("initial lost-ack execution failed: {err:?}"),
    };

    let draft_id = "76".repeat(16);
    let pre_migration_draft = EditorDraft {
        id: draft_id.clone(),
        subject: env.subject.clone(),
        space: space.clone(),
        card: card.clone(),
        version: snap.version,
        title: "Before migration".to_owned(),
        description: "Original draft text".to_owned(),
        saved_title: "Initial title".to_owned(),
        saved_description: "Initial description".to_owned(),
    };
    let still_pending_bytes = [0x77; 16];
    let still_pending_id = hex_id(still_pending_bytes);
    let still_pending_body = wire_body(
        still_pending_bytes,
        &CreateSpace {
            space: "78".repeat(16),
            name: "Unconfirmed For Rollback".to_owned(),
        },
    );

    let mut legacy = LegacyWebStoreSnapshot::default();
    legacy.local_storage.insert(
        format!("{DRAFT_KEY_PREFIX}{draft_id}"),
        serde_json::to_string(&pre_migration_draft).unwrap(),
    );
    legacy.indexed_db.insert(
        format!("shell.{lost_ack_id}"),
        json!({
            "subject": env.subject,
            "operation": "space.create",
            "body": lost_ack_body,
        }),
    );
    legacy.indexed_db.insert(
        format!("shell.{still_pending_id}"),
        json!({
            "subject": env.subject,
            "operation": "space.create",
            "body": still_pending_body,
        }),
    );

    let bundle = ClientStateBundle::from_legacy_snapshot(
        env.scope.clone(),
        HandoffSourceKind::WindowsBrowser,
        Some("http://127.0.0.1:41234".to_owned()),
        &legacy,
    )
    .unwrap();
    let receipt = env.store.import_bundle(&env.scope, &bundle).unwrap();
    assert!(!receipt.replayed);

    let mut post_migration_draft = pre_migration_draft.clone();
    post_migration_draft.title = "Edited after migration — не терять 🚀".to_owned();
    post_migration_draft.description = "Updated inside native client".to_owned();
    env.store
        .save_draft(&env.scope, &post_migration_draft, None)
        .unwrap();

    let verification = env.store.verify_import(&env.scope, &bundle.sha256).unwrap();
    assert_eq!(verification.drafts_modified_after_import, 1);

    let repeat = env.store.import_bundle(&env.scope, &bundle).unwrap();
    assert!(repeat.replayed);
    assert_eq!(
        env.store.load_draft(&env.scope, &draft_id).unwrap(),
        Some(post_migration_draft.clone())
    );

    let stale_new_bundle = ClientStateBundle::build(
        env.scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::UserExport,
            origin: None,
            cleanup_epoch: None,
        },
        vec![pre_migration_draft],
        vec![],
    )
    .unwrap();
    assert_eq!(
        env.store.import_bundle(&env.scope, &stale_new_bundle),
        Err(ClientStateError::DraftConflict)
    );
    assert_eq!(
        env.store.load_draft(&env.scope, &draft_id).unwrap(),
        Some(post_migration_draft.clone())
    );

    let lost_ack_delivery = env
        .local
        .deliver_pending(&env.scope, "shell", &lost_ack_id, &env.subject, &env.key)
        .await
        .unwrap();
    match lost_ack_delivery {
        PendingDelivery::Completed { result, replayed } => {
            assert!(replayed);
            let replayed_space: SpaceSnapshot = serde_json::from_value(result).unwrap();
            assert_eq!(replayed_space, original_applied);
        }
        other => panic!("expected replayed completion for lost-ack command, got {other:?}"),
    }
    assert_eq!(
        env.store
            .load_intention(&env.scope, "shell", &lost_ack_id)
            .unwrap(),
        None
    );
    match env
        .client
        .execute(
            [0x79; 16],
            ListSpaces {
                include_trashed: false,
                include_contents: None,
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => assert_eq!(ok.result.spaces.len(), 2),
        CommandResponse::Error(err) => panic!("list spaces failed: {err:?}"),
    }

    let rollback_snapshot = env.store.export_legacy_web_store(&env.scope).unwrap();
    let exported_draft: EditorDraft = serde_json::from_str(
        rollback_snapshot
            .local_storage
            .get(&format!("{DRAFT_KEY_PREFIX}{draft_id}"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(exported_draft, post_migration_draft);
    assert!(
        !rollback_snapshot
            .indexed_db
            .contains_key(&format!("shell.{lost_ack_id}"))
    );
    assert!(
        rollback_snapshot
            .indexed_db
            .contains_key(&format!("shell.{still_pending_id}"))
    );

    let rollback_file = env.db_path.parent().unwrap().join("rollback-export.json");
    let exported_bundle = env
        .store
        .export_bundle_file(
            &env.scope,
            &rollback_file,
            HandoffSourceKind::UserExport,
            None,
        )
        .unwrap();
    assert_eq!(exported_bundle.drafts, vec![post_migration_draft]);
    assert_eq!(exported_bundle.intentions.len(), 1);
    assert_eq!(exported_bundle.intentions[0].id, still_pending_id);

    let cleanup_cmd_bytes = [0x7a; 16];
    let cleanup_cmd_id = hex_id(cleanup_cmd_bytes);
    env.store
        .save_intention(
            &env.scope,
            &PendingIntention {
                namespace: "installation-cleanup".to_owned(),
                id: cleanup_cmd_id.clone(),
                subject: env.subject.clone(),
                operation: "installation.cleanup".to_owned(),
                body: wire_body(cleanup_cmd_bytes, &CleanupCommand::Inspect {}),
            },
        )
        .unwrap();
    assert_eq!(
        env.store.apply_cleanup_epoch(
            &env.scope.installation,
            &env.scope.channel,
            "cleanup-epoch-2",
        ),
        Err(ClientStateError::PendingIntentionsExist)
    );
    env.store
        .remove_intention(&env.scope, "installation-cleanup", &cleanup_cmd_id)
        .unwrap();
    assert!(
        env.store
            .apply_cleanup_epoch(
                &env.scope.installation,
                &env.scope.channel,
                "cleanup-epoch-2",
            )
            .unwrap()
    );
    assert!(
        !env.store
            .apply_cleanup_epoch(
                &env.scope.installation,
                &env.scope.channel,
                "cleanup-epoch-2",
            )
            .unwrap()
    );
    assert!(env.store.list_drafts(&env.scope).unwrap().is_empty());
    assert!(
        env.store
            .list_intentions(&env.scope, None)
            .unwrap()
            .is_empty()
    );

    let client_state_file = path_for(&env.db_path);
    assert!(client_state_file.exists());

    let inspected = match env
        .client
        .execute([0x80; 16], CleanupCommand::Inspect {}, &env.owner_key)
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("cleanup inspect failed: {err:?}"),
    };
    let prepared_cancel = match env
        .client
        .execute(
            [0x81; 16],
            CleanupCommand::Prepare {
                selection: CleanupSelection {
                    working_data: true,
                    automatic_copies: false,
                },
                expected: inspected.version,
            },
            &env.owner_key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("cleanup prepare failed: {err:?}"),
    };
    let plan_cancel = prepared_cancel.plan.unwrap();
    assert!(plan_cancel.items.iter().any(|item| {
        item.kind == "working_data"
            && item
                .files
                .iter()
                .any(|file| file.ends_with("zedone.sqlite.client-state"))
    }));
    let cancelled = match env
        .client
        .execute(
            [0x82; 16],
            CleanupCommand::Cancel {
                plan: plan_cancel.id,
                expected: prepared_cancel.version,
            },
            &env.owner_key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("cleanup cancel failed: {err:?}"),
    };
    assert_eq!(cancelled.plan.unwrap().phase, CleanupPhase::Cancelled);
    assert!(client_state_file.exists());

    let prepared_apply = match env
        .client
        .execute(
            [0x83; 16],
            CleanupCommand::Prepare {
                selection: CleanupSelection {
                    working_data: true,
                    automatic_copies: false,
                },
                expected: cancelled.version,
            },
            &env.owner_key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("cleanup prepare 2 failed: {err:?}"),
    };
    let plan_apply = prepared_apply.plan.unwrap();
    let applied = match env
        .client
        .execute(
            [0x84; 16],
            CleanupCommand::Apply {
                plan: plan_apply.id,
                expected: prepared_apply.version,
                confirm_final_loss: true,
            },
            &env.owner_key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("cleanup apply failed: {err:?}"),
    };
    assert_eq!(applied.plan.unwrap().phase, CleanupPhase::Completed);
    assert!(!client_state_file.exists());

    env.maintenance.shutdown().await.unwrap();
}

#[test]
fn canonical_bundle_sha256_matches_cross_language_golden_vector() {
    let scope = ClientScope {
        installation: "0123456789abcdef0123456789abcdef".to_owned(),
        channel: "nightly".to_owned(),
        subject: "fedcba9876543210fedcba9876543210".to_owned(),
    };
    let source = HandoffSource {
        kind: HandoffSourceKind::AndroidWebView,
        origin: Some("https://tauri.localhost".to_owned()),
        cleanup_epoch: Some("epoch-alpha".to_owned()),
    };
    let draft = EditorDraft {
        id: "11111111111111111111111111111111".to_owned(),
        subject: scope.subject.clone(),
        space: "22222222222222222222222222222222".to_owned(),
        card: "33333333333333333333333333333333".to_owned(),
        version: StateVersion([
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25, 26, 27, 28, 29, 30, 31,
        ]),
        title: "Черновик \"кавычки\" \\ e\u{0301} 🚀".to_owned(),
        description: "Line 1\nLine\t2\r\nBell\u{0007}".to_owned(),
        saved_title: "Base".to_owned(),
        saved_description: "".to_owned(),
    };
    let cmd_bytes = [
        0xaa, 0xbb, 0xcc, 0xdd, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b,
        0x0c,
    ];
    let intention = PendingIntention {
        namespace: "shell".to_owned(),
        id: hex_id(cmd_bytes),
        subject: scope.subject.clone(),
        operation: "space.create".to_owned(),
        body: wire_body(
            cmd_bytes,
            &CreateSpace {
                space: "44444444444444444444444444444444".to_owned(),
                name: "Пространство ✨".to_owned(),
            },
        ),
    };
    let bundle = ClientStateBundle::build(scope, source, vec![draft], vec![intention]).unwrap();
    assert_eq!(bundle.format, BUNDLE_FORMAT);
    let roundtrip = ClientStateBundle::from_json_bytes(&bundle.to_json_bytes().unwrap()).unwrap();
    assert_eq!(roundtrip, bundle);
    let expected: Value = serde_json::from_slice(&bundle.to_json_bytes().unwrap()).unwrap();
    assert_eq!(expected["sha256"].as_str().unwrap(), bundle.sha256);
    assert_eq!(
        bundle.sha256,
        "992b7b4b6ac1003fdfaffde387ff1013acd3fb973b95523e447846365460d7d2"
    );
}
