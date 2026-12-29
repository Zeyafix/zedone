#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    sync::{Arc, Barrier},
};

use serde_json::json;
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
    snapshots::{ImportSpace, StagedArchive, WriteArchiveUpload},
    spaces::{CreateSpace, ListSpaces, SpaceSnapshot},
    wire::{CommandRequest, CommandResponse},
};
use zedone_storage::{
    Storage,
    access::PendingAccess,
    client_state::{
        ClientScope, ClientStateError, ClientStateStore, EditorDraft, PendingIntention, path_for,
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
async fn native_drafts_and_pending_intentions_resume_commit_discard_and_abort_uploads() {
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
    env.store.save_draft(&env.scope, &draft_a, None).unwrap();
    env.store.save_draft(&env.scope, &draft_b, None).unwrap();

    let retry_space_id = "66".repeat(16);
    let retry_cmd = env
        .local
        .prepare_command(
            &env.scope,
            "shell",
            [0x61; 16],
            &CreateSpace {
                space: retry_space_id.clone(),
                name: "Recovered Space".to_owned(),
            },
        )
        .unwrap();
    let import_cmd = env
        .local
        .prepare_command(
            &env.scope,
            "shell",
            [0x62; 16],
            &ImportSpace {
                archive: None,
                upload: Some(StagedArchive {
                    upload: upload_id.clone(),
                    bytes: 4,
                    sha256: "77".repeat(32),
                }),
            },
        )
        .unwrap();

    let resumed = env
        .local
        .resume_draft(&env.scope, &draft_a_id, "native-window-1", &env.key)
        .await
        .unwrap();
    assert!(resumed.version_matches);
    assert_eq!(resumed.draft, draft_a);

    let mut edited = resumed.draft.clone();
    edited.title = "Черновик — дописано 🚀".to_owned();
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
        .deliver_pending(&env.scope, "shell", &retry_cmd.id, &env.subject, &env.key)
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
            .load_intention(&env.scope, "shell", &retry_cmd.id)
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
            .discard_pending(&env.scope, "shell", &import_cmd.id, Some(&env.key))
            .await
            .unwrap()
    );
    assert_eq!(
        env.store
            .load_intention(&env.scope, "shell", &import_cmd.id)
            .unwrap(),
        None
    );

    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn concurrent_draft_locks_invalid_intentions_identity_isolation_and_size_limits() {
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
    assert_eq!(
        tight_store.list_drafts(&env.scope).unwrap(),
        vec![small_draft]
    );

    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn lost_ack_replay_cleanup_epoch_and_installation_cleanup_lifecycle() {
    let env = harness().await;
    let space = "71".repeat(16);
    let column = "72".repeat(16);
    let card = "73".repeat(16);
    let snap = seed_card(&env.client, &env.key, &space, &column, &card).await;

    let lost_ack_bytes = [0x74; 16];
    let lost_ack_id = hex_id(lost_ack_bytes);
    let lost_ack_space = "75".repeat(16);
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
    let draft = EditorDraft {
        id: draft_id.clone(),
        subject: env.subject.clone(),
        space: space.clone(),
        card: card.clone(),
        version: snap.version,
        title: "Edited locally — не терять 🚀".to_owned(),
        description: "Updated inside native client".to_owned(),
        saved_title: "Initial title".to_owned(),
        saved_description: "Initial description".to_owned(),
    };
    env.store.save_draft(&env.scope, &draft, None).unwrap();

    env.local
        .prepare_command(
            &env.scope,
            "shell",
            lost_ack_bytes,
            &CreateSpace {
                space: lost_ack_space,
                name: "Applied Before Ack Lost".to_owned(),
            },
        )
        .unwrap();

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
