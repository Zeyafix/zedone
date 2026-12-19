use std::time::Instant;

use zedone_core::replay::StateVersion;

use crate::{
    draw::{
        DrawCommand, EditorOverlay, Frame, FrameTelemetry, Rect, SemanticNode, SemanticRole,
        UiAction,
    },
    style::{Palette, TextRole, Theme},
};

pub const TOPBAR_HEIGHT: f32 = 60.0;
pub const BOARD_PADDING: f32 = 16.0;
pub const COLUMN_GAP: f32 = 16.0;
pub const COLUMN_HEADER_HEIGHT: f32 = 52.0;
pub const COLUMN_INNER_PADDING: f32 = 12.0;
pub const CARD_HEIGHT: f32 = 104.0;
pub const CARD_GAP: f32 = 10.0;
pub const BUTTON_HEIGHT: f32 = 44.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardItem {
    pub id: String,
    pub column_id: String,
    pub title: String,
    pub description: String,
    pub preview: String,
    pub version: StateVersion,
}

impl CardItem {
    pub fn new(
        id: String,
        column_id: String,
        title: String,
        description: String,
        version: StateVersion,
    ) -> Self {
        let preview = make_preview(&description, 72);
        Self {
            id,
            column_id,
            title,
            description,
            preview,
            version,
        }
    }

    pub fn update_text(&mut self, title: String, description: String, version: StateVersion) {
        self.preview = make_preview(&description, 72);
        self.title = title;
        self.description = description;
        self.version = version;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnItem {
    pub id: String,
    pub name: String,
    pub card_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorState {
    pub card_id: String,
    pub session_id: Option<String>,
    pub version: StateVersion,
    pub saved_title: String,
    pub saved_description: String,
    pub title: String,
    pub description: String,
    pub undo_stack: Vec<(String, String)>,
    pub redo_stack: Vec<(String, String)>,
    pub text_sync_revision: u64,
}

impl EditorState {
    pub fn open(card: &CardItem, session_id: Option<String>) -> Self {
        Self {
            card_id: card.id.clone(),
            session_id,
            version: card.version,
            saved_title: card.title.clone(),
            saved_description: card.description.clone(),
            title: card.title.clone(),
            description: card.description.clone(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            text_sync_revision: 1,
        }
    }

    pub fn restore_draft(
        card: &CardItem,
        session_id: Option<String>,
        draft_title: String,
        draft_description: String,
    ) -> Self {
        let mut state = Self::open(card, session_id);
        if draft_title != state.title || draft_description != state.description {
            state
                .undo_stack
                .push((state.title.clone(), state.description.clone()));
            state.title = draft_title;
            state.description = draft_description;
            state.text_sync_revision = state.text_sync_revision.saturating_add(1);
        }
        state
    }

    pub fn is_dirty(&self) -> bool {
        self.title != self.saved_title || self.description != self.saved_description
    }

    pub fn set_title_from_input(&mut self, next: String) -> bool {
        if next == self.title {
            return false;
        }
        self.push_undo();
        self.title = next;
        true
    }

    pub fn set_description_from_input(&mut self, next: String) -> bool {
        if next == self.description {
            return false;
        }
        self.push_undo();
        self.description = next;
        true
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 128 {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.title.clone(), self.description.clone()));
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some((prev_title, prev_desc)) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack
            .push((self.title.clone(), self.description.clone()));
        self.title = prev_title;
        self.description = prev_desc;
        self.text_sync_revision = self.text_sync_revision.saturating_add(1);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((next_title, next_desc)) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack
            .push((self.title.clone(), self.description.clone()));
        self.title = next_title;
        self.description = next_desc;
        self.text_sync_revision = self.text_sync_revision.saturating_add(1);
        true
    }
}

pub struct UiEngine {
    pub space_name: String,
    pub theme: Theme,
    pub columns: Vec<ColumnItem>,
    pub cards: std::collections::HashMap<String, CardItem>,
    pub board_scroll_x: f32,
    pub column_scroll_y: Vec<f32>,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub editor: Option<EditorState>,
    pub status_message: String,
    pub focused_node_id: Option<u32>,
    dirty: bool,
    frame_seq: u64,
    idle_skips: u64,
    last_frame: Option<Frame>,
}

impl Default for UiEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl UiEngine {
    pub fn new() -> Self {
        Self {
            space_name: String::from("ZeDone"),
            theme: Theme::Light,
            columns: Vec::new(),
            cards: std::collections::HashMap::new(),
            board_scroll_x: 0.0,
            column_scroll_y: Vec::new(),
            viewport_width: 1280.0,
            viewport_height: 800.0,
            editor: None,
            status_message: String::new(),
            focused_node_id: None,
            dirty: true,
            frame_seq: 0,
            idle_skips: 0,
            last_frame: None,
        }
    }

    pub fn set_board(
        &mut self,
        space_name: String,
        columns: Vec<ColumnItem>,
        cards: std::collections::HashMap<String, CardItem>,
    ) {
        self.space_name = space_name;
        self.column_scroll_y = vec![0.0; columns.len()];
        self.columns = columns;
        self.cards = cards;
        self.board_scroll_x = 0.0;
        self.focused_node_id = None;
        self.clamp_scroll();
        self.mark_dirty();
    }

    pub fn set_viewport(&mut self, width: f32, height: f32) {
        let w = width.max(280.0);
        let h = height.max(320.0);
        if (self.viewport_width - w).abs() > 0.5 || (self.viewport_height - h).abs() > 0.5 {
            self.viewport_width = w;
            self.viewport_height = h;
            self.clamp_scroll();
            self.mark_dirty();
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        if self.theme != theme {
            self.theme = theme;
            self.status_message = theme.label().to_owned();
            self.mark_dirty();
        }
    }

    pub fn toggle_theme(&mut self) {
        self.set_theme(self.theme.toggle());
    }

    pub fn set_status(&mut self, status: impl Into<String>) {
        self.status_message = status.into();
        self.mark_dirty();
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn idle_skips(&self) -> u64 {
        self.idle_skips
    }

    pub fn frame_seq(&self) -> u64 {
        self.frame_seq
    }

    pub fn last_frame(&self) -> Option<&Frame> {
        self.last_frame.as_ref()
    }

    pub fn column_width(&self) -> f32 {
        (self.viewport_width - BOARD_PADDING * 2.0).clamp(240.0, 292.0)
    }

    pub fn max_board_scroll_x(&self) -> f32 {
        if self.columns.is_empty() {
            return 0.0;
        }
        let col_w = self.column_width();
        let total = BOARD_PADDING * 2.0
            + (self.columns.len() as f32) * col_w
            + (self.columns.len().saturating_sub(1) as f32) * COLUMN_GAP;
        (total - self.viewport_width).max(0.0)
    }

    pub fn column_body_height(&self) -> f32 {
        (self.viewport_height
            - TOPBAR_HEIGHT
            - BOARD_PADDING * 2.0
            - COLUMN_HEADER_HEIGHT
            - COLUMN_INNER_PADDING)
            .max(120.0)
    }

    pub fn max_column_scroll_y(&self, column_index: usize) -> f32 {
        let Some(column) = self.columns.get(column_index) else {
            return 0.0;
        };
        if column.card_ids.is_empty() {
            return 0.0;
        }
        let content = (column.card_ids.len() as f32) * CARD_HEIGHT
            + (column.card_ids.len().saturating_sub(1) as f32) * CARD_GAP
            + COLUMN_INNER_PADDING;
        (content - self.column_body_height()).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let max_x = self.max_board_scroll_x();
        self.board_scroll_x = self.board_scroll_x.clamp(0.0, max_x);
        if self.column_scroll_y.len() != self.columns.len() {
            self.column_scroll_y.resize(self.columns.len(), 0.0);
        }
        for idx in 0..self.columns.len() {
            let max_y = self.max_column_scroll_y(idx);
            if let Some(slot) = self.column_scroll_y.get_mut(idx) {
                *slot = slot.clamp(0.0, max_y);
            }
        }
    }

    pub fn column_index_at_x(&self, x: f32) -> Option<usize> {
        let col_w = self.column_width();
        let stride = col_w + COLUMN_GAP;
        let board_x = x + self.board_scroll_x - BOARD_PADDING;
        if board_x < 0.0 {
            return None;
        }
        let index = (board_x / stride) as usize;
        if index >= self.columns.len() {
            return None;
        }
        let local_x = board_x - (index as f32) * stride;
        if local_x <= col_w { Some(index) } else { None }
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32, pointer_x: f32, pointer_y: f32) -> bool {
        if self.editor.is_some() {
            return false;
        }
        let mut changed = false;
        if dx.abs() > 0.01 {
            let next_x = (self.board_scroll_x + dx).clamp(0.0, self.max_board_scroll_x());
            if (next_x - self.board_scroll_x).abs() > 0.01 {
                self.board_scroll_x = next_x;
                changed = true;
            }
        }
        if dy.abs() > 0.01 && pointer_y >= TOPBAR_HEIGHT {
            let col_idx = self.column_index_at_x(pointer_x).unwrap_or(0);
            if col_idx < self.column_scroll_y.len() {
                let max_y = self.max_column_scroll_y(col_idx);
                let prev_y = self.column_scroll_y[col_idx];
                let next_y = (prev_y + dy).clamp(0.0, max_y);
                if (next_y - prev_y).abs() > 0.01 {
                    self.column_scroll_y[col_idx] = next_y;
                    changed = true;
                }
            }
        }
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub fn scroll_horizontal(&mut self, delta: f32) -> bool {
        self.scroll_by(delta, 0.0, self.viewport_width * 0.5, TOPBAR_HEIGHT + 20.0)
    }

    pub fn scroll_column(&mut self, column_index: usize, delta: f32) -> bool {
        if self.editor.is_some() || column_index >= self.column_scroll_y.len() {
            return false;
        }
        let max_y = self.max_column_scroll_y(column_index);
        let prev = self.column_scroll_y[column_index];
        let next = (prev + delta).clamp(0.0, max_y);
        if (next - prev).abs() > 0.01 {
            self.column_scroll_y[column_index] = next;
            self.mark_dirty();
            true
        } else {
            false
        }
    }

    pub fn set_scroll_positions(&mut self, board_x: f32, column_index: usize, col_y: f32) -> bool {
        let mut changed = false;
        let clamped_x = board_x.clamp(0.0, self.max_board_scroll_x());
        if (clamped_x - self.board_scroll_x).abs() > 0.01 {
            self.board_scroll_x = clamped_x;
            changed = true;
        }
        if column_index < self.column_scroll_y.len() {
            let clamped_y = col_y.clamp(0.0, self.max_column_scroll_y(column_index));
            if (clamped_y - self.column_scroll_y[column_index]).abs() > 0.01 {
                self.column_scroll_y[column_index] = clamped_y;
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub fn move_focus(&mut self, forward: bool) -> bool {
        let Some(frame) = &self.last_frame else {
            return false;
        };
        let focusables: Vec<u32> = frame
            .semantics
            .iter()
            .filter(|node| node.focusable)
            .map(|node| node.id)
            .collect();
        if focusables.is_empty() {
            return false;
        }
        let next = match self
            .focused_node_id
            .and_then(|cur| focusables.iter().position(|id| *id == cur))
        {
            Some(pos) if forward => focusables[(pos + 1) % focusables.len()],
            Some(pos) => focusables[(pos + focusables.len() - 1) % focusables.len()],
            None if forward => focusables[0],
            None => *focusables.last().expect("non-empty"),
        };
        self.focused_node_id = Some(next);
        self.mark_dirty();
        true
    }

    pub fn focused_action(&self) -> UiAction {
        let Some(id) = self.focused_node_id else {
            return UiAction::None;
        };
        let Some(frame) = &self.last_frame else {
            return UiAction::None;
        };
        frame
            .semantics
            .iter()
            .find(|node| node.id == id)
            .map(|node| node.action.clone())
            .unwrap_or(UiAction::None)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> UiAction {
        let Some(frame) = &self.last_frame else {
            return UiAction::None;
        };
        for node in frame.semantics.iter().rev() {
            if !matches!(node.action, UiAction::None) && node.rect.contains(x, y) {
                return node.action.clone();
            }
        }
        UiAction::None
    }

    pub fn action_for_node(&self, node_id: u32) -> UiAction {
        let Some(frame) = &self.last_frame else {
            return UiAction::None;
        };
        frame
            .semantics
            .iter()
            .find(|node| node.id == node_id)
            .map(|node| node.action.clone())
            .unwrap_or(UiAction::None)
    }

    pub fn render_if_dirty(&mut self) -> Option<Frame> {
        if !self.dirty {
            self.idle_skips = self.idle_skips.saturating_add(1);
            return None;
        }
        let frame = self.render_now();
        self.dirty = false;
        Some(frame)
    }

    pub fn render_now(&mut self) -> Frame {
        let started = Instant::now();
        self.clamp_scroll();
        let palette = self.theme.palette();
        let mut commands = Vec::with_capacity(256);
        let mut semantics = Vec::with_capacity(96);
        let mut next_id = 1u32;
        let alloc_id = |counter: &mut u32| -> u32 {
            let id = *counter;
            *counter = counter.saturating_add(1);
            id
        };

        let root_rect = Rect::new(0.0, 0.0, self.viewport_width, self.viewport_height);
        let root_id = alloc_id(&mut next_id);
        semantics.push(SemanticNode {
            id: root_id,
            parent_id: 0,
            role: SemanticRole::Window,
            label: format!("ZeDone · {}", self.space_name),
            value: self.theme.label().to_owned(),
            rect: root_rect,
            focusable: false,
            focused: false,
            action: UiAction::None,
        });

        commands.push(DrawCommand::FillRect {
            rect: root_rect,
            color: palette.canvas,
            radius: 0.0,
        });

        let toolbar_rect = Rect::new(0.0, 0.0, self.viewport_width, TOPBAR_HEIGHT);
        let toolbar_id = alloc_id(&mut next_id);
        commands.push(DrawCommand::FillRect {
            rect: toolbar_rect,
            color: palette.rail,
            radius: 0.0,
        });
        commands.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, TOPBAR_HEIGHT - 1.0, self.viewport_width, 1.0),
            color: palette.border,
            radius: 0.0,
        });
        semantics.push(SemanticNode {
            id: toolbar_id,
            parent_id: root_id,
            role: SemanticRole::Toolbar,
            label: "Панель пространства".to_owned(),
            value: String::new(),
            rect: toolbar_rect,
            focusable: false,
            focused: false,
            action: UiAction::None,
        });

        let theme_btn_w = 104.0;
        let theme_btn_rect = Rect::new(
            (self.viewport_width - BOARD_PADDING - theme_btn_w).max(BOARD_PADDING),
            (TOPBAR_HEIGHT - BUTTON_HEIGHT) * 0.5,
            theme_btn_w,
            BUTTON_HEIGHT,
        );
        let title_rect = Rect::new(
            BOARD_PADDING,
            8.0,
            (theme_btn_rect.x - BOARD_PADDING - 12.0).max(80.0),
            26.0,
        );
        let subtitle_rect = Rect::new(BOARD_PADDING, 34.0, title_rect.width, 20.0);
        let heading_text = format!("{} ({})", self.space_name, self.cards.len());
        commands.push(DrawCommand::Text {
            rect: title_rect,
            text: heading_text.clone(),
            color: palette.ink,
            role: TextRole::DisplayTitle,
            max_lines: 1,
        });
        let status_copy = if self.status_message.is_empty() {
            format!("{} · {} колонок", self.theme.label(), self.columns.len())
        } else {
            self.status_message.clone()
        };
        commands.push(DrawCommand::Text {
            rect: subtitle_rect,
            text: status_copy.clone(),
            color: palette.muted,
            role: TextRole::Caption,
            max_lines: 1,
        });
        let heading_id = alloc_id(&mut next_id);
        semantics.push(SemanticNode {
            id: heading_id,
            parent_id: toolbar_id,
            role: SemanticRole::Heading,
            label: heading_text,
            value: status_copy,
            rect: title_rect,
            focusable: false,
            focused: false,
            action: UiAction::None,
        });

        let theme_btn_id = alloc_id(&mut next_id);
        let board_interactive = self.editor.is_none();
        let theme_focused = board_interactive && self.focused_node_id == Some(theme_btn_id);
        draw_button(
            &mut commands,
            theme_btn_rect,
            self.theme.toggle_label(),
            palette,
            false,
            false,
            theme_focused,
        );
        if board_interactive {
            semantics.push(SemanticNode {
                id: theme_btn_id,
                parent_id: toolbar_id,
                role: SemanticRole::Button,
                label: format!("Переключить тему: {}", self.theme.toggle_label()),
                value: self.theme.label().to_owned(),
                rect: theme_btn_rect,
                focusable: true,
                focused: theme_focused,
                action: UiAction::ToggleTheme,
            });
        }

        let board_clip = Rect::new(
            0.0,
            TOPBAR_HEIGHT,
            self.viewport_width,
            (self.viewport_height - TOPBAR_HEIGHT).max(0.0),
        );
        commands.push(DrawCommand::PushClip(board_clip));

        let col_w = self.column_width();
        let col_stride = col_w + COLUMN_GAP;
        let col_top = TOPBAR_HEIGHT + BOARD_PADDING;
        let col_h = (self.viewport_height - TOPBAR_HEIGHT - BOARD_PADDING * 2.0).max(160.0);
        let body_top = col_top + COLUMN_HEADER_HEIGHT;
        let body_h = (col_h - COLUMN_HEADER_HEIGHT - COLUMN_INNER_PADDING).max(60.0);
        let card_w = (col_w - COLUMN_INNER_PADDING * 2.0).max(120.0);
        let card_stride = CARD_HEIGHT + CARD_GAP;

        let first_col = ((self.board_scroll_x - BOARD_PADDING) / col_stride)
            .floor()
            .max(0.0) as usize;
        let last_col = (((self.board_scroll_x + self.viewport_width) - BOARD_PADDING) / col_stride)
            .ceil()
            .max(0.0) as usize;
        let end_col = last_col.min(self.columns.len());

        let mut visible_columns = 0usize;
        let mut visible_cards = 0usize;

        for col_idx in first_col..end_col {
            let col_x = BOARD_PADDING + (col_idx as f32) * col_stride - self.board_scroll_x;
            let col_rect = Rect::new(col_x, col_top, col_w, col_h);
            if !col_rect.intersects(board_clip) {
                continue;
            }
            visible_columns += 1;
            let column = &self.columns[col_idx];
            let col_node_id = alloc_id(&mut next_id);

            commands.push(DrawCommand::FillRect {
                rect: col_rect,
                color: palette.surface,
                radius: 6.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: col_rect,
                color: palette.border,
                width: 1.0,
                radius: 6.0,
            });
            commands.push(DrawCommand::FillRect {
                rect: Rect::new(col_x + 1.0, col_top + 1.0, col_w - 2.0, 3.0),
                color: palette.accent,
                radius: 2.0,
            });

            let col_title = format!("{} ({})", column.name, column.card_ids.len());
            commands.push(DrawCommand::Text {
                rect: Rect::new(col_x + COLUMN_INNER_PADDING, col_top + 14.0, card_w, 26.0),
                text: col_title.clone(),
                color: palette.ink,
                role: TextRole::ColumnHeading,
                max_lines: 1,
            });

            if board_interactive {
                semantics.push(SemanticNode {
                    id: col_node_id,
                    parent_id: root_id,
                    role: SemanticRole::Column,
                    label: col_title,
                    value: format!("{} карточек", column.card_ids.len()),
                    rect: col_rect,
                    focusable: false,
                    focused: false,
                    action: UiAction::None,
                });
            }

            let body_clip = Rect::new(
                col_x + COLUMN_INNER_PADDING * 0.5,
                body_top,
                col_w - COLUMN_INNER_PADDING,
                body_h,
            );
            commands.push(DrawCommand::PushClip(body_clip));

            let scroll_y = self.column_scroll_y.get(col_idx).copied().unwrap_or(0.0);
            let first_card = (scroll_y / card_stride).floor().max(0.0) as usize;
            let last_card = ((scroll_y + body_h) / card_stride).ceil().max(0.0) as usize;
            let end_card = last_card.min(column.card_ids.len());

            for card_idx in first_card..end_card {
                let card_id = &column.card_ids[card_idx];
                let Some(card) = self.cards.get(card_id) else {
                    continue;
                };
                let card_y = body_top + (card_idx as f32) * card_stride - scroll_y;
                let card_rect =
                    Rect::new(col_x + COLUMN_INNER_PADDING, card_y, card_w, CARD_HEIGHT);
                if !card_rect.intersects(body_clip) {
                    continue;
                }
                visible_cards += 1;

                let card_node_id = alloc_id(&mut next_id);
                let is_focused = board_interactive && self.focused_node_id == Some(card_node_id);

                commands.push(DrawCommand::FillRect {
                    rect: card_rect,
                    color: if is_focused {
                        palette.selected
                    } else {
                        palette.canvas
                    },
                    radius: 6.0,
                });
                commands.push(DrawCommand::StrokeRect {
                    rect: card_rect,
                    color: if is_focused {
                        palette.accent
                    } else {
                        palette.border
                    },
                    width: if is_focused { 2.5 } else { 1.0 },
                    radius: 6.0,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(card_rect.x + 10.0, card_rect.y + 8.0, card_w - 20.0, 24.0),
                    text: card.title.clone(),
                    color: palette.ink,
                    role: TextRole::CardTitle,
                    max_lines: 1,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(card_rect.x + 10.0, card_rect.y + 34.0, card_w - 20.0, 22.0),
                    text: card.preview.clone(),
                    color: palette.muted,
                    role: TextRole::CardBody,
                    max_lines: 1,
                });

                if board_interactive {
                    semantics.push(SemanticNode {
                        id: card_node_id,
                        parent_id: col_node_id,
                        role: SemanticRole::Card,
                        label: card.title.clone(),
                        value: card.preview.clone(),
                        rect: card_rect,
                        focusable: true,
                        focused: is_focused,
                        action: UiAction::OpenCard {
                            card_id: card.id.clone(),
                        },
                    });
                }

                let move_btn_w = 44.0;
                let move_btn_h = 34.0;
                let move_y = card_rect.bottom() - move_btn_h - 6.0;
                if col_idx > 0 {
                    let prev_col = self.columns[col_idx - 1].id.clone();
                    let left_rect = Rect::new(card_rect.x + 10.0, move_y, move_btn_w, move_btn_h);
                    let left_id = alloc_id(&mut next_id);
                    let left_focused = board_interactive && self.focused_node_id == Some(left_id);
                    draw_button(
                        &mut commands,
                        left_rect,
                        "←",
                        palette,
                        false,
                        false,
                        left_focused,
                    );
                    if board_interactive {
                        semantics.push(SemanticNode {
                            id: left_id,
                            parent_id: card_node_id,
                            role: SemanticRole::Button,
                            label: format!("Переместить «{}» влево", card.title),
                            value: String::new(),
                            rect: left_rect,
                            focusable: true,
                            focused: left_focused,
                            action: UiAction::MoveCard {
                                card_id: card.id.clone(),
                                target_column: prev_col,
                            },
                        });
                    }
                }
                if col_idx + 1 < self.columns.len() {
                    let next_col = self.columns[col_idx + 1].id.clone();
                    let right_rect = Rect::new(
                        card_rect.right() - move_btn_w - 10.0,
                        move_y,
                        move_btn_w,
                        move_btn_h,
                    );
                    let right_id = alloc_id(&mut next_id);
                    let right_focused = board_interactive && self.focused_node_id == Some(right_id);
                    draw_button(
                        &mut commands,
                        right_rect,
                        "→",
                        palette,
                        false,
                        false,
                        right_focused,
                    );
                    if board_interactive {
                        semantics.push(SemanticNode {
                            id: right_id,
                            parent_id: card_node_id,
                            role: SemanticRole::Button,
                            label: format!("Переместить «{}» вправо", card.title),
                            value: String::new(),
                            rect: right_rect,
                            focusable: true,
                            focused: right_focused,
                            action: UiAction::MoveCard {
                                card_id: card.id.clone(),
                                target_column: next_col,
                            },
                        });
                    }
                }
            }

            commands.push(DrawCommand::PopClip);
        }

        commands.push(DrawCommand::PopClip);

        let editor_overlay = if let Some(editor) = &self.editor {
            commands.push(DrawCommand::FillRect {
                rect: root_rect,
                color: palette.scrim,
                radius: 0.0,
            });
            let dialog_w = (self.viewport_width - 24.0).min(720.0);
            let dialog_h = (self.viewport_height - 32.0).min(640.0);
            let dialog_x = (self.viewport_width - dialog_w) * 0.5;
            let dialog_y = (self.viewport_height - dialog_h) * 0.5;
            let dialog_rect = Rect::new(dialog_x, dialog_y, dialog_w, dialog_h);
            let dialog_id = alloc_id(&mut next_id);

            commands.push(DrawCommand::FillRect {
                rect: dialog_rect,
                color: palette.surface,
                radius: 10.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: dialog_rect,
                color: palette.border,
                width: 1.5,
                radius: 10.0,
            });
            semantics.push(SemanticNode {
                id: dialog_id,
                parent_id: root_id,
                role: SemanticRole::Dialog,
                label: "Редактор карточки".to_owned(),
                value: editor.title.clone(),
                rect: dialog_rect,
                focusable: false,
                focused: false,
                action: UiAction::None,
            });

            let pad = 16.0;
            let inner_x = dialog_x + pad;
            let inner_w = (dialog_w - pad * 2.0).max(200.0);

            commands.push(DrawCommand::Text {
                rect: Rect::new(inner_x, dialog_y + pad, inner_w, 28.0),
                text: "Редактор карточки".to_owned(),
                color: palette.ink,
                role: TextRole::DisplayTitle,
                max_lines: 1,
            });

            let col_pos = self
                .cards
                .get(&editor.card_id)
                .and_then(|c| self.columns.iter().position(|col| col.id == c.column_id));
            let can_move_left = col_pos.is_some_and(|idx| idx > 0);
            let can_move_right = col_pos.is_some_and(|idx| idx + 1 < self.columns.len());

            let actions_y = dialog_y + pad + 34.0;
            let gap = 8.0;
            let avail_w = (inner_w - gap * 3.0).max(232.0);
            let w_undo = (avail_w * 0.22).floor();
            let w_redo = (avail_w * 0.22).floor();
            let w_cancel = (avail_w * 0.24).floor();
            let w_save = (avail_w - w_undo - w_redo - w_cancel).max(76.0);
            let undo_rect = Rect::new(inner_x, actions_y, w_undo, BUTTON_HEIGHT);
            let redo_rect = Rect::new(undo_rect.right() + gap, actions_y, w_redo, BUTTON_HEIGHT);
            let cancel_rect =
                Rect::new(redo_rect.right() + gap, actions_y, w_cancel, BUTTON_HEIGHT);
            let save_rect = Rect::new(cancel_rect.right() + gap, actions_y, w_save, BUTTON_HEIGHT);

            for (rect, label, primary, enabled, action) in [
                (
                    undo_rect,
                    "Назад",
                    false,
                    !editor.undo_stack.is_empty(),
                    UiAction::EditorUndo,
                ),
                (
                    redo_rect,
                    "Повтор",
                    false,
                    !editor.redo_stack.is_empty(),
                    UiAction::EditorRedo,
                ),
                (cancel_rect, "Отмена", false, true, UiAction::CancelEditor),
                (save_rect, "Сохранить", true, true, UiAction::SaveEditor),
            ] {
                let id = alloc_id(&mut next_id);
                let focused = self.focused_node_id == Some(id);
                draw_button(
                    &mut commands,
                    rect,
                    label,
                    palette,
                    primary,
                    !enabled,
                    focused,
                );
                semantics.push(SemanticNode {
                    id,
                    parent_id: dialog_id,
                    role: SemanticRole::Button,
                    label: label.to_owned(),
                    value: String::new(),
                    rect,
                    focusable: enabled,
                    focused,
                    action: if enabled { action } else { UiAction::None },
                });
            }

            let title_label_y = actions_y + BUTTON_HEIGHT + 12.0;
            commands.push(DrawCommand::Text {
                rect: Rect::new(inner_x, title_label_y, inner_w, 20.0),
                text: "Заголовок".to_owned(),
                color: palette.muted,
                role: TextRole::Caption,
                max_lines: 1,
            });
            let title_rect = Rect::new(inner_x, title_label_y + 22.0, inner_w, 46.0);
            commands.push(DrawCommand::FillRect {
                rect: title_rect,
                color: palette.canvas,
                radius: 6.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: title_rect,
                color: palette.border,
                width: 1.0,
                radius: 6.0,
            });
            let title_node_id = alloc_id(&mut next_id);
            semantics.push(SemanticNode {
                id: title_node_id,
                parent_id: dialog_id,
                role: SemanticRole::TextInput,
                label: "Заголовок".to_owned(),
                value: editor.title.clone(),
                rect: title_rect,
                focusable: true,
                focused: self.focused_node_id == Some(title_node_id),
                action: UiAction::None,
            });

            let desc_label_y = title_rect.bottom() + 12.0;
            commands.push(DrawCommand::Text {
                rect: Rect::new(inner_x, desc_label_y, inner_w, 20.0),
                text: "Описание".to_owned(),
                color: palette.muted,
                role: TextRole::Caption,
                max_lines: 1,
            });
            let desc_top = desc_label_y + 22.0;
            let move_row_h = if can_move_left || can_move_right {
                BUTTON_HEIGHT + 12.0
            } else {
                0.0
            };
            let desc_h = (dialog_rect.bottom() - pad - move_row_h - desc_top).max(100.0);
            let description_rect = Rect::new(inner_x, desc_top, inner_w, desc_h);
            commands.push(DrawCommand::FillRect {
                rect: description_rect,
                color: palette.canvas,
                radius: 6.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: description_rect,
                color: palette.border,
                width: 1.0,
                radius: 6.0,
            });
            let desc_node_id = alloc_id(&mut next_id);
            semantics.push(SemanticNode {
                id: desc_node_id,
                parent_id: dialog_id,
                role: SemanticRole::TextInput,
                label: "Описание".to_owned(),
                value: make_preview(&editor.description, 120),
                rect: description_rect,
                focusable: true,
                focused: self.focused_node_id == Some(desc_node_id),
                action: UiAction::None,
            });

            if let Some(idx) = col_pos {
                let move_y = description_rect.bottom() + 12.0;
                let half_w = (inner_w - gap) * 0.5;
                if can_move_left {
                    let target = self.columns[idx - 1].id.clone();
                    let rect = Rect::new(inner_x, move_y, half_w, BUTTON_HEIGHT);
                    let id = alloc_id(&mut next_id);
                    let focused = self.focused_node_id == Some(id);
                    draw_button(
                        &mut commands,
                        rect,
                        "← В предыдущую",
                        palette,
                        false,
                        false,
                        focused,
                    );
                    semantics.push(SemanticNode {
                        id,
                        parent_id: dialog_id,
                        role: SemanticRole::Button,
                        label: "Переместить в предыдущую колонку".to_owned(),
                        value: String::new(),
                        rect,
                        focusable: true,
                        focused,
                        action: UiAction::MoveCard {
                            card_id: editor.card_id.clone(),
                            target_column: target,
                        },
                    });
                }
                if can_move_right {
                    let target = self.columns[idx + 1].id.clone();
                    let rect = Rect::new(inner_x + half_w + gap, move_y, half_w, BUTTON_HEIGHT);
                    let id = alloc_id(&mut next_id);
                    let focused = self.focused_node_id == Some(id);
                    draw_button(
                        &mut commands,
                        rect,
                        "В следующую →",
                        palette,
                        false,
                        false,
                        focused,
                    );
                    semantics.push(SemanticNode {
                        id,
                        parent_id: dialog_id,
                        role: SemanticRole::Button,
                        label: "Переместить в следующую колонку".to_owned(),
                        value: String::new(),
                        rect,
                        focusable: true,
                        focused,
                        action: UiAction::MoveCard {
                            card_id: editor.card_id.clone(),
                            target_column: target,
                        },
                    });
                }
            }

            Some(EditorOverlay {
                card_id: editor.card_id.clone(),
                title_rect,
                description_rect,
                title: editor.title.clone(),
                description: editor.description.clone(),
                text_sync_revision: editor.text_sync_revision,
                can_undo: !editor.undo_stack.is_empty(),
                can_redo: !editor.redo_stack.is_empty(),
                dirty: editor.is_dirty(),
                can_move_left,
                can_move_right,
            })
        } else {
            None
        };

        self.frame_seq = self.frame_seq.saturating_add(1);
        let layout_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        let telemetry = FrameTelemetry {
            total_columns: self.columns.len(),
            visible_columns,
            total_cards: self.cards.len(),
            visible_cards,
            draw_commands: commands.len(),
            semantic_nodes: semantics.len(),
            layout_us,
            frame_seq: self.frame_seq,
            idle_skips: self.idle_skips,
        };
        let frame = Frame {
            theme: self.theme,
            palette,
            viewport_width: self.viewport_width,
            viewport_height: self.viewport_height,
            commands,
            semantics,
            editor: editor_overlay,
            telemetry,
        };
        self.last_frame = Some(frame.clone());
        frame
    }
}

fn draw_button(
    commands: &mut Vec<DrawCommand>,
    rect: Rect,
    label: &str,
    palette: Palette,
    primary: bool,
    disabled: bool,
    focused: bool,
) {
    let fill = if primary {
        palette.accent
    } else if focused {
        palette.selected
    } else {
        palette.surface
    };
    let border = if focused || primary {
        palette.accent
    } else {
        palette.border
    };
    let ink = if primary {
        palette.on_accent
    } else if disabled {
        palette.muted
    } else {
        palette.ink
    };
    commands.push(DrawCommand::FillRect {
        rect,
        color: fill,
        radius: 7.0,
    });
    commands.push(DrawCommand::StrokeRect {
        rect,
        color: border,
        width: if focused { 2.5 } else { 1.0 },
        radius: 7.0,
    });
    commands.push(DrawCommand::Text {
        rect: Rect::new(
            rect.x + 8.0,
            rect.y + ((rect.height - 20.0) * 0.5).max(2.0),
            (rect.width - 16.0).max(8.0),
            20.0,
        ),
        text: label.to_owned(),
        color: ink,
        role: TextRole::Button,
        max_lines: 1,
    });
}

fn make_preview(description: &str, max_chars: usize) -> String {
    let line = description
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut out = String::new();
    for (index, ch) in line.chars().enumerate() {
        if index >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}
