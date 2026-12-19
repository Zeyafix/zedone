use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::watch;

use zedone_adapters::{CommandClient, Service, maintenance::Maintenance};
use zedone_core::{
    card_history::{BeginCardEditing, FinishCardEditing},
    cards::{CreateCard, EditCard, ReadCard, TrashCard},
    columns::CreateColumn,
    error::CommandError,
    ordering::MoveCard,
    replay::CommandId,
    snapshots::ImportSpace,
    spaces::{CreateSpace, ListSpaces, ReadSpace, SpaceState},
    wire::CommandResponse,
};
use zedone_storage::{
    Storage,
    access::PendingAccess,
    client_state::{ClientScope, ClientStateStore, EditorDraft},
};

use crate::{
    draw::{Frame, UiAction},
    layout::{CardItem, ColumnItem, EditorState, UiEngine},
    style::Theme,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkloadKind {
    Small,
    K1,
}

impl WorkloadKind {
    pub fn card_count(self) -> usize {
        match self {
            Self::Small => 10,
            Self::K1 => 1000,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::K1 => "k1",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ActionTelemetry {
    pub last_command: String,
    pub last_command_us: u64,
    pub total_commands: u64,
}

pub struct PrototypeSession {
    data_dir: PathBuf,
    maintenance: Arc<Maintenance>,
    client: CommandClient,
    client_state: ClientStateStore,
    scope: ClientScope,
    key: String,
    space_id: String,
    draft_tx: watch::Sender<Option<EditorDraft>>,
    draft_worker: Option<tokio::task::JoinHandle<()>>,
    pub engine: UiEngine,
    pub telemetry: ActionTelemetry,
}

fn random_command_id() -> CommandId {
    let mut id = [0u8; 16];
    let _ = getrandom::fill(&mut id);
    if id == [0u8; 16] {
        id[15] = 1;
    }
    id
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn random_entity_id() -> String {
    hex_bytes(&random_command_id())
}

fn draft_id_for_card(card_id: &str) -> String {
    card_id.to_owned()
}

fn sample_card(index: usize) -> (String, String, usize, usize, bool) {
    let number = format!("{index:05}");
    let lines = if index.is_multiple_of(10) { 200 } else { 20 };
    let title = format!("Карточка {number} P09 k1");
    let mut description = String::with_capacity(lines * 96);
    for line in 0..lines {
        if line > 0 {
            description.push('\n');
        }
        use std::fmt::Write as _;
        let _ = write!(
            description,
            "{:03} Контрольная заметка P09.01: мысли, задачи и точный исходный текст {number}.",
            line + 1
        );
    }
    let column = index % 10;
    let edits = if (index / 10).is_multiple_of(5) {
        10
    } else {
        0
    };
    let trash = index % 10 == 9;
    (title, description, column, edits, trash)
}

impl PrototypeSession {
    pub async fn open_or_seed(
        data_dir: impl AsRef<Path>,
        workload: WorkloadKind,
        archive_bytes: Option<&[u8]>,
    ) -> Result<Self, CommandError> {
        let dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|_| CommandError {
            code: zedone_core::error::ErrorCode::Unavailable,
        })?;
        let db_path = dir.join("zedone.sqlite");
        let cred_path = dir.join("prototype-session.json");
        let storage = Storage::open(&db_path).await.map_err(CommandError::from)?;
        let (subject, key) = if cred_path.exists() {
            let text = std::fs::read_to_string(&cred_path).map_err(|_| CommandError {
                code: zedone_core::error::ErrorCode::Unavailable,
            })?;
            let parsed: serde_json::Value =
                serde_json::from_str(&text).map_err(|_| CommandError {
                    code: zedone_core::error::ErrorCode::Unavailable,
                })?;
            (
                parsed["subject"]
                    .as_str()
                    .ok_or(CommandError {
                        code: zedone_core::error::ErrorCode::Unavailable,
                    })?
                    .to_owned(),
                parsed["key"]
                    .as_str()
                    .ok_or(CommandError {
                        code: zedone_core::error::ErrorCode::Unavailable,
                    })?
                    .to_owned(),
            )
        } else {
            let access = PendingAccess::generate().map_err(CommandError::from)?;
            let subject = access.subject().to_owned();
            let key = hex_bytes(access.credential().0);
            storage
                .transact(move |ctx| ctx.bootstrap_access(&access))
                .await
                .map_err(CommandError::from)?;
            let payload = serde_json::json!({ "subject": subject, "key": key }).to_string();
            std::fs::write(&cred_path, payload).map_err(|_| CommandError {
                code: zedone_core::error::ErrorCode::Unavailable,
            })?;
            (subject, key)
        };

        let service = Service::new(storage);
        let maintenance = Maintenance::open(db_path.clone(), Some(service.clone()), None).await?;
        let installation = maintenance.installation_identity()?;
        let client_state =
            ClientStateStore::open_for_database(&db_path).map_err(|_| CommandError {
                code: zedone_core::error::ErrorCode::Unavailable,
            })?;
        let scope = ClientScope {
            installation,
            channel: "development".to_owned(),
            subject,
        };
        let client = CommandClient::new(Some(service), Some(maintenance.clone()));

        let existing_spaces = match client
            .execute(
                random_command_id(),
                ListSpaces {
                    include_trashed: false,
                    include_contents: None,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result.spaces,
            CommandResponse::Error(err) => return Err(err.error),
        };

        let space_id = if let Some(first) = existing_spaces.first() {
            first.space.clone()
        } else if let Some(bytes) = archive_bytes {
            match client
                .execute(
                    random_command_id(),
                    ImportSpace {
                        archive: Some(hex_bytes(bytes)),
                        upload: None,
                    },
                    &key,
                )
                .await
            {
                CommandResponse::Ok(ok) => ok.result.space,
                CommandResponse::Error(err) => return Err(err.error),
            }
        } else {
            seed_workload(&client, &key, workload).await?
        };

        let (draft_tx, mut draft_rx) = watch::channel::<Option<EditorDraft>>(None);
        let worker_store = client_state.clone();
        let worker_scope = scope.clone();
        let draft_worker = tokio::spawn(async move {
            while draft_rx.changed().await.is_ok() {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let latest = draft_rx.borrow_and_update().clone();
                if let Some(draft) = latest {
                    let store = worker_store.clone();
                    let sc = worker_scope.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = store.save_draft(&sc, &draft, None);
                    })
                    .await;
                }
            }
        });

        let mut session = Self {
            data_dir: dir,
            maintenance,
            client,
            client_state,
            scope,
            key,
            space_id,
            draft_tx,
            draft_worker: Some(draft_worker),
            engine: UiEngine::new(),
            telemetry: ActionTelemetry::default(),
        };
        session.reload_board().await?;
        session.restore_background_draft().await?;
        Ok(session)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn space_id(&self) -> &str {
        &self.space_id
    }

    pub fn client(&self) -> &CommandClient {
        &self.client
    }

    pub fn client_state(&self) -> &ClientStateStore {
        &self.client_state
    }

    pub fn scope(&self) -> &ClientScope {
        &self.scope
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub async fn reload_board(&mut self) -> Result<u64, CommandError> {
        let started = Instant::now();
        let snapshot = match self
            .client
            .execute(
                random_command_id(),
                ReadSpace {
                    space: self.space_id.clone(),
                    include_column_contents: Some(false),
                },
                &self.key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => return Err(err.error),
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("space.read", elapsed_us);

        let space_name = snapshot
            .names
            .first()
            .cloned()
            .unwrap_or_else(|| "ZeDone".to_owned());
        let mut columns = Vec::new();
        let mut col_lookup = HashMap::new();
        let mut cards = HashMap::new();

        if let Some(contents) = snapshot.contents {
            for column in contents.columns {
                if column.state != SpaceState::Active {
                    continue;
                }
                let index = columns.len();
                let name = column
                    .names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Колонка".to_owned());
                col_lookup.insert(column.column.clone(), index);
                columns.push(ColumnItem {
                    id: column.column,
                    name,
                    card_ids: Vec::new(),
                });
            }
            for card in contents.cards {
                if card.state != SpaceState::Active {
                    continue;
                }
                let Some(col_id) = card.columns.first().cloned() else {
                    continue;
                };
                let Some(&col_idx) = col_lookup.get(&col_id) else {
                    continue;
                };
                let title = card.titles.first().cloned().unwrap_or_default();
                let description = card.descriptions.first().cloned().unwrap_or_default();
                columns[col_idx].card_ids.push(card.card.clone());
                cards.insert(
                    card.card.clone(),
                    CardItem::new(card.card, col_id, title, description, card.version),
                );
            }
        }
        self.engine.set_board(space_name, columns, cards);
        Ok(elapsed_us)
    }

    pub async fn apply_action(&mut self, action: UiAction) -> Result<bool, CommandError> {
        match action {
            UiAction::None => Ok(false),
            UiAction::ToggleTheme => {
                self.engine.toggle_theme();
                Ok(true)
            }
            UiAction::ScrollHorizontal { delta } => Ok(self.engine.scroll_horizontal(delta)),
            UiAction::ScrollColumn {
                column_index,
                delta,
            } => Ok(self.engine.scroll_column(column_index, delta)),
            UiAction::FocusNext => Ok(self.engine.move_focus(true)),
            UiAction::FocusPrev => Ok(self.engine.move_focus(false)),
            UiAction::ActivateFocused => {
                let next = self.engine.focused_action();
                if matches!(next, UiAction::None | UiAction::ActivateFocused) {
                    Ok(false)
                } else {
                    Box::pin(self.apply_action(next)).await
                }
            }
            UiAction::OpenCard { card_id } => {
                self.open_card(&card_id).await?;
                Ok(true)
            }
            UiAction::MoveCard {
                card_id,
                target_column,
            } => {
                self.move_card(&card_id, &target_column).await?;
                Ok(true)
            }
            UiAction::SaveEditor => {
                self.save_editor().await?;
                Ok(true)
            }
            UiAction::CancelEditor => {
                self.cancel_editor().await?;
                Ok(true)
            }
            UiAction::EditorUndo => {
                if let Some(editor) = self.engine.editor.as_mut()
                    && editor.undo()
                {
                    self.engine.set_status("Отмена изменения");
                    self.schedule_draft_save();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::EditorRedo => {
                if let Some(editor) = self.engine.editor.as_mut()
                    && editor.redo()
                {
                    self.engine.set_status("Повтор изменения");
                    self.schedule_draft_save();
                    return Ok(true);
                }
                Ok(false)
            }
        }
    }

    pub fn update_editor_title(&mut self, title: String) -> bool {
        let changed = self
            .engine
            .editor
            .as_mut()
            .is_some_and(|editor| editor.set_title_from_input(title));
        if changed {
            self.schedule_draft_save();
            self.engine.mark_dirty();
        }
        changed
    }

    pub fn update_editor_description(&mut self, description: String) -> bool {
        let changed = self
            .engine
            .editor
            .as_mut()
            .is_some_and(|editor| editor.set_description_from_input(description));
        if changed {
            self.schedule_draft_save();
            self.engine.mark_dirty();
        }
        changed
    }

    pub fn persist_on_background(&mut self) {
        let _ = self.draft_tx.send(None);
        self.persist_active_draft();
    }

    pub async fn resume_from_background(&mut self) -> Result<bool, CommandError> {
        if self.engine.editor.is_some() {
            self.engine.mark_dirty();
            return Ok(true);
        }
        self.restore_background_draft().await
    }

    fn build_active_draft(&self) -> Option<EditorDraft> {
        let editor = self.engine.editor.as_ref()?;
        Some(EditorDraft {
            id: draft_id_for_card(&editor.card_id),
            subject: self.scope.subject.clone(),
            space: self.space_id.clone(),
            card: editor.card_id.clone(),
            version: editor.version,
            title: editor.title.clone(),
            description: editor.description.clone(),
            saved_title: editor.saved_title.clone(),
            saved_description: editor.saved_description.clone(),
        })
    }

    fn schedule_draft_save(&self) {
        if let Some(draft) = self.build_active_draft() {
            let _ = self.draft_tx.send(Some(draft));
        }
    }

    fn persist_active_draft(&self) {
        if let Some(draft) = self.build_active_draft() {
            let _ = self.client_state.save_draft(&self.scope, &draft, None);
        }
    }

    async fn restore_background_draft(&mut self) -> Result<bool, CommandError> {
        let Ok(drafts) = self.client_state.list_drafts(&self.scope) else {
            return Ok(false);
        };
        let Some(draft) = drafts.into_iter().find(|d| d.space == self.space_id) else {
            return Ok(false);
        };
        let Some(card) = self.engine.cards.get(&draft.card).cloned() else {
            return Ok(false);
        };
        let state = EditorState::restore_draft(&card, None, draft.title, draft.description);
        self.engine.editor = Some(state);
        self.engine.focused_node_id = None;
        self.engine.set_status("Черновик восстановлен");
        Ok(true)
    }

    async fn open_card(&mut self, card_id: &str) -> Result<(), CommandError> {
        let started = Instant::now();
        let live = match self
            .client
            .execute(
                random_command_id(),
                ReadCard {
                    space: self.space_id.clone(),
                    card: card_id.to_owned(),
                },
                &self.key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => return Err(err.error),
        };
        let begin_id = random_command_id();
        let begin_hex = hex_bytes(&begin_id);
        let _ = self
            .client
            .execute(
                begin_id,
                BeginCardEditing {
                    space: self.space_id.clone(),
                    card: card_id.to_owned(),
                    expected: live.version,
                },
                &self.key,
            )
            .await;
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.read+begin_editing", elapsed_us);

        let title = live.titles.first().cloned().unwrap_or_default();
        let description = live.descriptions.first().cloned().unwrap_or_default();
        if let Some(card) = self.engine.cards.get_mut(card_id) {
            card.update_text(title, description, live.version);
        }
        let card = self
            .engine
            .cards
            .get(card_id)
            .cloned()
            .ok_or(CommandError {
                code: zedone_core::error::ErrorCode::NotFound,
            })?;
        let state = match self
            .client_state
            .load_draft(&self.scope, &draft_id_for_card(card_id))
        {
            Ok(Some(draft)) => {
                EditorState::restore_draft(&card, Some(begin_hex), draft.title, draft.description)
            }
            _ => EditorState::open(&card, Some(begin_hex)),
        };
        self.engine.editor = Some(state);
        self.engine.focused_node_id = None;
        self.engine.set_status("Редактор открыт");
        Ok(())
    }

    async fn save_editor(&mut self) -> Result<(), CommandError> {
        let Some(editor) = self.engine.editor.clone() else {
            return Ok(());
        };
        let started = Instant::now();
        let updated = match self
            .client
            .execute(
                random_command_id(),
                EditCard {
                    space: self.space_id.clone(),
                    card: editor.card_id.clone(),
                    title: editor.title.clone(),
                    description: editor.description.clone(),
                    expected: editor.version,
                },
                &self.key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => return Err(err.error),
        };
        if let Some(session_id) = editor.session_id {
            let _ = self
                .client
                .execute(
                    random_command_id(),
                    FinishCardEditing {
                        space: self.space_id.clone(),
                        card: editor.card_id.clone(),
                        session: session_id,
                        expected: updated.version,
                    },
                    &self.key,
                )
                .await;
        }
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.edit", elapsed_us);

        let new_title = updated.titles.first().cloned().unwrap_or_default();
        let new_desc = updated.descriptions.first().cloned().unwrap_or_default();
        if let Some(card) = self.engine.cards.get_mut(&editor.card_id) {
            card.update_text(new_title, new_desc, updated.version);
        }
        let _ = self.draft_tx.send(None);
        let _ = self.client_state.discard_draft(
            &self.scope,
            &draft_id_for_card(&editor.card_id),
            "prototype",
        );
        self.engine.editor = None;
        self.engine.focused_node_id = None;
        self.engine.set_status("Карточка сохранена");
        Ok(())
    }

    async fn cancel_editor(&mut self) -> Result<(), CommandError> {
        let Some(editor) = self.engine.editor.take() else {
            return Ok(());
        };
        let _ = self.draft_tx.send(None);
        if let Some(session_id) = editor.session_id {
            let _ = self
                .client
                .execute(
                    random_command_id(),
                    FinishCardEditing {
                        space: self.space_id.clone(),
                        card: editor.card_id.clone(),
                        session: session_id,
                        expected: editor.version,
                    },
                    &self.key,
                )
                .await;
        }
        let _ = self.client_state.discard_draft(
            &self.scope,
            &draft_id_for_card(&editor.card_id),
            "prototype",
        );
        self.engine.focused_node_id = None;
        self.engine.set_status("Редактирование отменено");
        Ok(())
    }

    async fn move_card(&mut self, card_id: &str, target_column: &str) -> Result<(), CommandError> {
        let Some(card) = self.engine.cards.get(card_id).cloned() else {
            return Err(CommandError {
                code: zedone_core::error::ErrorCode::NotFound,
            });
        };
        if card.column_id == target_column {
            return Ok(());
        }
        let target_first_card = self
            .engine
            .columns
            .iter()
            .find(|col| col.id == target_column)
            .and_then(|col| col.card_ids.first().cloned());
        let started = Instant::now();
        let moved = match self
            .client
            .execute(
                random_command_id(),
                MoveCard {
                    space: self.space_id.clone(),
                    card: card_id.to_owned(),
                    column: target_column.to_owned(),
                    before: target_first_card,
                    expected: card.version,
                },
                &self.key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => return Err(err.error),
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.move", elapsed_us);

        for column in &mut self.engine.columns {
            if column.id == card.column_id {
                column.card_ids.retain(|id| id != card_id);
            }
            if column.id == target_column {
                column.card_ids.retain(|id| id != card_id);
                column.card_ids.insert(0, card_id.to_owned());
            }
        }
        if let Some(entry) = self.engine.cards.get_mut(card_id) {
            entry.column_id = target_column.to_owned();
            entry.version = moved.version;
        }
        if let Some(editor) = self.engine.editor.as_mut()
            && editor.card_id == card_id
        {
            editor.version = moved.version;
        }
        let target_name = self
            .engine
            .columns
            .iter()
            .find(|col| col.id == target_column)
            .map(|col| col.name.clone())
            .unwrap_or_default();
        self.engine
            .set_status(format!("Перемещено в «{target_name}»"));
        Ok(())
    }

    pub fn render_if_dirty(&mut self) -> Option<Frame> {
        self.engine.render_if_dirty()
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.engine.set_theme(theme);
    }

    fn record_command(&mut self, name: &str, elapsed_us: u64) {
        self.telemetry.last_command = name.to_owned();
        self.telemetry.last_command_us = elapsed_us;
        self.telemetry.total_commands = self.telemetry.total_commands.saturating_add(1);
    }

    pub async fn shutdown(mut self) -> Result<(), CommandError> {
        let _ = self.draft_tx.send(None);
        drop(self.draft_tx);
        if let Some(worker) = self.draft_worker.take() {
            let _ = worker.await;
        }
        self.maintenance.shutdown().await
    }
}

async fn seed_workload(
    client: &CommandClient,
    key: &str,
    workload: WorkloadKind,
) -> Result<String, CommandError> {
    let space = random_entity_id();
    match client
        .execute(
            random_command_id(),
            CreateSpace {
                space: space.clone(),
                name: workload.name().to_owned(),
            },
            key,
        )
        .await
    {
        CommandResponse::Ok(_) => {}
        CommandResponse::Error(err) => return Err(err.error),
    }

    let mut columns = Vec::with_capacity(10);
    for idx in 0..10 {
        let col_id = random_entity_id();
        match client
            .execute(
                random_command_id(),
                CreateColumn {
                    space: space.clone(),
                    column: col_id.clone(),
                    name: format!("Колонка {}", idx + 1),
                },
                key,
            )
            .await
        {
            CommandResponse::Ok(_) => columns.push(col_id),
            CommandResponse::Error(err) => return Err(err.error),
        }
    }

    for idx in 0..workload.card_count() {
        let card_id = random_entity_id();
        let (title, description, col_idx, edits, trash) = sample_card(idx);
        let mut current = match client
            .execute(
                random_command_id(),
                CreateCard {
                    space: space.clone(),
                    column: columns[col_idx].clone(),
                    card: card_id.clone(),
                    title: title.clone(),
                    description: description.clone(),
                },
                key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => return Err(err.error),
        };
        for edit in 1..=edits {
            current = match client
                .execute(
                    random_command_id(),
                    EditCard {
                        space: space.clone(),
                        card: card_id.clone(),
                        title: format!("{title} · {edit}"),
                        description: description.clone(),
                        expected: current.version,
                    },
                    key,
                )
                .await
            {
                CommandResponse::Ok(ok) => ok.result,
                CommandResponse::Error(err) => return Err(err.error),
            };
        }
        if trash {
            let _ = client
                .execute(
                    random_command_id(),
                    TrashCard {
                        space: space.clone(),
                        card: card_id,
                        expected: current.version,
                    },
                    key,
                )
                .await;
        }
    }
    Ok(space)
}
