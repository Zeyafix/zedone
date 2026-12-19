use crate::{
    qr_scanner::QrPhase,
    style::{Color, Palette, TextRole, Theme},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    FillRect {
        rect: Rect,
        color: Color,
        radius: f32,
    },
    StrokeRect {
        rect: Rect,
        color: Color,
        width: f32,
        radius: f32,
    },
    Text {
        rect: Rect,
        text: String,
        color: Color,
        role: TextRole,
        max_lines: u8,
    },
    PushClip(Rect),
    PopClip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SemanticRole {
    Window = 0,
    Toolbar = 1,
    Button = 2,
    Heading = 3,
    Column = 4,
    Card = 5,
    Dialog = 6,
    TextInput = 7,
    Status = 8,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    None,
    ToggleTheme,
    Refresh,
    HideWindow,
    BootstrapAccess,
    CreateDefaultSpace,
    SelectSpace {
        space_id: String,
    },
    SelectBackupFolder,
    ImportArchive,
    ExportArchive,
    OpenCard {
        card_id: String,
    },
    MoveCard {
        card_id: String,
        target_column: String,
    },
    SaveEditor,
    CancelEditor,
    EditorUndo,
    EditorRedo,
    CopyEditorText,
    StartQrScan,
    CancelQrScan,
    FocusNext,
    FocusPrev,
    ActivateFocused,
    ScrollHorizontal {
        delta: f32,
    },
    ScrollColumn {
        column_index: usize,
        delta: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemanticNode {
    pub id: u32,
    pub parent_id: u32,
    pub role: SemanticRole,
    pub label: String,
    pub value: String,
    pub rect: Rect,
    pub focusable: bool,
    pub focused: bool,
    pub action: UiAction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorOverlay {
    pub card_id: String,
    pub title: String,
    pub description: String,
    pub title_rect: Rect,
    pub description_rect: Rect,
    pub can_undo: bool,
    pub can_redo: bool,
    pub dirty: bool,
    pub text_sync_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FrameTelemetry {
    pub frame_seq: u64,
    pub layout_us: u64,
    pub visible_columns: usize,
    pub total_columns: usize,
    pub visible_cards: usize,
    pub total_cards: usize,
    pub draw_commands: usize,
    pub semantic_nodes: usize,
    pub idle_skips: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QrOverlay {
    pub preview_rect: Rect,
    pub phase: QrPhase,
    pub blocked: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub theme: Theme,
    pub palette: Palette,
    pub commands: Vec<DrawCommand>,
    pub semantics: Vec<SemanticNode>,
    pub editor: Option<EditorOverlay>,
    pub qr_overlay: Option<QrOverlay>,
    pub telemetry: FrameTelemetry,
}
