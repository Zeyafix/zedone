use zedone_core::{
    card_history::CardTextVersion,
    cards::CardSnapshot,
    cleanup::TrashSelection,
    columns::ColumnSnapshot,
    replay::StateVersion,
    search::SearchResults,
    spaces::{SpaceSnapshot, SpaceState},
    tags::{TagSnapshot, TagState},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveScreen {
    Panel,
    SpacesList,
    Board,
    Search,
    Trash,
    Tags,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceSummary {
    pub id: String,
    pub name: String,
    pub names: Vec<String>,
    pub state: SpaceState,
    pub empty: bool,
    pub version: StateVersion,
}

impl SpaceSummary {
    pub fn from_snapshot(snap: &SpaceSnapshot) -> Self {
        let name = if snap.names.len() == 1 {
            let first = snap.names[0].trim();
            if first.is_empty() {
                "Без названия".to_owned()
            } else {
                snap.names[0].clone()
            }
        } else if snap.names.is_empty() {
            "Без названия".to_owned()
        } else {
            "Конфликт названий".to_owned()
        };
        Self {
            id: snap.space.clone(),
            name,
            names: snap.names.clone(),
            state: snap.state.clone(),
            empty: snap.empty,
            version: snap.version,
        }
    }

    pub fn simple(id: impl Into<String>, name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: id.into(),
            names: vec![name.clone()],
            name,
            state: SpaceState::Active,
            empty: false,
            version: StateVersion([0; 32]),
        }
    }

    pub fn has_conflict(&self) -> bool {
        self.state == SpaceState::Conflicted || self.names.len() != 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagItem {
    pub id: String,
    pub name: String,
    pub names: Vec<String>,
    pub state: TagState,
    pub version: StateVersion,
}

impl TagItem {
    pub fn from_snapshot(snap: &TagSnapshot) -> Self {
        let name = if snap.names.is_empty() {
            "Без названия".to_owned()
        } else {
            snap.names.join(" / ")
        };
        Self {
            id: snap.tag.clone(),
            name,
            names: snap.names.clone(),
            state: snap.state,
            version: snap.version,
        }
    }

    pub fn has_conflict(&self) -> bool {
        self.state == TagState::Conflicted || self.names.len() != 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnItem {
    pub id: String,
    pub name: String,
    pub names: Vec<String>,
    pub state: SpaceState,
    pub empty: bool,
    pub version: StateVersion,
    pub has_position_conflict: bool,
    pub card_ids: Vec<String>,
}

impl ColumnItem {
    pub fn from_snapshot(snap: &ColumnSnapshot) -> Self {
        let name = if snap.names.len() == 1 {
            let first = snap.names[0].trim();
            if first.is_empty() {
                "Без названия".to_owned()
            } else {
                snap.names[0].clone()
            }
        } else if snap.names.is_empty() {
            "Без названия".to_owned()
        } else {
            "Конфликт названий".to_owned()
        };
        Self {
            id: snap.column.clone(),
            name,
            names: snap.names.clone(),
            state: snap.state.clone(),
            empty: snap.empty,
            version: snap.version,
            has_position_conflict: snap.positions.len() > 1,
            card_ids: Vec::new(),
        }
    }

    pub fn simple(id: impl Into<String>, name: impl Into<String>, card_ids: Vec<String>) -> Self {
        let name = name.into();
        let empty = card_ids.is_empty();
        Self {
            id: id.into(),
            names: vec![name.clone()],
            name,
            state: SpaceState::Active,
            empty,
            version: StateVersion([0; 32]),
            has_position_conflict: false,
            card_ids,
        }
    }

    pub fn has_conflict(&self) -> bool {
        self.state == SpaceState::Conflicted || self.names.len() != 1 || self.has_position_conflict
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardItem {
    pub id: String,
    pub column_id: String,
    pub title: String,
    pub description: String,
    pub preview: String,
    pub completed: bool,
    pub tags: Vec<String>,
    pub state: SpaceState,
    pub has_conflict: bool,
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
            completed: false,
            tags: Vec::new(),
            state: SpaceState::Active,
            has_conflict: false,
            version,
        }
    }

    pub fn from_snapshot(snap: &CardSnapshot) -> Self {
        let title = if snap.titles.len() == 1 {
            snap.titles[0].clone()
        } else if snap.titles.is_empty() {
            "Без заголовка".to_owned()
        } else {
            "Конфликт заголовков".to_owned()
        };
        let description = snap.descriptions.join("\n\n");
        let column_id = snap.columns.first().cloned().unwrap_or_default();
        let completed = snap.completed.len() == 1 && snap.completed[0];
        let has_conflict = snap.state == SpaceState::Conflicted
            || snap.titles.len() != 1
            || snap.descriptions.len() != 1
            || snap.columns.len() != 1
            || snap.positions.len() != 1
            || snap.placements.len() > 1
            || snap.completed.len() != 1
            || snap.deletion_conflict;
        let preview = make_preview(&description, 72);
        Self {
            id: snap.card.clone(),
            column_id,
            title,
            description,
            preview,
            completed,
            tags: snap.tags.clone(),
            state: snap.state.clone(),
            has_conflict,
            version: snap.version,
        }
    }

    pub fn update_text(&mut self, title: String, description: String, version: StateVersion) {
        self.preview = make_preview(&description, 72);
        self.title = title;
        self.description = description;
        self.version = version;
    }
}

pub fn make_preview(description: &str, max_chars: usize) -> String {
    let first_line = description
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    if first_line.chars().count() <= max_chars {
        return first_line.to_owned();
    }
    let mut out: String = first_line.chars().take(max_chars).collect();
    out.push('…');
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCardComparison {
    pub title: String,
    pub description: String,
    pub version: StateVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptKind {
    Connection {
        secret_input: bool,
    },
    CreateSpace,
    RenameSpace {
        space_id: String,
        expected: StateVersion,
    },
    CreateColumn,
    RenameColumn {
        column_id: String,
        expected: StateVersion,
    },
    CreateCard {
        column_id: String,
    },
    CreateTag,
    RenameTag {
        tag_id: String,
        expected: StateVersion,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptModal {
    pub kind: PromptKind,
    pub title: String,
    pub primary_label: String,
    pub secondary_label: Option<String>,
    pub submit_label: String,
    pub primary_value: String,
    pub secondary_value: String,
    pub text_sync_revision: u64,
    pub error: Option<String>,
}

impl PromptModal {
    pub fn has_secondary(&self) -> bool {
        self.secondary_label.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveKind {
    Card { card_id: String },
    Column { column_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveModal {
    pub kind: MoveKind,
    pub item_label: String,
    pub target_column_id: String,
    pub before_id: Option<String>,
    pub expected: StateVersion,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmKind {
    TrashSpace { space_id: String },
    TrashColumn { column_id: String },
    TrashCard { card_id: String },
    DeleteTag { tag_id: String },
    PurgeTrash { selection: TrashSelection },
    ClearHistory { card_id: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmModal {
    pub kind: ConfirmKind,
    pub title: String,
    pub summary: String,
    pub warning: String,
    pub scope_lines: Vec<String>,
    pub confirm_label: String,
    pub requires_checkbox: bool,
    pub checked: bool,
    pub blocked_reason: Option<String>,
    pub expected: StateVersion,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryModal {
    pub card_id: String,
    pub card_title: String,
    pub versions: Vec<CardTextVersion>,
    pub next_cursor: Option<String>,
    pub version: StateVersion,
    pub selected_id: Option<String>,
    pub mutable: bool,
    pub error: Option<String>,
    pub scroll_y: f32,
}

#[derive(Debug, Clone, Default)]
pub struct SearchState {
    pub query: String,
    pub all_spaces: bool,
    pub text_sync_revision: u64,
    pub results: Option<SearchResults>,
    pub error: Option<String>,
    pub scroll_y: f32,
}

#[derive(Debug, Clone, Default)]
pub struct TrashViewState {
    pub selected_columns: Vec<String>,
    pub selected_cards: Vec<String>,
    pub scroll_y: f32,
}

#[derive(Debug, Clone, Default)]
pub struct TagsViewState {
    pub scroll_y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalOverlayMetrics {
    pub overlay_id: String,
    pub has_secondary: bool,
}
