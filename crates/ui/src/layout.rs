use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use zedone_core::{replay::StateVersion, spaces::SpaceState};

use crate::{
    draw::{
        DrawCommand, EditorOverlay, Frame, FrameTelemetry, Rect, SemanticNode, SemanticRole,
        UiAction,
    },
    qr_scanner::{QrPhase, QrScannerState},
    state::{
        ActiveScreen, CardItem, ColumnItem, ConfirmModal, HistoryModal, MoveModal, PromptModal,
        SearchState, ServerCardComparison, SpaceSummary, TagItem, TagsViewState, TrashViewState,
    },
    style::{
        Palette, TextRole, Theme, ThemePreference, clamp_font_scale, font_scale_label,
        next_font_scale,
    },
    views::{
        RenderCtx, render_confirm_modal, render_editor_modal, render_history_modal,
        render_move_modal, render_prompt_modal, render_qr_overlay, render_search_screen,
        render_spaces_list, render_tags_screen, render_trash_screen,
    },
};

pub const TOPBAR_HEIGHT: f32 = 56.0;
pub const SPACES_BAR_HEIGHT: f32 = 38.0;
pub const BOARD_PADDING: f32 = 14.0;
pub const COLUMN_GAP: f32 = 14.0;
pub const COLUMN_HEADER_HEIGHT: f32 = 84.0;
pub const COLUMN_INNER_PADDING: f32 = 10.0;
pub const CARD_HEIGHT: f32 = 122.0;
pub const CARD_GAP: f32 = 10.0;
pub const BUTTON_HEIGHT: f32 = 34.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostViewState {
    Unconfigured,
    Unavailable { reason: String },
    Board,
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
    pub completed: bool,
    pub tags: Vec<String>,
    pub preview_mode: bool,
    pub undo_stack: Vec<(String, String)>,
    pub redo_stack: Vec<(String, String)>,
    pub text_sync_revision: u64,
    pub autosave_dirty: bool,
    pub last_edit_at: Option<Instant>,
    pub first_dirty_at: Option<Instant>,
    pub blocked: bool,
    pub error: Option<String>,
    pub link_error: Option<String>,
    pub server_comparison: Option<ServerCardComparison>,
    pub discard_warning: bool,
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
            completed: card.completed,
            tags: card.tags.clone(),
            preview_mode: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            text_sync_revision: 1,
            autosave_dirty: false,
            last_edit_at: None,
            first_dirty_at: None,
            blocked: false,
            error: None,
            link_error: None,
            server_comparison: None,
            discard_warning: false,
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

    pub fn pause_autosave(&mut self) {
        self.autosave_dirty = false;
        self.last_edit_at = None;
        self.first_dirty_at = None;
    }

    pub fn is_dirty(&self) -> bool {
        self.title != self.saved_title || self.description != self.saved_description
    }

    pub fn is_valid_title(&self) -> bool {
        !self.title.trim().is_empty()
    }

    pub fn should_autosave_now(&self, now: Instant) -> bool {
        if !self.autosave_dirty
            || self.session_id.is_none()
            || !self.is_valid_title()
            || self.blocked
            || self.server_comparison.is_some()
            || self.error.is_some()
        {
            return false;
        }
        let idle_ready = self
            .last_edit_at
            .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(500));
        let max_ready = self
            .first_dirty_at
            .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(2000));
        idle_ready || max_ready
    }

    fn note_edit(&mut self) {
        let now = Instant::now();
        self.autosave_dirty = self.is_dirty();
        self.last_edit_at = Some(now);
        if self.first_dirty_at.is_none() && self.autosave_dirty {
            self.first_dirty_at = Some(now);
        }
        if !self.autosave_dirty {
            self.first_dirty_at = None;
        }
        self.error = None;
        self.link_error = None;
        self.discard_warning = false;
    }

    pub fn set_title_from_input(&mut self, next: String) -> bool {
        if next == self.title {
            return false;
        }
        self.push_undo();
        self.title = next;
        self.note_edit();
        true
    }

    pub fn set_description_from_input(&mut self, next: String) -> bool {
        if next == self.description {
            return false;
        }
        self.push_undo();
        self.description = next;
        self.note_edit();
        true
    }

    pub fn mark_saved(&mut self, title: String, description: String, version: StateVersion) {
        self.saved_title = title;
        self.saved_description = description;
        self.version = version;
        self.error = None;
        self.blocked = false;
        self.server_comparison = None;
        self.discard_warning = false;
        self.autosave_dirty = self.is_dirty();
        if !self.autosave_dirty {
            self.first_dirty_at = None;
            self.last_edit_at = None;
        }
    }

    pub fn accept_server_version(&mut self, comp: ServerCardComparison) {
        self.title = comp.title.clone();
        self.description = comp.description.clone();
        self.saved_title = comp.title;
        self.saved_description = comp.description;
        self.version = comp.version;
        self.server_comparison = None;
        self.error = None;
        self.blocked = false;
        self.discard_warning = false;
        self.autosave_dirty = false;
        self.first_dirty_at = None;
        self.last_edit_at = None;
        self.text_sync_revision = self.text_sync_revision.saturating_add(1);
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
        self.note_edit();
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
        self.note_edit();
        true
    }
}

pub struct UiEngine {
    pub app_title: String,
    pub view_state: HostViewState,
    pub screen: ActiveScreen,
    pub(crate) panels: crate::panels::Page,
    pub spaces: Vec<SpaceSummary>,
    pub spaces_show_trash: bool,
    pub spaces_scroll_y: f32,
    pub active_space_id: Option<String>,
    pub space_name: String,
    pub backup_folder_label: Option<String>,
    pub theme_preference: ThemePreference,
    pub system_theme: Theme,
    pub theme: Theme,
    pub font_scale: f32,
    pub columns: Vec<ColumnItem>,
    pub cards: HashMap<String, CardItem>,
    pub tags: Vec<TagItem>,
    pub trashed_columns: Vec<ColumnItem>,
    pub trashed_cards: Vec<CardItem>,
    pub board_scroll_x: f32,
    pub column_scroll_y: Vec<f32>,
    pub saved_scroll: HashMap<String, (f32, Vec<f32>)>,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub editor: Option<EditorState>,
    pub history_modal: Option<HistoryModal>,
    pub move_modal: Option<MoveModal>,
    pub prompt_modal: Option<PromptModal>,
    pub confirm_modal: Option<ConfirmModal>,
    pub search: SearchState,
    pub trash: TrashViewState,
    pub tags_view: TagsViewState,
    pub qr_scanner: Option<QrScannerState>,
    pub status_message: String,
    pub focused_node_id: Option<u32>,
    pub focus_return_label: Option<String>,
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
            screen: ActiveScreen::Board,
            panels: Default::default(),
            spaces: Vec::new(),
            spaces_show_trash: false,
            spaces_scroll_y: 0.0,
            active_space_id: None,
            space_name: String::from("ZeDone"),
            backup_folder_label: None,
            theme_preference: ThemePreference::System,
            system_theme: Theme::Light,
            theme: Theme::Light,
            font_scale: 1.0,
            columns: Vec::new(),
            cards: HashMap::new(),
            tags: Vec::new(),
            trashed_columns: Vec::new(),
            trashed_cards: Vec::new(),
            board_scroll_x: 0.0,
            column_scroll_y: Vec::new(),
            saved_scroll: HashMap::new(),
            viewport_width: 1280.0,
            viewport_height: 800.0,
            editor: None,
            history_modal: None,
            move_modal: None,
            prompt_modal: None,
            confirm_modal: None,
            search: SearchState::default(),
            trash: TrashViewState::default(),
            tags_view: TagsViewState::default(),
            qr_scanner: None,
            status_message: String::new(),
            focused_node_id: None,
            focus_return_label: None,
            show_hide_button: true,
            dirty: true,
            frame_seq: 0,
            idle_skips: 0,
            last_frame: None,
        }
    }

    pub fn has_modal(&self) -> bool {
        self.editor.is_some()
            || self.history_modal.is_some()
            || self.move_modal.is_some()
            || self.prompt_modal.is_some()
            || self.confirm_modal.is_some()
            || self.qr_scanner.is_some()
    }

    pub fn active_spaces(&self) -> Vec<&SpaceSummary> {
        self.spaces
            .iter()
            .filter(|s| s.state != SpaceState::Trashed)
            .collect()
    }

    pub fn capture_focus_return(&mut self) {
        if let Some(id) = self.focused_node_id
            && let Some(frame) = &self.last_frame
            && let Some(node) = frame.semantics.iter().find(|n| n.id == id)
        {
            self.focus_return_label = Some(node.label.clone());
        }
    }

    pub fn restore_focus_by_label(&mut self) {
        let Some(label) = self.focus_return_label.take() else {
            self.focused_node_id = None;
            self.mark_dirty();
            return;
        };
        let frame = self.render_now();
        self.focused_node_id = frame
            .semantics
            .iter()
            .find(|n| n.focusable && n.label == label)
            .map(|n| n.id);
        self.mark_dirty();
    }

    pub fn save_current_space_scroll(&mut self) {
        if let Some(id) = self.active_space_id.clone() {
            self.saved_scroll
                .insert(id, (self.board_scroll_x, self.column_scroll_y.clone()));
        }
    }

    pub fn set_view_state(&mut self, state: HostViewState) {
        if self.view_state != state {
            self.view_state = state;
            if !matches!(self.view_state, HostViewState::Board) {
                self.editor = None;
                self.history_modal = None;
                self.move_modal = None;
                self.prompt_modal = None;
                self.confirm_modal = None;
                self.columns.clear();
                self.cards.clear();
                self.tags.clear();
                self.trashed_columns.clear();
                self.trashed_cards.clear();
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
        cards: HashMap<String, CardItem>,
    ) {
        self.set_board_with_extras(
            space_name,
            columns,
            cards,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    }

    pub fn set_board_with_extras(
        &mut self,
        space_name: String,
        columns: Vec<ColumnItem>,
        cards: HashMap<String, CardItem>,
        tags: Vec<TagItem>,
        trashed_columns: Vec<ColumnItem>,
        trashed_cards: Vec<CardItem>,
    ) {
        let same_space = self
            .active_space_id
            .as_ref()
            .is_some_and(|id| self.saved_scroll.contains_key(id) && self.space_name == space_name);
        let prev_x = self.board_scroll_x;
        let prev_col_y: HashMap<String, f32> = self
            .columns
            .iter()
            .zip(self.column_scroll_y.iter().copied())
            .map(|(col, y)| (col.id.clone(), y))
            .collect();

        self.view_state = HostViewState::Board;
        self.space_name = space_name;
        let mut next_col_y = vec![0.0; columns.len()];
        if let Some(space_id) = &self.active_space_id
            && let Some((saved_x, saved_ys)) = self.saved_scroll.get(space_id)
            && !same_space
        {
            self.board_scroll_x = *saved_x;
            for (idx, slot) in next_col_y.iter_mut().enumerate() {
                if let Some(&y) = saved_ys.get(idx) {
                    *slot = y;
                }
            }
        } else {
            self.board_scroll_x = prev_x;
            for (idx, col) in columns.iter().enumerate() {
                if let Some(&y) = prev_col_y.get(&col.id) {
                    next_col_y[idx] = y;
                }
            }
        }
        self.columns = columns;
        self.cards = cards;
        self.tags = tags;
        self.trashed_columns = trashed_columns;
        self.trashed_cards = trashed_cards;
        self.column_scroll_y = next_col_y;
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

    pub fn set_font_scale(&mut self, scale: f32) {
        let clamped = clamp_font_scale(scale);
        if (self.font_scale - clamped).abs() > 0.005 {
            self.font_scale = clamped;
            self.clamp_scroll();
            self.mark_dirty();
        }
    }

    pub fn cycle_font_scale(&mut self) {
        let next = next_font_scale(self.font_scale);
        self.font_scale = next;
        self.status_message = format!("Масштаб шрифта: {}", font_scale_label(next));
        self.clamp_scroll();
        self.mark_dirty();
    }

    pub fn resolved_theme(&self) -> Theme {
        self.theme_preference.resolve(self.system_theme)
    }

    pub fn set_system_theme(&mut self, system_theme: Theme) -> bool {
        let prev_system = self.system_theme;
        let prev_theme = self.theme;
        self.system_theme = system_theme;
        let resolved = self.resolved_theme();
        self.theme = resolved;
        if self.theme_preference == ThemePreference::System
            && prev_theme != resolved
            && is_theme_status_message(&self.status_message)
        {
            self.status_message = self.theme_preference.status_label(resolved).to_owned();
        }
        let changed = prev_system != system_theme || prev_theme != resolved;
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub fn set_theme_preference(&mut self, preference: ThemePreference) {
        let resolved = preference.resolve(self.system_theme);
        if self.theme_preference != preference || self.theme != resolved {
            self.theme_preference = preference;
            self.theme = resolved;
            self.status_message = preference.status_label(resolved).to_owned();
            self.mark_dirty();
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.set_theme_preference(ThemePreference::from_theme(theme));
    }

    pub fn toggle_theme(&mut self) {
        self.set_theme_preference(self.theme_preference.next(self.system_theme));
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

    pub fn card_height(&self) -> f32 {
        (CARD_HEIGHT * self.font_scale.min(1.35)).round()
    }

    pub fn column_header_height(&self) -> f32 {
        (COLUMN_HEADER_HEIGHT * self.font_scale.min(1.25)).round()
    }

    fn status_copy(&self) -> String {
        let theme_label = self.theme_preference.status_label(self.resolved_theme());
        if !self.status_message.is_empty() {
            self.status_message.clone()
        } else if self.screen == ActiveScreen::Panel {
            self.app_title.clone()
        } else if let Some(folder) = &self.backup_folder_label {
            format!("{theme_label} · Копии: {folder}")
        } else {
            format!("{theme_label} · {} колонок", self.columns.len())
        }
    }

    fn status_multiline(&self) -> bool {
        if self.viewport_width >= 780.0 {
            return false;
        }
        let status = self.status_copy();
        let avail = (self.viewport_width - BOARD_PADDING * 2.0).max(80.0);
        let approx_char_w = 6.2 * self.font_scale.min(1.5);
        (status.chars().count() as f32) * approx_char_w > avail
    }

    pub fn topbar_height(&self) -> f32 {
        let extra = if self.status_multiline() { 16.0 } else { 0.0 };
        if !matches!(self.view_state, HostViewState::Board) {
            return 96.0 + extra;
        }
        if self.screen != ActiveScreen::Panel && self.viewport_width < 780.0 {
            132.0 + extra
        } else {
            96.0 + extra
        }
    }

    fn content_top(&self) -> f32 {
        let topbar = self.topbar_height();
        if matches!(self.view_state, HostViewState::Board)
            && self.screen == ActiveScreen::Board
            && !self.active_spaces().is_empty()
        {
            topbar + SPACES_BAR_HEIGHT
        } else {
            topbar
        }
    }

    pub fn column_width(&self) -> f32 {
        if self.viewport_width < 480.0 {
            (self.viewport_width - BOARD_PADDING * 2.0).clamp(240.0, 320.0)
        } else {
            (296.0 * self.font_scale.min(1.25))
                .round()
                .clamp(260.0, 360.0)
        }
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
            - self.column_header_height()
            - COLUMN_INNER_PADDING)
            .max(100.0)
    }

    pub fn max_column_scroll_y(&self, column_index: usize) -> f32 {
        let Some(column) = self.columns.get(column_index) else {
            return 0.0;
        };
        if column.card_ids.is_empty() {
            return 0.0;
        }
        let ch = self.card_height();
        let content = (column.card_ids.len() as f32) * ch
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
        self.spaces_scroll_y = self.spaces_scroll_y.max(0.0);
        self.search.scroll_y = self.search.scroll_y.max(0.0);
        self.trash.scroll_y = self.trash.scroll_y.max(0.0);
        self.tags_view.scroll_y = self.tags_view.scroll_y.max(0.0);
        if let Some(history) = self.history_modal.as_mut() {
            history.scroll_y = history.scroll_y.max(0.0);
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
        if self.screen != ActiveScreen::Panel && !matches!(self.view_state, HostViewState::Board) {
            return false;
        }
        if let Some(history) = self.history_modal.as_mut() {
            if dy.abs() > 0.01 {
                let next = (history.scroll_y + dy).max(0.0);
                if (next - history.scroll_y).abs() > 0.01 {
                    history.scroll_y = next;
                    self.mark_dirty();
                    return true;
                }
            }
            return false;
        }
        if self.has_modal() {
            return false;
        }
        match self.screen {
            ActiveScreen::Panel => {
                let next = (self.panels.scroll + dy).clamp(0., self.panels.max_scroll(self));
                if next == self.panels.scroll {
                    return false;
                }
                self.panels.scroll = next;
                self.mark_dirty();
                return true;
            }
            ActiveScreen::SpacesList => {
                if dy.abs() > 0.01 {
                    let next = (self.spaces_scroll_y + dy).max(0.0);
                    if (next - self.spaces_scroll_y).abs() > 0.01 {
                        self.spaces_scroll_y = next;
                        self.mark_dirty();
                        return true;
                    }
                }
                return false;
            }
            ActiveScreen::Search => {
                if dy.abs() > 0.01 {
                    let next = (self.search.scroll_y + dy).max(0.0);
                    if (next - self.search.scroll_y).abs() > 0.01 {
                        self.search.scroll_y = next;
                        self.mark_dirty();
                        return true;
                    }
                }
                return false;
            }
            ActiveScreen::Trash => {
                if dy.abs() > 0.01 {
                    let next = (self.trash.scroll_y + dy).max(0.0);
                    if (next - self.trash.scroll_y).abs() > 0.01 {
                        self.trash.scroll_y = next;
                        self.mark_dirty();
                        return true;
                    }
                }
                return false;
            }
            ActiveScreen::Tags => {
                if dy.abs() > 0.01 {
                    let next = (self.tags_view.scroll_y + dy).max(0.0);
                    if (next - self.tags_view.scroll_y).abs() > 0.01 {
                        self.tags_view.scroll_y = next;
                        self.mark_dirty();
                        return true;
                    }
                }
                return false;
            }
            ActiveScreen::Board => {}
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
        if self.has_modal()
            || self.screen != ActiveScreen::Board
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
        if self.screen == ActiveScreen::Panel
            && !self.has_modal()
            && let Some(current) = frame
                .semantics
                .iter()
                .find(|node| Some(node.id) == self.focused_node_id)
            && let UiAction::PanelRow { generation, index } = current.action
            && generation == self.panels.generation
            && let Some((next, scroll)) = self.panels.focus_scroll(self, index, forward)
        {
            self.panels.scroll = scroll;
            self.focused_node_id = Some(current.id - index as u32 + next);
            self.mark_dirty();
            return true;
        }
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
        self.theme = self.resolved_theme();
        let palette = self.theme.palette();
        let mut commands = Vec::with_capacity(320);
        let mut semantics = Vec::with_capacity(128);
        let mut next_id = 1u32;

        let root_rect = Rect::new(0.0, 0.0, self.viewport_width, self.viewport_height);
        let root_id = alloc_id(&mut next_id);
        let window_label = match &self.view_state {
            HostViewState::Board if !self.active_spaces().is_empty() => {
                format!("{} · {}", self.app_title, self.space_name)
            }
            _ => self.app_title.clone(),
        };
        semantics.push(SemanticNode {
            id: root_id,
            parent_id: 0,
            role: SemanticRole::Window,
            label: window_label,
            value: self.theme_preference.status_label(self.theme).to_owned(),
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
            self.viewport_width < 780.0 && matches!(self.view_state, HostViewState::Board);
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

        let base_interactive = !self.has_modal();
        let scale_caption = font_scale_label(self.font_scale);
        let next_theme = self.theme_preference.next(self.system_theme);
        let mut utility_actions: Vec<(String, String, f32, UiAction)> = vec![
            (
                scale_caption.clone(),
                format!("Масштаб шрифта: {scale_caption}"),
                54.0,
                UiAction::CycleFontScale,
            ),
            (
                next_theme.button_label().to_owned(),
                format!("Переключить тему: {}", next_theme.accessible_target_label()),
                74.0,
                UiAction::ToggleTheme,
            ),
        ];
        if self.show_hide_button {
            utility_actions.push((
                "Скрыть".to_owned(),
                "Скрыть окно в трей".to_owned(),
                68.0,
                UiAction::HideWindow,
            ));
        }

        let btn_gap = 6.0;
        let row1_btn_y = 6.0;
        let row1_btn_h = 32.0;
        let mut placed_buttons: Vec<(Rect, String, String, bool, UiAction)> = Vec::new();
        let mut cursor_right = self.viewport_width - BOARD_PADDING;
        let mut top_row = Vec::new();
        for (caption, a11y_label, width, action) in utility_actions.into_iter().rev() {
            let next_left = cursor_right - width;
            top_row.push((
                Rect::new(next_left.max(BOARD_PADDING), row1_btn_y, width, row1_btn_h),
                caption,
                a11y_label,
                false,
                action,
            ));
            cursor_right = next_left - btn_gap;
        }
        top_row.reverse();
        let title_max_x = top_row
            .first()
            .map_or(self.viewport_width - BOARD_PADDING, |(r, _, _, _, _)| {
                r.x - 10.0
            });
        placed_buttons.extend(top_row);

        let status_multiline = self.status_multiline();
        let status_extra = if status_multiline { 16.0 } else { 0.0 };
        let action_row1_y = 60.0 + status_extra;
        let action_row2_y = 96.0 + status_extra;

        if matches!(self.view_state, HostViewState::Board) || self.screen == ActiveScreen::Panel {
            let has_space = self.active_space_id.is_some();
            let mut primary_row: Vec<(String, String, f32, bool, UiAction)> = vec![(
                if compact_toolbar {
                    "Список"
                } else {
                    "Пространства"
                }
                .to_owned(),
                "Список пространств".to_owned(),
                if compact_toolbar { 72.0 } else { 104.0 },
                self.screen == ActiveScreen::SpacesList,
                UiAction::OpenSpacesView,
            )];
            if has_space {
                primary_row.push((
                    if compact_toolbar {
                        "+ Кол."
                    } else {
                        "+ Колонка"
                    }
                    .to_owned(),
                    "Создать колонку".to_owned(),
                    if compact_toolbar { 70.0 } else { 86.0 },
                    false,
                    UiAction::OpenCreateColumn,
                ));
            }
            primary_row.push((
                "Поиск".to_owned(),
                "Поиск карточек".to_owned(),
                68.0,
                self.screen == ActiveScreen::Search,
                UiAction::OpenSearch,
            ));
            if has_space {
                primary_row.push((
                    "Теги".to_owned(),
                    "Теги пространства".to_owned(),
                    if compact_toolbar { 58.0 } else { 62.0 },
                    self.screen == ActiveScreen::Tags,
                    UiAction::OpenTags,
                ));
                primary_row.push((
                    "Корзина".to_owned(),
                    "Корзина пространства".to_owned(),
                    if compact_toolbar { 88.0 } else { 76.0 },
                    self.screen == ActiveScreen::Trash,
                    UiAction::OpenTrash,
                ));
            }

            let mut host_row: Vec<(String, String, f32, bool, UiAction)> = vec![
                (
                    if compact_toolbar {
                        "Обн."
                    } else {
                        "Обновить"
                    }
                    .to_owned(),
                    "Обновить пространство".to_owned(),
                    if compact_toolbar { 58.0 } else { 78.0 },
                    false,
                    UiAction::Refresh,
                ),
                (
                    "Связь".to_owned(),
                    "Доступ, устройства и конфликты".to_owned(),
                    if compact_toolbar { 68.0 } else { 64.0 },
                    false,
                    UiAction::OpenConnections,
                ),
                (
                    if compact_toolbar {
                        "Настр."
                    } else {
                        "Настройки"
                    }
                    .to_owned(),
                    "Настройки".to_owned(),
                    if compact_toolbar { 74.0 } else { 92.0 },
                    false,
                    UiAction::OpenAdministration,
                ),
                (
                    "Импорт".to_owned(),
                    "Импортировать архив пространства".to_owned(),
                    if compact_toolbar { 78.0 } else { 72.0 },
                    false,
                    UiAction::ImportArchive,
                ),
            ];
            if has_space {
                host_row.push((
                    "Экспорт".to_owned(),
                    "Экспортировать архив пространства".to_owned(),
                    if compact_toolbar { 84.0 } else { 74.0 },
                    false,
                    UiAction::ExportArchive,
                ));
            }

            if self.screen == ActiveScreen::Panel {
                primary_row = vec![
                    (
                        "Назад".into(),
                        "Назад".into(),
                        84.,
                        false,
                        UiAction::PanelBack,
                    ),
                    (
                        "Связь".into(),
                        "Доступ, устройства и конфликты".into(),
                        84.,
                        true,
                        UiAction::OpenConnections,
                    ),
                    (
                        "QR".into(),
                        if cfg!(target_os = "android") {
                            "Сканировать QR"
                        } else {
                            "Вставить текст QR"
                        }
                        .into(),
                        56.,
                        false,
                        UiAction::StartQrScan,
                    ),
                ];
                if self.panels.admin {
                    primary_row.truncate(1);
                    primary_row.push((
                        "Настройки".into(),
                        "Настройки".into(),
                        108.,
                        true,
                        UiAction::OpenAdministration,
                    ));
                }
                host_row.clear();
            }
            if compact_toolbar && self.screen != ActiveScreen::Panel {
                place_distributed_row(
                    &mut placed_buttons,
                    primary_row,
                    BOARD_PADDING,
                    self.viewport_width - BOARD_PADDING,
                    action_row1_y,
                    32.0,
                    btn_gap,
                );
                place_distributed_row(
                    &mut placed_buttons,
                    host_row,
                    BOARD_PADDING,
                    self.viewport_width - BOARD_PADDING,
                    action_row2_y,
                    32.0,
                    btn_gap,
                );
            } else {
                primary_row.extend(host_row);
                place_distributed_row(
                    &mut placed_buttons,
                    primary_row,
                    BOARD_PADDING,
                    self.viewport_width - BOARD_PADDING,
                    action_row1_y,
                    32.0,
                    btn_gap,
                );
            }
        } else {
            placed_buttons.push((
                Rect::new(BOARD_PADDING, action_row1_y, 120., 32.),
                "Настройки".into(),
                "Настройки".into(),
                false,
                UiAction::OpenAdministration,
            ));
        }

        let title_rect = Rect::new(
            BOARD_PADDING,
            8.0,
            (title_max_x - BOARD_PADDING).max(80.0),
            28.0,
        );
        let subtitle_rect = Rect::new(
            BOARD_PADDING,
            40.0,
            (self.viewport_width - BOARD_PADDING * 2.0).max(80.0),
            if status_multiline { 34.0 } else { 18.0 },
        );

        let heading_text = match &self.view_state {
            _ if self.screen == ActiveScreen::Panel => self.panels.title.clone(),
            HostViewState::Unconfigured => format!("{} · Настройка", self.app_title),
            HostViewState::Unavailable { .. } => format!("{} · Обслуживание", self.app_title),
            HostViewState::Board if self.screen == ActiveScreen::SpacesList => {
                format!("{} · Пространства", self.app_title)
            }
            HostViewState::Board if self.active_spaces().is_empty() => self.app_title.clone(),
            HostViewState::Board => format!("{} ({})", self.space_name, self.cards.len()),
        };
        commands.push(DrawCommand::Text {
            rect: title_rect,
            text: heading_text.clone(),
            color: palette.ink,
            role: TextRole::DisplayTitle,
            max_lines: 1,
        });
        let status_copy = self.status_copy();
        commands.push(DrawCommand::Text {
            rect: subtitle_rect,
            text: status_copy.clone(),
            color: palette.muted,
            role: TextRole::Caption,
            max_lines: if status_multiline { 2 } else { 1 },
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

        for (rect, caption, a11y_label, highlighted, action) in placed_buttons {
            let btn_id = alloc_id(&mut next_id);
            let focused = base_interactive && self.focused_node_id == Some(btn_id);
            draw_button(
                &mut commands,
                rect,
                &caption,
                palette,
                false,
                highlighted,
                focused,
            );
            if base_interactive {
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
        let mut editor_overlay: Option<EditorOverlay> = None;

        let content = if self.screen == ActiveScreen::Panel {
            &HostViewState::Board
        } else {
            &self.view_state
        };
        match content {
            HostViewState::Unconfigured => {
                self.render_unconfigured(
                    root_id,
                    topbar_h,
                    palette,
                    &mut commands,
                    &mut semantics,
                    &mut next_id,
                );
            }
            HostViewState::Unavailable { reason } => {
                self.render_unavailable(
                    root_id,
                    topbar_h,
                    reason,
                    palette,
                    &mut commands,
                    &mut semantics,
                    &mut next_id,
                );
            }
            HostViewState::Board => match self.screen {
                ActiveScreen::Panel => {
                    let mut ctx = RenderCtx {
                        palette,
                        commands: &mut commands,
                        semantics: &mut semantics,
                        next_id: &mut next_id,
                        focused_node_id: self.focused_node_id,
                        interactive: base_interactive,
                        font_scale: self.font_scale,
                    };
                    self.panels.render(self, root_id, &mut ctx);
                }
                ActiveScreen::SpacesList => {
                    let mut ctx = RenderCtx {
                        palette,
                        commands: &mut commands,
                        semantics: &mut semantics,
                        next_id: &mut next_id,
                        focused_node_id: self.focused_node_id,
                        interactive: base_interactive,
                        font_scale: self.font_scale,
                    };
                    render_spaces_list(self, root_id, topbar_h, &mut ctx);
                }
                ActiveScreen::Search => {
                    let mut ctx = RenderCtx {
                        palette,
                        commands: &mut commands,
                        semantics: &mut semantics,
                        next_id: &mut next_id,
                        focused_node_id: self.focused_node_id,
                        interactive: base_interactive,
                        font_scale: self.font_scale,
                    };
                    let mut ov =
                        render_search_screen(self, &self.search, root_id, topbar_h, &mut ctx);
                    if !base_interactive {
                        ov.read_only_preview = true;
                    }
                    editor_overlay = Some(ov);
                }
                ActiveScreen::Trash => {
                    let mut ctx = RenderCtx {
                        palette,
                        commands: &mut commands,
                        semantics: &mut semantics,
                        next_id: &mut next_id,
                        focused_node_id: self.focused_node_id,
                        interactive: base_interactive,
                        font_scale: self.font_scale,
                    };
                    render_trash_screen(self, &self.trash, root_id, topbar_h, &mut ctx);
                }
                ActiveScreen::Tags => {
                    let mut ctx = RenderCtx {
                        palette,
                        commands: &mut commands,
                        semantics: &mut semantics,
                        next_id: &mut next_id,
                        focused_node_id: self.focused_node_id,
                        interactive: base_interactive,
                        font_scale: self.font_scale,
                    };
                    render_tags_screen(self, &self.tags_view, root_id, topbar_h, &mut ctx);
                }
                ActiveScreen::Board => {
                    let (vc, vcards) = self.render_board_screen(
                        root_id,
                        topbar_h,
                        palette,
                        base_interactive,
                        &mut commands,
                        &mut semantics,
                        &mut next_id,
                    );
                    visible_columns = vc;
                    visible_cards = vcards;
                }
            },
        }

        let top_above_editor = self.history_modal.is_some()
            || self.move_modal.is_some()
            || self.prompt_modal.is_some()
            || self.confirm_modal.is_some()
            || self.qr_scanner.is_some();

        if let Some(editor) = &self.editor {
            let mut ctx = RenderCtx {
                palette,
                commands: &mut commands,
                semantics: &mut semantics,
                next_id: &mut next_id,
                focused_node_id: self.focused_node_id,
                interactive: !top_above_editor,
                font_scale: self.font_scale,
            };
            let mut ov = render_editor_modal(self, editor, root_id, &mut ctx);
            if top_above_editor {
                ov.read_only_preview = true;
            }
            editor_overlay = Some(ov);
        }

        if let Some(history) = &self.history_modal {
            let interactive = self.move_modal.is_none()
                && self.prompt_modal.is_none()
                && self.confirm_modal.is_none()
                && self.qr_scanner.is_none();
            let mut ctx = RenderCtx {
                palette,
                commands: &mut commands,
                semantics: &mut semantics,
                next_id: &mut next_id,
                focused_node_id: self.focused_node_id,
                interactive,
                font_scale: self.font_scale,
            };
            render_history_modal(self, history, root_id, &mut ctx);
        }

        if let Some(move_modal) = &self.move_modal {
            let interactive = self.prompt_modal.is_none()
                && self.confirm_modal.is_none()
                && self.qr_scanner.is_none();
            let mut ctx = RenderCtx {
                palette,
                commands: &mut commands,
                semantics: &mut semantics,
                next_id: &mut next_id,
                focused_node_id: self.focused_node_id,
                interactive,
                font_scale: self.font_scale,
            };
            render_move_modal(self, move_modal, root_id, &mut ctx);
        }

        if let Some(prompt) = &self.prompt_modal {
            let interactive = self.confirm_modal.is_none() && self.qr_scanner.is_none();
            let mut ctx = RenderCtx {
                palette,
                commands: &mut commands,
                semantics: &mut semantics,
                next_id: &mut next_id,
                focused_node_id: self.focused_node_id,
                interactive,
                font_scale: self.font_scale,
            };
            let mut ov = render_prompt_modal(self, prompt, root_id, &mut ctx);
            if !interactive {
                ov.read_only_preview = true;
            }
            editor_overlay = Some(ov);
        }

        if let Some(confirm) = &self.confirm_modal {
            let interactive = self.qr_scanner.is_none();
            let mut ctx = RenderCtx {
                palette,
                commands: &mut commands,
                semantics: &mut semantics,
                next_id: &mut next_id,
                focused_node_id: self.focused_node_id,
                interactive,
                font_scale: self.font_scale,
            };
            render_confirm_modal(self, confirm, root_id, &mut ctx);
        }

        let qr_overlay = self.qr_scanner.as_ref().map(|qr| {
            let mut ctx = RenderCtx {
                palette,
                commands: &mut commands,
                semantics: &mut semantics,
                next_id: &mut next_id,
                focused_node_id: self.focused_node_id,
                interactive: true,
                font_scale: self.font_scale,
            };
            render_qr_overlay(self, qr, root_id, &mut ctx)
        });

        self.frame_seq = self.frame_seq.saturating_add(1);
        let layout_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        let total_columns = self.columns.len();
        let total_cards = self.cards.len();
        let telemetry = FrameTelemetry {
            frame_seq: self.frame_seq,
            layout_us,
            visible_columns,
            total_columns,
            offscreen_columns_skipped: total_columns.saturating_sub(visible_columns),
            visible_cards,
            total_cards,
            offscreen_cards_skipped: total_cards.saturating_sub(visible_cards),
            draw_commands: commands.len(),
            semantic_nodes: semantics.len(),
            idle_skips: self.idle_skips,
            font_scale_pct: (self.font_scale * 100.0).round() as u16,
        };
        let frame = Frame {
            width: self.viewport_width,
            height: self.viewport_height,
            font_scale: self.font_scale,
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

    fn render_unconfigured(
        &self,
        root_id: u32,
        topbar_h: f32,
        palette: Palette,
        commands: &mut Vec<DrawCommand>,
        semantics: &mut Vec<SemanticNode>,
        next_id: &mut u32,
    ) {
        let panel_w = (self.viewport_width - 48.0).clamp(296.0, 520.0);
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
            rect: Rect::new(
                panel_rect.x + 20.0,
                panel_rect.y + 56.0,
                panel_w - 40.0,
                48.0,
            ),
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
        let btn_id = alloc_id(next_id);
        let focused = self.focused_node_id == Some(btn_id);
        draw_button(
            commands,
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

    #[allow(clippy::too_many_arguments)]
    fn render_unavailable(
        &self,
        root_id: u32,
        topbar_h: f32,
        reason: &str,
        palette: Palette,
        commands: &mut Vec<DrawCommand>,
        semantics: &mut Vec<SemanticNode>,
        next_id: &mut u32,
    ) {
        let panel_w = (self.viewport_width - 48.0).clamp(296.0, 560.0);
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
            text: reason.to_owned(),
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
        let retry_id = alloc_id(next_id);
        let focused = self.focused_node_id == Some(retry_id);
        draw_button(
            commands,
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

    #[allow(clippy::too_many_arguments)]
    fn render_board_screen(
        &self,
        root_id: u32,
        topbar_h: f32,
        palette: Palette,
        board_interactive: bool,
        commands: &mut Vec<DrawCommand>,
        semantics: &mut Vec<SemanticNode>,
        next_id: &mut u32,
    ) -> (usize, usize) {
        let active_spaces = self.active_spaces();
        if !active_spaces.is_empty() {
            let strip_rect = Rect::new(0.0, topbar_h, self.viewport_width, SPACES_BAR_HEIGHT);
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
            for space in &active_spaces {
                let tab_w = ((space.name.chars().count() as f32) * 8.5 + 24.0).clamp(80.0, 200.0);
                if tab_x + tab_w > self.viewport_width - BOARD_PADDING {
                    break;
                }
                let tab_rect = Rect::new(tab_x, topbar_h + 4.0, tab_w, 30.0);
                let active = self.active_space_id.as_deref() == Some(space.id.as_str());
                let tab_id = alloc_id(next_id);
                let focused = board_interactive && self.focused_node_id == Some(tab_id);
                draw_button(
                    commands,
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
        if active_spaces.is_empty() {
            let panel_w = (self.viewport_width - 48.0).clamp(296.0, 480.0);
            let panel_h = 180.0;
            let panel_rect = Rect::new(
                (self.viewport_width - panel_w) * 0.5,
                board_top + 40.0,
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
            let create_id = alloc_id(next_id);
            let focused = board_interactive && self.focused_node_id == Some(create_id);
            draw_button(
                commands,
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
            return (0, 0);
        }

        if self.columns.is_empty() {
            let panel_w = (self.viewport_width - 48.0).clamp(296.0, 460.0);
            let panel_h = 154.0;
            let panel_rect = Rect::new(
                (self.viewport_width - panel_w) * 0.5,
                board_top + 36.0,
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
                    26.0,
                ),
                text: "В этом пространстве ещё нет колонок".to_owned(),
                color: palette.ink,
                role: TextRole::ColumnHeading,
                max_lines: 1,
            });
            let btn_rect = Rect::new(
                panel_rect.x + 20.0,
                panel_rect.bottom() - BUTTON_HEIGHT - 20.0,
                190.0_f32.min(panel_w - 40.0),
                BUTTON_HEIGHT,
            );
            let btn_id = alloc_id(next_id);
            let focused = board_interactive && self.focused_node_id == Some(btn_id);
            draw_button(
                commands,
                btn_rect,
                "Создать колонку",
                palette,
                true,
                false,
                focused,
            );
            if board_interactive {
                semantics.push(SemanticNode {
                    id: btn_id,
                    parent_id: root_id,
                    role: SemanticRole::Button,
                    label: "Создать первую колонку".to_owned(),
                    value: String::new(),
                    rect: btn_rect,
                    focusable: true,
                    focused,
                    action: UiAction::OpenCreateColumn,
                });
            }
            return (0, 0);
        }

        let mut visible_columns = 0usize;
        let mut visible_cards = 0usize;
        let tag_names: HashMap<&str, &str> = self
            .tags
            .iter()
            .map(|t| (t.id.as_str(), t.name.as_str()))
            .collect();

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
        let col_header_h = self.column_header_height();
        let body_top = col_top + col_header_h;
        let body_h = (col_h - col_header_h - COLUMN_INNER_PADDING).max(60.0);
        let card_w = (col_w - COLUMN_INNER_PADDING * 2.0).max(120.0);
        let card_h = self.card_height();
        let card_stride = card_h + CARD_GAP;

        let first_col = ((self.board_scroll_x - BOARD_PADDING) / col_stride)
            .floor()
            .max(0.0) as usize;
        let last_col = (((self.board_scroll_x + self.viewport_width) - BOARD_PADDING) / col_stride)
            .ceil()
            .max(0.0) as usize;
        let end_col = last_col.min(self.columns.len());

        for col_idx in first_col..end_col {
            let col_x = BOARD_PADDING + (col_idx as f32) * col_stride - self.board_scroll_x;
            let col_rect = Rect::new(col_x, col_top, col_w, col_h);
            if !col_rect.intersects(board_clip) {
                continue;
            }
            visible_columns += 1;
            let column = &self.columns[col_idx];
            let col_node_id = alloc_id(next_id);

            commands.push(DrawCommand::FillRect {
                rect: col_rect,
                color: palette.surface,
                radius: 6.0,
            });
            commands.push(DrawCommand::StrokeRect {
                rect: col_rect,
                color: if column.has_conflict() {
                    palette.danger
                } else {
                    palette.border
                },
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
                rect: Rect::new(col_x + COLUMN_INNER_PADDING, col_top + 10.0, card_w, 24.0),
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

            let col_btn_y = col_top + col_header_h - 36.0;
            let col_btn_h = 28.0;
            let gap = 4.0;
            let col_actions: [(&str, String, f32, bool, UiAction); 4] = [
                (
                    "+ Карт.",
                    format!("Создать карточку в колонке «{}»", column.name),
                    0.32,
                    true,
                    UiAction::OpenCreateCard {
                        column_id: column.id.clone(),
                    },
                ),
                (
                    "Порядок",
                    format!("Переместить колонку «{}»", column.name),
                    0.26,
                    false,
                    UiAction::OpenMoveColumn {
                        column_id: column.id.clone(),
                    },
                ),
                (
                    "Изм.",
                    format!("Переименовать колонку «{}»", column.name),
                    0.20,
                    false,
                    UiAction::OpenRenameColumn {
                        column_id: column.id.clone(),
                    },
                ),
                (
                    "Корз.",
                    format!("В корзину: колонка «{}»", column.name),
                    0.22,
                    false,
                    UiAction::OpenTrashColumn {
                        column_id: column.id.clone(),
                    },
                ),
            ];
            let avail = card_w - gap * 3.0;
            let mut bx = col_x + COLUMN_INNER_PADDING;
            for (idx, (cap, lbl, weight, primary, action)) in col_actions.into_iter().enumerate() {
                let bw = if idx == 3 {
                    (col_x + COLUMN_INNER_PADDING + card_w - bx).max(36.0)
                } else {
                    (avail * weight).floor().max(36.0)
                };
                let b_rect = Rect::new(bx, col_btn_y, bw, col_btn_h);
                let b_id = alloc_id(next_id);
                let b_focused = board_interactive && self.focused_node_id == Some(b_id);
                draw_button(commands, b_rect, cap, palette, primary, false, b_focused);
                if board_interactive
                    && let Some(vis) = b_rect.intersect(board_clip)
                    && vis.width >= 16.0
                {
                    semantics.push(SemanticNode {
                        id: b_id,
                        parent_id: col_node_id,
                        role: SemanticRole::Button,
                        label: lbl,
                        value: String::new(),
                        rect: vis,
                        focusable: true,
                        focused: b_focused,
                        action,
                    });
                }
                bx += bw + gap;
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

            for (card_idx, card_id) in column
                .card_ids
                .iter()
                .enumerate()
                .take(end_card)
                .skip(first_card)
            {
                let Some(card) = self.cards.get(card_id) else {
                    continue;
                };
                let card_y = body_top + (card_idx as f32) * card_stride - scroll_y;
                let card_rect = Rect::new(col_x + COLUMN_INNER_PADDING, card_y, card_w, card_h);
                if !card_rect.intersects(body_clip) {
                    continue;
                }
                visible_cards += 1;

                let card_node_id = alloc_id(next_id);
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
                    color: if card.has_conflict {
                        palette.danger
                    } else if is_focused {
                        palette.accent
                    } else {
                        palette.border
                    },
                    width: if is_focused { 2.5 } else { 1.0 },
                    radius: 6.0,
                });

                let title_x = card_rect.x + 42.0;
                commands.push(DrawCommand::Text {
                    rect: Rect::new(title_x, card_rect.y + 8.0, (card_w - 50.0).max(40.0), 24.0),
                    text: card.title.clone(),
                    color: if card.completed {
                        palette.muted
                    } else {
                        palette.ink
                    },
                    role: TextRole::CardTitle,
                    max_lines: 1,
                });
                commands.push(DrawCommand::Text {
                    rect: Rect::new(card_rect.x + 10.0, card_rect.y + 38.0, card_w - 20.0, 20.0),
                    text: card.preview.clone(),
                    color: palette.muted,
                    role: TextRole::CardBody,
                    max_lines: 1,
                });

                if !card.tags.is_empty() {
                    let badge: String = card
                        .tags
                        .iter()
                        .filter_map(|tid| tag_names.get(tid.as_str()).copied())
                        .take(3)
                        .map(|n| format!("#{n}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !badge.is_empty() {
                        commands.push(DrawCommand::Text {
                            rect: Rect::new(
                                card_rect.x + 10.0,
                                card_rect.y + 60.0,
                                card_w - 20.0,
                                18.0,
                            ),
                            text: badge,
                            color: palette.accent,
                            role: TextRole::Caption,
                            max_lines: 1,
                        });
                    }
                }

                if board_interactive {
                    semantics.push(SemanticNode {
                        id: card_node_id,
                        parent_id: col_node_id,
                        role: SemanticRole::Card,
                        label: card.title.clone(),
                        value: if card.completed {
                            format!("выполнено · {}", card.preview)
                        } else {
                            card.preview.clone()
                        },
                        rect: card_rect,
                        focusable: true,
                        focused: is_focused,
                        action: UiAction::OpenCard {
                            card_id: card.id.clone(),
                        },
                    });
                }

                let check_rect = Rect::new(card_rect.x + 8.0, card_rect.y + 6.0, 28.0, 26.0);
                let check_id = alloc_id(next_id);
                let check_focused = board_interactive && self.focused_node_id == Some(check_id);
                draw_button(
                    commands,
                    check_rect,
                    if card.completed { "✓" } else { "☐" },
                    palette,
                    false,
                    card.completed,
                    check_focused,
                );
                if board_interactive
                    && let Some(vis) = check_rect.intersect(board_clip)
                    && vis.width >= 12.0
                {
                    semantics.push(SemanticNode {
                        id: check_id,
                        parent_id: card_node_id,
                        role: SemanticRole::Button,
                        label: if card.completed {
                            format!("Снять выполнение: «{}»", card.title)
                        } else {
                            format!("Отметить выполненной: «{}»", card.title)
                        },
                        value: if card.completed {
                            "выполнено".to_owned()
                        } else {
                            "не выполнено".to_owned()
                        },
                        rect: vis,
                        focusable: true,
                        focused: check_focused,
                        action: UiAction::ToggleCardCompleted {
                            card_id: card.id.clone(),
                        },
                    });
                }

                let act_h = 30.0;
                let act_y = card_rect.bottom() - act_h - 6.0;
                let arrow_w = 34.0;
                let trash_w = 50.0;
                let mut left_x = card_rect.x + 8.0;
                let mut right_x = card_rect.right() - 8.0;

                if col_idx > 0 {
                    let prev_col = self.columns[col_idx - 1].id.clone();
                    let prev_first = self.columns[col_idx - 1].card_ids.first().cloned();
                    let left_rect = Rect::new(left_x, act_y, arrow_w, act_h);
                    let left_id = alloc_id(next_id);
                    let left_focused = board_interactive && self.focused_node_id == Some(left_id);
                    draw_button(
                        commands,
                        left_rect,
                        "←",
                        palette,
                        false,
                        false,
                        left_focused,
                    );
                    if board_interactive
                        && let Some(vis) = left_rect.intersect(board_clip)
                        && vis.width >= 16.0
                    {
                        semantics.push(SemanticNode {
                            id: left_id,
                            parent_id: card_node_id,
                            role: SemanticRole::Button,
                            label: format!("Переместить «{}» влево", card.title),
                            value: String::new(),
                            rect: vis,
                            focusable: true,
                            focused: left_focused,
                            action: UiAction::MoveCard {
                                card_id: card.id.clone(),
                                target_column: prev_col,
                                before: prev_first,
                            },
                        });
                    }
                    left_x += arrow_w + 4.0;
                }

                if col_idx + 1 < self.columns.len() {
                    let next_col = self.columns[col_idx + 1].id.clone();
                    let next_first = self.columns[col_idx + 1].card_ids.first().cloned();
                    right_x -= arrow_w;
                    let right_rect = Rect::new(right_x, act_y, arrow_w, act_h);
                    let right_id = alloc_id(next_id);
                    let right_focused = board_interactive && self.focused_node_id == Some(right_id);
                    draw_button(
                        commands,
                        right_rect,
                        "→",
                        palette,
                        false,
                        false,
                        right_focused,
                    );
                    if board_interactive
                        && let Some(vis) = right_rect.intersect(board_clip)
                        && vis.width >= 16.0
                    {
                        semantics.push(SemanticNode {
                            id: right_id,
                            parent_id: card_node_id,
                            role: SemanticRole::Button,
                            label: format!("Переместить «{}» вправо", card.title),
                            value: String::new(),
                            rect: vis,
                            focusable: true,
                            focused: right_focused,
                            action: UiAction::MoveCard {
                                card_id: card.id.clone(),
                                target_column: next_col,
                                before: next_first,
                            },
                        });
                    }
                    right_x -= 4.0;
                }

                right_x -= trash_w;
                let trash_rect = Rect::new(right_x, act_y, trash_w, act_h);
                let trash_id = alloc_id(next_id);
                let trash_focused = board_interactive && self.focused_node_id == Some(trash_id);
                draw_button(
                    commands,
                    trash_rect,
                    "Корз.",
                    palette,
                    false,
                    false,
                    trash_focused,
                );
                if board_interactive
                    && let Some(vis) = trash_rect.intersect(board_clip)
                    && vis.width >= 16.0
                {
                    semantics.push(SemanticNode {
                        id: trash_id,
                        parent_id: card_node_id,
                        role: SemanticRole::Button,
                        label: format!("В корзину: «{}»", card.title),
                        value: String::new(),
                        rect: vis,
                        focusable: true,
                        focused: trash_focused,
                        action: UiAction::OpenTrashCard {
                            card_id: card.id.clone(),
                        },
                    });
                }
                right_x -= 4.0;

                let move_w = (right_x - left_x).max(40.0);
                let move_rect = Rect::new(left_x, act_y, move_w, act_h);
                let move_id = alloc_id(next_id);
                let move_focused = board_interactive && self.focused_node_id == Some(move_id);
                draw_button(
                    commands,
                    move_rect,
                    "Позиция",
                    palette,
                    false,
                    false,
                    move_focused,
                );
                if board_interactive
                    && let Some(vis) = move_rect.intersect(board_clip)
                    && vis.width >= 16.0
                {
                    semantics.push(SemanticNode {
                        id: move_id,
                        parent_id: card_node_id,
                        role: SemanticRole::Button,
                        label: format!("Переместить «{}»", card.title),
                        value: String::new(),
                        rect: vis,
                        focusable: true,
                        focused: move_focused,
                        action: UiAction::OpenMoveCard {
                            card_id: card.id.clone(),
                        },
                    });
                }
            }

            commands.push(DrawCommand::PopClip);
        }

        commands.push(DrawCommand::PopClip);
        (visible_columns, visible_cards)
    }
}

fn place_distributed_row(
    placed: &mut Vec<(Rect, String, String, bool, UiAction)>,
    items: Vec<(String, String, f32, bool, UiAction)>,
    left: f32,
    right: f32,
    y: f32,
    height: f32,
    gap: f32,
) {
    let count = items.len();
    if count == 0 {
        return;
    }
    let total_gap = gap * (count.saturating_sub(1) as f32);
    let avail = (right - left - total_gap).max(120.0);
    let total_weight: f32 = items.iter().map(|(_, _, w, _, _)| *w).sum();
    let mut x = left;
    for (idx, (caption, label, weight, hl, action)) in items.into_iter().enumerate() {
        let w = if idx + 1 == count {
            (right - x).max(36.0)
        } else {
            (avail * (weight / total_weight)).floor().max(36.0)
        };
        placed.push((Rect::new(x, y, w, height), caption, label, hl, action));
        x += w + gap;
    }
}

fn is_theme_status_message(message: &str) -> bool {
    matches!(
        message,
        "Системная тема (светлая)"
            | "Системная тема (тёмная)"
            | "Светлая тема"
            | "Тёмная тема"
    )
}

pub(crate) fn alloc_id(counter: &mut u32) -> u32 {
    let id = *counter;
    *counter = counter.saturating_add(1);
    id
}

pub(crate) fn draw_button(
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
    let pad_x = if rect.width < 96.0 { 3.0 } else { 5.0 };
    let text_h = (rect.height - 4.0).max(18.0);
    commands.push(DrawCommand::Text {
        rect: Rect::new(
            rect.x + pad_x,
            rect.y + (rect.height - text_h) * 0.5,
            (rect.width - pad_x * 2.0).max(8.0),
            text_h,
        ),
        text: label.to_owned(),
        color: text_color,
        role: TextRole::Button,
        max_lines: 1,
    });
}
