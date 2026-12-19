use std::time::Instant;

use zedone_core::replay::StateVersion;

use crate::{
    draw::{
        DrawCommand, EditorOverlay, Frame, FrameTelemetry, QrOverlay, Rect, SemanticNode,
        SemanticRole, UiAction,
    },
    qr_scanner::{QrPhase, QrScannerState},
    style::{Palette, TextRole, Theme},
};

pub const TOPBAR_HEIGHT: f32 = 60.0;
pub const SPACES_BAR_HEIGHT: f32 = 40.0;
pub const BOARD_PADDING: f32 = 16.0;
pub const COLUMN_GAP: f32 = 16.0;
pub const COLUMN_HEADER_HEIGHT: f32 = 52.0;
pub const COLUMN_INNER_PADDING: f32 = 12.0;
pub const CARD_HEIGHT: f32 = 104.0;
pub const CARD_GAP: f32 = 10.0;
pub const BUTTON_HEIGHT: f32 = 36.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceSummary {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostViewState {
    Unconfigured,
    Unavailable { reason: String },
    Board,
}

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
    pub app_title: String,
    pub view_state: HostViewState,
    pub spaces: Vec<SpaceSummary>,
    pub active_space_id: Option<String>,
    pub space_name: String,
    pub backup_folder_label: Option<String>,
    pub theme: Theme,
    pub columns: Vec<ColumnItem>,
    pub cards: std::collections::HashMap<String, CardItem>,
    pub board_scroll_x: f32,
    pub column_scroll_y: Vec<f32>,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub editor: Option<EditorState>,
    pub qr_scanner: Option<QrScannerState>,
    pub status_message: String,
    pub focused_node_id: Option<u32>,
    pub show_hide_button: bool,
    dirty: bool,
    frame_seq: u64,
    idle_skips: u64,
    last_frame: Option<Frame>,
}

impl Default for UiEngine {
    fn default() -> Self {
        Self::new("ZeDone")
    }
}

impl UiEngine {
    pub fn new(app_title: impl Into<String>) -> Self {
        Self {
            app_title: app_title.into(),
            view_state: HostViewState::Board,
            spaces: Vec::new(),
            active_space_id: None,
            space_name: String::from("ZeDone"),
            backup_folder_label: None,
            theme: Theme::Light,
            columns: Vec::new(),
            cards: std::collections::HashMap::new(),
            board_scroll_x: 0.0,
            column_scroll_y: Vec::new(),
            viewport_width: 1280.0,
            viewport_height: 800.0,
            editor: None,
            qr_scanner: None,
            status_message: String::new(),
            focused_node_id: None,
            show_hide_button: true,
            dirty: true,
            frame_seq: 0,
            idle_skips: 0,
            last_frame: None,
        }
    }

    pub fn set_view_state(&mut self, state: HostViewState) {
        if self.view_state != state {
            self.view_state = state;
            if !matches!(self.view_state, HostViewState::Board) {
                self.editor = None;
                self.columns.clear();
                self.cards.clear();
                self.column_scroll_y.clear();
            }
            self.focused_node_id = None;
            self.mark_dirty();
        }
    }

    pub fn set_spaces(&mut self, spaces: Vec<SpaceSummary>, active_space_id: Option<String>) {
        self.spaces = spaces;
        self.active_space_id = active_space_id;
        self.mark_dirty();
    }

    pub fn set_backup_folder_label(&mut self, label: Option<String>) {
        if self.backup_folder_label != label {
            self.backup_folder_label = label;
            self.mark_dirty();
        }
    }

    pub fn set_board(
        &mut self,
        space_name: String,
        columns: Vec<ColumnItem>,
        cards: std::collections::HashMap<String, CardItem>,
    ) {
        self.view_state = HostViewState::Board;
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
        let w = width.max(320.0);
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

    pub fn set_qr_scanner(&mut self, state: Option<QrScannerState>) {
        let active = state.filter(|s| s.phase != QrPhase::Idle);
        if self.qr_scanner != active {
            self.qr_scanner = active;
            self.focused_node_id = None;
            self.mark_dirty();
        }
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

    pub fn topbar_height(&self) -> f32 {
        if self.viewport_width < 720.0 && matches!(self.view_state, HostViewState::Board) {
            104.0
        } else {
            TOPBAR_HEIGHT
        }
    }

    fn content_top(&self) -> f32 {
        let topbar = self.topbar_height();
        if matches!(self.view_state, HostViewState::Board) && !self.spaces.is_empty() {
            topbar + SPACES_BAR_HEIGHT
        } else {
            topbar
        }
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
            - self.content_top()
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
        if self.editor.is_some()
            || self.qr_scanner.is_some()
            || !matches!(self.view_state, HostViewState::Board)
        {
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
        if dy.abs() > 0.01 && pointer_y >= self.content_top() {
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
        self.scroll_by(
            delta,
            0.0,
            self.viewport_width * 0.5,
            self.content_top() + 20.0,
        )
    }

    pub fn scroll_column(&mut self, column_index: usize, delta: f32) -> bool {
        if self.editor.is_some()
            || self.qr_scanner.is_some()
            || !matches!(self.view_state, HostViewState::Board)
            || column_index >= self.column_scroll_y.len()
        {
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
        let window_label = match &self.view_state {
            HostViewState::Board if !self.spaces.is_empty() => {
                format!("{} · {}", self.app_title, self.space_name)
            }
            _ => self.app_title.clone(),
        };
        semantics.push(SemanticNode {
            id: root_id,
            parent_id: 0,
            role: SemanticRole::Window,
            label: window_label,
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

        let topbar_h = self.topbar_height();
        let compact_toolbar =
            self.viewport_width < 720.0 && matches!(self.view_state, HostViewState::Board);
        let toolbar_rect = Rect::new(0.0, 0.0, self.viewport_width, topbar_h);
        let toolbar_id = alloc_id(&mut next_id);
        commands.push(DrawCommand::FillRect {
            rect: toolbar_rect,
            color: palette.rail,
            radius: 0.0,
        });
        commands.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, topbar_h - 1.0, self.viewport_width, 1.0),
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

        let board_interactive = self.editor.is_none() && self.qr_scanner.is_none();
        let mut board_actions: Vec<(&str, String, f32, UiAction)> = Vec::new();
        if matches!(self.view_state, HostViewState::Board) {
            board_actions.push((
                "Обновить",
                "Обновить пространство".to_owned(),
                88.0,
                UiAction::Refresh,
            ));
            board_actions.push((
                "QR",
                "Сканировать QR".to_owned(),
                48.0,
                UiAction::StartQrScan,
            ));
            board_actions.push((
                "Копии",
                "Выбрать папку резервных копий".to_owned(),
                74.0,
                UiAction::SelectBackupFolder,
            ));
            board_actions.push((
                "Импорт",
                "Импортировать архив пространства".to_owned(),
                78.0,
                UiAction::ImportArchive,
            ));
            if self.active_space_id.is_some() {
                board_actions.push((
                    "Экспорт",
                    "Экспортировать архив пространства".to_owned(),
                    82.0,
                    UiAction::ExportArchive,
                ));
            }
        }
        let mut utility_actions: Vec<(&str, String, f32, UiAction)> = vec![(
            self.theme.toggle_label(),
            format!("Переключить тему: {}", self.theme.toggle_label()),
            84.0,
            UiAction::ToggleTheme,
        )];
        if self.show_hide_button {
            utility_actions.push((
                "Скрыть",
                "Скрыть окно в трей".to_owned(),
                78.0,
                UiAction::HideWindow,
            ));
        }

        let btn_gap = 6.0;
        let btn_y = (TOPBAR_HEIGHT - BUTTON_HEIGHT) * 0.5;
        let mut placed_buttons = Vec::new();
        let title_max_x;
        if compact_toolbar {
            let mut cursor_right = self.viewport_width - BOARD_PADDING;
            let mut top_row = Vec::new();
            for (caption, a11y_label, width, action) in utility_actions.into_iter().rev() {
                let next_left = cursor_right - width;
                top_row.push((
                    Rect::new(next_left.max(BOARD_PADDING), btn_y, width, BUTTON_HEIGHT),
                    caption,
                    a11y_label,
                    action,
                ));
                cursor_right = next_left - btn_gap;
            }
            top_row.reverse();
            title_max_x = top_row
                .first()
                .map_or(self.viewport_width - BOARD_PADDING, |(r, _, _, _)| {
                    r.x - 10.0
                });
            placed_buttons.extend(top_row);

            let count = board_actions.len();
            if count > 0 {
                let row2_y = TOPBAR_HEIGHT + 2.0;
                let row2_h = 34.0;
                let total_gap = btn_gap * (count.saturating_sub(1) as f32);
                let avail_w = (self.viewport_width - BOARD_PADDING * 2.0 - total_gap).max(120.0);
                let total_weight: f32 = board_actions.iter().map(|(_, _, w, _)| *w).sum();
                let mut x = BOARD_PADDING;
                for (idx, (caption, a11y_label, weight, action)) in
                    board_actions.into_iter().enumerate()
                {
                    let width = if idx + 1 == count {
                        (self.viewport_width - BOARD_PADDING - x).max(40.0)
                    } else {
                        (avail_w * (weight / total_weight)).floor().max(40.0)
                    };
                    placed_buttons.push((
                        Rect::new(x, row2_y, width, row2_h),
                        caption,
                        a11y_label,
                        action,
                    ));
                    x += width + btn_gap;
                }
            }
        } else {
            let mut toolbar_actions = board_actions;
            toolbar_actions.extend(utility_actions);
            let mut cursor_right = self.viewport_width - BOARD_PADDING;
            for (caption, a11y_label, width, action) in toolbar_actions.into_iter().rev() {
                let next_left = cursor_right - width;
                if next_left < BOARD_PADDING + 140.0 && !placed_buttons.is_empty() {
                    break;
                }
                placed_buttons.push((
                    Rect::new(next_left.max(BOARD_PADDING), btn_y, width, BUTTON_HEIGHT),
                    caption,
                    a11y_label,
                    action,
                ));
                cursor_right = next_left - btn_gap;
            }
            placed_buttons.reverse();
            title_max_x = placed_buttons
                .first()
                .map_or(self.viewport_width - BOARD_PADDING, |(r, _, _, _)| {
                    r.x - 12.0
                });
        }
        let title_rect = Rect::new(
            BOARD_PADDING,
            8.0,
            (title_max_x - BOARD_PADDING).max(80.0),
            26.0,
        );
        let subtitle_rect = Rect::new(BOARD_PADDING, 34.0, title_rect.width, 20.0);

        let heading_text = match &self.view_state {
            HostViewState::Unconfigured => format!("{} · Настройка", self.app_title),
            HostViewState::Unavailable { .. } => format!("{} · Обслуживание", self.app_title),
            HostViewState::Board if self.spaces.is_empty() => self.app_title.clone(),
            HostViewState::Board => format!("{} ({})", self.space_name, self.cards.len()),
        };
        commands.push(DrawCommand::Text {
            rect: title_rect,
            text: heading_text.clone(),
            color: palette.ink,
            role: TextRole::DisplayTitle,
            max_lines: 1,
        });
        let status_copy = if !self.status_message.is_empty() {
            self.status_message.clone()
        } else if let Some(folder) = &self.backup_folder_label {
            format!("{} · Копии: {folder}", self.theme.label())
        } else {
            format!("{} · {} колонок", self.theme.label(), self.columns.len())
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

        for (rect, caption, a11y_label, action) in placed_buttons {
            let btn_id = alloc_id(&mut next_id);
            let focused = board_interactive && self.focused_node_id == Some(btn_id);
            draw_button(&mut commands, rect, caption, palette, false, false, focused);
            if board_interactive {
                semantics.push(SemanticNode {
                    id: btn_id,
                    parent_id: toolbar_id,
                    role: SemanticRole::Button,
                    label: a11y_label,
                    value: String::new(),
                    rect,
                    focusable: true,
                    focused,
                    action,
                });
            }
        }

        let mut visible_columns = 0usize;
        let mut visible_cards = 0usize;

        match &self.view_state {
            HostViewState::Unconfigured => {
                let panel_w = (self.viewport_width - 48.0).clamp(300.0, 520.0);
                let panel_h = 200.0;
                let panel_rect = Rect::new(
                    (self.viewport_width - panel_w) * 0.5,
                    topbar_h + 48.0,
                    panel_w,
                    panel_h,
                );
                commands.push(DrawCommand::FillRect {
                    rect: panel_rect,
                    color: palette.surface,
                    radius: 8.0,
                });
                commands.push(DrawCommand::StrokeRect {
                    rect: panel_rect,
                    color: palette.border,
                    width: 1.0,
                    radius: 8.0,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(
                        panel_rect.x + 20.0,
                        panel_rect.y + 20.0,
                        panel_w - 40.0,
                        28.0,
                    ),
                    text: "Доступ не настроен".to_owned(),
                    color: palette.ink,
                    role: TextRole::ColumnHeading,
                    max_lines: 1,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(panel_rect.x + 20.0, panel_rect.y + 56.0, panel_w - 40.0, 48.0),
                    text: "Создайте локального администратора для этой установки, чтобы работать с пространствами и агентами.".to_owned(),
                    color: palette.muted,
                    role: TextRole::CardBody,
                    max_lines: 2,
                });
                let btn_rect = Rect::new(
                    panel_rect.x + 20.0,
                    panel_rect.bottom() - BUTTON_HEIGHT - 20.0,
                    240.0_f32.min(panel_w - 40.0),
                    BUTTON_HEIGHT,
                );
                let btn_id = alloc_id(&mut next_id);
                let focused = self.focused_node_id == Some(btn_id);
                draw_button(
                    &mut commands,
                    btn_rect,
                    "Создать администратора",
                    palette,
                    true,
                    false,
                    focused,
                );
                semantics.push(SemanticNode {
                    id: btn_id,
                    parent_id: root_id,
                    role: SemanticRole::Button,
                    label: "Создать администратора".to_owned(),
                    value: String::new(),
                    rect: btn_rect,
                    focusable: true,
                    focused,
                    action: UiAction::BootstrapAccess,
                });
            }
            HostViewState::Unavailable { reason } => {
                let panel_w = (self.viewport_width - 48.0).clamp(300.0, 560.0);
                let panel_h = 200.0;
                let panel_rect = Rect::new(
                    (self.viewport_width - panel_w) * 0.5,
                    topbar_h + 48.0,
                    panel_w,
                    panel_h,
                );
                commands.push(DrawCommand::FillRect {
                    rect: panel_rect,
                    color: palette.surface,
                    radius: 8.0,
                });
                commands.push(DrawCommand::StrokeRect {
                    rect: panel_rect,
                    color: palette.danger,
                    width: 1.5,
                    radius: 8.0,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(
                        panel_rect.x + 20.0,
                        panel_rect.y + 20.0,
                        panel_w - 40.0,
                        28.0,
                    ),
                    text: "Хранилище недоступно".to_owned(),
                    color: palette.danger,
                    role: TextRole::ColumnHeading,
                    max_lines: 1,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(
                        panel_rect.x + 20.0,
                        panel_rect.y + 56.0,
                        panel_w - 40.0,
                        48.0,
                    ),
                    text: reason.clone(),
                    color: palette.muted,
                    role: TextRole::CardBody,
                    max_lines: 2,
                });
                let retry_rect = Rect::new(
                    panel_rect.x + 20.0,
                    panel_rect.bottom() - BUTTON_HEIGHT - 20.0,
                    148.0,
                    BUTTON_HEIGHT,
                );
                let retry_id = alloc_id(&mut next_id);
                let focused = self.focused_node_id == Some(retry_id);
                draw_button(
                    &mut commands,
                    retry_rect,
                    "Повторить",
                    palette,
                    true,
                    false,
                    focused,
                );
                semantics.push(SemanticNode {
                    id: retry_id,
                    parent_id: root_id,
                    role: SemanticRole::Button,
                    label: "Повторить подключение".to_owned(),
                    value: String::new(),
                    rect: retry_rect,
                    focusable: true,
                    focused,
                    action: UiAction::Refresh,
                });
            }
            HostViewState::Board => {
                if !self.spaces.is_empty() {
                    let strip_rect =
                        Rect::new(0.0, topbar_h, self.viewport_width, SPACES_BAR_HEIGHT);
                    commands.push(DrawCommand::FillRect {
                        rect: strip_rect,
                        color: palette.surface,
                        radius: 0.0,
                    });
                    commands.push(DrawCommand::FillRect {
                        rect: Rect::new(
                            0.0,
                            topbar_h + SPACES_BAR_HEIGHT - 1.0,
                            self.viewport_width,
                            1.0,
                        ),
                        color: palette.border,
                        radius: 0.0,
                    });
                    let mut tab_x = BOARD_PADDING;
                    for space in &self.spaces {
                        let tab_w =
                            ((space.name.chars().count() as f32) * 8.5 + 24.0).clamp(84.0, 200.0);
                        if tab_x + tab_w > self.viewport_width - BOARD_PADDING {
                            break;
                        }
                        let tab_rect = Rect::new(tab_x, topbar_h + 5.0, tab_w, 30.0);
                        let active = self.active_space_id.as_deref() == Some(space.id.as_str());
                        let tab_id = alloc_id(&mut next_id);
                        let focused = board_interactive && self.focused_node_id == Some(tab_id);
                        draw_button(
                            &mut commands,
                            tab_rect,
                            &space.name,
                            palette,
                            active,
                            false,
                            focused,
                        );
                        if board_interactive {
                            semantics.push(SemanticNode {
                                id: tab_id,
                                parent_id: root_id,
                                role: SemanticRole::Button,
                                label: format!("Пространство: {}", space.name),
                                value: if active {
                                    "активно".to_owned()
                                } else {
                                    String::new()
                                },
                                rect: tab_rect,
                                focusable: true,
                                focused,
                                action: UiAction::SelectSpace {
                                    space_id: space.id.clone(),
                                },
                            });
                        }
                        tab_x += tab_w + 8.0;
                    }
                }

                let board_top = self.content_top();
                if self.spaces.is_empty() {
                    let panel_w = (self.viewport_width - 48.0).clamp(300.0, 480.0);
                    let panel_h = 180.0;
                    let panel_rect = Rect::new(
                        (self.viewport_width - panel_w) * 0.5,
                        board_top + 48.0,
                        panel_w,
                        panel_h,
                    );
                    commands.push(DrawCommand::FillRect {
                        rect: panel_rect,
                        color: palette.surface,
                        radius: 8.0,
                    });
                    commands.push(DrawCommand::StrokeRect {
                        rect: panel_rect,
                        color: palette.border,
                        width: 1.0,
                        radius: 8.0,
                    });
                    commands.push(DrawCommand::Text {
                        rect: Rect::new(
                            panel_rect.x + 20.0,
                            panel_rect.y + 20.0,
                            panel_w - 40.0,
                            28.0,
                        ),
                        text: "Пространств пока нет".to_owned(),
                        color: palette.ink,
                        role: TextRole::ColumnHeading,
                        max_lines: 1,
                    });
                    commands.push(DrawCommand::Text {
                        rect: Rect::new(
                            panel_rect.x + 20.0,
                            panel_rect.y + 54.0,
                            panel_w - 40.0,
                            40.0,
                        ),
                        text: "Создайте пространство или импортируйте архив .zedspace.".to_owned(),
                        color: palette.muted,
                        role: TextRole::CardBody,
                        max_lines: 2,
                    });
                    let create_rect = Rect::new(
                        panel_rect.x + 20.0,
                        panel_rect.bottom() - BUTTON_HEIGHT - 20.0,
                        216.0_f32.min(panel_w - 40.0),
                        BUTTON_HEIGHT,
                    );
                    let create_id = alloc_id(&mut next_id);
                    let focused = board_interactive && self.focused_node_id == Some(create_id);
                    draw_button(
                        &mut commands,
                        create_rect,
                        "Создать пространство",
                        palette,
                        true,
                        false,
                        focused,
                    );
                    if board_interactive {
                        semantics.push(SemanticNode {
                            id: create_id,
                            parent_id: root_id,
                            role: SemanticRole::Button,
                            label: "Создать пространство".to_owned(),
                            value: String::new(),
                            rect: create_rect,
                            focusable: true,
                            focused,
                            action: UiAction::CreateDefaultSpace,
                        });
                    }
                } else {
                    let board_clip = Rect::new(
                        0.0,
                        board_top,
                        self.viewport_width,
                        (self.viewport_height - board_top).max(0.0),
                    );
                    commands.push(DrawCommand::PushClip(board_clip));

                    let col_w = self.column_width();
                    let col_stride = col_w + COLUMN_GAP;
                    let col_top = board_top + BOARD_PADDING;
                    let col_h = (self.viewport_height - board_top - BOARD_PADDING * 2.0).max(160.0);
                    let body_top = col_top + COLUMN_HEADER_HEIGHT;
                    let body_h = (col_h - COLUMN_HEADER_HEIGHT - COLUMN_INNER_PADDING).max(60.0);
                    let card_w = (col_w - COLUMN_INNER_PADDING * 2.0).max(120.0);
                    let card_stride = CARD_HEIGHT + CARD_GAP;

                    let first_col = ((self.board_scroll_x - BOARD_PADDING) / col_stride)
                        .floor()
                        .max(0.0) as usize;
                    let last_col = (((self.board_scroll_x + self.viewport_width) - BOARD_PADDING)
                        / col_stride)
                        .ceil()
                        .max(0.0) as usize;
                    let end_col = last_col.min(self.columns.len());

                    for col_idx in first_col..end_col {
                        let col_x =
                            BOARD_PADDING + (col_idx as f32) * col_stride - self.board_scroll_x;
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
                            rect: Rect::new(
                                col_x + COLUMN_INNER_PADDING,
                                col_top + 14.0,
                                card_w,
                                26.0,
                            ),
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
                        let last_card =
                            ((scroll_y + body_h) / card_stride).ceil().max(0.0) as usize;
                        let end_card = last_card.min(column.card_ids.len());

                        for card_idx in first_card..end_card {
                            let card_id = &column.card_ids[card_idx];
                            let Some(card) = self.cards.get(card_id) else {
                                continue;
                            };
                            let card_y = body_top + (card_idx as f32) * card_stride - scroll_y;
                            let card_rect = Rect::new(
                                col_x + COLUMN_INNER_PADDING,
                                card_y,
                                card_w,
                                CARD_HEIGHT,
                            );
                            if !card_rect.intersects(body_clip) {
                                continue;
                            }
                            visible_cards += 1;

                            let card_node_id = alloc_id(&mut next_id);
                            let is_focused =
                                board_interactive && self.focused_node_id == Some(card_node_id);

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
                                rect: Rect::new(
                                    card_rect.x + 10.0,
                                    card_rect.y + 8.0,
                                    card_w - 20.0,
                                    24.0,
                                ),
                                text: card.title.clone(),
                                color: palette.ink,
                                role: TextRole::CardTitle,
                                max_lines: 1,
                            });
                            commands.push(DrawCommand::Text {
                                rect: Rect::new(
                                    card_rect.x + 10.0,
                                    card_rect.y + 34.0,
                                    card_w - 20.0,
                                    22.0,
                                ),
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
                                let left_rect =
                                    Rect::new(card_rect.x + 10.0, move_y, move_btn_w, move_btn_h);
                                let left_id = alloc_id(&mut next_id);
                                let left_focused =
                                    board_interactive && self.focused_node_id == Some(left_id);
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
                                let right_focused =
                                    board_interactive && self.focused_node_id == Some(right_id);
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
                }
            }
        }

        let editor_overlay = self.editor.as_ref().map(|editor| {
            let dialog_w = (self.viewport_width - 32.0).clamp(280.0, 660.0);
            let dialog_h = (self.viewport_height - 24.0).clamp(260.0, 620.0);
            let dialog_x = (self.viewport_width - dialog_w) * 0.5;
            let dialog_y = (self.viewport_height - dialog_h) * 0.5;
            let dialog_rect = Rect::new(dialog_x, dialog_y, dialog_w, dialog_h);

            commands.push(DrawCommand::FillRect {
                rect: root_rect,
                color: palette.scrim,
                radius: 0.0,
            });
            commands.push(DrawCommand::FillRect {
                rect: dialog_rect,
                color: palette.surface,
                radius: 8.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: dialog_rect,
                color: palette.border,
                width: 1.5,
                radius: 8.0,
            });

            let dialog_id = alloc_id(&mut next_id);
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
            let inner_w = dialog_w - pad * 2.0;
            let header_y = dialog_y + 14.0;
            let copy_w = 104.0_f32.min(inner_w * 0.36);
            commands.push(DrawCommand::Text {
                rect: Rect::new(
                    dialog_x + pad,
                    header_y,
                    (inner_w - copy_w - 8.0).max(80.0),
                    26.0,
                ),
                text: if editor.is_dirty() {
                    "Редактор карточки · не сохранено".to_owned()
                } else {
                    "Редактор карточки".to_owned()
                },
                color: palette.ink,
                role: TextRole::ColumnHeading,
                max_lines: 1,
            });
            let copy_rect = Rect::new(
                dialog_x + pad + inner_w - copy_w,
                header_y - 4.0,
                copy_w,
                32.0,
            );
            let copy_id = alloc_id(&mut next_id);
            let copy_focused = self.focused_node_id == Some(copy_id);
            draw_button(
                &mut commands,
                copy_rect,
                "Копировать",
                palette,
                false,
                false,
                copy_focused,
            );
            semantics.push(SemanticNode {
                id: copy_id,
                parent_id: dialog_id,
                role: SemanticRole::Button,
                label: "Копировать текст карточки".to_owned(),
                value: String::new(),
                rect: copy_rect,
                focusable: true,
                focused: copy_focused,
                action: UiAction::CopyEditorText,
            });

            let title_label_y = header_y + 32.0;
            commands.push(DrawCommand::Text {
                rect: Rect::new(dialog_x + pad, title_label_y, inner_w, 18.0),
                text: "Заголовок".to_owned(),
                color: palette.muted,
                role: TextRole::Caption,
                max_lines: 1,
            });
            let title_rect = Rect::new(dialog_x + pad, title_label_y + 20.0, inner_w, 44.0);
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
                label: "Заголовок карточки".to_owned(),
                value: editor.title.clone(),
                rect: title_rect,
                focusable: true,
                focused: false,
                action: UiAction::None,
            });

            let desc_label_y = title_rect.bottom() + 12.0;
            commands.push(DrawCommand::Text {
                rect: Rect::new(dialog_x + pad, desc_label_y, inner_w, 18.0),
                text: format!(
                    "Описание ({} строк)",
                    editor.description.lines().count().max(1)
                ),
                color: palette.muted,
                role: TextRole::Caption,
                max_lines: 1,
            });

            let action_btn_h = if dialog_h < 340.0 { 38.0 } else { 44.0 };
            let footer_h = action_btn_h + 14.0;
            let move_row_h = if self.columns.len() > 1 { 38.0 } else { 0.0 };
            let desc_top = desc_label_y + 20.0;
            let desc_h = (dialog_rect.bottom() - footer_h - move_row_h - desc_top - 10.0).max(48.0);
            let description_rect = Rect::new(dialog_x + pad, desc_top, inner_w, desc_h);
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
                label: "Описание карточки".to_owned(),
                value: make_preview(&editor.description, 120),
                rect: description_rect,
                focusable: true,
                focused: false,
                action: UiAction::None,
            });

            let btn_y = dialog_rect.bottom() - action_btn_h - 12.0;
            let gap = 8.0;
            let avail_w = inner_w - gap * 3.0;
            let undo_w = (avail_w * 0.22).floor();
            let redo_w = (avail_w * 0.22).floor();
            let cancel_w = (avail_w * 0.24).floor();
            let save_w = avail_w - undo_w - redo_w - cancel_w;

            let undo_rect = Rect::new(dialog_x + pad, btn_y, undo_w, action_btn_h);
            let redo_rect = Rect::new(undo_rect.right() + gap, btn_y, redo_w, action_btn_h);
            let cancel_rect = Rect::new(redo_rect.right() + gap, btn_y, cancel_w, action_btn_h);
            let save_rect = Rect::new(cancel_rect.right() + gap, btn_y, save_w, action_btn_h);

            let undo_id = alloc_id(&mut next_id);
            let redo_id = alloc_id(&mut next_id);
            let cancel_id = alloc_id(&mut next_id);
            let save_id = alloc_id(&mut next_id);

            draw_button(
                &mut commands,
                undo_rect,
                "Назад",
                palette,
                false,
                !editor.undo_stack.is_empty(),
                self.focused_node_id == Some(undo_id),
            );
            draw_button(
                &mut commands,
                redo_rect,
                "Повтор",
                palette,
                false,
                !editor.redo_stack.is_empty(),
                self.focused_node_id == Some(redo_id),
            );
            draw_button(
                &mut commands,
                cancel_rect,
                "Отмена",
                palette,
                false,
                false,
                self.focused_node_id == Some(cancel_id),
            );
            draw_button(
                &mut commands,
                save_rect,
                "Сохранить",
                palette,
                true,
                false,
                self.focused_node_id == Some(save_id),
            );

            semantics.push(SemanticNode {
                id: undo_id,
                parent_id: dialog_id,
                role: SemanticRole::Button,
                label: "Назад".to_owned(),
                value: String::new(),
                rect: undo_rect,
                focusable: true,
                focused: self.focused_node_id == Some(undo_id),
                action: UiAction::EditorUndo,
            });
            semantics.push(SemanticNode {
                id: redo_id,
                parent_id: dialog_id,
                role: SemanticRole::Button,
                label: "Повтор".to_owned(),
                value: String::new(),
                rect: redo_rect,
                focusable: true,
                focused: self.focused_node_id == Some(redo_id),
                action: UiAction::EditorRedo,
            });
            semantics.push(SemanticNode {
                id: cancel_id,
                parent_id: dialog_id,
                role: SemanticRole::Button,
                label: "Отмена".to_owned(),
                value: String::new(),
                rect: cancel_rect,
                focusable: true,
                focused: self.focused_node_id == Some(cancel_id),
                action: UiAction::CancelEditor,
            });
            semantics.push(SemanticNode {
                id: save_id,
                parent_id: dialog_id,
                role: SemanticRole::Button,
                label: "Сохранить".to_owned(),
                value: String::new(),
                rect: save_rect,
                focusable: true,
                focused: self.focused_node_id == Some(save_id),
                action: UiAction::SaveEditor,
            });

            if self.columns.len() > 1
                && let Some(card) = self.cards.get(&editor.card_id)
                && let Some(cur_idx) = self.columns.iter().position(|c| c.id == card.column_id)
            {
                let next_idx = (cur_idx + 1) % self.columns.len();
                let target_col = self.columns[next_idx].id.clone();
                let move_rect = Rect::new(
                    dialog_x + pad,
                    description_rect.bottom() + 6.0,
                    inner_w,
                    34.0,
                );
                let move_id = alloc_id(&mut next_id);
                let move_focused = self.focused_node_id == Some(move_id);
                draw_button(
                    &mut commands,
                    move_rect,
                    &format!("Переместить в «{}»", self.columns[next_idx].name),
                    palette,
                    false,
                    false,
                    move_focused,
                );
                semantics.push(SemanticNode {
                    id: move_id,
                    parent_id: dialog_id,
                    role: SemanticRole::Button,
                    label: "Переместить в следующую колонку".to_owned(),
                    value: self.columns[next_idx].name.clone(),
                    rect: move_rect,
                    focusable: true,
                    focused: move_focused,
                    action: UiAction::MoveCard {
                        card_id: editor.card_id.clone(),
                        target_column: target_col,
                    },
                });
            }

            EditorOverlay {
                card_id: editor.card_id.clone(),
                title: editor.title.clone(),
                description: editor.description.clone(),
                title_rect,
                description_rect,
                can_undo: !editor.undo_stack.is_empty(),
                can_redo: !editor.redo_stack.is_empty(),
                dirty: editor.is_dirty(),
                text_sync_revision: editor.text_sync_revision,
            }
        });

        let qr_overlay = self.qr_scanner.as_ref().map(|qr| {
            let dialog_w = (self.viewport_width - 32.0).clamp(280.0, 520.0);
            let dialog_h = (self.viewport_height - 64.0).clamp(320.0, 520.0);
            let dialog_x = (self.viewport_width - dialog_w) * 0.5;
            let dialog_y = (self.viewport_height - dialog_h) * 0.5;
            let dialog_rect = Rect::new(dialog_x, dialog_y, dialog_w, dialog_h);

            commands.push(DrawCommand::FillRect {
                rect: root_rect,
                color: palette.scrim,
                radius: 0.0,
            });
            commands.push(DrawCommand::FillRect {
                rect: dialog_rect,
                color: palette.surface,
                radius: 8.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: dialog_rect,
                color: palette.border,
                width: 1.5,
                radius: 8.0,
            });

            let dialog_id = alloc_id(&mut next_id);
            semantics.push(SemanticNode {
                id: dialog_id,
                parent_id: root_id,
                role: SemanticRole::Dialog,
                label: "Сканер QR".to_owned(),
                value: qr.message.clone(),
                rect: dialog_rect,
                focusable: false,
                focused: false,
                action: UiAction::None,
            });

            let pad = 16.0;
            let inner_w = dialog_w - pad * 2.0;
            commands.push(DrawCommand::Text {
                rect: Rect::new(dialog_x + pad, dialog_y + 14.0, inner_w, 26.0),
                text: "Сканирование QR".to_owned(),
                color: palette.ink,
                role: TextRole::ColumnHeading,
                max_lines: 1,
            });
            commands.push(DrawCommand::Text {
                rect: Rect::new(dialog_x + pad, dialog_y + 46.0, inner_w, 42.0),
                text: qr.message.clone(),
                color: palette.muted,
                role: TextRole::CardBody,
                max_lines: 2,
            });
            let cancel_h = 44.0;
            let cancel_rect = Rect::new(
                dialog_x + pad,
                dialog_rect.bottom() - cancel_h - 14.0,
                inner_w,
                cancel_h,
            );
            let preview_top = dialog_y + 96.0;
            let preview_h = (cancel_rect.y - preview_top - 12.0).max(96.0);
            let preview_rect = Rect::new(dialog_x + pad, preview_top, inner_w, preview_h);
            commands.push(DrawCommand::FillRect {
                rect: preview_rect,
                color: palette.canvas,
                radius: 6.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: preview_rect,
                color: palette.accent,
                width: 1.5,
                radius: 6.0,
            });
            let cancel_id = alloc_id(&mut next_id);
            let cancel_focused = self.focused_node_id == Some(cancel_id);
            draw_button(
                &mut commands,
                cancel_rect,
                "Отмена сканирования",
                palette,
                false,
                false,
                cancel_focused,
            );
            semantics.push(SemanticNode {
                id: cancel_id,
                parent_id: dialog_id,
                role: SemanticRole::Button,
                label: "Отмена сканирования".to_owned(),
                value: String::new(),
                rect: cancel_rect,
                focusable: true,
                focused: cancel_focused,
                action: UiAction::CancelQrScan,
            });

            QrOverlay {
                preview_rect,
                phase: qr.phase,
                blocked: qr.blocked,
                message: qr.message.clone(),
            }
        });

        self.frame_seq = self.frame_seq.saturating_add(1);
        let layout_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        let telemetry = FrameTelemetry {
            frame_seq: self.frame_seq,
            layout_us,
            visible_columns,
            total_columns: self.columns.len(),
            visible_cards,
            total_cards: self.cards.len(),
            draw_commands: commands.len(),
            semantic_nodes: semantics.len(),
            idle_skips: self.idle_skips,
        };
        let frame = Frame {
            width: self.viewport_width,
            height: self.viewport_height,
            theme: self.theme,
            palette,
            commands,
            semantics,
            editor: editor_overlay,
            qr_overlay,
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
    highlighted: bool,
    focused: bool,
) {
    let fill = if primary {
        palette.accent
    } else if focused || highlighted {
        palette.selected
    } else {
        palette.canvas
    };
    let border = if focused || primary {
        palette.accent
    } else {
        palette.border
    };
    let text_color = if primary {
        palette.accent_ink
    } else {
        palette.ink
    };
    commands.push(DrawCommand::FillRect {
        rect,
        color: fill,
        radius: 6.0,
    });
    commands.push(DrawCommand::StrokeRect {
        rect,
        color: border,
        width: if focused { 2.5 } else { 1.0 },
        radius: 6.0,
    });
    commands.push(DrawCommand::Text {
        rect: Rect::new(
            rect.x + 6.0,
            rect.y + (rect.height - 20.0) * 0.5,
            (rect.width - 12.0).max(8.0),
            20.0,
        ),
        text: label.to_owned(),
        color: text_color,
        role: TextRole::Button,
        max_lines: 1,
    });
}

fn make_preview(description: &str, max_chars: usize) -> String {
    let first_line = description.lines().next().unwrap_or("");
    let mut out = String::new();
    for (idx, ch) in first_line.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}
