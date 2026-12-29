use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use zedone_adapters::{CommandClient, Service, maintenance::Maintenance};
use zedone_core::{
    cards::{CreateCard, EditCard, ReadCard, TrashCard},
    cleanup::TrashSelection,
    columns::CreateColumn,
    spaces::{CreateSpace, ReadSpace, SpaceState},
    tags::CreateTag,
    wire::CommandResponse,
};
use zedone_storage::{
    Storage,
    access::PendingAccess,
    client_state::{ClientScope, ClientStateStore},
};
use zedone_ui::{
    ActiveScreen, CardItem, ColumnItem, DialogOutcome, HostBridge, HostCredential,
    HostSessionState, NativeSession, SemanticRole, SpaceSummary, Theme, UiAction, UiEngine,
};

struct TestBridge {
    state: Mutex<HostSessionState>,
    store: Option<ClientStateStore>,
    opened_urls: Mutex<Vec<String>>,
    allow_external_url: AtomicBool,
    hide_count: AtomicUsize,
}

impl TestBridge {
    fn configured(
        subject: String,
        key: String,
        scope: ClientScope,
        store: ClientStateStore,
    ) -> Self {
        Self {
            state: Mutex::new(HostSessionState::Configured {
                credential: HostCredential { subject, key },
                scope: Some(scope),
            }),
            store: Some(store),
            opened_urls: Mutex::new(Vec::new()),
            allow_external_url: AtomicBool::new(true),
            hide_count: AtomicUsize::new(0),
        }
    }
}

impl HostBridge for TestBridge {
    fn session_state(&self) -> HostSessionState {
        self.state.lock().expect("lock").clone()
    }

    fn client_state_store(&self) -> Option<ClientStateStore> {
        self.store.clone()
    }

    fn select_backup_folder(&self) -> DialogOutcome<String> {
        DialogOutcome::Cancelled
    }

    fn open_archive_file(&self) -> DialogOutcome<Vec<u8>> {
        DialogOutcome::Cancelled
    }

    fn save_archive_file(&self, _suggested_name: &str, _bytes: &[u8]) -> DialogOutcome<String> {
        DialogOutcome::Cancelled
    }

    fn request_hide_window(&self) {
        self.hide_count.fetch_add(1, Ordering::SeqCst);
    }

    fn open_external_url(&self, url: &str) -> bool {
        if !self.allow_external_url.load(Ordering::SeqCst) {
            return false;
        }
        self.opened_urls.lock().expect("lock").push(url.to_owned());
        true
    }
}

struct TestEnv {
    storage: Storage,
    _dir: tempfile::TempDir,
    key: String,
    client: CommandClient,
    maintenance: Arc<Maintenance>,
    store: ClientStateStore,
    bridge: Arc<TestBridge>,
}

async fn setup_env() -> TestEnv {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("zedone.sqlite");
    let storage = Storage::open(&db_path).await.expect("storage");
    let access = PendingAccess::generate().expect("access");
    let subject = access.subject().to_owned();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    storage
        .transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .expect("bootstrap");
    let service = Service::new(storage.clone());
    let maintenance = Maintenance::open(db_path.clone(), Some(service.clone()), None)
        .await
        .expect("maintenance");
    let installation = maintenance.installation_identity().expect("id");
    let store = ClientStateStore::open_for_database(&db_path).expect("client state");
    let scope = ClientScope {
        installation,
        channel: "development".to_owned(),
        subject: subject.clone(),
    };
    let client = CommandClient::new(Some(service), Some(maintenance.clone()));
    let bridge = Arc::new(TestBridge::configured(
        subject,
        key.clone(),
        scope,
        store.clone(),
    ));
    TestEnv {
        storage,
        _dir: dir,
        key,
        client,
        maintenance,
        store,
        bridge,
    }
}

fn fixed_id(seed: u8, n: u32) -> String {
    format!("{seed:02x}{n:030x}")
}

fn fixed_cmd_id(seq: u32) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[0] = 0x25;
    id[12..16].copy_from_slice(&seq.to_be_bytes());
    id
}

#[tokio::test]
async fn everyday_workspace_crud_tags_search_history_trash_and_warnings() {
    let env = setup_env().await;
    let mut session = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    session.refresh(env.bridge.as_ref()).await.expect("refresh");

    session
        .apply_action(UiAction::OpenCreateSpace, env.bridge.as_ref())
        .await
        .expect("open create space");
    let prompt_frame = session.engine.render_now();
    assert!(
        prompt_frame
            .editor
            .as_ref()
            .is_some_and(|e| !e.has_secondary)
    );
    assert!(session.update_primary_input("Проект Альфа".to_owned()));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("create space");
    let space_id = session.space_id().expect("space id").to_owned();
    assert_eq!(session.engine.space_name, "Проект Альфа");

    session
        .apply_action(
            UiAction::OpenRenameSpace {
                space_id: space_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open rename space");
    assert!(session.update_primary_input("Работа".to_owned()));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("rename space");
    assert_eq!(session.engine.space_name, "Работа");

    for col_name in ["Входящие", "В работе"] {
        session
            .apply_action(UiAction::OpenCreateColumn, env.bridge.as_ref())
            .await
            .expect("open create column");
        assert!(session.update_primary_input(col_name.to_owned()));
        session
            .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
            .await
            .expect("create column");
    }
    assert_eq!(session.engine.columns.len(), 2);
    let col1 = session.engine.columns[0].id.clone();
    let col2 = session.engine.columns[1].id.clone();

    session
        .apply_action(
            UiAction::OpenRenameColumn {
                column_id: col1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open rename col");
    assert!(session.update_primary_input("План".to_owned()));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("rename col");
    assert_eq!(session.engine.columns[0].name, "План");

    session
        .apply_action(
            UiAction::OpenMoveColumn {
                column_id: col2.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open move col");
    session
        .apply_action(
            UiAction::MoveDialogSelectBefore {
                before: Some(col1.clone()),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("select before");
    session
        .apply_action(UiAction::SubmitMoveDialog, env.bridge.as_ref())
        .await
        .expect("move col");
    assert_eq!(session.engine.columns[0].id, col2);
    assert_eq!(session.engine.columns[1].id, col1);

    session
        .apply_action(
            UiAction::OpenCreateCard {
                column_id: col1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open create card 1");
    assert!(session.update_primary_input("Первая карточка".to_owned()));
    assert!(session.update_secondary_input(
        "# Макет\n\nПроверить [сайт](https://example.org/docs) и [опасно](javascript:alert(1))\n\n![Фото](https://example.org/pic.png)".to_owned(),
    ));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("create card 1");

    session
        .apply_action(
            UiAction::OpenCreateCard {
                column_id: col2.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open create card 2");
    assert!(session.update_primary_input("Вторая карточка".to_owned()));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("create card 2");

    let card1 = session
        .engine
        .cards
        .values()
        .find(|c| c.title == "Первая карточка")
        .expect("card1")
        .id
        .clone();
    let card2 = session
        .engine
        .cards
        .values()
        .find(|c| c.title == "Вторая карточка")
        .expect("card2")
        .id
        .clone();

    session
        .apply_action(
            UiAction::ToggleCardCompleted {
                card_id: card1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("complete");
    assert!(session.engine.cards[&card1].completed);

    session
        .apply_action(
            UiAction::OpenMoveCard {
                card_id: card1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open move card");
    let move_frame = session.engine.render_now();
    assert!(
        move_frame
            .semantics
            .iter()
            .any(|n| n.label == "Подтвердить перемещение")
    );
    session
        .apply_action(
            UiAction::MoveDialogSelectColumn {
                column_id: col2.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("select target col");
    session
        .apply_action(
            UiAction::MoveDialogSelectBefore {
                before: Some(card2.clone()),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("select before card2");
    session
        .apply_action(UiAction::SubmitMoveDialog, env.bridge.as_ref())
        .await
        .expect("submit move card");
    let target_col = session
        .engine
        .columns
        .iter()
        .find(|c| c.id == col2)
        .expect("col2");
    assert_eq!(target_col.card_ids, vec![card1.clone(), card2.clone()]);

    session
        .apply_action(UiAction::OpenTags, env.bridge.as_ref())
        .await
        .expect("open tags");
    session
        .apply_action(UiAction::OpenCreateTag, env.bridge.as_ref())
        .await
        .expect("open create tag");
    assert!(session.update_primary_input("Срочно".to_owned()));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("create tag");
    let tag_id = session.engine.tags[0].id.clone();

    session
        .apply_action(
            UiAction::OpenRenameTag {
                tag_id: tag_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open rename tag");
    assert!(session.update_primary_input("Приоритет".to_owned()));
    session
        .apply_action(UiAction::SubmitPromptDialog, env.bridge.as_ref())
        .await
        .expect("rename tag");
    assert_eq!(session.engine.tags[0].name, "Приоритет");
    session
        .apply_action(UiAction::CloseTags, env.bridge.as_ref())
        .await
        .expect("close tags");

    session
        .apply_action(
            UiAction::ToggleCardTag {
                card_id: card1.clone(),
                tag_id: tag_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("assign tag");
    assert!(session.engine.cards[&card1].tags.contains(&tag_id));

    let agent_read = match env
        .client
        .execute(
            fixed_cmd_id(10),
            ReadCard {
                space: space_id.clone(),
                card: card1.clone(),
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(e) => panic!("agent read failed: {:?}", e.error),
    };
    assert_eq!(agent_read.completed, vec![true]);
    assert_eq!(agent_read.tags, vec![tag_id.clone()]);
    assert_eq!(agent_read.columns, vec![col2.clone()]);

    session
        .apply_action(
            UiAction::ToggleCardTag {
                card_id: card1.clone(),
                tag_id: tag_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("remove tag");
    assert!(session.engine.cards[&card1].tags.is_empty());

    session
        .apply_action(
            UiAction::OpenDeleteTag {
                tag_id: tag_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open delete tag");
    assert!(
        session
            .engine
            .confirm_modal
            .as_ref()
            .expect("confirm")
            .requires_checkbox
    );
    assert!(
        session
            .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
            .await
            .is_err()
    );
    session
        .apply_action(UiAction::ToggleConfirmCheckbox, env.bridge.as_ref())
        .await
        .expect("check");
    session
        .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
        .await
        .expect("delete tag");

    session
        .apply_action(UiAction::OpenSearch, env.bridge.as_ref())
        .await
        .expect("open search");
    assert!(
        session
            .apply_action(UiAction::SubmitSearch, env.bridge.as_ref())
            .await
            .is_err()
    );
    assert!(session.engine.search.error.is_some());
    assert!(session.update_primary_input("Макет".to_owned()));
    session
        .apply_action(UiAction::SubmitSearch, env.bridge.as_ref())
        .await
        .expect("submit search");
    let hits = session
        .engine
        .search
        .results
        .as_ref()
        .expect("results")
        .spaces
        .iter()
        .map(|s| s.hits.len())
        .sum::<usize>();
    assert_eq!(hits, 1);

    session
        .apply_action(
            UiAction::OpenCard {
                card_id: card1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open from search");
    assert_eq!(session.engine.screen, ActiveScreen::Board);
    assert!(session.engine.editor.is_some());

    assert!(session.update_primary_input("Первая карточка v2".to_owned()));
    assert!(session.autosave_editor_now().await);
    assert!(!session.engine.editor.as_ref().expect("ed").is_dirty());
    assert!(session.update_primary_input("Первая карточка v3".to_owned()));
    session
        .apply_action(UiAction::SaveEditor, env.bridge.as_ref())
        .await
        .expect("save v3");

    session
        .apply_action(
            UiAction::OpenCardHistory {
                card_id: card1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open history");
    let hist_frame = session.engine.render_now();
    assert!(
        hist_frame
            .semantics
            .iter()
            .any(|n| n.label == "Вернуться к карточке")
    );
    let history = session.engine.history_modal.as_ref().expect("history");
    assert!(history.versions.len() >= 2);
    let oldest = history.versions.last().expect("oldest").id.clone();
    let oldest_title = history.versions.last().expect("oldest").title.clone();
    session
        .apply_action(
            UiAction::RestoreHistoryVersion { version_id: oldest },
            env.bridge.as_ref(),
        )
        .await
        .expect("restore text");
    assert_eq!(session.engine.cards[&card1].title, oldest_title);

    session
        .apply_action(
            UiAction::OpenClearHistory {
                card_id: Some(card1.clone()),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open clear history");
    let confirm = session
        .engine
        .confirm_modal
        .as_ref()
        .expect("clear confirm");
    assert!(confirm.requires_checkbox);
    assert!(confirm.scope_lines.iter().any(|l| l.contains("UTF-8")));
    session
        .apply_action(UiAction::ToggleConfirmCheckbox, env.bridge.as_ref())
        .await
        .expect("check clear");
    session
        .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
        .await
        .expect("clear history");

    session
        .apply_action(
            UiAction::OpenTrashCard {
                card_id: card1.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open trash card");
    session
        .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
        .await
        .expect("trash card");
    assert!(!session.engine.cards.contains_key(&card1));
    assert!(session.engine.trashed_cards.iter().any(|c| c.id == card1));

    session
        .apply_action(UiAction::OpenTrash, env.bridge.as_ref())
        .await
        .expect("open trash");
    session
        .apply_action(
            UiAction::RestoreCard {
                card_id: card1.clone(),
                column_id: None,
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("restore card");
    assert!(session.engine.cards.contains_key(&card1));

    session
        .apply_action(
            UiAction::OpenTrashColumn {
                column_id: col2.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open trash col");
    assert!(
        session
            .engine
            .confirm_modal
            .as_ref()
            .expect("col warn")
            .scope_lines
            .iter()
            .any(|l| l.contains("Карточек в колонке: 2"))
    );
    session
        .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
        .await
        .expect("trash col");

    session
        .apply_action(
            UiAction::OpenPurgeTrash {
                selection: TrashSelection::All,
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open purge");
    let purge_frame = session.engine.render_now();
    assert!(
        purge_frame
            .semantics
            .iter()
            .any(|n| n.label == "Подтверждаю необратимое действие")
    );
    assert!(
        session
            .engine
            .confirm_modal
            .as_ref()
            .expect("purge")
            .requires_checkbox
    );
    session
        .apply_action(UiAction::ToggleConfirmCheckbox, env.bridge.as_ref())
        .await
        .expect("check purge");
    session
        .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
        .await
        .expect("purge trash");
    assert!(session.engine.trashed_columns.is_empty());
    assert!(session.engine.trashed_cards.is_empty());
    let agent_space = match env
        .client
        .execute(
            fixed_cmd_id(11),
            ReadSpace {
                space: space_id.clone(),
                include_column_contents: Some(false),
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(e) => panic!("{:?}", e.error),
    };
    assert_eq!(agent_space.contents.expect("contents").cards.len(), 0);

    session
        .apply_action(
            UiAction::OpenTrashSpace {
                space_id: space_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open trash space");
    session
        .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
        .await
        .expect("trash space");
    assert!(
        session
            .engine
            .spaces
            .iter()
            .any(|s| s.id == space_id && s.state == SpaceState::Trashed)
    );
    session
        .apply_action(
            UiAction::RestoreSpace {
                space_id: space_id.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("restore space");
    assert_eq!(session.space_id(), Some(space_id.as_str()));

    session.shutdown().await;
    env.maintenance.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn editor_failure_preservation_stale_comparison_draft_recovery_and_markdown_links() {
    let env = setup_env().await;
    let space = fixed_id(1, 1);
    let col = fixed_id(2, 1);
    let card = fixed_id(3, 1);
    let _ = env
        .client
        .execute(
            fixed_cmd_id(1),
            CreateSpace {
                space: space.clone(),
                name: "Редактор".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(2),
            CreateColumn {
                space: space.clone(),
                column: col.clone(),
                name: "Входящие".to_owned(),
            },
            &env.key,
        )
        .await;
    let created = match env
        .client
        .execute(
            fixed_cmd_id(3),
            CreateCard {
                space: space.clone(),
                column: col.clone(),
                card: card.clone(),
                title: "Начало".to_owned(),
                description:
                    "Открыть [доки](https://example.org/guide) и [плохо](javascript:alert(1))"
                        .to_owned(),
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(e) => panic!("{:?}", e.error),
    };

    let mut session = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    session.refresh(env.bridge.as_ref()).await.expect("refresh");
    session
        .apply_action(
            UiAction::OpenCard {
                card_id: card.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open");

    session
        .apply_action(UiAction::ToggleEditorPreview, env.bridge.as_ref())
        .await
        .expect("preview");
    let frame = session.engine.render_now();
    assert!(frame.editor.as_ref().expect("overlay").read_only_preview);
    let link_node = frame
        .semantics
        .iter()
        .find(|n| matches!(&n.action, UiAction::OpenExternalUrl { url } if url == "https://example.org/guide"))
        .expect("safe link button");
    assert!(!frame.semantics.iter().any(
        |n| matches!(&n.action, UiAction::OpenExternalUrl { url } if url.starts_with("javascript:"))
    ));

    session
        .apply_action(link_node.action.clone(), env.bridge.as_ref())
        .await
        .expect("open safe url");
    assert_eq!(
        env.bridge.opened_urls.lock().expect("lock").as_slice(),
        &["https://example.org/guide".to_owned()]
    );

    session
        .apply_action(
            UiAction::OpenExternalUrl {
                url: "javascript:alert(1)".to_owned(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("blocked unsafe");
    assert!(
        session
            .engine
            .editor
            .as_ref()
            .expect("ed")
            .link_error
            .is_some()
    );
    assert_eq!(env.bridge.opened_urls.lock().expect("lock").len(), 1);

    env.bridge.allow_external_url.store(false, Ordering::SeqCst);
    session
        .apply_action(
            UiAction::OpenExternalUrl {
                url: "https://example.org/fail".to_owned(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("failed url");
    assert!(
        session
            .engine
            .editor
            .as_ref()
            .expect("ed")
            .link_error
            .is_some()
    );

    session
        .apply_action(UiAction::ToggleEditorPreview, env.bridge.as_ref())
        .await
        .expect("back to edit");

    assert!(session.update_primary_input("   ".to_owned()));
    assert!(session.update_secondary_input("Несохранённая строка".to_owned()));
    assert!(
        session
            .apply_action(UiAction::SaveEditor, env.bridge.as_ref())
            .await
            .is_err()
    );
    let ed = session.engine.editor.as_ref().expect("still open");
    assert_eq!(ed.description, "Несохранённая строка");
    assert!(ed.error.is_some());

    assert!(session.update_primary_input("Локальный черновик 🚀".to_owned()));
    let _ = env
        .client
        .execute(
            fixed_cmd_id(4),
            EditCard {
                space: space.clone(),
                card: card.clone(),
                title: "Агент обновил".to_owned(),
                description: "Версия агента".to_owned(),
                expected: created.version,
            },
            &env.key,
        )
        .await;

    assert!(
        session
            .apply_action(UiAction::SaveEditor, env.bridge.as_ref())
            .await
            .is_err()
    );
    let ed = session.engine.editor.as_ref().expect("still open on stale");
    assert_eq!(ed.title, "Локальный черновик 🚀");
    assert_eq!(ed.description, "Несохранённая строка");
    assert_eq!(
        ed.server_comparison.as_ref().expect("comparison").title,
        "Агент обновил"
    );

    session
        .apply_action(UiAction::CancelEditor, env.bridge.as_ref())
        .await
        .expect("discard warning");
    assert!(session.engine.editor.as_ref().expect("ed").discard_warning);
    session
        .apply_action(UiAction::StayInEditor, env.bridge.as_ref())
        .await
        .expect("stay");
    assert!(!session.engine.editor.as_ref().expect("ed").discard_warning);

    session
        .apply_action(UiAction::KeepDraftAndCloseEditor, env.bridge.as_ref())
        .await
        .expect("keep draft");
    assert!(session.engine.editor.is_none());

    session.shutdown().await;

    let mut restarted = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    restarted
        .refresh(env.bridge.as_ref())
        .await
        .expect("refresh after restart");
    let recovered = restarted.engine.editor.as_ref().expect("draft recovered");
    assert_eq!(recovered.title, "Локальный черновик 🚀");
    assert_eq!(recovered.description, "Несохранённая строка");
    assert!(recovered.server_comparison.is_some());

    restarted
        .apply_action(UiAction::ApplyDraftToServer, env.bridge.as_ref())
        .await
        .expect("apply draft on top of server");
    assert!(restarted.engine.editor.is_none());
    assert_eq!(restarted.engine.cards[&card].title, "Локальный черновик 🚀");

    restarted.shutdown().await;
    env.maintenance.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restored_draft_and_hidden_editor_do_not_silently_autosave() {
    use std::time::{Duration, Instant};

    let env = setup_env().await;
    let space = fixed_id(11, 1);
    let col = fixed_id(12, 1);
    let card = fixed_id(13, 1);
    let _ = env
        .client
        .execute(
            fixed_cmd_id(101),
            CreateSpace {
                space: space.clone(),
                name: "Черновики".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(102),
            CreateColumn {
                space: space.clone(),
                column: col.clone(),
                name: "Входящие".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(103),
            CreateCard {
                space: space.clone(),
                column: col.clone(),
                card: card.clone(),
                title: "Исходная карточка".to_owned(),
                description: "Исходный текст".to_owned(),
            },
            &env.key,
        )
        .await;

    let mut session = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    session.refresh(env.bridge.as_ref()).await.expect("refresh");
    session
        .apply_action(
            UiAction::OpenCard {
                card_id: card.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open card");

    assert!(session.update_primary_input("Черновик после сворачивания".to_owned()));
    assert!(session.update_secondary_input("Несохранённый текст".to_owned()));
    let active = session.engine.editor.as_ref().expect("active editor");
    assert!(active.is_dirty());
    assert!(active.autosave_dirty);
    assert!(active.should_autosave_now(Instant::now() + Duration::from_secs(1)));

    session.persist_on_hide();
    let hidden = session.engine.editor.as_ref().expect("hidden editor");
    assert!(hidden.is_dirty());
    assert!(!hidden.autosave_dirty);
    assert!(!hidden.should_autosave_now(Instant::now() + Duration::from_secs(5)));
    assert!(!session.poll_autosave().await);
    assert_eq!(session.engine.cards[&card].title, "Исходная карточка");

    session.shutdown().await;

    let mut restarted = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    restarted
        .refresh(env.bridge.as_ref())
        .await
        .expect("cold refresh");
    let recovered = restarted.engine.editor.as_ref().expect("recovered draft");
    assert_eq!(recovered.title, "Черновик после сворачивания");
    assert_eq!(recovered.description, "Несохранённый текст");
    assert!(recovered.is_dirty());
    assert!(!recovered.autosave_dirty);
    assert!(!recovered.should_autosave_now(Instant::now() + Duration::from_secs(5)));
    assert!(!restarted.poll_autosave().await);
    assert_eq!(restarted.engine.cards[&card].title, "Исходная карточка");

    assert!(
        restarted
            .handle_back(env.bridge.as_ref())
            .await
            .expect("back on restored draft")
    );
    let warned = restarted
        .engine
        .editor
        .as_ref()
        .expect("editor stayed open");
    assert!(warned.discard_warning);
    assert!(warned.is_dirty());

    restarted
        .apply_action(UiAction::StayInEditor, env.bridge.as_ref())
        .await
        .expect("stay");
    restarted
        .apply_action(UiAction::KeepDraftAndCloseEditor, env.bridge.as_ref())
        .await
        .expect("keep draft");
    assert!(restarted.engine.editor.is_none());

    restarted
        .apply_action(
            UiAction::OpenCard {
                card_id: card.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("reopen card with kept draft");
    let reopened = restarted.engine.editor.as_ref().expect("reopened draft");
    assert_eq!(reopened.title, "Черновик после сворачивания");
    assert!(reopened.is_dirty());
    assert!(!reopened.autosave_dirty);
    assert!(!reopened.should_autosave_now(Instant::now() + Duration::from_secs(5)));
    assert!(!restarted.poll_autosave().await);

    assert!(restarted.update_primary_input("Черновик с новой правкой".to_owned()));
    let edited = restarted.engine.editor.as_ref().expect("edited draft");
    assert!(edited.autosave_dirty);
    assert!(edited.should_autosave_now(Instant::now() + Duration::from_secs(1)));

    assert!(
        restarted
            .handle_back(env.bridge.as_ref())
            .await
            .expect("back after edit")
    );
    assert!(
        restarted
            .engine
            .editor
            .as_ref()
            .expect("warned editor")
            .discard_warning
    );
    restarted
        .apply_action(UiAction::ConfirmDiscardEditor, env.bridge.as_ref())
        .await
        .expect("discard");
    assert!(restarted.engine.editor.is_none());
    assert_eq!(restarted.engine.cards[&card].title, "Исходная карточка");

    restarted
        .apply_action(
            UiAction::OpenCard {
                card_id: card.clone(),
            },
            env.bridge.as_ref(),
        )
        .await
        .expect("open clean card");
    let clean = restarted.engine.editor.as_ref().expect("clean editor");
    assert_eq!(clean.title, "Исходная карточка");
    assert!(!clean.is_dirty());

    restarted.shutdown().await;
    env.maintenance.shutdown().await.expect("shutdown");
}

#[test]
fn narrow_layout_font_scaling_focus_scroll_and_k1_virtualization() {
    let mut engine = UiEngine::new("ZeDone");
    engine.set_spaces(
        vec![
            SpaceSummary::simple("s1", "k1"),
            SpaceSummary::simple("s2", "Личное"),
        ],
        Some("s1".to_owned()),
    );
    let mut columns = Vec::new();
    let mut cards = HashMap::new();
    for c in 0..10 {
        let col_id = format!("col-{c}");
        let mut ids = Vec::new();
        for i in 0..90 {
            let id = format!("card-{c}-{i}");
            ids.push(id.clone());
            cards.insert(
                id.clone(),
                CardItem::new(
                    id,
                    col_id.clone(),
                    format!("Карточка {c}-{i}"),
                    if i % 9 == 0 {
                        (0..200)
                            .map(|l| format!("Строка {l} с кириллицей"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        "Краткое описание".to_owned()
                    },
                    zedone_core::replay::StateVersion([0; 32]),
                ),
            );
        }
        columns.push(ColumnItem::simple(
            col_id,
            format!("Колонка {}", c + 1),
            ids,
        ));
    }
    engine.set_board("k1".to_owned(), columns, cards);

    for &(vw, vh) in &[(1280.0_f32, 800.0_f32), (360.0, 640.0)] {
        for &scale in &[1.0_f32, 1.25, 1.5] {
            for &theme in &[Theme::Light, Theme::Dark] {
                engine.set_viewport(vw, vh);
                engine.set_font_scale(scale);
                engine.set_theme(theme);
                let frame = engine.render_if_dirty().expect("dirty");
                assert_eq!(frame.telemetry.total_columns, 10);
                assert_eq!(frame.telemetry.total_cards, 900);
                assert!(frame.telemetry.offscreen_columns_skipped >= 5);
                assert!(frame.telemetry.offscreen_cards_skipped >= 850);
                assert_eq!(
                    frame.telemetry.visible_cards + frame.telemetry.offscreen_cards_skipped,
                    900
                );
                assert_eq!(
                    frame.telemetry.font_scale_pct,
                    (scale * 100.0).round() as u16
                );
                for node in &frame.semantics {
                    if node.role == SemanticRole::Button {
                        assert!(
                            node.rect.x >= -1.0 && node.rect.right() <= vw + 1.0,
                            "button {} overflows width {} at scale {}: {:?}",
                            node.label,
                            vw,
                            scale,
                            node.rect
                        );
                    }
                }
                assert!(engine.render_if_dirty().is_none());
            }
        }
    }
    assert_eq!(engine.idle_skips(), 12);
    assert!(engine.move_focus(true));
    assert!(engine.render_if_dirty().is_some());

    engine.set_viewport(411.0, 860.0);
    engine.set_font_scale(1.1);
    engine
        .set_status("Сканер недоступен. Приглашение не проверялось. Введите адрес и код вручную.");
    let phone_frame = engine.render_now();
    let trash_btn = phone_frame
        .semantics
        .iter()
        .find(|n| n.label == "Корзина пространства")
        .expect("trash button");
    let list_btn = phone_frame
        .semantics
        .iter()
        .find(|n| n.label == "Список пространств")
        .expect("spaces list button");
    let scale_btn = phone_frame
        .semantics
        .iter()
        .find(|n| n.label.starts_with("Масштаб шрифта:"))
        .expect("scale button");
    assert!(
        trash_btn.rect.width > list_btn.rect.width && trash_btn.rect.width >= 82.0,
        "compact trash button too narrow: {:?}",
        trash_btn.rect
    );
    let status_cmd = phone_frame
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            zedone_ui::DrawCommand::Text {
                rect,
                text,
                max_lines,
                ..
            } if text.starts_with("Сканер недоступен.") => {
                Some((*rect, *max_lines))
            }
            _ => None,
        })
        .expect("status draw command");
    assert!(
        status_cmd.0.width >= 380.0,
        "status subtitle should span full toolbar width: {:?}",
        status_cmd.0
    );
    assert_eq!(status_cmd.1, 2);
    assert!(
        status_cmd.0.y >= scale_btn.rect.bottom(),
        "status subtitle overlaps utility buttons"
    );
    assert!(
        trash_btn.rect.y >= status_cmd.0.bottom(),
        "toolbar row overlaps multiline status subtitle"
    );

    let sample_card = engine.cards.values().next().expect("sample card").clone();
    engine.editor = Some(zedone_ui::EditorState::open(&sample_card, None));
    let editor_frame = engine.render_now();
    let copy_btn = editor_frame
        .semantics
        .iter()
        .find(|n| n.label == "Копировать текст карточки")
        .expect("copy button");
    let history_btn = editor_frame
        .semantics
        .iter()
        .find(|n| n.label == "История карточки")
        .expect("history button");
    assert!(
        copy_btn.rect.width > history_btn.rect.width && copy_btn.rect.width >= 100.0,
        "editor copy button too narrow: {:?}",
        copy_btn.rect
    );
    engine.editor = None;
    engine.set_status("");

    engine.set_viewport(1280.0, 800.0);
    engine.set_font_scale(1.0);
    let _ = engine.render_now();
    assert!(engine.scroll_by(420.0, 360.0, 400.0, 300.0));
    let saved_x = engine.board_scroll_x;
    assert!(saved_x > 100.0);
    assert!(engine.move_focus(true));
    assert!(engine.focused_node_id.is_some());
    engine.capture_focus_return();
    assert!(engine.focus_return_label.is_some());
    engine.restore_focus_by_label();
    assert!(engine.focused_node_id.is_some());
}

fn summarize_frame(frame: &zedone_ui::Frame) -> serde_json::Value {
    let mut headings = Vec::new();
    let mut buttons = Vec::new();
    let mut inputs = Vec::new();
    let mut dialogs = Vec::new();
    let mut cards = Vec::new();
    for node in &frame.semantics {
        match node.role {
            SemanticRole::Heading => headings.push(node.label.clone()),
            SemanticRole::Button => buttons.push(node.label.clone()),
            SemanticRole::TextInput => inputs.push(node.label.clone()),
            SemanticRole::Dialog => dialogs.push(node.label.clone()),
            SemanticRole::Card => cards.push(node.label.clone()),
            _ => {}
        }
    }
    serde_json::json!({
        "headings": headings,
        "buttons": buttons,
        "inputs": inputs,
        "dialogs": dialogs,
        "cards": cards,
        "visible_columns": frame.telemetry.visible_columns,
        "total_columns": frame.telemetry.total_columns,
        "offscreen_columns_skipped": frame.telemetry.offscreen_columns_skipped,
        "visible_cards": frame.telemetry.visible_cards,
        "total_cards": frame.telemetry.total_cards,
        "offscreen_cards_skipped": frame.telemetry.offscreen_cards_skipped,
        "draw_commands": frame.telemetry.draw_commands,
        "semantic_nodes": frame.telemetry.semantic_nodes,
        "font_scale_pct": frame.telemetry.font_scale_pct,
    })
}

#[tokio::test]
#[ignore]
async fn emit_native_ui_impact_json() {
    let env = setup_env().await;
    let space = fixed_id(0xaa, 1);
    let col1 = fixed_id(0xbb, 1);
    let col2 = fixed_id(0xbb, 2);
    let card1 = fixed_id(0xcc, 1);
    let card2 = fixed_id(0xcc, 2);
    let trashed_card = fixed_id(0xcc, 3);
    let tag1 = fixed_id(0xdd, 1);

    let _ = env
        .client
        .execute(
            fixed_cmd_id(1),
            CreateSpace {
                space: space.clone(),
                name: "Impact".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(2),
            CreateColumn {
                space: space.clone(),
                column: col1.clone(),
                name: "Входящие".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(3),
            CreateColumn {
                space: space.clone(),
                column: col2.clone(),
                name: "Готово".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(4),
            CreateTag {
                space: space.clone(),
                tag: tag1.clone(),
                name: "Важное".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(5),
            CreateCard {
                space: space.clone(),
                column: col1.clone(),
                card: card1.clone(),
                title: "Первая карточка".to_owned(),
                description: "# Заголовок\n\n[Документация](https://example.org/docs) и [Блок](javascript:alert(1))".to_owned(),
            },
            &env.key,
        )
        .await;
    let _ = env
        .client
        .execute(
            fixed_cmd_id(6),
            CreateCard {
                space: space.clone(),
                column: col2.clone(),
                card: card2.clone(),
                title: "Вторая карточка".to_owned(),
                description: "Обычное описание".to_owned(),
            },
            &env.key,
        )
        .await;
    let tc = match env
        .client
        .execute(
            fixed_cmd_id(7),
            CreateCard {
                space: space.clone(),
                column: col1.clone(),
                card: trashed_card.clone(),
                title: "Удалённая карточка".to_owned(),
                description: "В корзине".to_owned(),
            },
            &env.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(e) => panic!("{:?}", e.error),
    };
    let _ = env
        .client
        .execute(
            fixed_cmd_id(8),
            TrashCard {
                space: space.clone(),
                card: trashed_card,
                expected: tc.version,
            },
            &env.key,
        )
        .await;

    let mut session = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    session.refresh(env.bridge.as_ref()).await.expect("refresh");

    let mut screens = serde_json::Map::new();
    for (profile, vw, vh, hide_btn) in [
        ("desktop", 1280.0_f32, 800.0_f32, true),
        ("touch", 360.0_f32, 760.0_f32, false),
    ] {
        session.engine.show_hide_button = hide_btn;
        session.engine.set_viewport(vw, vh);
        session.engine.set_font_scale(1.0);
        session.engine.set_system_theme(Theme::Light);
        session
            .engine
            .set_theme_preference(zedone_ui::ThemePreference::System);

        session.engine.screen = ActiveScreen::SpacesList;
        let spaces_list = summarize_frame(&session.engine.render_now());

        session.engine.screen = ActiveScreen::Board;
        let board = summarize_frame(&session.engine.render_now());

        session.engine.set_font_scale(1.25);
        let board_scaled = summarize_frame(&session.engine.render_now());
        session.engine.set_font_scale(1.0);

        session
            .apply_action(
                UiAction::OpenCard {
                    card_id: card1.clone(),
                },
                env.bridge.as_ref(),
            )
            .await
            .expect("open card");
        let card_editor = summarize_frame(&session.engine.render_now());

        session
            .apply_action(UiAction::ToggleEditorPreview, env.bridge.as_ref())
            .await
            .expect("preview");
        let card_editor_preview = summarize_frame(&session.engine.render_now());

        session
            .apply_action(UiAction::ConfirmDiscardEditor, env.bridge.as_ref())
            .await
            .expect("close editor");

        session
            .apply_action(UiAction::OpenSearch, env.bridge.as_ref())
            .await
            .expect("open search");
        session.update_primary_input("Первая".to_owned());
        session
            .apply_action(UiAction::SubmitSearch, env.bridge.as_ref())
            .await
            .expect("search");
        let search = summarize_frame(&session.engine.render_now());
        session
            .apply_action(UiAction::CloseSearch, env.bridge.as_ref())
            .await
            .expect("close search");

        session
            .apply_action(UiAction::OpenTags, env.bridge.as_ref())
            .await
            .expect("open tags");
        let tags = summarize_frame(&session.engine.render_now());
        session
            .apply_action(UiAction::CloseTags, env.bridge.as_ref())
            .await
            .expect("close tags");

        session
            .apply_action(UiAction::OpenTrash, env.bridge.as_ref())
            .await
            .expect("open trash");
        let trash = summarize_frame(&session.engine.render_now());
        session
            .apply_action(UiAction::CloseTrash, env.bridge.as_ref())
            .await
            .expect("close trash");

        session
            .apply_action(UiAction::OpenConnections, env.bridge.as_ref())
            .await
            .expect("connections");
        let connections = summarize_frame(&session.engine.render_now());
        session
            .apply_action(UiAction::PanelBack, env.bridge.as_ref())
            .await
            .expect("return from connections");

        session
            .apply_action(UiAction::OpenAdministration, env.bridge.as_ref())
            .await
            .unwrap();
        let settings = summarize_frame(&session.engine.render_now());
        session
            .apply_action(UiAction::PanelBack, env.bridge.as_ref())
            .await
            .unwrap();
        for (name, val) in [
            ("settings", settings),
            ("connections", connections),
            ("spaces_list", spaces_list),
            ("board", board),
            ("board_scale_125", board_scaled),
            ("card_editor", card_editor),
            ("card_editor_preview", card_editor_preview),
            ("search", search),
            ("tags", tags),
            ("trash", trash),
        ] {
            let entry = screens
                .entry(name.to_owned())
                .or_insert_with(|| serde_json::json!({}));
            entry[profile] = val;
        }
    }

    let mut k1_engine = UiEngine::new("ZeDone");
    k1_engine.set_spaces(
        vec![SpaceSummary::simple("k1", "k1")],
        Some("k1".to_owned()),
    );
    let mut k1_cols = Vec::new();
    let mut k1_cards = HashMap::new();
    for c in 0..10 {
        let col_id = format!("col-{c}");
        let mut ids = Vec::new();
        for i in 0..90 {
            let id = format!("card-{c}-{i}");
            ids.push(id.clone());
            k1_cards.insert(
                id.clone(),
                CardItem::new(
                    id,
                    col_id.clone(),
                    format!("Карточка {c:02}-{i:03}"),
                    "Описание".to_owned(),
                    zedone_core::replay::StateVersion([0; 32]),
                ),
            );
        }
        k1_cols.push(ColumnItem::simple(
            col_id,
            format!("Колонка {}", c + 1),
            ids,
        ));
    }
    k1_engine.set_board("k1".to_owned(), k1_cols, k1_cards);

    let mut work_counts = serde_json::Map::new();
    for (profile, vw, vh, hide_btn) in [
        ("desktop", 1280.0_f32, 800.0_f32, true),
        ("touch", 360.0_f32, 760.0_f32, false),
    ] {
        k1_engine.show_hide_button = hide_btn;
        k1_engine.set_viewport(vw, vh);
        k1_engine.set_font_scale(1.0);
        let initial = k1_engine.render_if_dirty().expect("k1 dirty");
        let idle_frame_emitted = k1_engine.render_if_dirty().is_some();
        k1_engine.scroll_by(500.0, 900.0, 200.0, 300.0);
        let scrolled = k1_engine.render_if_dirty().expect("k1 scrolled");
        work_counts.insert(
            profile.to_owned(),
            serde_json::json!({
                "total_columns": initial.telemetry.total_columns,
                "visible_columns": initial.telemetry.visible_columns,
                "offscreen_columns_skipped": initial.telemetry.offscreen_columns_skipped,
                "total_cards": initial.telemetry.total_cards,
                "visible_cards": initial.telemetry.visible_cards,
                "offscreen_cards_skipped": initial.telemetry.offscreen_cards_skipped,
                "draw_commands": initial.telemetry.draw_commands,
                "semantic_nodes": initial.telemetry.semantic_nodes,
                "idle_frame_emitted": idle_frame_emitted,
                "scrolled_visible_cards": scrolled.telemetry.visible_cards,
                "scrolled_offscreen_cards_skipped": scrolled.telemetry.offscreen_cards_skipped,
                "scrolled_draw_commands": scrolled.telemetry.draw_commands,
            }),
        );
    }

    let payload = serde_json::json!({
        "schema_version": 1,
        "screens": screens,
        "k1_virtualization": work_counts,
    });
    println!("ZEDONE_NATIVE_UI_IMPACT_JSON:{}", payload);

    session.shutdown().await;
    env.maintenance.shutdown().await.expect("shutdown");
}

fn panel_button(session: &mut NativeSession, prefix: &str) -> UiAction {
    session.engine.scroll_by(0., -100000., 140., 240.);
    loop {
        let frame = session.engine.render_now();
        if let Some(node) = frame
            .semantics
            .iter()
            .find(|n| n.focusable && n.label.starts_with(prefix))
        {
            return session.resolve_native_action(node.action.clone());
        }
        if !session.engine.scroll_by(0., 200., 140., 240.) {
            panic!(
                "missing {prefix} in {:?}",
                frame.semantics.iter().map(|n| &n.label).collect::<Vec<_>>()
            );
        }
    }
}

async fn press(session: &mut NativeSession, env: &TestEnv, labels: &[&str]) {
    for label in labels {
        let action = panel_button(session, label);
        assert!(
            session
                .apply_action(action, env.bridge.as_ref())
                .await
                .unwrap_or_else(|e| panic!("{label} {e:?}"))
        );
    }
}

async fn admin_board(env: &TestEnv, space: &str) -> NativeSession {
    assert!(matches!(
        env.client
            .execute(
                fixed_cmd_id(1),
                CreateSpace {
                    space: space.into(),
                    name: "Исходное".into()
                },
                &env.key
            )
            .await,
        CommandResponse::Ok(_)
    ));
    let mut session = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
    session.engine.set_viewport(360., 590.);
    session.refresh(env.bridge.as_ref()).await.unwrap();
    session
}

#[tokio::test]
async fn missing_recovery_preserves_identity_and_rejects_corruption_duplicate_and_stale_confirmation()
 {
    use zedone_core::{error::ErrorCode, recovery::InspectRecovery};
    let source = setup_env().await;
    let original = fixed_id(0xaa, 1);
    let mut a = admin_board(&source, &original).await;
    let (_, archive) = a.export_active_archive_bytes().await.unwrap();
    let env = setup_env().await;
    let other = fixed_id(0xbb, 1);
    let mut b = admin_board(&env, &other).await;
    press(&mut b, &env, &["Настройки", "Резервные копии"]).await;
    let missing = panel_button(&mut b, "Восстановить отсутствующее");
    assert!(
        b.accept_archive(missing.clone(), vec![0; 64])
            .await
            .is_err()
    );
    assert_eq!(b.space_id(), Some(other.as_str()));
    b.accept_archive(missing.clone(), archive.clone())
        .await
        .unwrap();
    let stale = panel_button(&mut b, "Восстановить пространство");
    press(&mut b, &env, &["Отмена"]).await;
    assert!(!b.apply_action(stale, env.bridge.as_ref()).await.unwrap());
    assert_eq!(b.engine.spaces.len(), 1);
    b.accept_archive(missing.clone(), archive.clone())
        .await
        .unwrap();
    press(&mut b, &env, &["Восстановить пространство"]).await;
    assert_eq!(b.space_id(), Some(original.as_str()));
    assert_eq!(b.engine.spaces.len(), 2);
    assert_eq!(
        b.accept_archive(missing, archive.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::StaleState
    );
    press(&mut b, &env, &["Настройки", "Резервные копии"]).await;
    let restore = panel_button(&mut b, "Восстановить текущее");
    b.accept_archive(restore.clone(), vec![0; 64])
        .await
        .unwrap();
    let replace = panel_button(&mut b, "Заменить содержимое");
    assert!(b.apply_action(replace, env.bridge.as_ref()).await.is_err());
    press(&mut b, &env, &["Отмена"]).await;
    b.accept_archive(restore.clone(), archive.clone())
        .await
        .unwrap();
    assert!(matches!(
        env.client
            .execute(
                fixed_cmd_id(2),
                CreateColumn {
                    space: original.clone(),
                    column: fixed_id(0xcc, 1),
                    name: "Изменение агента".into()
                },
                &env.key
            )
            .await,
        CommandResponse::Ok(_)
    ));
    let replace = panel_button(&mut b, "Заменить содержимое");
    assert_eq!(
        b.apply_action(replace, env.bridge.as_ref())
            .await
            .unwrap_err()
            .code,
        ErrorCode::StaleState
    );
    press(&mut b, &env, &["Отмена"]).await;
    b.accept_archive(restore, archive.clone()).await.unwrap();
    press(&mut b, &env, &["Заменить содержимое"]).await;
    assert!(b.engine.columns.is_empty());
    let CommandResponse::Ok(state) = env
        .client
        .execute(
            fixed_cmd_id(3),
            InspectRecovery {
                space: original.clone(),
            },
            &env.key,
        )
        .await
    else {
        panic!()
    };
    assert!(state.result.paused && state.result.backup.is_some());
    press(
        &mut b,
        &env,
        &[
            "Настройки",
            "Резервные копии",
            "Ежедневные",
            "Вернуть состояние",
            "Заменить содержимое",
        ],
    )
    .await;
    assert_eq!(b.engine.columns[0].name, "Изменение агента");
    press(
        &mut b,
        &env,
        &[
            "Настройки",
            "Резервные копии",
            "Ежедневные",
            "Возобновить синхронизацию",
            "Подтвердить",
        ],
    )
    .await;
    let CommandResponse::Ok(state) = env
        .client
        .execute(
            fixed_cmd_id(4),
            InspectRecovery { space: original },
            &env.key,
        )
        .await
    else {
        panic!()
    };
    assert!(!state.result.paused);
    b.accept_archive(UiAction::ImportArchive, archive)
        .await
        .unwrap();
    assert_eq!(b.engine.spaces.len(), 3);
    b.shutdown().await;
    env.maintenance.shutdown().await.unwrap();
    a.shutdown().await;
    source.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn settings_read_authoritative_update_channel_and_offline_failure_without_network() {
    use zedone_core::updates::{UpdateChannel, UpdateCommand, UpdateFailure};
    let env = setup_env().await;
    let mut session = admin_board(&env, &fixed_id(0xaa, 1)).await;
    press(
        &mut session,
        &env,
        &[
            "Настройки",
            "Обновления",
            "Выбрать Nightly",
            "Отключить автоматическую проверку",
            "Проверить сейчас",
        ],
    )
    .await;
    let attempt = env.storage.update_tick().await.unwrap().unwrap();
    env.storage
        .update_finish(attempt, Err((UpdateFailure::Network, 0)))
        .await
        .unwrap();
    press(&mut session, &env, &["Обновить сведения"]).await;
    assert!(
        session
            .engine
            .render_now()
            .semantics
            .iter()
            .any(|n| n.label.contains("Нет связи с сервером"))
    );
    let CommandResponse::Ok(view) = env
        .client
        .execute(fixed_cmd_id(2), UpdateCommand::Inspect {}, &env.key)
        .await
    else {
        panic!()
    };
    assert!(!view.result.automatic);
    assert_eq!(view.result.channel, UpdateChannel::Nightly);
    assert_eq!(view.result.failure, Some(UpdateFailure::Network));
    press(
        &mut session,
        &env,
        &[
            "Выбрать стабильный",
            "Включить автоматическую",
            "Назад",
            "Лицензии и авторство",
            "Сторонние компоненты",
            "cargo:adler2",
        ],
    )
    .await;
    assert!(
        session
            .engine
            .render_now()
            .semantics
            .iter()
            .any(|n| n.label.starts_with("Source: "))
    );
    assert!(env.bridge.opened_urls.lock().unwrap().is_empty());
    session.shutdown().await;
    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn daily_backup_cancellation_and_deletion_are_visible_in_command_api() {
    use zedone_core::backups::InspectDailyBackups;
    let env = setup_env().await;
    let space = fixed_id(0xaa, 1);
    let mut session = admin_board(&env, &space).await;
    env.storage.daily_tick(true).await.unwrap();
    press(
        &mut session,
        &env,
        &[
            "Настройки",
            "Резервные копии",
            "Ежедневные",
            "Удалить ежедневную",
            "Отмена",
        ],
    )
    .await;
    let CommandResponse::Ok(view) = env
        .client
        .execute(
            fixed_cmd_id(2),
            InspectDailyBackups {
                space: space.clone(),
            },
            &env.key,
        )
        .await
    else {
        panic!()
    };
    assert_eq!(view.result.copies.len(), 1);
    press(
        &mut session,
        &env,
        &[
            "Резервные копии",
            "Ежедневные",
            "Удалить ежедневную",
            "Подтвердить",
        ],
    )
    .await;
    let CommandResponse::Ok(view) = env
        .client
        .execute(fixed_cmd_id(3), InspectDailyBackups { space }, &env.key)
        .await
    else {
        panic!()
    };
    assert!(view.result.copies.is_empty());
    session.shutdown().await;
    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn registering_a_folder_requires_a_separate_move_and_catalog_export_keeps_the_archive() {
    use zedone_core::backup_catalog::{InspectBackupFolders, InspectBackupLocation};
    let env = setup_env().await;
    let mut session = admin_board(&env, &fixed_id(0xaa, 1)).await;
    env.storage.daily_tick(true).await.unwrap();
    let destination = tempfile::tempdir().unwrap();
    let root = destination.path().to_string_lossy().into_owned();
    press(
        &mut session,
        &env,
        &["Настройки", "Резервные копии", "Папки и каталог"],
    )
    .await;
    session
        .accept_folder(UiAction::SelectBackupFolder, env.bridge.as_ref(), root)
        .await
        .unwrap();
    let CommandResponse::Ok(view) = env
        .client
        .execute(fixed_cmd_id(2), InspectBackupLocation {}, &env.key)
        .await
    else {
        panic!()
    };
    assert!(view.result.is_default);
    let CommandResponse::Ok(folders) = env
        .client
        .execute(fixed_cmd_id(3), InspectBackupFolders {}, &env.key)
        .await
    else {
        panic!()
    };
    let label = &folders
        .result
        .folders
        .iter()
        .find(|f| f.label != view.result.folder)
        .unwrap()
        .label;
    let transfer = format!("Перенести копии в «{label}»");
    press(
        &mut session,
        &env,
        &[
            &transfer,
            "Отмена",
            &transfer,
            "Перенести существующие",
            "Подтвердить",
        ],
    )
    .await;
    assert_eq!(session.engine.backup_folder_label.as_ref(), Some(label));
    press(&mut session, &env, &[&format!("Открыть · {label}")]).await;
    let export = panel_button(&mut session, "Сохранить копию в файл");
    let (_, bytes) = session.export_archive(export).await.unwrap();
    assert!(!bytes.is_empty());
    press(
        &mut session,
        &env,
        &[
            "Проверить восстановление",
            "Отмена",
            "Папки и каталог",
            &format!("Перенести копии в «{}»", view.result.folder),
            "Перенести существующие",
            "Подтвердить",
            &format!("Забыть папку «{label}»"),
            "Подтвердить",
        ],
    )
    .await;
    let CommandResponse::Ok(after) = env
        .client
        .execute(fixed_cmd_id(4), InspectBackupLocation {}, &env.key)
        .await
    else {
        panic!()
    };
    assert!(after.result.is_default);
    assert_eq!(after.result.folder, view.result.folder);
    let CommandResponse::Ok(folders) = env
        .client
        .execute(fixed_cmd_id(5), InspectBackupFolders {}, &env.key)
        .await
    else {
        panic!()
    };
    assert!(folders.result.folders.iter().all(|f| f.label != *label));
    session.shutdown().await;
    env.maintenance.shutdown().await.unwrap();
}

#[tokio::test]
async fn catalog_retries_missing_folder_without_moving_backups() {
    use zedone_core::backup_catalog::{InspectBackupFolders, InspectBackupLocation};
    let env = setup_env().await;
    let mut session = admin_board(&env, &fixed_id(0xaa, 1)).await;
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("detachable");
    std::fs::create_dir(&folder).unwrap();
    press(
        &mut session,
        &env,
        &["Настройки", "Резервные копии", "Папки и каталог"],
    )
    .await;
    session
        .accept_folder(
            UiAction::SelectBackupFolder,
            env.bridge.as_ref(),
            folder.to_string_lossy().into_owned(),
        )
        .await
        .unwrap();
    let CommandResponse::Ok(before) = env
        .client
        .execute(fixed_cmd_id(2), InspectBackupLocation {}, &env.key)
        .await
    else {
        panic!()
    };
    let CommandResponse::Ok(folders) = env
        .client
        .execute(fixed_cmd_id(3), InspectBackupFolders {}, &env.key)
        .await
    else {
        panic!()
    };
    let target = folders
        .result
        .folders
        .iter()
        .find(|f| f.label != before.result.folder)
        .unwrap();
    std::fs::remove_dir(&folder).unwrap();
    press(
        &mut session,
        &env,
        &[&format!("Открыть · {}", target.label), "Повторить чтение"],
    )
    .await;
    assert_eq!(
        panel_button(&mut session, "Выбрать папку заново"),
        UiAction::SelectBackupFolder
    );
    std::fs::create_dir(&folder).unwrap();
    press(&mut session, &env, &["Повторить чтение"]).await;
    assert!(
        session
            .engine
            .render_now()
            .semantics
            .iter()
            .any(|n| n.label.contains("Доступных копий нет"))
    );
    let CommandResponse::Ok(after) = env
        .client
        .execute(fixed_cmd_id(4), InspectBackupLocation {}, &env.key)
        .await
    else {
        panic!()
    };
    assert_eq!(before.result.version, after.result.version);
    assert!(after.result.is_default);
}

#[tokio::test]
async fn cached_releases_follow_the_channel_selected_in_settings_and_the_command_api() {
    use zedone_core::updates::{UpdateChannel, UpdateCommand, UpdateRelease};
    use zedone_storage::updates::UpdateFeed;
    let env = setup_env().await;
    let mut session = admin_board(&env, &fixed_id(0xaa, 1)).await;
    press(
        &mut session,
        &env,
        &["Настройки", "Обновления", "Проверить сейчас"],
    )
    .await;
    let release = |version: &str, channel| UpdateRelease {
        version: version.into(),
        channel,
        url: format!("https://github.com/Zeyafix/zedone/releases/tag/v{version}"),
        manifest_url: None,
        signature_url: None,
        package_url: None,
        package_name: None,
        package_bytes: None,
    };
    let stable = release("1.2.0.1", UpdateChannel::Stable);
    let nightly = release("1.3.0.1", UpdateChannel::Nightly);
    let attempt = env.storage.update_tick().await.unwrap().unwrap();
    env.storage
        .update_finish(
            attempt,
            Ok(UpdateFeed {
                stable: Some(stable.clone()),
                nightly: Some(nightly.clone()),
                etag: None,
                unchanged: false,
            }),
        )
        .await
        .unwrap();
    for (id, button, expected) in [
        (2, "Обновить сведения", &stable),
        (3, "Выбрать Nightly", &nightly),
        (4, "Выбрать стабильный канал", &stable),
    ] {
        press(
            &mut session,
            &env,
            &[button, &format!("Открыть выпуск {}", expected.version)],
        )
        .await;
        let CommandResponse::Ok(view) = env
            .client
            .execute(fixed_cmd_id(id), UpdateCommand::Inspect {}, &env.key)
            .await
        else {
            panic!()
        };
        assert_eq!(view.result.channel, expected.channel);
        assert_eq!(view.result.release.unwrap().url, expected.url);
        assert_eq!(
            env.bridge.opened_urls.lock().unwrap().last(),
            Some(&expected.url)
        );
    }
}

#[tokio::test]
async fn historical_fixtures_and_large_archives_preserve_spaces_and_agree_with_command_api() {
    use zedone_core::{cards::ListCards, error::ErrorCode};

    const HISTORICAL_DB: &[u8] = include_bytes!("../../storage/tests/fixtures/schema-v1.sqlite");
    const HISTORICAL_SNAPSHOT: &[u8] = include_bytes!("../../storage/tests/fixtures/space-v1.bin");

    let isolated = tempfile::tempdir().unwrap();
    let db_path = isolated.path().join("zedone.sqlite");
    std::fs::write(&db_path, HISTORICAL_DB).unwrap();
    let storage = Storage::open(&db_path).await.unwrap();
    storage
        .read(|ctx| {
            assert!(ctx.recorded(b"old-command")?.is_some());
            assert!(ctx.document("Историческое ../ 空間").is_ok());
            Ok(())
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();

    let env = setup_env().await;
    let source_space = fixed_id(0xee, 1);
    let source_col = fixed_id(0xee, 2);
    let mut session = admin_board(&env, &source_space).await;
    assert!(matches!(
        env.client
            .execute(
                fixed_cmd_id(10),
                CreateColumn {
                    space: source_space.clone(),
                    column: source_col.clone(),
                    name: "Большой архив".into(),
                },
                &env.key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    let long_body = (0..60)
        .map(|line| format!("Строка {line:02} исторической проверки"))
        .collect::<Vec<_>>()
        .join("\n");
    for index in 0..80u32 {
        assert!(matches!(
            env.client
                .execute(
                    fixed_cmd_id(100 + index),
                    CreateCard {
                        space: source_space.clone(),
                        column: source_col.clone(),
                        card: fixed_id(0xef, index + 1),
                        title: format!("Архивная карточка {index:03}"),
                        description: long_body.clone(),
                    },
                    &env.key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
    }
    session.refresh(env.bridge.as_ref()).await.unwrap();
    assert_eq!(session.engine.cards.len(), 80);

    let (_, large_archive) = session.export_active_archive_bytes().await.unwrap();
    assert!(large_archive.len() > 16 * 1024);

    assert!(
        session
            .accept_archive(UiAction::ImportArchive, HISTORICAL_SNAPSHOT.to_vec())
            .await
            .is_err()
    );
    assert_eq!(
        session
            .accept_archive(
                UiAction::RecoverArchive { target: None },
                HISTORICAL_SNAPSHOT.to_vec(),
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidRequest
    );
    assert_eq!(session.engine.spaces.len(), 1);
    assert_eq!(session.engine.cards.len(), 80);

    let mut truncated = large_archive.clone();
    truncated.truncate(truncated.len() / 2);
    assert!(
        session
            .accept_archive(UiAction::ImportArchive, truncated)
            .await
            .is_err()
    );
    assert_eq!(session.engine.spaces.len(), 1);

    assert!(
        session
            .accept_archive(UiAction::ImportArchive, large_archive)
            .await
            .unwrap()
    );
    assert_eq!(session.engine.spaces.len(), 2);
    let imported_space = session.space_id().unwrap().to_owned();
    assert_ne!(imported_space, source_space);
    assert_eq!(session.engine.cards.len(), 80);

    let CommandResponse::Ok(listed) = env
        .client
        .execute(
            fixed_cmd_id(500),
            ListCards {
                space: imported_space,
                include_trashed: false,
            },
            &env.key,
        )
        .await
    else {
        panic!("expected command API card list");
    };
    assert_eq!(listed.result.cards.len(), 80);

    session.shutdown().await;
    env.maintenance.shutdown().await.unwrap();
}

mod workflow_guards {
    use super::*;

    fn assert_inverse_restores_state<T: PartialEq + std::fmt::Debug>(
        action: &str,
        before: &T,
        after: &T,
    ) -> Result<(), String> {
        if before == after {
            Ok(())
        } else {
            Err(format!(
                "broken inverse action `{action}`: expected state {before:?}, observed {after:?}"
            ))
        }
    }

    fn assert_accessible_control(
        frame: &zedone_ui::Frame,
        expected_label: &str,
    ) -> Result<(), String> {
        let matching = frame.semantics.iter().find(|node| {
            node.label == expected_label
                && node.focusable
                && node.rect.width > 0.0
                && node.rect.height > 0.0
        });
        if matching.is_some() {
            Ok(())
        } else {
            let available: Vec<&str> = frame
                .semantics
                .iter()
                .filter(|node| node.focusable)
                .map(|node| node.label.as_str())
                .collect();
            Err(format!(
                "missing accessible control `{expected_label}`; focusable controls: {available:?}"
            ))
        }
    }

    fn assert_command_parity<T: PartialEq + std::fmt::Debug>(
        operation: &str,
        ui_state: &T,
        api_state: &T,
    ) -> Result<(), String> {
        if ui_state == api_state {
            Ok(())
        } else {
            Err(format!(
                "command mismatch for `{operation}`: UI rendered {ui_state:?}, authoritative API returned {api_state:?}"
            ))
        }
    }

    async fn seed_guard_board() -> (TestEnv, String, String, String, NativeSession) {
        let env = setup_env().await;
        let space = fixed_id(0x91, 1);
        let col = fixed_id(0x92, 1);
        let card = fixed_id(0x93, 1);
        assert!(matches!(
            env.client
                .execute(
                    fixed_cmd_id(901),
                    CreateSpace {
                        space: space.clone(),
                        name: "Контроль".to_owned(),
                    },
                    &env.key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            env.client
                .execute(
                    fixed_cmd_id(902),
                    CreateColumn {
                        space: space.clone(),
                        column: col.clone(),
                        name: "Входящие".to_owned(),
                    },
                    &env.key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            env.client
                .execute(
                    fixed_cmd_id(903),
                    CreateCard {
                        space: space.clone(),
                        column: col.clone(),
                        card: card.clone(),
                        title: "Исходная задача".to_owned(),
                        description: "Описание".to_owned(),
                    },
                    &env.key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        let mut session = NativeSession::new("ZeDone", env.client.clone(), Some(env.store.clone()));
        session.refresh(env.bridge.as_ref()).await.expect("refresh");
        (env, space, col, card, session)
    }

    #[tokio::test]
    async fn inverse_action_guard_passes_for_real_roundtrip_and_reports_broken_inverse() {
        let (env, _space, _col, card, mut session) = seed_guard_board().await;

        let initial_completed = session.engine.cards[&card].completed;
        session
            .apply_action(
                UiAction::ToggleCardCompleted {
                    card_id: card.clone(),
                },
                env.bridge.as_ref(),
            )
            .await
            .expect("complete");
        let broken = assert_inverse_restores_state(
            "card.set_completed",
            &initial_completed,
            &session.engine.cards[&card].completed,
        )
        .expect_err("unreversed toggle must fail inverse check");
        assert!(broken.contains("broken inverse action `card.set_completed`"));

        session
            .apply_action(
                UiAction::ToggleCardCompleted {
                    card_id: card.clone(),
                },
                env.bridge.as_ref(),
            )
            .await
            .expect("uncomplete");
        assert_inverse_restores_state(
            "card.set_completed",
            &initial_completed,
            &session.engine.cards[&card].completed,
        )
        .expect("reversed toggle restores prior completion state");

        let initial_card_ids: Vec<String> = session.engine.columns[0].card_ids.clone();
        session
            .apply_action(
                UiAction::OpenTrashCard {
                    card_id: card.clone(),
                },
                env.bridge.as_ref(),
            )
            .await
            .expect("open trash");
        session
            .apply_action(UiAction::ConfirmDestructiveAction, env.bridge.as_ref())
            .await
            .expect("trash card");
        let broken_trash = assert_inverse_restores_state(
            "card.trash/card.restore",
            &initial_card_ids,
            &session.engine.columns[0].card_ids,
        )
        .expect_err("trashed card before restore must fail inverse check");
        assert!(broken_trash.contains("broken inverse action `card.trash/card.restore`"));

        session
            .apply_action(UiAction::OpenTrash, env.bridge.as_ref())
            .await
            .expect("open trash view");
        session
            .apply_action(
                UiAction::RestoreCard {
                    card_id: card.clone(),
                    column_id: None,
                },
                env.bridge.as_ref(),
            )
            .await
            .expect("restore card");
        assert_inverse_restores_state(
            "card.trash/card.restore",
            &initial_card_ids,
            &session.engine.columns[0].card_ids,
        )
        .expect("restored card returns to original column");

        session.shutdown().await;
        env.maintenance.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn accessible_control_guard_passes_for_live_frame_and_reports_missing_control() {
        let (env, _space, _col, _card, mut session) = seed_guard_board().await;

        for (vw, vh) in [(1280.0_f32, 800.0_f32), (360.0, 760.0)] {
            session.engine.set_viewport(vw, vh);
            let frame = session.engine.render_now();
            for required in [
                "Настройки",
                "Доступ, устройства и конфликты",
                "Поиск карточек",
                "Теги пространства",
                "Корзина пространства",
                "Исходная задача",
            ] {
                assert_accessible_control(&frame, required).expect("required accessible control");
            }
            let missing = assert_accessible_control(&frame, "Несуществующая кнопка")
                .expect_err("absent control must fail accessibility guard");
            assert!(missing.contains("missing accessible control `Несуществующая кнопка`"));
            assert!(missing.contains("focusable controls:"));
        }

        session.shutdown().await;
        env.maintenance.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn command_parity_guard_passes_against_authoritative_api_and_reports_mismatch() {
        let (env, space, col, card, mut session) = seed_guard_board().await;

        let CommandResponse::Ok(api_before) = env
            .client
            .execute(
                fixed_cmd_id(910),
                ReadCard {
                    space: space.clone(),
                    card: card.clone(),
                },
                &env.key,
            )
            .await
        else {
            panic!("expected card.read ok");
        };
        let ui_before = (
            session.engine.cards[&card].title.clone(),
            session.engine.cards[&card].column_id.clone(),
            session.engine.cards[&card].completed,
        );
        let api_tuple_before = (
            api_before.result.titles[0].clone(),
            api_before.result.columns[0].clone(),
            api_before.result.completed[0],
        );
        assert_command_parity("card.read", &ui_before, &api_tuple_before)
            .expect("UI matches authoritative card.read");

        let CommandResponse::Ok(api_after) = env
            .client
            .execute(
                fixed_cmd_id(911),
                EditCard {
                    space: space.clone(),
                    card: card.clone(),
                    title: "Изменено агентом".to_owned(),
                    description: "Описание".to_owned(),
                    expected: api_before.result.version,
                },
                &env.key,
            )
            .await
        else {
            panic!("expected agent card.edit ok");
        };
        let api_tuple_after = (
            api_after.result.titles[0].clone(),
            col.clone(),
            api_after.result.completed[0],
        );
        let mismatch = assert_command_parity("card.read", &ui_before, &api_tuple_after)
            .expect_err("stale UI must fail command parity check before refresh");
        assert!(mismatch.contains("command mismatch for `card.read`"));
        assert!(mismatch.contains("Исходная задача"));
        assert!(mismatch.contains("Изменено агентом"));

        session.refresh(env.bridge.as_ref()).await.expect("refresh");
        let ui_after = (
            session.engine.cards[&card].title.clone(),
            session.engine.cards[&card].column_id.clone(),
            session.engine.cards[&card].completed,
        );
        assert_command_parity("card.read", &ui_after, &api_tuple_after)
            .expect("refreshed UI converges to authoritative agent edit");

        session.shutdown().await;
        env.maintenance.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    #[ignore]
    async fn probe_broken_inverse_action_fails() {
        let (env, _space, _col, card, mut session) = seed_guard_board().await;
        let before = session.engine.cards[&card].completed;
        session
            .apply_action(
                UiAction::ToggleCardCompleted {
                    card_id: card.clone(),
                },
                env.bridge.as_ref(),
            )
            .await
            .expect("toggle");
        let check = assert_inverse_restores_state(
            "card.set_completed",
            &before,
            &session.engine.cards[&card].completed,
        );
        session.shutdown().await;
        env.maintenance.shutdown().await.expect("shutdown");
        if let Err(diagnostic) = check {
            panic!("{diagnostic}");
        }
    }

    #[tokio::test]
    #[ignore]
    async fn probe_missing_accessible_control_fails() {
        let (env, _space, _col, _card, mut session) = seed_guard_board().await;
        session.engine.set_viewport(1280.0, 800.0);
        let frame = session.engine.render_now();
        let check = assert_accessible_control(&frame, "Удалённая контрольная кнопка");
        session.shutdown().await;
        env.maintenance.shutdown().await.expect("shutdown");
        if let Err(diagnostic) = check {
            panic!("{diagnostic}");
        }
    }

    #[tokio::test]
    #[ignore]
    async fn probe_command_mismatch_fails() {
        let (env, space, _col, card, session) = seed_guard_board().await;
        let CommandResponse::Ok(read) = env
            .client
            .execute(
                fixed_cmd_id(921),
                ReadCard {
                    space: space.clone(),
                    card: card.clone(),
                },
                &env.key,
            )
            .await
        else {
            panic!("expected read");
        };
        let CommandResponse::Ok(edited) = env
            .client
            .execute(
                fixed_cmd_id(922),
                EditCard {
                    space: space.clone(),
                    card: card.clone(),
                    title: "Авторитетное значение API".to_owned(),
                    description: "Описание".to_owned(),
                    expected: read.result.version,
                },
                &env.key,
            )
            .await
        else {
            panic!("expected edit");
        };
        let check = assert_command_parity(
            "card.read",
            &session.engine.cards[&card].title,
            &edited.result.titles[0],
        );
        session.shutdown().await;
        env.maintenance.shutdown().await.expect("shutdown");
        if let Err(diagnostic) = check {
            panic!("{diagnostic}");
        }
    }
}

#[tokio::test]
async fn system_theme_default_live_updates_manual_override_and_return_to_system() {
    use zedone_ui::ThemePreference;

    let env = setup_env().await;
    let space = fixed_id(0xbc, 1);
    let mut session = admin_board(&env, &space).await;

    assert_eq!(session.engine.theme_preference, ThemePreference::System);
    assert_eq!(session.engine.system_theme, Theme::Light);
    let initial = session.engine.render_now();
    assert_eq!(initial.theme, Theme::Light);
    assert!(
        initial
            .semantics
            .iter()
            .any(|n| n.label == "Переключить тему: Тёмная")
    );
    assert!(
        initial
            .semantics
            .iter()
            .any(|n| n.role == SemanticRole::Window && n.value == "Системная тема (светлая)")
    );

    assert!(session.set_system_theme(Theme::Dark));
    let dark_sys = session.engine.render_now();
    assert_eq!(dark_sys.theme, Theme::Dark);
    assert_eq!(session.engine.theme_preference, ThemePreference::System);
    assert!(
        dark_sys
            .semantics
            .iter()
            .any(|n| n.label == "Переключить тему: Светлая")
    );
    assert!(
        dark_sys
            .semantics
            .iter()
            .any(|n| n.role == SemanticRole::Window && n.value == "Системная тема (тёмная)")
    );

    session
        .apply_action(UiAction::ToggleTheme, env.bridge.as_ref())
        .await
        .expect("override to light");
    assert_eq!(session.engine.theme_preference, ThemePreference::Light);
    assert_eq!(session.engine.render_now().theme, Theme::Light);

    assert!(session.set_system_theme(Theme::Light));
    assert_eq!(session.engine.theme_preference, ThemePreference::Light);
    assert_eq!(session.engine.render_now().theme, Theme::Light);
    assert!(session.set_system_theme(Theme::Dark));
    assert_eq!(session.engine.theme_preference, ThemePreference::Light);
    assert_eq!(session.engine.render_now().theme, Theme::Light);

    session
        .apply_action(UiAction::ToggleTheme, env.bridge.as_ref())
        .await
        .expect("override to dark");
    assert_eq!(session.engine.theme_preference, ThemePreference::Dark);
    let dark_manual = session.engine.render_now();
    assert_eq!(dark_manual.theme, Theme::Dark);
    assert!(
        dark_manual
            .semantics
            .iter()
            .any(|n| n.label == "Переключить тему: Системная")
    );

    assert!(session.set_system_theme(Theme::Light));
    assert_eq!(session.engine.theme_preference, ThemePreference::Dark);
    assert_eq!(session.engine.render_now().theme, Theme::Dark);

    session
        .apply_action(UiAction::ToggleTheme, env.bridge.as_ref())
        .await
        .expect("override light before system");
    assert_eq!(session.engine.theme_preference, ThemePreference::Light);
    assert!(
        session
            .engine
            .render_now()
            .semantics
            .iter()
            .any(|n| n.label == "Переключить тему: Системная")
    );

    session
        .apply_action(UiAction::ToggleTheme, env.bridge.as_ref())
        .await
        .expect("return to system");
    assert_eq!(session.engine.theme_preference, ThemePreference::System);
    assert_eq!(session.engine.render_now().theme, Theme::Light);

    assert!(session.set_system_theme(Theme::Dark));
    assert_eq!(session.engine.render_now().theme, Theme::Dark);

    session.shutdown().await;
    env.maintenance.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn in_app_update_download_cancel_tamper_error_and_install_controls_match_command_api() {
    use zedone_adapters::updates::{
        InstallOutcome, PreparedInstall, UpdateDownloader, UpdateInstaller,
    };
    use zedone_core::updates::{
        UpdateChannel, UpdateCommand, UpdateDownloadStatus, UpdateFailure, UpdateRelease,
        UpdateTarget,
    };
    use zedone_storage::updates::{UpdateBuild, UpdateFeed, VerifiedDownload};

    let target = UpdateTarget::current_platform().unwrap_or(UpdateTarget::WindowsX64);
    let pkg_name = target.package_filename(UpdateChannel::Stable, "0.3.0.0");
    let build = UpdateBuild {
        version: "0.2.0.0".into(),
        channel: "stable".into(),
        target: Some(target),
        update_public_key: Some([9u8; 32]),
        android_certificate_sha256: target.is_android().then(|| "a".repeat(64)),
    };

    struct StaticSource(UpdateRelease);
    impl zedone_adapters::updates::UpdateSource for StaticSource {
        fn fetch(
            &self,
            _: Option<String>,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = zedone_adapters::updates::FeedResult> + Send + '_>,
        > {
            let release = self.0.clone();
            Box::pin(async move {
                Ok(UpdateFeed {
                    stable: Some(release),
                    nightly: None,
                    etag: None,
                    unchanged: false,
                })
            })
        }
    }
    struct IdleDownloader;
    impl UpdateDownloader for IdleDownloader {
        fn fetch_bytes(
            &self,
            _: String,
            _: usize,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Vec<u8>, UpdateFailure>> + Send + '_>,
        > {
            Box::pin(async { std::future::pending().await })
        }
        fn download_to_file(
            &self,
            _: String,
            _: std::path::PathBuf,
            _: u64,
            _: tokio::sync::watch::Receiver<u64>,
            _: u64,
            _: std::sync::Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = zedone_adapters::updates::DownloadResult>
                    + Send
                    + '_,
            >,
        > {
            Box::pin(async { std::future::pending().await })
        }
    }
    struct NoopInstaller;
    impl UpdateInstaller for NoopInstaller {
        fn install(
            &self,
            _: PreparedInstall,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = InstallOutcome> + Send + '_>>
        {
            Box::pin(async { InstallOutcome::Started })
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("zedone.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let access = std::sync::Arc::new(zedone_storage::access::PendingAccess::generate().unwrap());
    let subject = access.subject().to_owned();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let a = access.clone();
    storage
        .transact(move |ctx| ctx.bootstrap_access(&a))
        .await
        .unwrap();
    let release = UpdateRelease {
        version: "0.3.0.0".into(),
        channel: UpdateChannel::Stable,
        url: "https://github.com/Zeyafix/zedone/releases/tag/v0.3.0".into(),
        manifest_url: Some(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.json"
                .into(),
        ),
        signature_url: Some(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.sig".into(),
        ),
        package_url: Some(format!(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/{pkg_name}"
        )),
        package_name: Some(pkg_name.clone()),
        package_bytes: Some(2 * 1024 * 1024),
    };
    let service = zedone_adapters::Service::new(storage.clone()).with_update_runtime(
        build.clone(),
        std::sync::Arc::new(StaticSource(release)),
        std::sync::Arc::new(IdleDownloader),
        std::sync::Arc::new(NoopInstaller),
        Some(dir.path().join("updates-staging")),
    );
    let maintenance = zedone_adapters::maintenance::Maintenance::open(
        db_path.clone(),
        Some(service.clone()),
        None,
    )
    .await
    .unwrap();
    let installation = maintenance.installation_identity().unwrap();
    let store =
        zedone_storage::client_state::ClientStateStore::open_for_database(&db_path).unwrap();
    let scope = zedone_storage::client_state::ClientScope {
        installation,
        channel: "stable".into(),
        subject: subject.clone(),
    };
    let client = zedone_adapters::CommandClient::new(Some(service), Some(maintenance.clone()));
    let bridge = std::sync::Arc::new(TestBridge::configured(
        subject,
        key.clone(),
        scope,
        store.clone(),
    ));

    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if let CommandResponse::Ok(r) = client
                .execute(fixed_cmd_id(98), UpdateCommand::Inspect {}, &key)
                .await
                && r.result.status == zedone_core::updates::UpdateStatus::Available
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let mut session = NativeSession::new("ZeDone", client.clone(), Some(store));
    session.refresh(bridge.as_ref()).await.unwrap();
    let click = |session: &mut NativeSession, label: &str| {
        let frame = session.engine.render_now();
        frame
            .semantics
            .iter()
            .find(|n| n.role == SemanticRole::Button && n.label.starts_with(label))
            .unwrap_or_else(|| panic!("missing button {label}"))
            .action
            .clone()
    };

    for label in ["Настройки", "Обновления"] {
        let action = click(&mut session, label);
        session.apply_action(action, bridge.as_ref()).await.unwrap();
    }
    let frame = session.engine.render_now();
    assert!(
        frame
            .semantics
            .iter()
            .any(|n| n.label == "Скачать обновление 0.3.0.0")
    );
    assert!(
        frame
            .semantics
            .iter()
            .any(|n| n.label == "Открыть выпуск 0.3.0.0")
    );

    let dl_action = click(&mut session, "Скачать обновление 0.3.0.0");
    session
        .apply_action(dl_action, bridge.as_ref())
        .await
        .unwrap();
    let dl_frame = session.engine.render_now();
    assert!(
        dl_frame
            .semantics
            .iter()
            .any(|n| n.label == "Отменить загрузку")
    );

    let cancel_action = click(&mut session, "Отменить загрузку");
    session
        .apply_action(cancel_action, bridge.as_ref())
        .await
        .unwrap();
    assert!(
        session
            .engine
            .render_now()
            .semantics
            .iter()
            .any(|n| n.label == "Скачать обновление 0.3.0.0")
    );

    let redl_action = click(&mut session, "Скачать обновление 0.3.0.0");
    session
        .apply_action(redl_action, bridge.as_ref())
        .await
        .unwrap();
    let active_job = storage.update_download_active_job().await.unwrap().unwrap();
    storage
        .update_download_finish(active_job, Err(UpdateFailure::UntrustedSignature))
        .await
        .unwrap();
    let inspect_action = click(&mut session, "Обновить сведения");
    session
        .apply_action(inspect_action, bridge.as_ref())
        .await
        .unwrap();
    let err_frame = session.engine.render_now();
    assert!(
        err_frame
            .semantics
            .iter()
            .any(|n| n.label.contains("Подпись обновления не прошла проверку"))
    );
    assert!(
        err_frame
            .semantics
            .iter()
            .any(|n| n.label == "Открыть выпуск 0.3.0.0")
    );

    let reset_action = click(&mut session, "Сбросить ошибку");
    session
        .apply_action(reset_action, bridge.as_ref())
        .await
        .unwrap();
    let start_good = click(&mut session, "Скачать обновление 0.3.0.0");
    session
        .apply_action(start_good, bridge.as_ref())
        .await
        .unwrap();
    let good_job = storage.update_download_active_job().await.unwrap().unwrap();
    storage
        .update_download_finish(
            good_job,
            Ok(VerifiedDownload {
                version: "0.3.0.0".into(),
                channel: UpdateChannel::Stable,
                target,
                bytes: 2 * 1024 * 1024,
                sha256: "b".repeat(64),
                certificate_sha256: target.is_android().then(|| "a".repeat(64)),
                staged_file: pkg_name,
            }),
        )
        .await
        .unwrap();
    let refresh_ready = click(&mut session, "Обновить сведения");
    session
        .apply_action(refresh_ready, bridge.as_ref())
        .await
        .unwrap();
    let ready_frame = session.engine.render_now();
    assert!(
        ready_frame
            .semantics
            .iter()
            .any(|n| n.label == "Установить обновление 0.3.0.0")
    );
    assert!(
        ready_frame
            .semantics
            .iter()
            .any(|n| n.label == "Удалить загруженное обновление")
    );

    let CommandResponse::Ok(api_view) = client
        .execute(fixed_cmd_id(99), UpdateCommand::Inspect {}, &key)
        .await
    else {
        panic!("inspect api");
    };
    assert_eq!(api_view.result.download.status, UpdateDownloadStatus::Ready);

    session.shutdown().await;
    maintenance.shutdown().await.unwrap();
}
