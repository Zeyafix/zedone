#![forbid(unsafe_code)]

mod connections;
pub mod draw;
pub mod layout;
pub mod markdown;
pub mod qr_decode;
pub mod qr_scanner;
pub mod session;
pub mod state;
pub mod style;
mod views;
pub mod wire;

pub use draw::{
    DrawCommand, EditorOverlay, Frame, FrameTelemetry, QrOverlay, Rect, SemanticNode, SemanticRole,
    UiAction,
};
pub use layout::{EditorState, HostViewState, UiEngine};
pub use markdown::{InlineSpan, MarkdownBlock, MarkdownDoc, parse_markdown, safe_http_url};
pub use qr_scanner::{QrDriverEffect, QrPermission, QrPhase, QrScannerMachine, QrScannerState};
pub use session::{
    ActionTelemetry, DialogOutcome, HostBridge, HostCredential, HostSessionState, NativeSession,
    error_label, random_command_id,
};
pub use state::{
    ActiveScreen, CardItem, ColumnItem, ConfirmKind, ConfirmModal, HistoryModal, MoveKind,
    MoveModal, PromptKind, PromptModal, SearchState, ServerCardComparison, SpaceSummary, TagItem,
    TagsViewState, TrashViewState,
};
pub use style::{
    Color, Palette, TextRole, Theme, clamp_font_scale, font_scale_label, next_font_scale,
};
pub use wire::encode_frame;

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use zedone_adapters::{CommandClient, Service, maintenance::Maintenance};
    use zedone_core::{
        backup_catalog::BackupFolder,
        cards::CreateCard,
        columns::CreateColumn,
        error::{CommandError, ErrorCode},
        spaces::CreateSpace,
        wire::CommandResponse,
    };
    use zedone_storage::{
        Storage,
        access::PendingAccess,
        client_state::{ClientScope, ClientStateStore},
    };

    use super::*;

    struct MockBridge {
        state: Mutex<HostSessionState>,
        store: Option<ClientStateStore>,
        backup_outcome: Mutex<DialogOutcome<BackupFolder>>,
        open_outcome: Mutex<DialogOutcome<Vec<u8>>>,
        save_outcome: Mutex<DialogOutcome<String>>,
        saved_bytes: Mutex<Option<Vec<u8>>>,
        hide_count: AtomicUsize,
    }

    impl HostBridge for MockBridge {
        fn session_state(&self) -> HostSessionState {
            self.state.lock().expect("lock").clone()
        }

        fn client_state_store(&self) -> Option<ClientStateStore> {
            self.store.clone()
        }

        fn bootstrap_local_access(&self) -> Result<HostCredential, CommandError> {
            Err(CommandError {
                code: ErrorCode::Unavailable,
            })
        }

        fn select_backup_folder(&self, _key: &str) -> DialogOutcome<BackupFolder> {
            self.backup_outcome.lock().expect("lock").clone()
        }

        fn open_archive_file(&self) -> DialogOutcome<Vec<u8>> {
            self.open_outcome.lock().expect("lock").clone()
        }

        fn save_archive_file(&self, _suggested_name: &str, bytes: &[u8]) -> DialogOutcome<String> {
            *self.saved_bytes.lock().expect("lock") = Some(bytes.to_vec());
            self.save_outcome.lock().expect("lock").clone()
        }

        fn request_hide_window(&self) {
            self.hide_count.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn virtualized_board_and_idle_redraws_stay_bounded() {
        let mut engine = UiEngine::new("ZeDone");
        engine.set_viewport(1280.0, 800.0);
        engine.set_spaces(
            vec![SpaceSummary::simple("s1", "k1")],
            Some("s1".to_owned()),
        );
        let mut columns = Vec::new();
        let mut cards = std::collections::HashMap::new();
        for c in 0..10 {
            let col_id = format!("col-{c}");
            let mut ids = Vec::new();
            for i in 0..100 {
                let id = format!("card-{c}-{i}");
                ids.push(id.clone());
                cards.insert(
                    id.clone(),
                    CardItem::new(
                        id,
                        col_id.clone(),
                        format!("Карточка {i}"),
                        "Описание".to_owned(),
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
        let frame = engine.render_if_dirty().expect("initial dirty frame");
        assert!(frame.telemetry.visible_columns <= 5);
        assert!(frame.telemetry.offscreen_columns_skipped >= 5);
        assert!(frame.telemetry.visible_cards < 40);
        assert!(frame.telemetry.offscreen_cards_skipped > 950);
        assert!(engine.render_if_dirty().is_none());
        assert_eq!(engine.idle_skips(), 1);
        assert!(engine.move_focus(true));
        assert!(engine.render_if_dirty().is_some());
    }

    #[tokio::test]
    async fn session_handles_dialogs_cancel_error_denial_and_reconnect() {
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
        let service = Service::new(storage);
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

        let space = "1".repeat(32);
        let col1 = "2".repeat(32);
        let col2 = "3".repeat(32);
        let card = "4".repeat(32);
        assert!(matches!(
            client
                .execute(
                    [1; 16],
                    CreateSpace {
                        space: space.clone(),
                        name: "Desktop".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            client
                .execute(
                    [2; 16],
                    CreateColumn {
                        space: space.clone(),
                        column: col1.clone(),
                        name: "Inbox".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            client
                .execute(
                    [3; 16],
                    CreateColumn {
                        space: space.clone(),
                        column: col2.clone(),
                        name: "Done".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            client
                .execute(
                    [4; 16],
                    CreateCard {
                        space: space.clone(),
                        column: col1.clone(),
                        card: card.clone(),
                        title: "Card A".to_owned(),
                        description: "Line 1\nLine 2".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));

        let bridge = Arc::new(MockBridge {
            state: Mutex::new(HostSessionState::Configured {
                credential: HostCredential {
                    subject,
                    key: key.clone(),
                },
                scope: Some(scope),
            }),
            store: Some(store.clone()),
            backup_outcome: Mutex::new(DialogOutcome::Cancelled),
            open_outcome: Mutex::new(DialogOutcome::Cancelled),
            save_outcome: Mutex::new(DialogOutcome::Selected("C:\\export.zedspace".to_owned())),
            saved_bytes: Mutex::new(None),
            hide_count: AtomicUsize::new(0),
        });

        let mut session = NativeSession::new("ZeDone", client, Some(store));
        session.refresh(bridge.as_ref()).await.expect("refresh");
        assert_eq!(session.engine.columns.len(), 2);
        assert_eq!(session.engine.cards.len(), 1);

        assert!(
            session
                .apply_action(UiAction::SelectBackupFolder, bridge.as_ref())
                .await
                .expect("cancel backup dialog")
        );
        assert!(session.engine.backup_folder_label.is_none());

        *bridge.backup_outcome.lock().expect("lock") = DialogOutcome::Unavailable;
        assert!(
            session
                .apply_action(UiAction::SelectBackupFolder, bridge.as_ref())
                .await
                .is_err()
        );

        *bridge.backup_outcome.lock().expect("lock") = DialogOutcome::Selected(BackupFolder {
            id: "f1".to_owned(),
            label: "D:\\Backups".to_owned(),
            writable: true,
        });
        assert!(
            session
                .apply_action(UiAction::SelectBackupFolder, bridge.as_ref())
                .await
                .expect("selected backup folder")
        );
        assert_eq!(
            session.engine.backup_folder_label.as_deref(),
            Some("D:\\Backups")
        );

        assert!(
            session
                .apply_action(UiAction::ExportArchive, bridge.as_ref())
                .await
                .expect("export")
        );
        let exported = bridge
            .saved_bytes
            .lock()
            .expect("lock")
            .clone()
            .expect("archive bytes");
        assert!(!exported.is_empty());

        *bridge.open_outcome.lock().expect("lock") = DialogOutcome::Selected(b"not-valid".to_vec());
        assert!(
            session
                .apply_action(UiAction::ImportArchive, bridge.as_ref())
                .await
                .is_err()
        );
        assert_eq!(session.engine.spaces.len(), 1);

        *bridge.open_outcome.lock().expect("lock") = DialogOutcome::Selected(exported);
        assert!(
            session
                .apply_action(UiAction::ImportArchive, bridge.as_ref())
                .await
                .expect("import valid archive")
        );
        assert_eq!(session.engine.spaces.len(), 2);

        session.override_key_for_test("0".repeat(64));
        assert_eq!(
            session
                .reload_spaces_and_board()
                .await
                .expect_err("denied")
                .code,
            ErrorCode::AccessDenied
        );
        session.refresh(bridge.as_ref()).await.expect("reconnected");
        assert_eq!(session.engine.spaces.len(), 2);

        assert!(
            session
                .apply_action(UiAction::HideWindow, bridge.as_ref())
                .await
                .expect("hide")
        );
        assert_eq!(bridge.hide_count.load(Ordering::SeqCst), 1);

        session.shutdown().await;
        maintenance.shutdown().await.expect("shutdown");
    }
}
