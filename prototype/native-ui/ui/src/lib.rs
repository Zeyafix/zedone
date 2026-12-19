#![forbid(unsafe_code)]

pub mod draw;
pub mod layout;
pub mod session;
pub mod style;

pub use draw::{
    DrawCommand, EditorOverlay, Frame, FrameTelemetry, Rect, SemanticNode, SemanticRole, UiAction,
};
pub use layout::{CardItem, ColumnItem, EditorState, UiEngine};
pub use session::{ActionTelemetry, PrototypeSession, WorkloadKind};
pub use style::{Color, Palette, TextRole, Theme};

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn virtualized_board_scroll_move_edit_undo_redo_theme_and_background_resume() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = PrototypeSession::open_or_seed(dir.path(), WorkloadKind::Small, None)
            .await
            .unwrap();
        session.engine.set_viewport(1280.0, 800.0);
        let first = session.render_if_dirty().unwrap();
        assert_eq!(first.theme, Theme::Light);
        assert_eq!(first.telemetry.total_columns, 10);
        assert!(first.telemetry.visible_columns <= 5);
        assert!(first.telemetry.visible_cards <= first.telemetry.total_cards);
        assert!(session.render_if_dirty().is_none());
        assert_eq!(session.engine.idle_skips(), 1);

        assert!(session.apply_action(UiAction::ToggleTheme).await.unwrap());
        let dark = session.render_if_dirty().unwrap();
        assert_eq!(dark.theme, Theme::Dark);
        assert_ne!(dark.palette.canvas, first.palette.canvas);

        assert!(
            session
                .apply_action(UiAction::ScrollHorizontal { delta: 400.0 })
                .await
                .unwrap()
        );
        let scrolled = session.render_if_dirty().unwrap();
        assert!(session.engine.board_scroll_x > 0.0);
        assert!(scrolled.telemetry.visible_columns > 0);
        session.engine.set_scroll_positions(0.0, 0, 0.0);
        let _ = session.render_if_dirty();

        let col0 = session.engine.columns[0].id.clone();
        let col1 = session.engine.columns[1].id.clone();
        let card_id = session.engine.columns[0].card_ids[0].clone();
        let original_title = session.engine.cards[&card_id].title.clone();

        session
            .apply_action(UiAction::MoveCard {
                card_id: card_id.clone(),
                target_column: col1.clone(),
            })
            .await
            .unwrap();
        assert_eq!(session.engine.cards[&card_id].column_id, col1);
        assert_eq!(session.engine.columns[1].card_ids[0], card_id);

        session
            .apply_action(UiAction::MoveCard {
                card_id: card_id.clone(),
                target_column: col0.clone(),
            })
            .await
            .unwrap();
        assert_eq!(session.engine.cards[&card_id].column_id, col0);
        assert_eq!(session.engine.columns[0].card_ids[0], card_id);

        session
            .apply_action(UiAction::OpenCard {
                card_id: card_id.clone(),
            })
            .await
            .unwrap();
        let open_frame = session.render_if_dirty().unwrap();
        let overlay = open_frame.editor.unwrap();
        assert_eq!(overlay.title, original_title);
        assert!(!overlay.can_undo);
        assert!(!overlay.can_redo);

        let rev_before_typing = overlay.text_sync_revision;
        assert!(session.update_editor_title("Кириллица 🚀 тест".to_owned()));
        assert!(session.update_editor_description("Строка 1\nСтрока 2 😀".to_owned()));
        let typed = session.render_if_dirty().unwrap().editor.unwrap();
        assert_eq!(typed.text_sync_revision, rev_before_typing);
        assert!(typed.can_undo);

        assert!(session.apply_action(UiAction::EditorUndo).await.unwrap());
        let undone = session.render_if_dirty().unwrap().editor.unwrap();
        assert!(undone.text_sync_revision > rev_before_typing);
        assert!(undone.can_redo);

        assert!(session.apply_action(UiAction::EditorRedo).await.unwrap());
        let redone = session.render_if_dirty().unwrap().editor.unwrap();
        assert_eq!(redone.description, "Строка 1\nСтрока 2 😀");

        session.persist_on_background();
        session.engine.editor = None;
        assert!(session.resume_from_background().await.unwrap());
        let resumed = session.render_if_dirty().unwrap().editor.unwrap();
        assert_eq!(resumed.title, "Кириллица 🚀 тест");
        assert_eq!(resumed.description, "Строка 1\nСтрока 2 😀");

        session.apply_action(UiAction::CancelEditor).await.unwrap();
        assert!(session.engine.editor.is_none());
        session
            .apply_action(UiAction::OpenCard {
                card_id: card_id.clone(),
            })
            .await
            .unwrap();
        let reopened = session.render_if_dirty().unwrap().editor.unwrap();
        assert_eq!(reopened.title, original_title);

        assert!(session.update_editor_title("Сохранено ✨".to_owned()));
        session.apply_action(UiAction::SaveEditor).await.unwrap();
        assert_eq!(session.engine.cards[&card_id].title, "Сохранено ✨");

        session.shutdown().await.unwrap();
    }

    #[test]
    fn thousand_card_board_virtualizes_visible_items_and_skips_idle_redraws() {
        let mut engine = UiEngine::new();
        engine.set_viewport(1280.0, 800.0);
        let mut columns = Vec::new();
        let mut cards = std::collections::HashMap::new();
        for c in 0..10 {
            let col_id = format!("{:032x}", c + 1);
            let mut card_ids = Vec::with_capacity(100);
            for i in 0..100 {
                let id = format!("{:032x}", c * 100 + i + 100);
                card_ids.push(id.clone());
                cards.insert(
                    id.clone(),
                    CardItem::new(
                        id,
                        col_id.clone(),
                        format!("Карточка {:04}", c * 100 + i),
                        "Длинное описание\n".repeat(200),
                        zedone_core::replay::StateVersion([1; 32]),
                    ),
                );
            }
            columns.push(ColumnItem {
                id: col_id,
                name: format!("Колонка {}", c + 1),
                card_ids,
            });
        }
        engine.set_board("k1".to_owned(), columns, cards);
        let frame = engine.render_if_dirty().unwrap();
        assert_eq!(frame.telemetry.total_columns, 10);
        assert_eq!(frame.telemetry.total_cards, 1000);
        assert!(frame.telemetry.visible_columns <= 5);
        assert!(frame.telemetry.visible_cards <= 40);
        assert!(engine.render_if_dirty().is_none());
        assert_eq!(engine.idle_skips(), 1);

        assert!(engine.scroll_column(0, 2400.0));
        let scrolled = engine.render_if_dirty().unwrap();
        assert!(scrolled.telemetry.visible_cards <= 40);
        assert!(engine.move_focus(true));
        assert!(engine.focused_node_id.is_some());
    }
}
