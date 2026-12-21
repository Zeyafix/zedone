use zedone_core::{cleanup::TrashSelection, spaces::SpaceState, tags::TagState};

use crate::{
    draw::{DrawCommand, EditorOverlay, QrOverlay, Rect, SemanticNode, SemanticRole, UiAction},
    layout::{BOARD_PADDING, BUTTON_HEIGHT, EditorState, UiEngine, alloc_id, draw_button},
    markdown::{MarkdownBlock, parse_markdown},
    qr_scanner::QrScannerState,
    state::{
        ConfirmModal, HistoryModal, MoveKind, MoveModal, PromptModal, SearchState, TagsViewState,
        TrashViewState,
    },
    style::{Palette, TextRole},
};

pub(crate) struct RenderCtx<'a> {
    pub palette: Palette,
    pub commands: &'a mut Vec<DrawCommand>,
    pub semantics: &'a mut Vec<SemanticNode>,
    pub next_id: &'a mut u32,
    pub focused_node_id: Option<u32>,
    pub interactive: bool,
    pub font_scale: f32,
}

impl<'a> RenderCtx<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn button(
        &mut self,
        parent_id: u32,
        rect: Rect,
        caption: &str,
        a11y_label: String,
        primary: bool,
        highlighted: bool,
        action: UiAction,
    ) -> u32 {
        let id = alloc_id(self.next_id);
        let focused = self.interactive && self.focused_node_id == Some(id);
        draw_button(
            self.commands,
            rect,
            caption,
            self.palette,
            primary,
            highlighted,
            focused,
        );
        if self.interactive {
            self.semantics.push(SemanticNode {
                id,
                parent_id,
                role: SemanticRole::Button,
                label: a11y_label,
                value: String::new(),
                rect,
                focusable: true,
                focused,
                action,
            });
        }
        id
    }

    #[allow(clippy::too_many_arguments)]
    pub fn modal_shell(
        &mut self,
        root_id: u32,
        vw: f32,
        vh: f32,
        max_w: f32,
        max_h: f32,
        danger_border: bool,
        dialog_label: &str,
        dialog_value: String,
    ) -> (Rect, u32) {
        let dialog_w = (vw - 24.0).clamp(280.0_f32.min(max_w), max_w);
        let dialog_h = (vh - 20.0).clamp(220.0_f32.min(max_h), max_h);
        let dialog_x = (vw - dialog_w) * 0.5;
        let dialog_y = (vh - dialog_h) * 0.5;
        let rect = Rect::new(dialog_x, dialog_y, dialog_w, dialog_h);
        self.commands.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, vw, vh),
            color: self.palette.scrim,
            radius: 0.0,
        });
        self.commands.push(DrawCommand::FillRect {
            rect,
            color: self.palette.surface,
            radius: 8.0,
        });
        self.commands.push(DrawCommand::StrokeRect {
            rect,
            color: if danger_border {
                self.palette.danger
            } else {
                self.palette.border
            },
            width: 1.5,
            radius: 8.0,
        });
        let id = alloc_id(self.next_id);
        self.semantics.push(SemanticNode {
            id,
            parent_id: root_id,
            role: SemanticRole::Dialog,
            label: dialog_label.to_owned(),
            value: dialog_value,
            rect,
            focusable: false,
            focused: false,
            action: UiAction::None,
        });
        (rect, id)
    }
}

pub(crate) fn render_spaces_list(
    engine: &UiEngine,
    root_id: u32,
    content_top: f32,
    ctx: &mut RenderCtx<'_>,
) {
    let pad = BOARD_PADDING;
    let width = (engine.viewport_width - pad * 2.0).max(280.0);
    let btn_h = (BUTTON_HEIGHT * ctx.font_scale.min(1.25)).round();
    let mut y = content_top + 12.0;

    let mut x = pad;
    let actions: Vec<(&str, String, f32, bool, bool, UiAction)> = vec![
        (
            "+ Пространство",
            "Создать пространство".to_owned(),
            138.0,
            true,
            false,
            UiAction::OpenCreateSpace,
        ),
        (
            "Поиск",
            "Поиск карточек".to_owned(),
            84.0,
            false,
            false,
            UiAction::OpenSearch,
        ),
        (
            if engine.spaces_show_trash {
                "Активные"
            } else {
                "Корзина"
            },
            if engine.spaces_show_trash {
                "Показать активные пространства".to_owned()
            } else {
                "Корзина пространств".to_owned()
            },
            96.0,
            false,
            engine.spaces_show_trash,
            UiAction::ToggleSpacesTrash,
        ),
    ];
    for (caption, label, w, primary, hl, action) in actions {
        let bw = w.min(width * 0.45);
        if x + bw > pad + width && x > pad {
            x = pad;
            y += btn_h + 6.0;
        }
        ctx.button(
            root_id,
            Rect::new(x, y, bw, btn_h),
            caption,
            label,
            primary,
            hl,
            action,
        );
        x += bw + 8.0;
    }
    y += btn_h + 12.0;

    let visible_spaces: Vec<_> = engine
        .spaces
        .iter()
        .filter(|s| {
            if engine.spaces_show_trash {
                s.state == SpaceState::Trashed
            } else {
                s.state != SpaceState::Trashed
            }
        })
        .collect();

    if visible_spaces.is_empty() {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(pad, y + 12.0, width, 28.0),
            text: if engine.spaces_show_trash {
                "В корзине нет пространств.".to_owned()
            } else {
                "Пространств пока нет. Создайте первое пространство.".to_owned()
            },
            color: ctx.palette.muted,
            role: TextRole::CardBody,
            max_lines: 2,
        });
        return;
    }

    let list_clip = Rect::new(pad, y, width, (engine.viewport_height - y - pad).max(100.0));
    ctx.commands.push(DrawCommand::PushClip(list_clip));
    let row_h = (84.0 * ctx.font_scale.min(1.25)).round();
    let row_gap = 10.0;
    let stride = row_h + row_gap;

    for (idx, space) in visible_spaces.iter().enumerate() {
        let row_y = y + (idx as f32) * stride - engine.spaces_scroll_y;
        if row_y + row_h < list_clip.y || row_y > list_clip.bottom() {
            continue;
        }
        let row_rect = Rect::new(pad, row_y, width, row_h);
        ctx.commands.push(DrawCommand::FillRect {
            rect: row_rect,
            color: ctx.palette.surface,
            radius: 8.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: row_rect,
            color: if space.has_conflict() {
                ctx.palette.danger
            } else {
                ctx.palette.border
            },
            width: 1.0,
            radius: 8.0,
        });
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(row_rect.x + 12.0, row_rect.y + 8.0, width - 24.0, 22.0),
            text: space.name.clone(),
            color: ctx.palette.ink,
            role: TextRole::CardTitle,
            max_lines: 1,
        });
        let subtitle = if space.state == SpaceState::Trashed {
            "В корзине"
        } else if space.has_conflict() {
            "Есть конфликт"
        } else if space.empty {
            "Пустое пространство"
        } else {
            "Активное пространство"
        };
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(row_rect.x + 12.0, row_rect.y + 28.0, width - 24.0, 18.0),
            text: subtitle.to_owned(),
            color: ctx.palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });

        let act_y = row_rect.bottom() - 32.0 - 6.0;
        let mut bx = row_rect.x + 12.0;
        ctx.button(
            root_id,
            Rect::new(bx, act_y, 88.0, 30.0),
            "Открыть",
            format!("Открыть пространство «{}»", space.name),
            true,
            false,
            UiAction::SelectSpace {
                space_id: space.id.clone(),
            },
        );
        bx += 94.0;
        if space.state == SpaceState::Active {
            ctx.button(
                root_id,
                Rect::new(bx, act_y, 114.0, 30.0),
                "Переименовать",
                format!("Переименовать пространство «{}»", space.name),
                false,
                false,
                UiAction::OpenRenameSpace {
                    space_id: space.id.clone(),
                },
            );
            bx += 120.0;
            if bx + 86.0 <= row_rect.right() - 8.0 {
                ctx.button(
                    root_id,
                    Rect::new(bx, act_y, 86.0, 30.0),
                    "В корзину",
                    format!("В корзину: пространство «{}»", space.name),
                    false,
                    false,
                    UiAction::OpenTrashSpace {
                        space_id: space.id.clone(),
                    },
                );
            }
        } else if space.state == SpaceState::Trashed {
            ctx.button(
                root_id,
                Rect::new(bx, act_y, 114.0, 30.0),
                "Восстановить",
                format!("Восстановить пространство «{}»", space.name),
                false,
                false,
                UiAction::RestoreSpace {
                    space_id: space.id.clone(),
                },
            );
        }
    }
    ctx.commands.push(DrawCommand::PopClip);
}

pub(crate) fn render_search_screen(
    engine: &UiEngine,
    search: &SearchState,
    root_id: u32,
    content_top: f32,
    ctx: &mut RenderCtx<'_>,
) -> EditorOverlay {
    let pad = BOARD_PADDING;
    let width = (engine.viewport_width - pad * 2.0).max(280.0);
    let mut y = content_top + 10.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(pad, y, width - 104.0, 24.0),
        text: "Поиск карточек".to_owned(),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    ctx.button(
        root_id,
        Rect::new(pad + width - 96.0, y - 2.0, 96.0, 30.0),
        "Закрыть",
        "Закрыть поиск".to_owned(),
        false,
        false,
        UiAction::CloseSearch,
    );
    y += 34.0;

    let input_rect = Rect::new(pad, y, width, 42.0);
    ctx.commands.push(DrawCommand::FillRect {
        rect: input_rect,
        color: ctx.palette.surface,
        radius: 6.0,
    });
    ctx.commands.push(DrawCommand::StrokeRect {
        rect: input_rect,
        color: ctx.palette.border,
        width: 1.0,
        radius: 6.0,
    });
    let input_node = alloc_id(ctx.next_id);
    ctx.semantics.push(SemanticNode {
        id: input_node,
        parent_id: root_id,
        role: SemanticRole::TextInput,
        label: "Поисковый запрос".to_owned(),
        value: search.query.clone(),
        rect: input_rect,
        focusable: true,
        focused: false,
        action: UiAction::None,
    });
    y += 48.0;

    let mut bx = pad;
    let has_space = engine.active_space_id.is_some();
    if has_space {
        ctx.button(
            root_id,
            Rect::new(bx, y, 128.0, 32.0),
            "В пространстве",
            "Искать в текущем пространстве".to_owned(),
            !search.all_spaces,
            false,
            UiAction::SetSearchScope { all_spaces: false },
        );
        bx += 134.0;
    }
    ctx.button(
        root_id,
        Rect::new(bx, y, 96.0, 32.0),
        "Во всех",
        "Искать во всех пространствах".to_owned(),
        search.all_spaces || !has_space,
        false,
        UiAction::SetSearchScope { all_spaces: true },
    );
    y += 38.0;

    ctx.button(
        root_id,
        Rect::new(pad, y, 100.0, 34.0),
        "Найти",
        "Найти карточки".to_owned(),
        true,
        false,
        UiAction::SubmitSearch,
    );
    ctx.button(
        root_id,
        Rect::new(pad + 108.0, y, 132.0, 34.0),
        "Очистить",
        "Очистить запрос".to_owned(),
        false,
        false,
        UiAction::ClearSearch,
    );
    y += 42.0;

    if let Some(err) = &search.error {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(pad, y, width, 22.0),
            text: err.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 2,
        });
        y += 26.0;
    }

    let total_hits: usize = search
        .results
        .as_ref()
        .map_or(0, |r| r.spaces.iter().map(|s| s.hits.len()).sum());
    let status_text = if search.results.is_some() {
        format!("Найдено карточек: {total_hits}")
    } else {
        "Нажмите «Найти», чтобы получить результаты.".to_owned()
    };
    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(pad, y, width, 20.0),
        text: status_text,
        color: ctx.palette.muted,
        role: TextRole::Caption,
        max_lines: 1,
    });
    y += 24.0;

    if let Some(results) = &search.results {
        let clip = Rect::new(pad, y, width, (engine.viewport_height - y - pad).max(80.0));
        ctx.commands.push(DrawCommand::PushClip(clip));
        let mut cursor_y = y - search.scroll_y;
        for space_group in &results.spaces {
            let space_name = space_group
                .space
                .names
                .first()
                .cloned()
                .unwrap_or_else(|| "Без названия".to_owned());
            if cursor_y + 22.0 >= clip.y && cursor_y <= clip.bottom() {
                ctx.commands.push(DrawCommand::Text {
                    rect: Rect::new(pad, cursor_y, width, 20.0),
                    text: format!("{} ({})", space_name, space_group.hits.len()),
                    color: ctx.palette.accent,
                    role: TextRole::CardTitle,
                    max_lines: 1,
                });
            }
            cursor_y += 24.0;
            for hit in &space_group.hits {
                let card_h = 64.0;
                if cursor_y + card_h >= clip.y && cursor_y <= clip.bottom() {
                    let row = Rect::new(pad, cursor_y, width, card_h);
                    ctx.commands.push(DrawCommand::FillRect {
                        rect: row,
                        color: ctx.palette.surface,
                        radius: 6.0,
                    });
                    ctx.commands.push(DrawCommand::StrokeRect {
                        rect: row,
                        color: ctx.palette.border,
                        width: 1.0,
                        radius: 6.0,
                    });
                    let title = hit
                        .card
                        .titles
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "Без заголовка".to_owned());
                    let completed_suffix = if hit.card.completed.len() == 1 && hit.card.completed[0]
                    {
                        " · Выполнено"
                    } else {
                        ""
                    };
                    ctx.commands.push(DrawCommand::Text {
                        rect: Rect::new(row.x + 10.0, row.y + 8.0, width - 20.0, 20.0),
                        text: format!("{title}{completed_suffix}"),
                        color: ctx.palette.ink,
                        role: TextRole::CardTitle,
                        max_lines: 1,
                    });
                    let desc = hit.card.descriptions.first().cloned().unwrap_or_default();
                    let preview = crate::state::make_preview(&desc, 80);
                    ctx.commands.push(DrawCommand::Text {
                        rect: Rect::new(row.x + 10.0, row.y + 30.0, width - 20.0, 24.0),
                        text: preview,
                        color: ctx.palette.muted,
                        role: TextRole::Caption,
                        max_lines: 1,
                    });
                    let hit_id = alloc_id(ctx.next_id);
                    if ctx.interactive {
                        ctx.semantics.push(SemanticNode {
                            id: hit_id,
                            parent_id: root_id,
                            role: SemanticRole::Card,
                            label: format!("Открыть из поиска: {title}"),
                            value: space_name.clone(),
                            rect: row,
                            focusable: true,
                            focused: ctx.focused_node_id == Some(hit_id),
                            action: UiAction::OpenCard {
                                card_id: hit.card.card.clone(),
                            },
                        });
                    }
                }
                cursor_y += card_h + 8.0;
            }
        }
        ctx.commands.push(DrawCommand::PopClip);
    }

    EditorOverlay {
        card_id: "search".to_owned(),
        title: search.query.clone(),
        description: String::new(),
        title_rect: input_rect,
        description_rect: Rect::new(0.0, 0.0, 1.0, 1.0),
        can_undo: false,
        can_redo: false,
        dirty: false,
        has_secondary: false,
        read_only_preview: false,
        text_sync_revision: search.text_sync_revision,
    }
}

pub(crate) fn render_trash_screen(
    engine: &UiEngine,
    trash: &TrashViewState,
    root_id: u32,
    content_top: f32,
    ctx: &mut RenderCtx<'_>,
) {
    let pad = BOARD_PADDING;
    let width = (engine.viewport_width - pad * 2.0).max(280.0);
    let mut y = content_top + 10.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(pad, y, width - 104.0, 24.0),
        text: "Корзина пространства".to_owned(),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    ctx.button(
        root_id,
        Rect::new(pad + width - 96.0, y - 2.0, 96.0, 30.0),
        "Закрыть",
        "Закрыть корзину".to_owned(),
        false,
        false,
        UiAction::CloseTrash,
    );
    y += 34.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(pad, y, width, 30.0),
        text:
            "Объекты хранятся здесь до ручной очистки. Восстановление возвращает элементы на доску."
                .to_owned(),
        color: ctx.palette.muted,
        role: TextRole::Caption,
        max_lines: 2,
    });
    y += 34.0;

    let has_selection = !trash.selected_columns.is_empty() || !trash.selected_cards.is_empty();
    let has_items = !engine.trashed_columns.is_empty() || !engine.trashed_cards.is_empty();
    let mut bx = pad;
    if has_selection {
        ctx.button(
            root_id,
            Rect::new(bx, y, 148.0, 32.0),
            "Очистить выбранное",
            "Очистить выбранное из корзины".to_owned(),
            false,
            true,
            UiAction::OpenPurgeTrash {
                selection: TrashSelection::Objects {
                    columns: trash.selected_columns.clone(),
                    cards: trash.selected_cards.clone(),
                },
            },
        );
        bx += 154.0;
    }
    if has_items {
        ctx.button(
            root_id,
            Rect::new(bx, y, 152.0, 32.0),
            "Очистить всю корзину",
            "Очистить всю корзину".to_owned(),
            false,
            false,
            UiAction::OpenPurgeTrash {
                selection: TrashSelection::All,
            },
        );
    }
    y += 40.0;

    if !has_items {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(pad, y + 12.0, width, 24.0),
            text: "В корзине нет колонок и карточек.".to_owned(),
            color: ctx.palette.muted,
            role: TextRole::CardBody,
            max_lines: 1,
        });
        return;
    }

    let clip = Rect::new(pad, y, width, (engine.viewport_height - y - pad).max(80.0));
    ctx.commands.push(DrawCommand::PushClip(clip));
    let mut cursor_y = y - trash.scroll_y;

    for col in &engine.trashed_columns {
        let row_h = 66.0;
        if cursor_y + row_h >= clip.y && cursor_y <= clip.bottom() {
            let row = Rect::new(pad, cursor_y, width, row_h);
            ctx.commands.push(DrawCommand::FillRect {
                rect: row,
                color: ctx.palette.surface,
                radius: 6.0,
            });
            ctx.commands.push(DrawCommand::StrokeRect {
                rect: row,
                color: ctx.palette.border,
                width: 1.0,
                radius: 6.0,
            });
            let selected = trash.selected_columns.contains(&col.id);
            ctx.button(
                root_id,
                Rect::new(row.x + 8.0, row.y + 8.0, 36.0, 30.0),
                if selected { "✓" } else { " " },
                format!("Выбрать колонку «{}»", col.name),
                false,
                selected,
                UiAction::ToggleTrashSelectColumn {
                    column_id: col.id.clone(),
                },
            );
            ctx.commands.push(DrawCommand::Text {
                rect: Rect::new(row.x + 52.0, row.y + 10.0, width - 178.0, 22.0),
                text: format!("Колонка: {}", col.name),
                color: ctx.palette.ink,
                role: TextRole::CardTitle,
                max_lines: 1,
            });
            ctx.button(
                root_id,
                Rect::new(row.right() - 122.0, row.y + 16.0, 114.0, 32.0),
                "Восстановить",
                format!("Восстановить колонку «{}»", col.name),
                true,
                false,
                UiAction::RestoreColumn {
                    column_id: col.id.clone(),
                },
            );
        }
        cursor_y += row_h + 8.0;
    }

    for card in &engine.trashed_cards {
        let row_h = 74.0;
        if cursor_y + row_h >= clip.y && cursor_y <= clip.bottom() {
            let row = Rect::new(pad, cursor_y, width, row_h);
            ctx.commands.push(DrawCommand::FillRect {
                rect: row,
                color: ctx.palette.surface,
                radius: 6.0,
            });
            ctx.commands.push(DrawCommand::StrokeRect {
                rect: row,
                color: ctx.palette.border,
                width: 1.0,
                radius: 6.0,
            });
            let selected = trash.selected_cards.contains(&card.id);
            ctx.button(
                root_id,
                Rect::new(row.x + 8.0, row.y + 8.0, 36.0, 30.0),
                if selected { "✓" } else { " " },
                format!("Выбрать карточку «{}»", card.title),
                false,
                selected,
                UiAction::ToggleTrashSelectCard {
                    card_id: card.id.clone(),
                },
            );
            ctx.commands.push(DrawCommand::Text {
                rect: Rect::new(row.x + 52.0, row.y + 8.0, width - 178.0, 20.0),
                text: card.title.clone(),
                color: ctx.palette.ink,
                role: TextRole::CardTitle,
                max_lines: 1,
            });
            ctx.commands.push(DrawCommand::Text {
                rect: Rect::new(row.x + 52.0, row.y + 30.0, width - 178.0, 20.0),
                text: card.preview.clone(),
                color: ctx.palette.muted,
                role: TextRole::Caption,
                max_lines: 1,
            });
            ctx.button(
                root_id,
                Rect::new(row.right() - 122.0, row.y + 20.0, 114.0, 32.0),
                "Восстановить",
                format!("Восстановить карточку «{}»", card.title),
                true,
                false,
                UiAction::RestoreCard {
                    card_id: card.id.clone(),
                    column_id: None,
                },
            );
        }
        cursor_y += row_h + 8.0;
    }

    ctx.commands.push(DrawCommand::PopClip);
}

pub(crate) fn render_tags_screen(
    engine: &UiEngine,
    tags_view: &TagsViewState,
    root_id: u32,
    content_top: f32,
    ctx: &mut RenderCtx<'_>,
) {
    let pad = BOARD_PADDING;
    let width = (engine.viewport_width - pad * 2.0).max(280.0);
    let mut y = content_top + 10.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(pad, y, width - 104.0, 24.0),
        text: "Теги пространства".to_owned(),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    ctx.button(
        root_id,
        Rect::new(pad + width - 96.0, y - 2.0, 96.0, 30.0),
        "Закрыть",
        "Закрыть теги".to_owned(),
        false,
        false,
        UiAction::CloseTags,
    );
    y += 36.0;

    ctx.button(
        root_id,
        Rect::new(pad, y, 132.0, 34.0),
        "+ Создать тег",
        "Создать тег".to_owned(),
        true,
        false,
        UiAction::OpenCreateTag,
    );
    y += 44.0;

    let active_tags: Vec<_> = engine
        .tags
        .iter()
        .filter(|t| t.state != TagState::Deleted)
        .collect();
    if active_tags.is_empty() {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(pad, y + 8.0, width, 24.0),
            text: "Тегов пока нет.".to_owned(),
            color: ctx.palette.muted,
            role: TextRole::CardBody,
            max_lines: 1,
        });
        return;
    }

    let clip = Rect::new(pad, y, width, (engine.viewport_height - y - pad).max(80.0));
    ctx.commands.push(DrawCommand::PushClip(clip));
    let mut cursor_y = y - tags_view.scroll_y;
    for tag in active_tags {
        let row_h = 54.0;
        if cursor_y + row_h >= clip.y && cursor_y <= clip.bottom() {
            let row = Rect::new(pad, cursor_y, width, row_h);
            ctx.commands.push(DrawCommand::FillRect {
                rect: row,
                color: ctx.palette.surface,
                radius: 6.0,
            });
            ctx.commands.push(DrawCommand::StrokeRect {
                rect: row,
                color: ctx.palette.border,
                width: 1.0,
                radius: 6.0,
            });
            ctx.commands.push(DrawCommand::Text {
                rect: Rect::new(row.x + 12.0, row.y + 15.0, (width - 216.0).max(60.0), 22.0),
                text: tag.name.clone(),
                color: ctx.palette.ink,
                role: TextRole::CardTitle,
                max_lines: 1,
            });
            ctx.button(
                root_id,
                Rect::new(row.right() - 196.0, row.y + 11.0, 108.0, 32.0),
                "Изм.",
                format!("Переименовать тег «{}»", tag.name),
                false,
                false,
                UiAction::OpenRenameTag {
                    tag_id: tag.id.clone(),
                },
            );
            ctx.button(
                root_id,
                Rect::new(row.right() - 82.0, row.y + 11.0, 74.0, 32.0),
                "Удалить",
                format!("Удалить тег «{}»", tag.name),
                false,
                false,
                UiAction::OpenDeleteTag {
                    tag_id: tag.id.clone(),
                },
            );
        }
        cursor_y += row_h + 8.0;
    }
    ctx.commands.push(DrawCommand::PopClip);
}

pub(crate) fn render_editor_modal(
    engine: &UiEngine,
    editor: &EditorState,
    root_id: u32,
    ctx: &mut RenderCtx<'_>,
) -> EditorOverlay {
    let (dialog_rect, dialog_id) = ctx.modal_shell(
        root_id,
        engine.viewport_width,
        engine.viewport_height,
        720.0,
        660.0,
        false,
        "Редактор карточки",
        editor.title.clone(),
    );
    let pad = 14.0;
    let inner_w = dialog_rect.width - pad * 2.0;
    let mut y = dialog_rect.y + 12.0;

    let heading_text = if editor.is_dirty() {
        "Редактор · не сохранено"
    } else if editor.preview_mode {
        "Просмотр Markdown"
    } else {
        "Редактор · сохранено"
    };
    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(dialog_rect.x + pad, y, inner_w, 22.0),
        text: heading_text.to_owned(),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    y += 26.0;

    let tool_btn_h = (30.0 * ctx.font_scale.min(1.25)).round();
    let tool_gap = 6.0;
    let top_actions: Vec<(&str, String, f32, bool, bool, UiAction)> = vec![
        (
            if editor.preview_mode {
                "Редактор"
            } else {
                "Просмотр"
            },
            if editor.preview_mode {
                "Вернуться к редактированию".to_owned()
            } else {
                "Просмотр Markdown".to_owned()
            },
            82.0,
            false,
            editor.preview_mode,
            UiAction::ToggleEditorPreview,
        ),
        (
            if editor.completed {
                "✓ Готово"
            } else {
                "☐ Готово"
            },
            "Переключить выполнение карточки".to_owned(),
            82.0,
            false,
            editor.completed,
            UiAction::ToggleCardCompleted {
                card_id: editor.card_id.clone(),
            },
        ),
        (
            "История",
            "История карточки".to_owned(),
            74.0,
            false,
            false,
            UiAction::OpenCardHistory {
                card_id: editor.card_id.clone(),
            },
        ),
        (
            "Копировать",
            "Копировать текст карточки".to_owned(),
            106.0,
            false,
            false,
            UiAction::CopyEditorText,
        ),
    ];
    let t_count = top_actions.len();
    let avail_w = (inner_w - tool_gap * (t_count.saturating_sub(1) as f32)).max(120.0);
    let total_weight: f32 = top_actions.iter().map(|(_, _, w, _, _, _)| *w).sum();
    let mut bx = dialog_rect.x + pad;
    for (idx, (cap, lbl, weight, prim, hl, act)) in top_actions.into_iter().enumerate() {
        let bw = if idx + 1 == t_count {
            (dialog_rect.x + pad + inner_w - bx).max(48.0)
        } else {
            (avail_w * (weight / total_weight)).floor().max(48.0)
        };
        ctx.button(
            dialog_id,
            Rect::new(bx, y, bw, tool_btn_h),
            cap,
            lbl,
            prim,
            hl,
            act,
        );
        bx += bw + tool_gap;
    }
    y += tool_btn_h + 8.0;

    let active_tags: Vec<_> = engine
        .tags
        .iter()
        .filter(|t| t.state == TagState::Active)
        .collect();
    if !active_tags.is_empty() && dialog_rect.height >= 360.0 {
        let mut tx = dialog_rect.x + pad;
        for tag in active_tags.iter().take(6) {
            let assigned = editor.tags.contains(&tag.id);
            let chip_text = if assigned {
                format!("✓ {}", tag.name)
            } else {
                format!("+ {}", tag.name)
            };
            let cw = ((chip_text.chars().count() as f32) * 7.8 + 18.0).clamp(56.0, 148.0);
            if tx + cw > dialog_rect.right() - pad {
                break;
            }
            ctx.button(
                dialog_id,
                Rect::new(tx, y, cw, 26.0),
                &chip_text,
                format!("Тег «{}»", tag.name),
                false,
                assigned,
                UiAction::ToggleCardTag {
                    card_id: editor.card_id.clone(),
                    tag_id: tag.id.clone(),
                },
            );
            tx += cw + 6.0;
        }
        y += 32.0;
    }

    if editor.discard_warning {
        let bar = Rect::new(dialog_rect.x + pad, y, inner_w, 60.0);
        ctx.commands.push(DrawCommand::FillRect {
            rect: bar,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: bar,
            color: ctx.palette.danger,
            width: 1.0,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(bar.x + 8.0, bar.y + 4.0, bar.width - 16.0, 18.0),
            text: "Есть несохранённые изменения. Закрыть редактор?".to_owned(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 1,
        });
        let bw = ((bar.width - 28.0) / 3.0).floor();
        ctx.button(
            dialog_id,
            Rect::new(bar.x + 8.0, bar.y + 26.0, bw, 28.0),
            "Остаться",
            "Остаться в редакторе".to_owned(),
            true,
            false,
            UiAction::StayInEditor,
        );
        ctx.button(
            dialog_id,
            Rect::new(bar.x + 14.0 + bw, bar.y + 26.0, bw, 28.0),
            "Черновик",
            "Сохранить черновик и закрыть".to_owned(),
            false,
            false,
            UiAction::KeepDraftAndCloseEditor,
        );
        ctx.button(
            dialog_id,
            Rect::new(bar.x + 20.0 + bw * 2.0, bar.y + 26.0, bw, 28.0),
            "Отбросить",
            "Отбросить изменения".to_owned(),
            false,
            false,
            UiAction::ConfirmDiscardEditor,
        );
        y += 66.0;
    } else if let Some(comp) = &editor.server_comparison {
        let bar = Rect::new(dialog_rect.x + pad, y, inner_w, 64.0);
        ctx.commands.push(DrawCommand::FillRect {
            rect: bar,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: bar,
            color: ctx.palette.danger,
            width: 1.0,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(bar.x + 8.0, bar.y + 4.0, bar.width - 16.0, 20.0),
            text: format!("Карточка изменилась: «{}»", comp.title),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 1,
        });
        let bw = ((bar.width - 22.0) / 2.0).floor();
        ctx.button(
            dialog_id,
            Rect::new(bar.x + 8.0, bar.y + 28.0, bw, 28.0),
            "Принять сохранённую",
            "Принять сохранённую версию".to_owned(),
            false,
            false,
            UiAction::AcceptServerVersion,
        );
        ctx.button(
            dialog_id,
            Rect::new(bar.x + 14.0 + bw, bar.y + 28.0, bw, 28.0),
            "Применить черновик",
            "Применить черновик поверх сохранённой".to_owned(),
            true,
            false,
            UiAction::ApplyDraftToServer,
        );
        y += 70.0;
    } else if let Some(err) = editor.error.as_ref().or(editor.link_error.as_ref()) {
        let bar_h = 34.0;
        let has_retry = editor.error.is_some();
        let text_w = if has_retry { inner_w - 94.0 } else { inner_w };
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(dialog_rect.x + pad, y + 6.0, text_w, 24.0),
            text: err.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 2,
        });
        if has_retry {
            ctx.button(
                dialog_id,
                Rect::new(dialog_rect.right() - pad - 88.0, y + 2.0, 88.0, 28.0),
                "Повторить",
                "Повторить сохранение".to_owned(),
                false,
                false,
                UiAction::RetryEditorCommand,
            );
        }
        y += bar_h + 4.0;
    }

    let action_btn_h = if dialog_rect.height < 360.0 {
        36.0
    } else {
        40.0
    };
    let secondary_row_h = if dialog_rect.height >= 360.0 {
        34.0
    } else {
        0.0
    };
    let footer_top = dialog_rect.bottom() - action_btn_h - secondary_row_h - 16.0;

    let (title_rect, description_rect) = if editor.preview_mode {
        let preview_rect = Rect::new(
            dialog_rect.x + pad,
            y,
            inner_w,
            (footer_top - y - 8.0).max(60.0),
        );
        ctx.commands.push(DrawCommand::FillRect {
            rect: preview_rect,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: preview_rect,
            color: ctx.palette.border,
            width: 1.0,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::PushClip(preview_rect));
        let mut py = preview_rect.y + 10.0;
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(preview_rect.x + 12.0, py, preview_rect.width - 24.0, 24.0),
            text: editor.title.clone(),
            color: ctx.palette.ink,
            role: TextRole::DisplayTitle,
            max_lines: 1,
        });
        py += 28.0;

        let doc = parse_markdown(&editor.description);
        for block in &doc.blocks {
            if py > preview_rect.bottom() - 40.0 {
                break;
            }
            let (role, color, bh, lines) = match block {
                MarkdownBlock::Heading { .. } => {
                    (TextRole::ColumnHeading, ctx.palette.ink, 24.0, 1)
                }
                MarkdownBlock::CodeBlock(_) => (TextRole::Caption, ctx.palette.accent, 34.0, 3),
                MarkdownBlock::Quote(_) => (TextRole::CardBody, ctx.palette.muted, 24.0, 2),
                MarkdownBlock::Rule => (TextRole::Caption, ctx.palette.border, 16.0, 1),
                _ => (TextRole::CardBody, ctx.palette.ink, 24.0, 2),
            };
            ctx.commands.push(DrawCommand::Text {
                rect: Rect::new(preview_rect.x + 12.0, py, preview_rect.width - 24.0, bh),
                text: block.plain_text(),
                color,
                role,
                max_lines: lines,
            });
            py += bh + 4.0;
        }

        if !doc.safe_links.is_empty() {
            let mut lx = preview_rect.x + 12.0;
            let ly = (preview_rect.bottom() - 34.0).max(py);
            for (label, url) in doc.safe_links.iter().take(4) {
                let caption = format!("↗ {label}");
                let lw = ((caption.chars().count() as f32) * 7.8 + 18.0).clamp(72.0, 190.0);
                if lx + lw > preview_rect.right() - 12.0 {
                    break;
                }
                ctx.button(
                    dialog_id,
                    Rect::new(lx, ly, lw, 28.0),
                    &caption,
                    format!("Открыть ссылку: {label}"),
                    false,
                    true,
                    UiAction::OpenExternalUrl { url: url.clone() },
                );
                lx += lw + 6.0;
            }
        }
        ctx.commands.push(DrawCommand::PopClip);
        (Rect::new(0.0, 0.0, 1.0, 1.0), Rect::new(0.0, 0.0, 1.0, 1.0))
    } else {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(dialog_rect.x + pad, y, inner_w, 16.0),
            text: "Заголовок".to_owned(),
            color: ctx.palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });
        let t_rect = Rect::new(dialog_rect.x + pad, y + 18.0, inner_w, 40.0);
        ctx.commands.push(DrawCommand::FillRect {
            rect: t_rect,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: t_rect,
            color: ctx.palette.border,
            width: 1.0,
            radius: 6.0,
        });
        let t_id = alloc_id(ctx.next_id);
        ctx.semantics.push(SemanticNode {
            id: t_id,
            parent_id: dialog_id,
            role: SemanticRole::TextInput,
            label: "Заголовок карточки".to_owned(),
            value: editor.title.clone(),
            rect: t_rect,
            focusable: true,
            focused: false,
            action: UiAction::None,
        });

        let d_label_y = t_rect.bottom() + 8.0;
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(dialog_rect.x + pad, d_label_y, inner_w, 16.0),
            text: format!(
                "Описание ({} строк)",
                editor.description.lines().count().max(1)
            ),
            color: ctx.palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });
        let d_top = d_label_y + 18.0;
        let d_h = (footer_top - d_top - 8.0).max(48.0);
        let d_rect = Rect::new(dialog_rect.x + pad, d_top, inner_w, d_h);
        ctx.commands.push(DrawCommand::FillRect {
            rect: d_rect,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: d_rect,
            color: ctx.palette.border,
            width: 1.0,
            radius: 6.0,
        });
        let d_id = alloc_id(ctx.next_id);
        ctx.semantics.push(SemanticNode {
            id: d_id,
            parent_id: dialog_id,
            role: SemanticRole::TextInput,
            label: "Описание карточки".to_owned(),
            value: crate::state::make_preview(&editor.description, 120),
            rect: d_rect,
            focusable: true,
            focused: false,
            action: UiAction::None,
        });
        (t_rect, d_rect)
    };

    if secondary_row_h > 0.0 {
        let row_y = footer_top;
        let half = ((inner_w - 8.0) * 0.5).floor();
        ctx.button(
            dialog_id,
            Rect::new(dialog_rect.x + pad, row_y, half, 30.0),
            "Переместить",
            "Переместить карточку".to_owned(),
            false,
            false,
            UiAction::OpenMoveCard {
                card_id: editor.card_id.clone(),
            },
        );
        ctx.button(
            dialog_id,
            Rect::new(
                dialog_rect.x + pad + half + 8.0,
                row_y,
                inner_w - half - 8.0,
                30.0,
            ),
            "В корзину",
            "Отправить карточку в корзину".to_owned(),
            false,
            false,
            UiAction::OpenTrashCard {
                card_id: editor.card_id.clone(),
            },
        );
    }

    let btn_y = dialog_rect.bottom() - action_btn_h - 10.0;
    let gap = 6.0;
    let avail_w = inner_w - gap * 3.0;
    let undo_w = (avail_w * 0.22).floor();
    let redo_w = (avail_w * 0.22).floor();
    let cancel_w = (avail_w * 0.24).floor();
    let save_w = avail_w - undo_w - redo_w - cancel_w;

    ctx.button(
        dialog_id,
        Rect::new(dialog_rect.x + pad, btn_y, undo_w, action_btn_h),
        "Назад",
        "Назад".to_owned(),
        false,
        !editor.undo_stack.is_empty(),
        UiAction::EditorUndo,
    );
    ctx.button(
        dialog_id,
        Rect::new(
            dialog_rect.x + pad + undo_w + gap,
            btn_y,
            redo_w,
            action_btn_h,
        ),
        "Повтор",
        "Повтор".to_owned(),
        false,
        !editor.redo_stack.is_empty(),
        UiAction::EditorRedo,
    );
    ctx.button(
        dialog_id,
        Rect::new(
            dialog_rect.x + pad + undo_w + redo_w + gap * 2.0,
            btn_y,
            cancel_w,
            action_btn_h,
        ),
        "Отмена",
        "Отмена".to_owned(),
        false,
        false,
        UiAction::CancelEditor,
    );
    ctx.button(
        dialog_id,
        Rect::new(
            dialog_rect.x + pad + undo_w + redo_w + cancel_w + gap * 3.0,
            btn_y,
            save_w,
            action_btn_h,
        ),
        "Сохранить",
        "Сохранить".to_owned(),
        true,
        false,
        UiAction::SaveEditor,
    );

    EditorOverlay {
        card_id: editor.card_id.clone(),
        title: editor.title.clone(),
        description: editor.description.clone(),
        title_rect,
        description_rect,
        can_undo: !editor.undo_stack.is_empty(),
        can_redo: !editor.redo_stack.is_empty(),
        dirty: editor.is_dirty(),
        has_secondary: true,
        read_only_preview: editor.preview_mode,
        text_sync_revision: editor.text_sync_revision,
    }
}

pub(crate) fn render_history_modal(
    engine: &UiEngine,
    history: &HistoryModal,
    root_id: u32,
    ctx: &mut RenderCtx<'_>,
) {
    let (rect, dialog_id) = ctx.modal_shell(
        root_id,
        engine.viewport_width,
        engine.viewport_height,
        660.0,
        580.0,
        false,
        "История карточки",
        history.card_title.clone(),
    );
    let pad = 16.0;
    let inner_w = rect.width - pad * 2.0;
    let mut y = rect.y + 14.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 24.0),
        text: format!("История: {}", history.card_title),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    y += 28.0;

    ctx.button(
        dialog_id,
        Rect::new(rect.x + pad, y, 132.0, 32.0),
        "К карточке",
        "Вернуться к карточке".to_owned(),
        false,
        false,
        UiAction::CloseCardHistory,
    );
    ctx.button(
        dialog_id,
        Rect::new(rect.x + pad + 140.0, y, 152.0, 32.0),
        "Очистить историю",
        "Объём и очистка истории".to_owned(),
        false,
        false,
        UiAction::OpenClearHistory {
            card_id: Some(history.card_id.clone()),
        },
    );
    y += 40.0;

    if let Some(err) = &history.error {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, y, inner_w, 22.0),
            text: err.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 2,
        });
        y += 26.0;
    }

    if history.versions.is_empty() {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, y + 8.0, inner_w, 24.0),
            text: "Сохранённых версий пока нет.".to_owned(),
            color: ctx.palette.muted,
            role: TextRole::CardBody,
            max_lines: 1,
        });
        return;
    }

    let preview_h = 148.0;
    let list_h = (rect.bottom() - preview_h - y - 16.0).max(80.0);
    let list_rect = Rect::new(rect.x + pad, y, inner_w, list_h);
    ctx.commands.push(DrawCommand::PushClip(list_rect));
    let mut ly = list_rect.y - history.scroll_y;
    for ver in &history.versions {
        let item_h = 38.0;
        if ly + item_h >= list_rect.y && ly <= list_rect.bottom() {
            let selected = history.selected_id.as_deref() == Some(ver.id.as_str());
            ctx.button(
                dialog_id,
                Rect::new(list_rect.x, ly, inner_w, item_h),
                &format!("Версия {} · {}", ver.sequence, ver.title),
                format!("Выбрать версию {}: {}", ver.sequence, ver.title),
                false,
                selected,
                UiAction::SelectHistoryVersion {
                    version_id: ver.id.clone(),
                },
            );
        }
        ly += item_h + 6.0;
    }
    if history.next_cursor.is_some() && ly <= list_rect.bottom() {
        ctx.button(
            dialog_id,
            Rect::new(list_rect.x, ly, 168.0, 32.0),
            "Показать ещё",
            "Показать ещё версии".to_owned(),
            false,
            false,
            UiAction::LoadMoreCardHistory,
        );
    }
    ctx.commands.push(DrawCommand::PopClip);

    let selected_ver = history
        .selected_id
        .as_deref()
        .and_then(|id| history.versions.iter().find(|v| v.id == id))
        .or_else(|| history.versions.first());
    if let Some(ver) = selected_ver {
        let py = rect.bottom() - preview_h - 10.0;
        let box_rect = Rect::new(rect.x + pad, py, inner_w, preview_h);
        ctx.commands.push(DrawCommand::FillRect {
            rect: box_rect,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: box_rect,
            color: ctx.palette.border,
            width: 1.0,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(box_rect.x + 10.0, box_rect.y + 8.0, inner_w - 20.0, 20.0),
            text: format!("Версия {} · {}", ver.sequence, ver.title),
            color: ctx.palette.ink,
            role: TextRole::CardTitle,
            max_lines: 1,
        });
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(box_rect.x + 10.0, box_rect.y + 32.0, inner_w - 20.0, 62.0),
            text: if ver.description.is_empty() {
                "Без описания".to_owned()
            } else {
                ver.description.clone()
            },
            color: ctx.palette.muted,
            role: TextRole::CardBody,
            max_lines: 3,
        });
        if history.mutable {
            ctx.button(
                dialog_id,
                Rect::new(
                    box_rect.x + 10.0,
                    box_rect.bottom() - 42.0,
                    inner_w - 20.0,
                    34.0,
                ),
                "Восстановить эту версию",
                format!("Восстановить версию {}", ver.sequence),
                true,
                false,
                UiAction::RestoreHistoryVersion {
                    version_id: ver.id.clone(),
                },
            );
        }
    }
}

pub(crate) fn render_move_modal(
    engine: &UiEngine,
    modal: &MoveModal,
    root_id: u32,
    ctx: &mut RenderCtx<'_>,
) {
    let heading = match &modal.kind {
        MoveKind::Card { .. } => "Переместить карточку",
        MoveKind::Column { .. } => "Переместить колонку",
    };
    let (rect, dialog_id) = ctx.modal_shell(
        root_id,
        engine.viewport_width,
        engine.viewport_height,
        520.0,
        460.0,
        false,
        heading,
        modal.item_label.clone(),
    );
    let pad = 16.0;
    let inner_w = rect.width - pad * 2.0;
    let mut y = rect.y + 14.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 24.0),
        text: format!("{heading}: {}", modal.item_label),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    y += 30.0;

    if matches!(modal.kind, MoveKind::Card { .. }) {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, y, inner_w, 18.0),
            text: "Колонка назначения".to_owned(),
            color: ctx.palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });
        y += 22.0;
        let mut cx = rect.x + pad;
        for col in &engine.columns {
            if col.state != SpaceState::Active {
                continue;
            }
            let w = ((col.name.chars().count() as f32) * 8.0 + 22.0).clamp(76.0, 160.0);
            if cx + w > rect.right() - pad && cx > rect.x + pad {
                cx = rect.x + pad;
                y += 36.0;
            }
            let selected = modal.target_column_id == col.id;
            ctx.button(
                dialog_id,
                Rect::new(cx, y, w, 30.0),
                &col.name,
                format!("Выбрать колонку «{}»", col.name),
                selected,
                false,
                UiAction::MoveDialogSelectColumn {
                    column_id: col.id.clone(),
                },
            );
            cx += w + 6.0;
        }
        y += 38.0;
    }

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 18.0),
        text: "Позиция".to_owned(),
        color: ctx.palette.muted,
        role: TextRole::Caption,
        max_lines: 1,
    });
    y += 22.0;

    let footer_y = rect.bottom() - 52.0;
    let list_clip = Rect::new(rect.x + pad, y, inner_w, (footer_y - y - 10.0).max(60.0));
    ctx.commands.push(DrawCommand::PushClip(list_clip));
    let mut py = list_clip.y;
    let end_selected = modal.before_id.is_none();
    ctx.button(
        dialog_id,
        Rect::new(list_clip.x, py, inner_w, 32.0),
        "В конец",
        "Поместить в конец".to_owned(),
        end_selected,
        false,
        UiAction::MoveDialogSelectBefore { before: None },
    );
    py += 38.0;

    let neighbors: Vec<(String, String)> = match &modal.kind {
        MoveKind::Column { column_id } => engine
            .columns
            .iter()
            .filter(|c| c.state == SpaceState::Active && &c.id != column_id)
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect(),
        MoveKind::Card { card_id } => engine
            .columns
            .iter()
            .find(|c| c.id == modal.target_column_id)
            .map(|col| {
                col.card_ids
                    .iter()
                    .filter(|id| *id != card_id)
                    .filter_map(|id| {
                        engine
                            .cards
                            .get(id)
                            .map(|c| (c.id.clone(), c.title.clone()))
                    })
                    .take(24)
                    .collect()
            })
            .unwrap_or_default(),
    };
    for (nid, nlabel) in neighbors {
        if py + 32.0 > list_clip.bottom() {
            break;
        }
        let selected = modal.before_id.as_deref() == Some(nid.as_str());
        ctx.button(
            dialog_id,
            Rect::new(list_clip.x, py, inner_w, 32.0),
            &format!("Перед: {nlabel}"),
            format!("Поместить перед «{nlabel}»"),
            selected,
            false,
            UiAction::MoveDialogSelectBefore { before: Some(nid) },
        );
        py += 38.0;
    }
    ctx.commands.push(DrawCommand::PopClip);

    if let Some(err) = &modal.error {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, footer_y - 22.0, inner_w, 20.0),
            text: err.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 1,
        });
    }

    let half = ((inner_w - 8.0) * 0.5).floor();
    ctx.button(
        dialog_id,
        Rect::new(rect.x + pad, footer_y, half, 38.0),
        "Отмена",
        "Отмена перемещения".to_owned(),
        false,
        false,
        UiAction::CancelMoveDialog,
    );
    ctx.button(
        dialog_id,
        Rect::new(
            rect.x + pad + half + 8.0,
            footer_y,
            inner_w - half - 8.0,
            38.0,
        ),
        "Переместить",
        "Подтвердить перемещение".to_owned(),
        true,
        false,
        UiAction::SubmitMoveDialog,
    );
}

pub(crate) fn render_prompt_modal(
    engine: &UiEngine,
    modal: &PromptModal,
    root_id: u32,
    ctx: &mut RenderCtx<'_>,
) -> EditorOverlay {
    let max_h = if modal.has_secondary() { 420.0 } else { 250.0 };
    let (rect, dialog_id) = ctx.modal_shell(
        root_id,
        engine.viewport_width,
        engine.viewport_height,
        520.0,
        max_h,
        false,
        &modal.title,
        modal.primary_value.clone(),
    );
    let pad = 16.0;
    let inner_w = rect.width - pad * 2.0;
    let mut y = rect.y + 14.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 24.0),
        text: modal.title.clone(),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    y += 30.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 18.0),
        text: modal.primary_label.clone(),
        color: ctx.palette.muted,
        role: TextRole::Caption,
        max_lines: 1,
    });
    let primary_rect = Rect::new(rect.x + pad, y + 20.0, inner_w, 42.0);
    ctx.commands.push(DrawCommand::FillRect {
        rect: primary_rect,
        color: ctx.palette.canvas,
        radius: 6.0,
    });
    ctx.commands.push(DrawCommand::StrokeRect {
        rect: primary_rect,
        color: ctx.palette.border,
        width: 1.0,
        radius: 6.0,
    });
    let p_node = alloc_id(ctx.next_id);
    ctx.semantics.push(SemanticNode {
        id: p_node,
        parent_id: dialog_id,
        role: SemanticRole::TextInput,
        label: modal.primary_label.clone(),
        value: modal.primary_value.clone(),
        rect: primary_rect,
        focusable: true,
        focused: false,
        action: UiAction::None,
    });
    y = primary_rect.bottom() + 10.0;

    let footer_y = rect.bottom() - 52.0;
    let secondary_rect = if let Some(sec_label) = &modal.secondary_label {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, y, inner_w, 18.0),
            text: sec_label.clone(),
            color: ctx.palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });
        let s_top = y + 20.0;
        let s_h = (footer_y - s_top - 28.0).max(60.0);
        let s_rect = Rect::new(rect.x + pad, s_top, inner_w, s_h);
        ctx.commands.push(DrawCommand::FillRect {
            rect: s_rect,
            color: ctx.palette.canvas,
            radius: 6.0,
        });
        ctx.commands.push(DrawCommand::StrokeRect {
            rect: s_rect,
            color: ctx.palette.border,
            width: 1.0,
            radius: 6.0,
        });
        let s_node = alloc_id(ctx.next_id);
        ctx.semantics.push(SemanticNode {
            id: s_node,
            parent_id: dialog_id,
            role: SemanticRole::TextInput,
            label: sec_label.clone(),
            value: modal.secondary_value.clone(),
            rect: s_rect,
            focusable: true,
            focused: false,
            action: UiAction::None,
        });
        s_rect
    } else {
        Rect::new(0.0, 0.0, 1.0, 1.0)
    };

    if let Some(err) = &modal.error {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, footer_y - 24.0, inner_w, 20.0),
            text: err.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 1,
        });
    }

    let half = ((inner_w - 8.0) * 0.5).floor();
    ctx.button(
        dialog_id,
        Rect::new(rect.x + pad, footer_y, half, 38.0),
        "Отмена",
        "Отмена действия".to_owned(),
        false,
        false,
        UiAction::CancelPromptDialog,
    );
    ctx.button(
        dialog_id,
        Rect::new(
            rect.x + pad + half + 8.0,
            footer_y,
            inner_w - half - 8.0,
            38.0,
        ),
        &modal.submit_label,
        modal.submit_label.clone(),
        true,
        false,
        UiAction::SubmitPromptDialog,
    );

    EditorOverlay {
        card_id: if matches!(
            modal.kind,
            crate::PromptKind::Connection { secret_input: true }
        ) {
            "pairing-code"
        } else {
            "prompt"
        }
        .to_owned(),
        title: modal.primary_value.clone(),
        description: modal.secondary_value.clone(),
        title_rect: primary_rect,
        description_rect: secondary_rect,
        can_undo: false,
        can_redo: false,
        dirty: false,
        has_secondary: modal.has_secondary(),
        read_only_preview: false,
        text_sync_revision: modal.text_sync_revision,
    }
}

pub(crate) fn render_confirm_modal(
    engine: &UiEngine,
    modal: &ConfirmModal,
    root_id: u32,
    ctx: &mut RenderCtx<'_>,
) {
    let (rect, dialog_id) = ctx.modal_shell(
        root_id,
        engine.viewport_width,
        engine.viewport_height,
        540.0,
        460.0,
        true,
        &modal.title,
        modal.summary.clone(),
    );
    let pad = 16.0;
    let inner_w = rect.width - pad * 2.0;
    let mut y = rect.y + 14.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 24.0),
        text: modal.title.clone(),
        color: ctx.palette.danger,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    y += 28.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 36.0),
        text: modal.summary.clone(),
        color: ctx.palette.ink,
        role: TextRole::CardBody,
        max_lines: 2,
    });
    y += 40.0;

    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(rect.x + pad, y, inner_w, 40.0),
        text: modal.warning.clone(),
        color: ctx.palette.danger,
        role: TextRole::Caption,
        max_lines: 3,
    });
    y += 44.0;

    for line in modal.scope_lines.iter().take(6) {
        if y + 20.0 > rect.bottom() - 108.0 {
            break;
        }
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, y, inner_w, 18.0),
            text: line.clone(),
            color: ctx.palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });
        y += 20.0;
    }

    if let Some(reason) = &modal.blocked_reason {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, rect.bottom() - 104.0, inner_w, 22.0),
            text: reason.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 2,
        });
    } else if modal.requires_checkbox {
        ctx.button(
            dialog_id,
            Rect::new(rect.x + pad, rect.bottom() - 96.0, inner_w, 34.0),
            if modal.checked {
                "✓ Подтверждаю необратимое действие"
            } else {
                "☐ Подтверждаю необратимое действие"
            },
            "Подтверждаю необратимое действие".to_owned(),
            false,
            modal.checked,
            UiAction::ToggleConfirmCheckbox,
        );
    }

    if let Some(err) = &modal.error {
        ctx.commands.push(DrawCommand::Text {
            rect: Rect::new(rect.x + pad, rect.bottom() - 124.0, inner_w, 18.0),
            text: err.clone(),
            color: ctx.palette.danger,
            role: TextRole::Caption,
            max_lines: 1,
        });
    }

    let footer_y = rect.bottom() - 52.0;
    let half = ((inner_w - 8.0) * 0.5).floor();
    ctx.button(
        dialog_id,
        Rect::new(rect.x + pad, footer_y, half, 38.0),
        "Отмена",
        "Отмена подтверждения".to_owned(),
        false,
        false,
        UiAction::CancelConfirmDialog,
    );
    let can_confirm = modal.blocked_reason.is_none() && (!modal.requires_checkbox || modal.checked);
    ctx.button(
        dialog_id,
        Rect::new(
            rect.x + pad + half + 8.0,
            footer_y,
            inner_w - half - 8.0,
            38.0,
        ),
        &modal.confirm_label,
        modal.confirm_label.clone(),
        can_confirm,
        false,
        if can_confirm {
            UiAction::ConfirmDestructiveAction
        } else {
            UiAction::None
        },
    );
}

pub(crate) fn render_qr_overlay(
    engine: &UiEngine,
    qr: &QrScannerState,
    root_id: u32,
    ctx: &mut RenderCtx<'_>,
) -> QrOverlay {
    let (dialog_rect, dialog_id) = ctx.modal_shell(
        root_id,
        engine.viewport_width,
        engine.viewport_height,
        520.0,
        540.0,
        qr.blocked,
        "Сканер QR",
        qr.message.clone(),
    );
    let pad = 16.0;
    let inner_w = dialog_rect.width - pad * 2.0;
    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(dialog_rect.x + pad, dialog_rect.y + 14.0, inner_w, 26.0),
        text: "Сканирование QR".to_owned(),
        color: ctx.palette.ink,
        role: TextRole::ColumnHeading,
        max_lines: 1,
    });
    ctx.commands.push(DrawCommand::Text {
        rect: Rect::new(dialog_rect.x + pad, dialog_rect.y + 46.0, inner_w, 42.0),
        text: qr.message.clone(),
        color: if qr.blocked {
            ctx.palette.danger
        } else {
            ctx.palette.muted
        },
        role: TextRole::CardBody,
        max_lines: 2,
    });
    let cancel_h = 44.0;
    let preview_top = dialog_rect.y + 96.0;
    let preview_h = (dialog_rect.bottom() - cancel_h - 24.0 - preview_top).max(120.0);
    let preview_rect = Rect::new(dialog_rect.x + pad, preview_top, inner_w, preview_h);
    ctx.commands.push(DrawCommand::FillRect {
        rect: preview_rect,
        color: ctx.palette.canvas,
        radius: 6.0,
    });
    ctx.commands.push(DrawCommand::StrokeRect {
        rect: preview_rect,
        color: ctx.palette.accent,
        width: 1.5,
        radius: 6.0,
    });
    let cancel_rect = Rect::new(
        dialog_rect.x + pad,
        dialog_rect.bottom() - cancel_h - 14.0,
        inner_w,
        cancel_h,
    );
    ctx.button(
        dialog_id,
        cancel_rect,
        "Отмена сканирования",
        "Отмена сканирования".to_owned(),
        false,
        false,
        UiAction::CancelQrScan,
    );
    QrOverlay {
        preview_rect,
        phase: qr.phase,
        blocked: qr.blocked,
        message: qr.message.clone(),
    }
}
