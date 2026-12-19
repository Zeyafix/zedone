use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use tokio::sync::watch;

use zedone_adapters::CommandClient;
use zedone_core::{
    backup_catalog::{BackupFolder, InspectBackupFolders},
    card_history::{AutosaveCard, BeginCardEditing, FinishCardEditing, RestoreCardText},
    cards::{
        CreateCard, EditCard, ReadCard, ReadCardHistory, RestoreCard, SetCardCompleted, TrashCard,
    },
    cleanup::{ClearHistory, InspectHistory, InspectTrash, PurgeTrash, TrashSelection},
    columns::{CreateColumn, ReadColumn, RenameColumn, RestoreColumn, TrashColumn},
    error::{CommandError, ErrorCode},
    ordering::{MoveCard, MoveColumn},
    replay::CommandId,
    search::{SearchCards, SearchScope},
    snapshots::{ExportSpace, ImportSpace, MAX_ARCHIVE_BYTES},
    spaces::{
        CreateSpace, ListSpaces, ReadSpace, RenameSpace, RestoreSpace, SpaceState, TrashSpace,
    },
    tags::{CreateTag, DeleteTag, ListTags, ReadTag, RenameTag, SetCardTag},
    wire::CommandResponse,
};
use zedone_storage::client_state::{ClientScope, ClientStateStore, EditorDraft};

use crate::{
    draw::{Frame, UiAction},
    layout::{EditorState, HostViewState, UiEngine},
    markdown::safe_http_url,
    state::{
        ActiveScreen, CardItem, ColumnItem, ConfirmKind, ConfirmModal, HistoryModal, MoveKind,
        MoveModal, PromptKind, PromptModal, ServerCardComparison, SpaceSummary, TagItem,
    },
    style::Theme,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCredential {
    pub subject: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostSessionState {
    Unconfigured,
    Unavailable {
        reason: String,
    },
    Configured {
        credential: HostCredential,
        scope: Option<ClientScope>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogOutcome<T> {
    Selected(T),
    Cancelled,
    Unavailable,
}

pub trait HostBridge: Send + Sync {
    fn session_state(&self) -> HostSessionState;
    fn client_state_store(&self) -> Option<ClientStateStore>;
    fn bootstrap_local_access(&self) -> Result<HostCredential, CommandError>;
    fn select_backup_folder(&self, key: &str) -> DialogOutcome<BackupFolder>;
    fn open_archive_file(&self) -> DialogOutcome<Vec<u8>>;
    fn save_archive_file(&self, suggested_name: &str, bytes: &[u8]) -> DialogOutcome<String>;
    fn request_hide_window(&self);
    fn copy_to_clipboard(&self, _text: &str) -> bool {
        false
    }
    fn open_external_url(&self, _url: &str) -> bool {
        false
    }
    fn device_control(
        &self,
    ) -> Option<std::sync::Arc<dyn zedone_adapters::device_control::DeviceControl>> {
        None
    }
    fn request_start_qr_scan(&self) -> bool {
        false
    }
    fn request_cancel_qr_scan(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Default)]
pub struct ActionTelemetry {
    pub last_command: String,
    pub last_command_us: u64,
    pub total_commands: u64,
}

pub struct NativeSession {
    pub(crate) connections: crate::connections::Connections,
    client: CommandClient,
    client_state: Option<ClientStateStore>,
    scope: Option<ClientScope>,
    key: Option<String>,
    space_id: Option<String>,
    draft_tx: watch::Sender<Option<(ClientScope, EditorDraft)>>,
    draft_worker: Option<tokio::task::JoinHandle<()>>,
    pub engine: UiEngine,
    pub telemetry: ActionTelemetry,
}

pub fn random_command_id() -> CommandId {
    let mut id = [0u8; 16];
    let _ = getrandom::fill(&mut id);
    if id == [0u8; 16] {
        id[15] = 1;
    }
    id
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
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

fn decode_hex_archive(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_bytes().as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn draft_id_for_card(card_id: &str) -> String {
    card_id.to_owned()
}

pub fn error_label(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::InvalidRequest => "Некорректные данные запроса",
        ErrorCode::IncompatibleSync => "Несовместимая версия синхронизации",
        ErrorCode::AccessDenied => "Доступ отклонён",
        ErrorCode::NotFound => "Элемент не найден",
        ErrorCode::StaleState => "Состояние устарело: обновите пространство",
        ErrorCode::Conflict => "Обнаружен конфликт данных",
        ErrorCode::CommandMismatch => "Конфликт идентификатора команды",
        ErrorCode::Unavailable => "Служба временно недоступна",
        ErrorCode::OutcomeUnknown => "Результат команды неизвестен: повторите проверку",
    }
}

impl NativeSession {
    pub fn new(
        app_title: impl Into<String>,
        client: CommandClient,
        client_state: Option<ClientStateStore>,
    ) -> Self {
        let (draft_tx, mut draft_rx) = watch::channel::<Option<(ClientScope, EditorDraft)>>(None);
        let worker_store = client_state.clone();
        let draft_worker = tokio::runtime::Handle::try_current().ok().map(|handle| {
            handle.spawn(async move {
                while draft_rx.changed().await.is_ok() {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let latest = draft_rx.borrow_and_update().clone();
                    if let (Some(store), Some((scope, draft))) = (worker_store.clone(), latest) {
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = store.save_draft(&scope, &draft, None);
                        })
                        .await;
                    }
                }
            })
        });
        Self {
            connections: Default::default(),
            client,
            client_state,
            scope: None,
            key: None,
            space_id: None,
            draft_tx,
            draft_worker,
            engine: UiEngine::new(app_title),
            telemetry: ActionTelemetry::default(),
        }
    }

    pub fn space_id(&self) -> Option<&str> {
        self.space_id.as_deref()
    }

    pub fn client(&self) -> &CommandClient {
        &self.client
    }

    pub fn client_state(&self) -> Option<&ClientStateStore> {
        self.client_state.as_ref()
    }

    pub fn scope(&self) -> Option<&ClientScope> {
        self.scope.as_ref()
    }

    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn override_key_for_test(&mut self, key: String) {
        self.key = Some(key);
    }

    pub async fn refresh(&mut self, bridge: &dyn HostBridge) -> Result<(), CommandError> {
        if self.client_state.is_none() {
            self.client_state = bridge.client_state_store();
        }
        let state = bridge.session_state();
        if !matches!(&state,HostSessionState::Configured{credential,scope} if self.key.as_ref()==Some(&credential.key) && self.scope.as_ref()==scope.as_ref() && self.connections.subject==credential.subject)
        {
            self.close_connections();
        }
        match state {
            HostSessionState::Unconfigured => {
                self.key = None;
                self.scope = None;
                self.space_id = None;
                self.engine.set_spaces(Vec::new(), None);
                self.engine.set_view_state(HostViewState::Unconfigured);
                self.engine
                    .set_status("Требуется настройка локального доступа");
                return Ok(());
            }
            HostSessionState::Unavailable { reason } => {
                self.key = None;
                self.scope = None;
                self.engine.set_view_state(HostViewState::Unavailable {
                    reason: reason.clone(),
                });
                self.engine.set_status(reason);
                return Ok(());
            }
            HostSessionState::Configured { credential, scope } => {
                self.connections.subject = credential.subject;
                self.key = Some(credential.key);
                self.scope = scope;
                self.engine.set_view_state(HostViewState::Board);
            }
        }
        if let Err(e) = self.reload_spaces_and_board().await {
            self.close_connections();
            return Err(e);
        }
        if self.engine.screen == ActiveScreen::Connections {
            return Ok(());
        }
        self.refresh_backup_label().await;
        let _ = self.restore_background_draft().await;
        Ok(())
    }

    async fn refresh_backup_label(&mut self) {
        let Some(key) = self.key.clone() else {
            return;
        };
        if let CommandResponse::Ok(ok) = self
            .client
            .execute(random_command_id(), InspectBackupFolders {}, &key)
            .await
        {
            let label = ok
                .result
                .folders
                .iter()
                .find(|f| f.writable)
                .or_else(|| ok.result.folders.first())
                .map(|f| f.label.clone());
            self.engine.set_backup_folder_label(label);
        }
    }

    pub async fn reload_spaces_and_board(&mut self) -> Result<u64, CommandError> {
        let Some(key) = self.key.clone() else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let started = Instant::now();
        let spaces_reply = match self
            .client
            .execute(
                random_command_id(),
                ListSpaces {
                    include_trashed: true,
                    include_contents: None,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result.spaces,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let summaries: Vec<SpaceSummary> = spaces_reply
            .iter()
            .map(SpaceSummary::from_snapshot)
            .collect();
        let chosen = self
            .space_id
            .as_ref()
            .filter(|id| {
                summaries
                    .iter()
                    .any(|s| &s.id == *id && s.state != SpaceState::Trashed)
            })
            .cloned()
            .or_else(|| {
                summaries
                    .iter()
                    .find(|s| s.state != SpaceState::Trashed)
                    .map(|s| s.id.clone())
            });
        self.space_id = chosen.clone();
        self.engine.set_spaces(summaries, chosen.clone());
        if let Some(space_id) = chosen {
            self.load_board(&space_id, &key).await
        } else {
            let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            self.record_command("space.list", elapsed_us);
            self.engine.set_board_with_extras(
                self.engine.app_title.clone(),
                Vec::new(),
                HashMap::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            );
            Ok(elapsed_us)
        }
    }

    async fn load_board(&mut self, space_id: &str, key: &str) -> Result<u64, CommandError> {
        let started = Instant::now();
        let snapshot = match self
            .client
            .execute(
                random_command_id(),
                ReadSpace {
                    space: space_id.to_owned(),
                    include_column_contents: Some(false),
                },
                key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("space.read", elapsed_us);

        let space_name = snapshot
            .names
            .first()
            .cloned()
            .unwrap_or_else(|| "ZeDone".to_owned());
        let mut columns = Vec::new();
        let mut trashed_columns = Vec::new();
        let mut col_lookup = HashMap::new();
        let mut cards = HashMap::new();
        let mut trashed_cards = Vec::new();
        let mut tags = Vec::new();

        if let Some(contents) = snapshot.contents {
            for tag in &contents.tags {
                tags.push(TagItem::from_snapshot(tag));
            }
            for column in &contents.columns {
                let item = ColumnItem::from_snapshot(column);
                if column.state == SpaceState::Trashed {
                    trashed_columns.push(item);
                } else {
                    let index = columns.len();
                    col_lookup.insert(item.id.clone(), index);
                    columns.push(item);
                }
            }
            for card in &contents.cards {
                let item = CardItem::from_snapshot(card);
                if card.state == SpaceState::Trashed {
                    trashed_cards.push(item);
                    continue;
                }
                if let Some(&col_idx) = col_lookup.get(&item.column_id) {
                    columns[col_idx].card_ids.push(item.id.clone());
                    cards.insert(item.id.clone(), item);
                } else {
                    trashed_cards.push(item);
                }
            }
        }
        self.engine.set_board_with_extras(
            space_name,
            columns,
            cards,
            tags,
            trashed_columns,
            trashed_cards,
        );
        Ok(elapsed_us)
    }

    pub async fn poll_autosave(&mut self) -> bool {
        let should_run = self
            .engine
            .editor
            .as_ref()
            .is_some_and(|e| e.should_autosave_now(Instant::now()));
        if !should_run {
            return false;
        }
        self.autosave_editor_now().await
    }

    pub async fn autosave_editor_now(&mut self) -> bool {
        let (Some(key), Some(space_id), Some(editor)) = (
            self.key.clone(),
            self.space_id.clone(),
            self.engine.editor.clone(),
        ) else {
            return false;
        };
        let Some(session_id) = editor.session_id.clone() else {
            return false;
        };
        if !editor.is_valid_title() || !editor.is_dirty() {
            return false;
        }
        let started = Instant::now();
        let reply = self
            .client
            .execute(
                random_command_id(),
                AutosaveCard {
                    space: space_id.clone(),
                    card: editor.card_id.clone(),
                    session: session_id,
                    title: editor.title.clone(),
                    description: editor.description.clone(),
                    expected: editor.version,
                },
                &key,
            )
            .await;
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.autosave", elapsed_us);
        match reply {
            CommandResponse::Ok(ok) => {
                let updated = ok.result;
                let saved_title = updated.titles.first().cloned().unwrap_or_default();
                let saved_desc = updated.descriptions.first().cloned().unwrap_or_default();
                if let Some(card) = self.engine.cards.get_mut(&editor.card_id) {
                    card.update_text(saved_title.clone(), saved_desc.clone(), updated.version);
                }
                if let Some(ed) = self.engine.editor.as_mut()
                    && ed.card_id == editor.card_id
                {
                    ed.mark_saved(saved_title, saved_desc, updated.version);
                    if !ed.is_dirty() {
                        let _ = self.draft_tx.send(None);
                        if let (Some(store), Some(scope)) = (&self.client_state, &self.scope) {
                            let _ = store.discard_draft(
                                scope,
                                &draft_id_for_card(&ed.card_id),
                                "autosave",
                            );
                        }
                    }
                }
                self.engine.set_status("Автосохранение выполнено");
                true
            }
            CommandResponse::Error(err) => {
                self.handle_editor_command_error(&space_id, &editor.card_id, &key, err.error.code)
                    .await;
                true
            }
        }
    }

    async fn handle_editor_command_error(
        &mut self,
        space_id: &str,
        card_id: &str,
        key: &str,
        code: ErrorCode,
    ) {
        if code == ErrorCode::StaleState
            && let CommandResponse::Ok(ok) = self
                .client
                .execute(
                    random_command_id(),
                    ReadCard {
                        space: space_id.to_owned(),
                        card: card_id.to_owned(),
                    },
                    key,
                )
                .await
        {
            let live = ok.result;
            let comp = ServerCardComparison {
                title: live.titles.first().cloned().unwrap_or_default(),
                description: live.descriptions.first().cloned().unwrap_or_default(),
                version: live.version,
            };
            if let Some(ed) = self.engine.editor.as_mut() {
                ed.server_comparison = Some(comp);
                ed.error = None;
                ed.blocked = true;
            }
            self.persist_active_draft();
            self.engine
                .set_status("Карточка изменена в другой сессии: выберите действие");
            return;
        }
        let msg = error_label(code);
        if let Some(ed) = self.engine.editor.as_mut() {
            ed.error = Some(msg.to_owned());
            ed.autosave_dirty = false;
        }
        self.persist_active_draft();
        self.engine.set_status(msg);
    }

    pub async fn handle_back(&mut self, bridge: &dyn HostBridge) -> Result<bool, CommandError> {
        if self.engine.qr_scanner.is_some() {
            return self.apply_action(UiAction::CancelQrScan, bridge).await;
        }
        if self.engine.confirm_modal.is_some() {
            return self
                .apply_action(UiAction::CancelConfirmDialog, bridge)
                .await;
        }
        if self.engine.move_modal.is_some() {
            return self.apply_action(UiAction::CancelMoveDialog, bridge).await;
        }
        if self.engine.prompt_modal.is_some() {
            return self
                .apply_action(UiAction::CancelPromptDialog, bridge)
                .await;
        }
        if self.engine.history_modal.is_some() {
            return self.apply_action(UiAction::CloseCardHistory, bridge).await;
        }
        if let Some(editor) = &self.engine.editor {
            if editor.discard_warning {
                return self.apply_action(UiAction::StayInEditor, bridge).await;
            }
            return self.apply_action(UiAction::CancelEditor, bridge).await;
        }
        match self.engine.screen {
            ActiveScreen::Connections => self.apply_action(UiAction::ConnectionBack, bridge).await,
            ActiveScreen::Search => self.apply_action(UiAction::CloseSearch, bridge).await,
            ActiveScreen::Trash => self.apply_action(UiAction::CloseTrash, bridge).await,
            ActiveScreen::Tags => self.apply_action(UiAction::CloseTags, bridge).await,
            ActiveScreen::SpacesList if self.space_id.is_some() => {
                self.engine.screen = ActiveScreen::Board;
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub async fn apply_action(
        &mut self,
        action: UiAction,
        bridge: &dyn HostBridge,
    ) -> Result<bool, CommandError> {
        match action {
            UiAction::OpenConnections
            | UiAction::ConnectionBack
            | UiAction::ConnectionRow { .. } => self.connection_action(action, bridge).await,
            UiAction::None => Ok(false),
            UiAction::ToggleTheme => {
                self.engine.toggle_theme();
                Ok(true)
            }
            UiAction::CycleFontScale => {
                self.engine.cycle_font_scale();
                Ok(true)
            }
            UiAction::Refresh => {
                self.refresh(bridge).await?;
                self.engine.set_status("Данные обновлены");
                Ok(true)
            }
            UiAction::HideWindow => {
                self.persist_on_hide();
                bridge.request_hide_window();
                Ok(true)
            }
            UiAction::BootstrapAccess => match bridge.bootstrap_local_access() {
                Ok(_) => {
                    self.refresh(bridge).await?;
                    self.engine.set_status("Локальный доступ настроен");
                    Ok(true)
                }
                Err(err) => {
                    self.engine.set_status(error_label(err.code));
                    Err(err)
                }
            },
            UiAction::OpenSpacesView => {
                self.engine.capture_focus_return();
                self.engine.save_current_space_scroll();
                self.engine.screen = ActiveScreen::SpacesList;
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::ToggleSpacesTrash => {
                self.engine.spaces_show_trash = !self.engine.spaces_show_trash;
                self.engine.spaces_scroll_y = 0.0;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::CreateDefaultSpace => {
                let Some(key) = self.key.clone() else {
                    self.engine.set_status(error_label(ErrorCode::AccessDenied));
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                let space_id = random_entity_id();
                match self
                    .client
                    .execute(
                        random_command_id(),
                        CreateSpace {
                            space: space_id.clone(),
                            name: "Пространство".to_owned(),
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {}
                    CommandResponse::Error(err) => {
                        self.engine.set_status(error_label(err.error.code));
                        return Err(err.error);
                    }
                }
                let col_id = random_entity_id();
                let _ = self
                    .client
                    .execute(
                        random_command_id(),
                        CreateColumn {
                            space: space_id.clone(),
                            column: col_id,
                            name: "Колонка 1".to_owned(),
                        },
                        &key,
                    )
                    .await;
                self.space_id = Some(space_id);
                self.engine.screen = ActiveScreen::Board;
                self.reload_spaces_and_board().await?;
                self.engine.set_status("Пространство создано");
                Ok(true)
            }
            UiAction::OpenCreateSpace => {
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::CreateSpace,
                    title: "Новое пространство".to_owned(),
                    primary_label: "Название пространства".to_owned(),
                    secondary_label: None,
                    submit_label: "Создать".to_owned(),
                    primary_value: String::new(),
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenRenameSpace { space_id } => {
                let Some(space) = self
                    .engine
                    .spaces
                    .iter()
                    .find(|s| s.id == space_id)
                    .cloned()
                else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::RenameSpace {
                        space_id,
                        expected: space.version,
                    },
                    title: "Переименовать пространство".to_owned(),
                    primary_label: "Новое название".to_owned(),
                    secondary_label: None,
                    submit_label: "Сохранить".to_owned(),
                    primary_value: space.name,
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenTrashSpace { space_id } => {
                let Some(key) = self.key.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                let snap = match self
                    .client
                    .execute(
                        random_command_id(),
                        ReadSpace {
                            space: space_id.clone(),
                            include_column_contents: Some(false),
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(ok) => ok.result,
                    CommandResponse::Error(err) => {
                        self.engine.set_status(error_label(err.error.code));
                        return Err(err.error);
                    }
                };
                let name = snap
                    .names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Пространство".to_owned());
                let (col_count, card_count) = snap
                    .contents
                    .as_ref()
                    .map_or((0, 0), |c| (c.columns.len(), c.cards.len()));
                self.engine.capture_focus_return();
                self.engine.confirm_modal = Some(ConfirmModal {
                    kind: ConfirmKind::TrashSpace { space_id },
                    title: "Отправить пространство в корзину?".to_owned(),
                    summary: format!("Пространство «{name}» будет перемещено в корзину."),
                    warning: "Колонки и карточки останутся сохранёнными в корзине пространств до ручной очистки."
                        .to_owned(),
                    scope_lines: vec![
                        format!("Колонок внутри: {col_count}"),
                        format!("Карточек внутри: {card_count}"),
                    ],
                    confirm_label: "В корзину".to_owned(),
                    requires_checkbox: false,
                    checked: false,
                    blocked_reason: None,
                    expected: snap.version,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::RestoreSpace { space_id } => {
                let Some(key) = self.key.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                let Some(space) = self
                    .engine
                    .spaces
                    .iter()
                    .find(|s| s.id == space_id)
                    .cloned()
                else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                let started = Instant::now();
                match self
                    .client
                    .execute(
                        random_command_id(),
                        RestoreSpace {
                            space: space_id.clone(),
                            expected: space.version,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        let elapsed_us =
                            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                        self.record_command("space.restore", elapsed_us);
                        self.space_id = Some(space_id);
                        self.engine.spaces_show_trash = false;
                        self.reload_spaces_and_board().await?;
                        self.engine.set_status("Пространство восстановлено");
                        Ok(true)
                    }
                    CommandResponse::Error(err) => {
                        self.engine.set_status(error_label(err.error.code));
                        Err(err.error)
                    }
                }
            }
            UiAction::SelectSpace { space_id } => {
                self.engine.save_current_space_scroll();
                self.persist_on_hide();
                self.engine.editor = None;
                self.engine.screen = ActiveScreen::Board;
                self.space_id = Some(space_id);
                self.reload_spaces_and_board().await?;
                let _ = self.restore_background_draft().await;
                Ok(true)
            }
            UiAction::OpenCreateColumn => {
                if self.space_id.is_none() {
                    return Ok(false);
                }
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::CreateColumn,
                    title: "Новая колонка".to_owned(),
                    primary_label: "Название колонки".to_owned(),
                    secondary_label: None,
                    submit_label: "Создать".to_owned(),
                    primary_value: String::new(),
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenRenameColumn { column_id } => {
                let Some(col) = self
                    .engine
                    .columns
                    .iter()
                    .find(|c| c.id == column_id)
                    .cloned()
                else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::RenameColumn {
                        column_id,
                        expected: col.version,
                    },
                    title: "Переименовать колонку".to_owned(),
                    primary_label: "Новое название колонки".to_owned(),
                    secondary_label: None,
                    submit_label: "Сохранить".to_owned(),
                    primary_value: col.name,
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenMoveColumn { column_id } => {
                let Some(col) = self
                    .engine
                    .columns
                    .iter()
                    .find(|c| c.id == column_id)
                    .cloned()
                else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.engine.move_modal = Some(MoveModal {
                    kind: MoveKind::Column { column_id },
                    item_label: col.name,
                    target_column_id: String::new(),
                    before_id: None,
                    expected: col.version,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::MoveColumn { column_id, before } => {
                self.move_column(&column_id, before).await?;
                Ok(true)
            }
            UiAction::OpenTrashColumn { column_id } => {
                let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                let snap = match self
                    .client
                    .execute(
                        random_command_id(),
                        ReadColumn {
                            space: space_id,
                            column: column_id.clone(),
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(ok) => ok.result,
                    CommandResponse::Error(err) => {
                        self.engine.set_status(error_label(err.error.code));
                        return Err(err.error);
                    }
                };
                let name = snap
                    .names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Колонка".to_owned());
                let card_count = snap.contents.as_ref().map_or(0, Vec::len);
                self.engine.capture_focus_return();
                self.engine.confirm_modal = Some(ConfirmModal {
                    kind: ConfirmKind::TrashColumn { column_id },
                    title: "Отправить колонку в корзину?".to_owned(),
                    summary: format!("Колонка «{name}» будет перемещена в корзину пространства."),
                    warning: "Карточки внутри колонки можно вернуть, восстановив колонку или карточки из корзины."
                        .to_owned(),
                    scope_lines: vec![format!("Карточек в колонке: {card_count}")],
                    confirm_label: "В корзину".to_owned(),
                    requires_checkbox: false,
                    checked: false,
                    blocked_reason: None,
                    expected: snap.version,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::RestoreColumn { column_id } => {
                let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                let Some(col) = self
                    .engine
                    .trashed_columns
                    .iter()
                    .find(|c| c.id == column_id)
                    .cloned()
                else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                let started = Instant::now();
                match self
                    .client
                    .execute(
                        random_command_id(),
                        RestoreColumn {
                            space: space_id.clone(),
                            column: column_id,
                            expected: col.version,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        let elapsed_us =
                            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                        self.record_command("column.restore", elapsed_us);
                        self.load_board(&space_id, &key).await?;
                        self.engine.set_status("Колонка восстановлена");
                        Ok(true)
                    }
                    CommandResponse::Error(err) => {
                        self.engine.set_status(error_label(err.error.code));
                        Err(err.error)
                    }
                }
            }
            UiAction::OpenCreateCard { column_id } => {
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::CreateCard { column_id },
                    title: "Новая карточка".to_owned(),
                    primary_label: "Заголовок карточки".to_owned(),
                    secondary_label: Some("Описание (поддерживается Markdown)".to_owned()),
                    submit_label: "Создать".to_owned(),
                    primary_value: String::new(),
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenCard { card_id } => {
                self.engine.capture_focus_return();
                self.open_card(&card_id).await?;
                Ok(true)
            }
            UiAction::ToggleCardCompleted { card_id } => {
                self.toggle_card_completed(&card_id).await?;
                Ok(true)
            }
            UiAction::OpenMoveCard { card_id } => {
                let Some(card) = self.engine.cards.get(&card_id).cloned() else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.engine.move_modal = Some(MoveModal {
                    kind: MoveKind::Card { card_id },
                    item_label: card.title,
                    target_column_id: card.column_id,
                    before_id: None,
                    expected: card.version,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::MoveCard {
                card_id,
                target_column,
                before,
            } => {
                self.move_card(&card_id, &target_column, before).await?;
                Ok(true)
            }
            UiAction::OpenTrashCard { card_id } => {
                let Some(card) = self.engine.cards.get(&card_id).cloned() else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.engine.confirm_modal = Some(ConfirmModal {
                    kind: ConfirmKind::TrashCard { card_id },
                    title: "Отправить карточку в корзину?".to_owned(),
                    summary: format!("Карточка «{}» будет перемещена в корзину.", card.title),
                    warning: "Карточку можно восстановить из корзины пространства.".to_owned(),
                    scope_lines: Vec::new(),
                    confirm_label: "В корзину".to_owned(),
                    requires_checkbox: false,
                    checked: false,
                    blocked_reason: None,
                    expected: card.version,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::RestoreCard { card_id, column_id } => {
                self.restore_card(&card_id, column_id).await?;
                Ok(true)
            }
            UiAction::OpenTags => {
                if self.space_id.is_none() {
                    return Ok(false);
                }
                self.engine.capture_focus_return();
                self.engine.screen = ActiveScreen::Tags;
                self.engine.tags_view.scroll_y = 0.0;
                self.reload_tags().await?;
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::CloseTags => {
                self.engine.screen = ActiveScreen::Board;
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            UiAction::OpenCreateTag => {
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::CreateTag,
                    title: "Новый тег".to_owned(),
                    primary_label: "Название тега".to_owned(),
                    secondary_label: None,
                    submit_label: "Создать".to_owned(),
                    primary_value: String::new(),
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenRenameTag { tag_id } => {
                let Some(tag) = self.engine.tags.iter().find(|t| t.id == tag_id).cloned() else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.engine.prompt_modal = Some(PromptModal {
                    kind: PromptKind::RenameTag {
                        tag_id,
                        expected: tag.version,
                    },
                    title: "Переименовать тег".to_owned(),
                    primary_label: "Новое название тега".to_owned(),
                    secondary_label: None,
                    submit_label: "Сохранить".to_owned(),
                    primary_value: tag.name,
                    secondary_value: String::new(),
                    text_sync_revision: 1,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenDeleteTag { tag_id } => {
                let Some(tag) = self.engine.tags.iter().find(|t| t.id == tag_id).cloned() else {
                    return Ok(false);
                };
                let used_count = self
                    .engine
                    .cards
                    .values()
                    .filter(|c| c.tags.contains(&tag_id))
                    .count();
                self.engine.capture_focus_return();
                self.engine.confirm_modal = Some(ConfirmModal {
                    kind: ConfirmKind::DeleteTag { tag_id },
                    title: "Удалить тег безвозвратно?".to_owned(),
                    summary: format!("Тег «{}» будет удалён из пространства.", tag.name),
                    warning: "Это действие необратимо. Тег будет снят со всех карточек и не попадёт в корзину."
                        .to_owned(),
                    scope_lines: vec![format!("Назначен карточкам на доске: {used_count}")],
                    confirm_label: "Удалить тег".to_owned(),
                    requires_checkbox: true,
                    checked: false,
                    blocked_reason: None,
                    expected: tag.version,
                    error: None,
                });
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::ToggleCardTag { card_id, tag_id } => {
                self.toggle_card_tag(&card_id, &tag_id).await?;
                Ok(true)
            }
            UiAction::OpenSearch => {
                self.engine.capture_focus_return();
                if self.space_id.is_none() {
                    self.engine.search.all_spaces = true;
                }
                self.engine.search.text_sync_revision =
                    self.engine.search.text_sync_revision.saturating_add(1);
                self.engine.screen = ActiveScreen::Search;
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::CloseSearch => {
                self.engine.screen = if self.space_id.is_some() {
                    ActiveScreen::Board
                } else {
                    ActiveScreen::SpacesList
                };
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            UiAction::SetSearchScope { all_spaces } => {
                self.engine.search.all_spaces = all_spaces || self.space_id.is_none();
                self.engine.search.error = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::SubmitSearch => {
                self.run_search().await?;
                Ok(true)
            }
            UiAction::ClearSearch => {
                self.engine.search.query.clear();
                self.engine.search.results = None;
                self.engine.search.error = None;
                self.engine.search.scroll_y = 0.0;
                self.engine.search.text_sync_revision =
                    self.engine.search.text_sync_revision.saturating_add(1);
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenTrash => {
                let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
                    return Ok(false);
                };
                self.engine.capture_focus_return();
                self.load_board(&space_id, &key).await?;
                self.engine.trash.selected_columns.clear();
                self.engine.trash.selected_cards.clear();
                self.engine.trash.scroll_y = 0.0;
                self.engine.screen = ActiveScreen::Trash;
                self.engine.focused_node_id = None;
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::CloseTrash => {
                self.engine.screen = ActiveScreen::Board;
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            UiAction::ToggleTrashSelectColumn { column_id } => {
                if let Some(pos) = self
                    .engine
                    .trash
                    .selected_columns
                    .iter()
                    .position(|id| id == &column_id)
                {
                    self.engine.trash.selected_columns.remove(pos);
                } else {
                    self.engine.trash.selected_columns.push(column_id);
                }
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::ToggleTrashSelectCard { card_id } => {
                if let Some(pos) = self
                    .engine
                    .trash
                    .selected_cards
                    .iter()
                    .position(|id| id == &card_id)
                {
                    self.engine.trash.selected_cards.remove(pos);
                } else {
                    self.engine.trash.selected_cards.push(card_id);
                }
                self.engine.mark_dirty();
                Ok(true)
            }
            UiAction::OpenPurgeTrash { selection } => {
                self.open_purge_trash(selection).await?;
                Ok(true)
            }
            UiAction::OpenCardHistory { card_id } => {
                self.open_card_history(&card_id).await?;
                Ok(true)
            }
            UiAction::CloseCardHistory => {
                self.engine.history_modal = None;
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            UiAction::LoadMoreCardHistory => {
                self.load_more_card_history().await?;
                Ok(true)
            }
            UiAction::SelectHistoryVersion { version_id } => {
                if let Some(history) = self.engine.history_modal.as_mut() {
                    history.selected_id = Some(version_id);
                    history.error = None;
                    self.engine.mark_dirty();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::RestoreHistoryVersion { version_id } => {
                self.restore_history_version(&version_id).await?;
                Ok(true)
            }
            UiAction::OpenClearHistory { card_id } => {
                self.open_clear_history(card_id).await?;
                Ok(true)
            }
            UiAction::SelectBackupFolder => {
                let Some(key) = self.key.clone() else {
                    self.engine.set_status(error_label(ErrorCode::AccessDenied));
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                match bridge.select_backup_folder(&key) {
                    DialogOutcome::Selected(folder) => {
                        let label = folder.label.clone();
                        self.engine.set_backup_folder_label(Some(label.clone()));
                        self.engine
                            .set_status(format!("Папка резервных копий: {label}"));
                        Ok(true)
                    }
                    DialogOutcome::Cancelled => {
                        self.engine.set_status("Выбор папки отменён");
                        Ok(true)
                    }
                    DialogOutcome::Unavailable => {
                        self.engine
                            .set_status("Не удалось выбрать папку резервных копий");
                        Err(CommandError {
                            code: ErrorCode::Unavailable,
                        })
                    }
                }
            }
            UiAction::ImportArchive => {
                let Some(key) = self.key.clone() else {
                    self.engine.set_status(error_label(ErrorCode::AccessDenied));
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                };
                match bridge.open_archive_file() {
                    DialogOutcome::Selected(bytes) => {
                        if bytes.is_empty() || bytes.len() > MAX_ARCHIVE_BYTES {
                            self.engine.set_status("Архив пустой или превышает лимит");
                            return Err(CommandError {
                                code: ErrorCode::InvalidRequest,
                            });
                        }
                        let started = Instant::now();
                        match self
                            .client
                            .execute(
                                random_command_id(),
                                ImportSpace {
                                    archive: Some(hex_bytes(&bytes)),
                                    upload: None,
                                },
                                &key,
                            )
                            .await
                        {
                            CommandResponse::Ok(ok) => {
                                let elapsed_us = u64::try_from(started.elapsed().as_micros())
                                    .unwrap_or(u64::MAX);
                                self.record_command("space.import", elapsed_us);
                                self.space_id = Some(ok.result.space);
                                self.engine.screen = ActiveScreen::Board;
                                self.reload_spaces_and_board().await?;
                                self.engine.set_status("Пространство импортировано");
                                Ok(true)
                            }
                            CommandResponse::Error(err) => {
                                self.engine.set_status(error_label(err.error.code));
                                Err(err.error)
                            }
                        }
                    }
                    DialogOutcome::Cancelled => {
                        self.engine.set_status("Импорт отменён");
                        Ok(true)
                    }
                    DialogOutcome::Unavailable => {
                        self.engine.set_status("Не удалось открыть архив");
                        Err(CommandError {
                            code: ErrorCode::Unavailable,
                        })
                    }
                }
            }
            UiAction::ExportArchive => {
                let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
                    self.engine
                        .set_status("Нет активного пространства для экспорта");
                    return Ok(false);
                };
                let started = Instant::now();
                let archive_hex = match self
                    .client
                    .execute(
                        random_command_id(),
                        ExportSpace {
                            space: space_id.clone(),
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(ok) => ok.result.archive,
                    CommandResponse::Error(err) => {
                        self.engine.set_status(error_label(err.error.code));
                        return Err(err.error);
                    }
                };
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command("space.export", elapsed_us);
                let Some(bytes) = decode_hex_archive(&archive_hex) else {
                    self.engine.set_status("Ошибка формирования архива");
                    return Err(CommandError {
                        code: ErrorCode::Unavailable,
                    });
                };
                let suggested = format!("{}.zedspace", self.engine.space_name);
                match bridge.save_archive_file(&suggested, &bytes) {
                    DialogOutcome::Selected(path) => {
                        self.engine.set_status(format!("Экспортировано: {path}"));
                        Ok(true)
                    }
                    DialogOutcome::Cancelled => {
                        self.engine.set_status("Экспорт отменён");
                        Ok(true)
                    }
                    DialogOutcome::Unavailable => {
                        self.engine.set_status("Не удалось сохранить архив");
                        Err(CommandError {
                            code: ErrorCode::Unavailable,
                        })
                    }
                }
            }
            UiAction::ToggleEditorPreview => {
                if let Some(editor) = self.engine.editor.as_mut() {
                    editor.preview_mode = !editor.preview_mode;
                    editor.link_error = None;
                    if !editor.preview_mode {
                        editor.text_sync_revision = editor.text_sync_revision.saturating_add(1);
                    }
                    self.engine.mark_dirty();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::SaveEditor => {
                self.save_editor().await?;
                Ok(true)
            }
            UiAction::CancelEditor => {
                self.request_cancel_editor().await?;
                Ok(true)
            }
            UiAction::StayInEditor => {
                if let Some(editor) = self.engine.editor.as_mut() {
                    editor.discard_warning = false;
                    self.engine.mark_dirty();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::KeepDraftAndCloseEditor => {
                self.keep_draft_and_close_editor().await?;
                Ok(true)
            }
            UiAction::ConfirmDiscardEditor => {
                self.discard_and_close_editor().await?;
                Ok(true)
            }
            UiAction::RetryEditorCommand => {
                if let Some(editor) = self.engine.editor.as_mut() {
                    editor.error = None;
                }
                self.save_editor().await?;
                Ok(true)
            }
            UiAction::AcceptServerVersion => {
                if let Some(editor) = self.engine.editor.as_mut()
                    && let Some(comp) = editor.server_comparison.clone()
                {
                    let card_id = editor.card_id.clone();
                    editor.accept_server_version(comp.clone());
                    if let Some(card) = self.engine.cards.get_mut(&card_id) {
                        card.update_text(comp.title, comp.description, comp.version);
                    }
                    let _ = self.draft_tx.send(None);
                    if let (Some(store), Some(scope)) = (&self.client_state, &self.scope) {
                        let _ = store.discard_draft(scope, &draft_id_for_card(&card_id), "server");
                    }
                    self.engine.set_status("Принята сохранённая версия");
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::ApplyDraftToServer => {
                if let Some(editor) = self.engine.editor.as_mut()
                    && let Some(comp) = editor.server_comparison.take()
                {
                    editor.version = comp.version;
                    editor.blocked = false;
                    editor.error = None;
                }
                self.save_editor().await?;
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
            UiAction::CopyEditorText => {
                if let Some(editor) = &self.engine.editor {
                    let combined = if editor.description.is_empty() {
                        editor.title.clone()
                    } else {
                        format!("{}\n{}", editor.title, editor.description)
                    };
                    if bridge.copy_to_clipboard(&combined) {
                        self.engine.set_status("Текст скопирован в буфер");
                    } else {
                        self.engine.set_status("Буфер обмена недоступен");
                    }
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::OpenExternalUrl { url } => {
                let Some(safe) = safe_http_url(&url) else {
                    if let Some(editor) = self.engine.editor.as_mut() {
                        editor.link_error = Some(
                            "Небезопасная ссылка заблокирована (разрешены только http/https)"
                                .to_owned(),
                        );
                    }
                    self.engine.set_status("Небезопасная ссылка заблокирована");
                    return Ok(true);
                };
                if bridge.open_external_url(&safe) {
                    if let Some(editor) = self.engine.editor.as_mut() {
                        editor.link_error = None;
                    }
                    self.engine.set_status(format!("Открыта ссылка: {safe}"));
                } else {
                    if let Some(editor) = self.engine.editor.as_mut() {
                        editor.link_error = Some("Не удалось открыть внешнюю ссылку".to_owned());
                    }
                    self.engine.set_status("Не удалось открыть внешнюю ссылку");
                }
                Ok(true)
            }
            UiAction::SubmitPromptDialog => {
                if self
                    .engine
                    .prompt_modal
                    .as_ref()
                    .is_some_and(|m| matches!(m.kind, PromptKind::Connection { .. }))
                {
                    return self.connection_action(action, bridge).await;
                }
                self.submit_prompt_dialog().await?;
                Ok(true)
            }
            UiAction::CancelPromptDialog => {
                self.connections.clear_input();
                self.engine.prompt_modal = None;
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            UiAction::MoveDialogSelectColumn { column_id } => {
                if let Some(modal) = self.engine.move_modal.as_mut() {
                    modal.target_column_id = column_id;
                    modal.before_id = None;
                    modal.error = None;
                    self.engine.mark_dirty();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::MoveDialogSelectBefore { before } => {
                if let Some(modal) = self.engine.move_modal.as_mut() {
                    modal.before_id = before;
                    modal.error = None;
                    self.engine.mark_dirty();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::SubmitMoveDialog => {
                self.submit_move_dialog().await?;
                Ok(true)
            }
            UiAction::CancelMoveDialog => {
                self.engine.move_modal = None;
                self.engine.restore_focus_by_label();
                Ok(true)
            }
            UiAction::ToggleConfirmCheckbox => {
                if let Some(modal) = self.engine.confirm_modal.as_mut() {
                    modal.checked = !modal.checked;
                    modal.error = None;
                    self.engine.mark_dirty();
                    return Ok(true);
                }
                Ok(false)
            }
            UiAction::ConfirmDestructiveAction => {
                self.confirm_destructive_action().await?;
                Ok(true)
            }
            UiAction::CancelConfirmDialog => {
                self.engine.confirm_modal = None;
                self.engine.restore_focus_by_label();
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
                    Box::pin(self.apply_action(next, bridge)).await
                }
            }
            UiAction::StartQrScan => {
                if bridge.request_start_qr_scan() {
                    Ok(true)
                } else {
                    self.open_qr_input();
                    Ok(true)
                }
            }
            UiAction::CancelQrScan => {
                let _ = bridge.request_cancel_qr_scan();
                self.engine.set_qr_scanner(None);
                self.engine.set_status("Сканирование отменено");
                Ok(true)
            }
        }
    }

    pub async fn import_archive_bytes(&mut self, bytes: &[u8]) -> Result<bool, CommandError> {
        let Some(key) = self.key.clone() else {
            self.engine.set_status(error_label(ErrorCode::AccessDenied));
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        if bytes.is_empty() || bytes.len() > MAX_ARCHIVE_BYTES {
            self.engine.set_status("Архив пустой или превышает лимит");
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            });
        }
        let started = Instant::now();
        match self
            .client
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
            CommandResponse::Ok(ok) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command("space.import", elapsed_us);
                self.space_id = Some(ok.result.space);
                self.engine.screen = ActiveScreen::Board;
                self.reload_spaces_and_board().await?;
                self.engine.set_status("Пространство импортировано");
                Ok(true)
            }
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                Err(err.error)
            }
        }
    }

    pub async fn export_active_archive_bytes(&mut self) -> Result<(String, Vec<u8>), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            self.engine
                .set_status("Нет активного пространства для экспорта");
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let started = Instant::now();
        let archive_hex = match self
            .client
            .execute(random_command_id(), ExportSpace { space: space_id }, &key)
            .await
        {
            CommandResponse::Ok(ok) => ok.result.archive,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("space.export", elapsed_us);
        let Some(bytes) = decode_hex_archive(&archive_hex) else {
            self.engine.set_status("Ошибка формирования архива");
            return Err(CommandError {
                code: ErrorCode::Unavailable,
            });
        };
        let suggested = format!("{}.zedspace", self.engine.space_name);
        Ok((suggested, bytes))
    }

    pub fn update_primary_input(&mut self, text: String) -> bool {
        if let Some(modal) = self.engine.prompt_modal.as_mut() {
            if modal.primary_value == text {
                return false;
            }
            modal.primary_value = text;
            modal.error = None;
            self.engine.mark_dirty();
            return true;
        }
        if let Some(editor) = self.engine.editor.as_mut() {
            let changed = editor.set_title_from_input(text);
            if changed {
                self.schedule_draft_save();
                self.engine.mark_dirty();
            }
            return changed;
        }
        if self.engine.screen == ActiveScreen::Search {
            if self.engine.search.query == text {
                return false;
            }
            self.engine.search.query = text;
            self.engine.search.error = None;
            self.engine.mark_dirty();
            return true;
        }
        false
    }

    pub fn update_secondary_input(&mut self, text: String) -> bool {
        if let Some(modal) = self.engine.prompt_modal.as_mut()
            && modal.has_secondary()
        {
            if matches!(modal.kind, PromptKind::Connection { secret_input: true })
                && self.connections.accept_code(&text)
            {
                modal.secondary_value.clear();
                modal.error = None;
                self.engine.mark_dirty();
                return true;
            }
            if modal.secondary_value == text {
                return false;
            }
            modal.secondary_value = text;
            modal.error = None;
            self.engine.mark_dirty();
            return true;
        }
        if let Some(editor) = self.engine.editor.as_mut() {
            let changed = editor.set_description_from_input(text);
            if changed {
                self.schedule_draft_save();
                self.engine.mark_dirty();
            }
            return changed;
        }
        false
    }

    pub fn update_editor_title(&mut self, title: String) -> bool {
        self.update_primary_input(title)
    }

    pub fn update_editor_description(&mut self, description: String) -> bool {
        self.update_secondary_input(description)
    }

    pub fn persist_on_hide(&mut self) {
        self.protect_connections();
        let _ = self.draft_tx.send(None);
        self.persist_active_draft();
    }

    pub async fn on_reopen(&mut self, bridge: &dyn HostBridge) -> Result<bool, CommandError> {
        self.refresh(bridge).await?;
        self.engine.mark_dirty();
        Ok(true)
    }

    fn build_active_draft(&self) -> Option<(ClientScope, EditorDraft)> {
        let editor = self.engine.editor.as_ref()?;
        let scope = self.scope.clone()?;
        let space = self.space_id.clone()?;
        Some((
            scope.clone(),
            EditorDraft {
                id: draft_id_for_card(&editor.card_id),
                subject: scope.subject,
                space,
                card: editor.card_id.clone(),
                version: editor.version,
                title: editor.title.clone(),
                description: editor.description.clone(),
                saved_title: editor.saved_title.clone(),
                saved_description: editor.saved_description.clone(),
            },
        ))
    }

    fn schedule_draft_save(&self) {
        if let Some(pair) = self.build_active_draft() {
            let _ = self.draft_tx.send(Some(pair));
        }
    }

    fn persist_active_draft(&self) {
        if let (Some(store), Some((scope, draft))) = (&self.client_state, self.build_active_draft())
        {
            let _ = store.save_draft(&scope, &draft, None);
        }
    }

    async fn restore_background_draft(&mut self) -> Result<bool, CommandError> {
        if self.engine.editor.is_some() {
            return Ok(false);
        }
        let (Some(store), Some(scope), Some(space_id)) =
            (&self.client_state, &self.scope, &self.space_id)
        else {
            return Ok(false);
        };
        let Ok(drafts) = store.list_drafts(scope) else {
            return Ok(false);
        };
        let Some(draft) = drafts.into_iter().find(|d| &d.space == space_id) else {
            return Ok(false);
        };
        let Some(card) = self.engine.cards.get(&draft.card).cloned() else {
            return Ok(false);
        };
        let session_id = if let Some(key) = self.key.clone() {
            let begin_id = random_command_id();
            let begin_hex = hex_bytes(&begin_id);
            match self
                .client
                .execute(
                    begin_id,
                    BeginCardEditing {
                        space: space_id.clone(),
                        card: card.id.clone(),
                        expected: card.version,
                    },
                    &key,
                )
                .await
            {
                CommandResponse::Ok(_) => Some(begin_hex),
                CommandResponse::Error(_) => None,
            }
        } else {
            None
        };
        let mut state =
            EditorState::restore_draft(&card, session_id, draft.title, draft.description);
        if draft.version != card.version && state.is_dirty() {
            state.server_comparison = Some(ServerCardComparison {
                title: card.title.clone(),
                description: card.description.clone(),
                version: card.version,
            });
            state.blocked = true;
        }
        self.engine.editor = Some(state);
        self.engine.focused_node_id = None;
        self.engine.set_status("Черновик восстановлен");
        Ok(true)
    }

    async fn open_card(&mut self, card_id: &str) -> Result<(), CommandError> {
        let Some(key) = self.key.clone() else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let target_space = self
            .engine
            .search
            .results
            .as_ref()
            .and_then(|res| {
                res.spaces.iter().find_map(|s| {
                    s.hits
                        .iter()
                        .any(|h| h.card.card == card_id)
                        .then(|| s.space.space.clone())
                })
            })
            .or_else(|| self.space_id.clone());
        let Some(space_id) = target_space else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        if self.space_id.as_deref() != Some(space_id.as_str()) {
            self.space_id = Some(space_id.clone());
            self.engine.screen = ActiveScreen::Board;
            self.reload_spaces_and_board().await?;
        } else if self.engine.screen == ActiveScreen::Search {
            self.engine.screen = ActiveScreen::Board;
        }

        let started = Instant::now();
        let live = match self
            .client
            .execute(
                random_command_id(),
                ReadCard {
                    space: space_id.clone(),
                    card: card_id.to_owned(),
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let begin_id = random_command_id();
        let begin_hex = hex_bytes(&begin_id);
        let _ = self
            .client
            .execute(
                begin_id,
                BeginCardEditing {
                    space: space_id,
                    card: card_id.to_owned(),
                    expected: live.version,
                },
                &key,
            )
            .await;
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.read+begin_editing", elapsed_us);

        let updated_item = CardItem::from_snapshot(&live);
        self.engine
            .cards
            .insert(updated_item.id.clone(), updated_item.clone());
        let mut state = match (&self.client_state, &self.scope) {
            (Some(store), Some(scope)) => {
                match store.load_draft(scope, &draft_id_for_card(card_id)) {
                    Ok(Some(draft)) => {
                        let mut restored = EditorState::restore_draft(
                            &updated_item,
                            Some(begin_hex),
                            draft.title,
                            draft.description,
                        );
                        if draft.version != updated_item.version && restored.is_dirty() {
                            restored.server_comparison = Some(ServerCardComparison {
                                title: updated_item.title.clone(),
                                description: updated_item.description.clone(),
                                version: updated_item.version,
                            });
                            restored.blocked = true;
                        }
                        restored
                    }
                    _ => EditorState::open(&updated_item, Some(begin_hex)),
                }
            }
            _ => EditorState::open(&updated_item, Some(begin_hex)),
        };
        state.completed = updated_item.completed;
        state.tags = updated_item.tags;
        self.engine.editor = Some(state);
        self.engine.focused_node_id = None;
        self.engine.set_status("Редактор открыт");
        Ok(())
    }

    async fn save_editor(&mut self) -> Result<(), CommandError> {
        let (Some(key), Some(space_id), Some(editor)) = (
            self.key.clone(),
            self.space_id.clone(),
            self.engine.editor.clone(),
        ) else {
            return Ok(());
        };
        if !editor.is_valid_title() {
            if let Some(ed) = self.engine.editor.as_mut() {
                ed.error = Some("Заголовок карточки не может быть пустым".to_owned());
            }
            self.engine
                .set_status("Заголовок карточки не может быть пустым");
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            });
        }
        let started = Instant::now();
        let updated = match self
            .client
            .execute(
                random_command_id(),
                EditCard {
                    space: space_id.clone(),
                    card: editor.card_id.clone(),
                    title: editor.title.clone(),
                    description: editor.description.clone(),
                    expected: editor.version,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.handle_editor_command_error(&space_id, &editor.card_id, &key, err.error.code)
                    .await;
                return Err(err.error);
            }
        };
        if let Some(session_id) = editor.session_id {
            let _ = self
                .client
                .execute(
                    random_command_id(),
                    FinishCardEditing {
                        space: space_id,
                        card: editor.card_id.clone(),
                        session: session_id,
                        expected: updated.version,
                    },
                    &key,
                )
                .await;
        }
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.edit", elapsed_us);

        let new_item = CardItem::from_snapshot(&updated);
        self.engine.cards.insert(new_item.id.clone(), new_item);
        let _ = self.draft_tx.send(None);
        if let (Some(store), Some(scope)) = (&self.client_state, &self.scope) {
            let _ = store.discard_draft(scope, &draft_id_for_card(&editor.card_id), "native");
        }
        self.engine.editor = None;
        self.engine.restore_focus_by_label();
        self.engine.set_status("Карточка сохранена");
        Ok(())
    }

    async fn request_cancel_editor(&mut self) -> Result<(), CommandError> {
        let needs_warning = self.engine.editor.as_ref().is_some_and(|e| {
            !e.discard_warning
                && (e.is_dirty() || e.error.is_some() || e.server_comparison.is_some())
        });
        if needs_warning {
            if let Some(ed) = self.engine.editor.as_mut() {
                ed.discard_warning = true;
            }
            self.engine.mark_dirty();
            return Ok(());
        }
        self.discard_and_close_editor().await
    }

    async fn keep_draft_and_close_editor(&mut self) -> Result<(), CommandError> {
        self.persist_on_hide();
        let Some(editor) = self.engine.editor.take() else {
            return Ok(());
        };
        if let (Some(key), Some(space_id), Some(session_id)) =
            (self.key.clone(), self.space_id.clone(), editor.session_id)
        {
            let _ = self
                .client
                .execute(
                    random_command_id(),
                    FinishCardEditing {
                        space: space_id,
                        card: editor.card_id,
                        session: session_id,
                        expected: editor.version,
                    },
                    &key,
                )
                .await;
        }
        self.engine.restore_focus_by_label();
        self.engine.set_status("Черновик сохранён локально");
        Ok(())
    }

    async fn discard_and_close_editor(&mut self) -> Result<(), CommandError> {
        let Some(editor) = self.engine.editor.take() else {
            return Ok(());
        };
        let _ = self.draft_tx.send(None);
        if let (Some(key), Some(space_id), Some(session_id)) =
            (self.key.clone(), self.space_id.clone(), editor.session_id)
        {
            let _ = self
                .client
                .execute(
                    random_command_id(),
                    FinishCardEditing {
                        space: space_id,
                        card: editor.card_id.clone(),
                        session: session_id,
                        expected: editor.version,
                    },
                    &key,
                )
                .await;
        }
        if let (Some(store), Some(scope)) = (&self.client_state, &self.scope) {
            let _ = store.discard_draft(scope, &draft_id_for_card(&editor.card_id), "native");
        }
        self.engine.restore_focus_by_label();
        self.engine.set_status("Редактирование отменено");
        Ok(())
    }

    async fn toggle_card_completed(&mut self, card_id: &str) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let Some(card) = self.engine.cards.get(card_id).cloned() else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let expected = self
            .engine
            .editor
            .as_ref()
            .filter(|e| e.card_id == card_id)
            .map_or(card.version, |e| e.version);
        let next_completed = !card.completed;
        let started = Instant::now();
        let updated = match self
            .client
            .execute(
                random_command_id(),
                SetCardCompleted {
                    space: space_id,
                    card: card_id.to_owned(),
                    completed: next_completed,
                    expected,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.set_completed", elapsed_us);
        let updated_item = CardItem::from_snapshot(&updated);
        let done = updated_item.completed;
        self.engine
            .cards
            .insert(updated_item.id.clone(), updated_item);
        if let Some(editor) = self.engine.editor.as_mut()
            && editor.card_id == card_id
        {
            editor.completed = done;
            editor.version = updated.version;
        }
        self.engine.set_status(if done {
            "Карточка отмечена выполненной"
        } else {
            "Отметка выполнения снята"
        });
        Ok(())
    }

    async fn move_card(
        &mut self,
        card_id: &str,
        target_column: &str,
        before: Option<String>,
    ) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let Some(card) = self.engine.cards.get(card_id).cloned() else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let expected = self
            .engine
            .editor
            .as_ref()
            .filter(|e| e.card_id == card_id)
            .map_or(card.version, |e| e.version);
        let started = Instant::now();
        let moved = match self
            .client
            .execute(
                random_command_id(),
                MoveCard {
                    space: space_id.clone(),
                    card: card_id.to_owned(),
                    column: target_column.to_owned(),
                    before: before.clone(),
                    expected,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.move", elapsed_us);

        for column in &mut self.engine.columns {
            if column.id == card.column_id {
                column.card_ids.retain(|id| id != card_id);
            }
            if column.id == target_column {
                column.card_ids.retain(|id| id != card_id);
                if let Some(ref before_id) = before
                    && let Some(pos) = column.card_ids.iter().position(|id| id == before_id)
                {
                    column.card_ids.insert(pos, card_id.to_owned());
                } else {
                    column.card_ids.push(card_id.to_owned());
                }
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

    async fn move_column(
        &mut self,
        column_id: &str,
        before: Option<String>,
    ) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let Some(col) = self
            .engine
            .columns
            .iter()
            .find(|c| c.id == column_id)
            .cloned()
        else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let started = Instant::now();
        match self
            .client
            .execute(
                random_command_id(),
                MoveColumn {
                    space: space_id.clone(),
                    column: column_id.to_owned(),
                    before,
                    expected: col.version,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(_) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command("column.move", elapsed_us);
                self.load_board(&space_id, &key).await?;
                self.engine.set_status("Порядок колонок обновлён");
                Ok(())
            }
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                Err(err.error)
            }
        }
    }

    async fn restore_card(
        &mut self,
        card_id: &str,
        column_id: Option<String>,
    ) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let Some(card) = self
            .engine
            .trashed_cards
            .iter()
            .find(|c| c.id == card_id)
            .cloned()
        else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let (target_col, expected_col) = if let Some(col_id) = column_id {
            let ver = self
                .engine
                .columns
                .iter()
                .find(|c| c.id == col_id)
                .map(|c| c.version);
            (Some(col_id), ver)
        } else if self.engine.columns.iter().any(|c| c.id == card.column_id) {
            (None, None)
        } else if let Some(first) = self.engine.columns.first() {
            (Some(first.id.clone()), Some(first.version))
        } else {
            (None, None)
        };
        let started = Instant::now();
        match self
            .client
            .execute(
                random_command_id(),
                RestoreCard {
                    space: space_id.clone(),
                    card: card_id.to_owned(),
                    expected: card.version,
                    column: target_col,
                    expected_column: expected_col,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(_) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command("card.restore", elapsed_us);
                self.load_board(&space_id, &key).await?;
                self.engine.set_status("Карточка восстановлена");
                Ok(())
            }
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                Err(err.error)
            }
        }
    }

    async fn reload_tags(&mut self) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let started = Instant::now();
        match self
            .client
            .execute(
                random_command_id(),
                ListTags {
                    space: space_id,
                    include_deleted: false,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command("tag.list", elapsed_us);
                self.engine.tags = ok.result.tags.iter().map(TagItem::from_snapshot).collect();
                self.engine.mark_dirty();
                Ok(())
            }
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                Err(err.error)
            }
        }
    }

    async fn toggle_card_tag(&mut self, card_id: &str, tag_id: &str) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let Some(card) = self.engine.cards.get(card_id).cloned() else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let Some(tag) = self.engine.tags.iter().find(|t| t.id == tag_id).cloned() else {
            return Err(CommandError {
                code: ErrorCode::NotFound,
            });
        };
        let expected = self
            .engine
            .editor
            .as_ref()
            .filter(|e| e.card_id == card_id)
            .map_or(card.version, |e| e.version);
        let currently_present = self
            .engine
            .editor
            .as_ref()
            .filter(|e| e.card_id == card_id)
            .map_or_else(
                || card.tags.contains(&tag_id.to_owned()),
                |e| e.tags.contains(&tag_id.to_owned()),
            );
        let started = Instant::now();
        let updated = match self
            .client
            .execute(
                random_command_id(),
                SetCardTag {
                    space: space_id.clone(),
                    card: card_id.to_owned(),
                    tag: tag_id.to_owned(),
                    present: !currently_present,
                    expected,
                    expected_tag: tag.version,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.set_tag", elapsed_us);
        let new_item = CardItem::from_snapshot(&updated);
        let new_tags = new_item.tags.clone();
        self.engine.cards.insert(new_item.id.clone(), new_item);
        if let CommandResponse::Ok(tag_ok) = self
            .client
            .execute(
                random_command_id(),
                ReadTag {
                    space: space_id,
                    tag: tag_id.to_owned(),
                },
                &key,
            )
            .await
        {
            let refreshed = TagItem::from_snapshot(&tag_ok.result);
            if let Some(slot) = self.engine.tags.iter_mut().find(|t| t.id == tag_id) {
                *slot = refreshed;
            }
        }
        if let Some(editor) = self.engine.editor.as_mut()
            && editor.card_id == card_id
        {
            editor.tags = new_tags;
            editor.version = updated.version;
        }
        self.engine.set_status(if currently_present {
            format!("Тег «{}» снят", tag.name)
        } else {
            format!("Тег «{}» назначен", tag.name)
        });
        Ok(())
    }

    async fn run_search(&mut self) -> Result<(), CommandError> {
        let Some(key) = self.key.clone() else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let query = self.engine.search.query.clone();
        if query.trim().is_empty() {
            self.engine.search.error = Some("Введите текст для поиска".to_owned());
            self.engine.mark_dirty();
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            });
        }
        let scope = if self.engine.search.all_spaces {
            SearchScope::all()
        } else if let Some(space_id) = self.space_id.clone() {
            SearchScope::space(space_id)
        } else {
            SearchScope::all()
        };
        let started = Instant::now();
        match self
            .client
            .execute(random_command_id(), SearchCards { query, scope }, &key)
            .await
        {
            CommandResponse::Ok(ok) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command("card.search", elapsed_us);
                self.engine.search.results = Some(ok.result);
                self.engine.search.error = None;
                self.engine.search.scroll_y = 0.0;
                self.engine.set_status("Поиск выполнен");
                Ok(())
            }
            CommandResponse::Error(err) => {
                let msg = error_label(err.error.code);
                self.engine.search.error = Some(msg.to_owned());
                self.engine.set_status(msg);
                Err(err.error)
            }
        }
    }

    async fn open_card_history(&mut self, card_id: &str) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        self.engine.capture_focus_return();
        let started = Instant::now();
        let history = match self
            .client
            .execute(
                random_command_id(),
                ReadCardHistory {
                    space: space_id,
                    card: card_id.to_owned(),
                    after: None,
                    limit: 25,
                    expected: None,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.history", elapsed_us);
        let card_title = self
            .engine
            .cards
            .get(card_id)
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "Карточка".to_owned());
        let mutable = self
            .engine
            .cards
            .get(card_id)
            .is_some_and(|c| c.state == SpaceState::Active && !c.has_conflict);
        let selected_id = history.versions.first().map(|v| v.id.clone());
        self.engine.history_modal = Some(HistoryModal {
            card_id: card_id.to_owned(),
            card_title,
            versions: history.versions,
            next_cursor: history.next,
            version: history.version,
            selected_id,
            mutable,
            error: None,
            scroll_y: 0.0,
        });
        self.engine.focused_node_id = None;
        self.engine.mark_dirty();
        Ok(())
    }

    async fn load_more_card_history(&mut self) -> Result<(), CommandError> {
        let (Some(key), Some(space_id), Some(history)) = (
            self.key.clone(),
            self.space_id.clone(),
            self.engine.history_modal.clone(),
        ) else {
            return Ok(());
        };
        let Some(after) = history.next_cursor else {
            return Ok(());
        };
        match self
            .client
            .execute(
                random_command_id(),
                ReadCardHistory {
                    space: space_id,
                    card: history.card_id,
                    after: Some(after),
                    limit: 25,
                    expected: Some(history.version),
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => {
                if let Some(modal) = self.engine.history_modal.as_mut() {
                    modal.versions.extend(ok.result.versions);
                    modal.next_cursor = ok.result.next;
                    modal.version = ok.result.version;
                    modal.error = None;
                }
                self.engine.mark_dirty();
                Ok(())
            }
            CommandResponse::Error(err) => {
                if let Some(modal) = self.engine.history_modal.as_mut() {
                    modal.error = Some(error_label(err.error.code).to_owned());
                }
                self.engine.mark_dirty();
                Err(err.error)
            }
        }
    }

    async fn restore_history_version(&mut self, version_id: &str) -> Result<(), CommandError> {
        let (Some(key), Some(space_id), Some(history)) = (
            self.key.clone(),
            self.space_id.clone(),
            self.engine.history_modal.clone(),
        ) else {
            return Ok(());
        };
        let expected = self
            .engine
            .editor
            .as_ref()
            .filter(|e| e.card_id == history.card_id)
            .map(|e| e.version)
            .or_else(|| self.engine.cards.get(&history.card_id).map(|c| c.version))
            .unwrap_or(history.version);
        let started = Instant::now();
        let restored = match self
            .client
            .execute(
                random_command_id(),
                RestoreCardText {
                    space: space_id,
                    card: history.card_id.clone(),
                    text_version: version_id.to_owned(),
                    expected,
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                if let Some(modal) = self.engine.history_modal.as_mut() {
                    modal.error = Some(error_label(err.error.code).to_owned());
                }
                self.engine.mark_dirty();
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("card.restore_text", elapsed_us);
        let item = CardItem::from_snapshot(&restored);
        if let Some(editor) = self.engine.editor.as_mut()
            && editor.card_id == item.id
        {
            editor.accept_server_version(ServerCardComparison {
                title: item.title.clone(),
                description: item.description.clone(),
                version: item.version,
            });
        }
        self.engine.cards.insert(item.id.clone(), item);
        self.engine.history_modal = None;
        self.engine.restore_focus_by_label();
        self.engine.set_status("Версия текста восстановлена");
        Ok(())
    }

    async fn open_purge_trash(&mut self, selection: TrashSelection) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let started = Instant::now();
        let preview = match self
            .client
            .execute(
                random_command_id(),
                InspectTrash {
                    space: space_id,
                    selection: selection.clone(),
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("trash.inspect", elapsed_us);
        let blocked_reason = if !preview.conflicts.is_empty() {
            Some(format!(
                "Очистка заблокирована конфликтами ({}). Сначала разрешите конфликты.",
                preview.conflicts.len()
            ))
        } else if !preview.includes_space && preview.columns.is_empty() && preview.cards.is_empty()
        {
            Some("Нет объектов в корзине для очистки.".to_owned())
        } else {
            None
        };
        self.engine.capture_focus_return();
        self.engine.confirm_modal = Some(ConfirmModal {
            kind: ConfirmKind::PurgeTrash { selection },
            title: "Очистить корзину навсегда?".to_owned(),
            summary: format!(
                "Будет удалено колонок: {}, карточек: {}.",
                preview.columns.len(),
                preview.cards.len()
            ),
            warning: "Удаление необратимо. Объекты и их история будут стёрты без возможности восстановления."
                .to_owned(),
            scope_lines: vec![
                format!("Колонок к удалению: {}", preview.columns.len()),
                format!("Карточек к удалению: {}", preview.cards.len()),
                format!("Конфликтов: {}", preview.conflicts.len()),
            ],
            confirm_label: "Удалить навсегда".to_owned(),
            requires_checkbox: true,
            checked: false,
            blocked_reason,
            expected: preview.version,
            error: None,
        });
        self.engine.focused_node_id = None;
        self.engine.mark_dirty();
        Ok(())
    }

    async fn open_clear_history(&mut self, card_id: Option<String>) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let started = Instant::now();
        let preview = match self
            .client
            .execute(
                random_command_id(),
                InspectHistory {
                    space: space_id,
                    card: card_id.clone(),
                },
                &key,
            )
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.engine.set_status(error_label(err.error.code));
                return Err(err.error);
            }
        };
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_command("history.inspect", elapsed_us);
        let removable_count = preview.entries.iter().filter(|e| !e.retained).count();
        let retained_count = preview.entries.iter().filter(|e| e.retained).count();
        let blocked_reason = if removable_count == 0 {
            Some(
                "Нет старых версий для очистки — остаётся только текущая сохранённая версия."
                    .to_owned(),
            )
        } else {
            None
        };
        self.engine.capture_focus_return();
        self.engine.confirm_modal = Some(ConfirmModal {
            kind: ConfirmKind::ClearHistory { card_id },
            title: "Очистить историю текста?".to_owned(),
            summary: format!(
                "Будет удалено версий: {removable_count}, останется: {retained_count}."
            ),
            warning: "Очистка истории необратима. Удалённые версии текста нельзя восстановить."
                .to_owned(),
            scope_lines: vec![
                format!("Общий размер текста (UTF-8): {} Б", preview.text_bytes),
                format!("Будет освобождено (UTF-8): {} Б", preview.removable_bytes),
                format!("Удаляемых версий: {removable_count} · Сохранится: {retained_count}"),
            ],
            confirm_label: "Очистить историю".to_owned(),
            requires_checkbox: true,
            checked: false,
            blocked_reason,
            expected: preview.version,
            error: None,
        });
        self.engine.focused_node_id = None;
        self.engine.mark_dirty();
        Ok(())
    }

    async fn submit_prompt_dialog(&mut self) -> Result<(), CommandError> {
        let Some(modal) = self.engine.prompt_modal.clone() else {
            return Ok(());
        };
        let Some(key) = self.key.clone() else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let trimmed = modal.primary_value.trim().to_owned();
        if trimmed.is_empty() {
            if let Some(m) = self.engine.prompt_modal.as_mut() {
                m.error = Some("Поле не может быть пустым".to_owned());
            }
            self.engine.mark_dirty();
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            });
        }
        let started = Instant::now();
        let result: Result<(&'static str, String), CommandError> = match modal.kind {
            PromptKind::Connection { .. } => {
                return Err(CommandError {
                    code: ErrorCode::InvalidRequest,
                });
            }
            PromptKind::CreateSpace => {
                let space_id = random_entity_id();
                match self
                    .client
                    .execute(
                        random_command_id(),
                        CreateSpace {
                            space: space_id.clone(),
                            name: trimmed,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        self.space_id = Some(space_id);
                        self.engine.screen = ActiveScreen::Board;
                        Ok(("space.create", "Пространство создано".to_owned()))
                    }
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            PromptKind::RenameSpace { space_id, expected } => match self
                .client
                .execute(
                    random_command_id(),
                    RenameSpace {
                        space: space_id,
                        name: trimmed,
                        expected,
                    },
                    &key,
                )
                .await
            {
                CommandResponse::Ok(_) => {
                    Ok(("space.rename", "Пространство переименовано".to_owned()))
                }
                CommandResponse::Error(err) => Err(err.error),
            },
            PromptKind::CreateColumn => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        CreateColumn {
                            space: space_id,
                            column: random_entity_id(),
                            name: trimmed,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => Ok(("column.create", "Колонка создана".to_owned())),
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            PromptKind::RenameColumn {
                column_id,
                expected,
            } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        RenameColumn {
                            space: space_id,
                            column: column_id,
                            name: trimmed,
                            expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        Ok(("column.rename", "Колонка переименована".to_owned()))
                    }
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            PromptKind::CreateCard { column_id } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        CreateCard {
                            space: space_id,
                            column: column_id,
                            card: random_entity_id(),
                            title: modal.primary_value.clone(),
                            description: modal.secondary_value.clone(),
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => Ok(("card.create", "Карточка создана".to_owned())),
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            PromptKind::CreateTag => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        CreateTag {
                            space: space_id,
                            tag: random_entity_id(),
                            name: trimmed,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => Ok(("tag.create", "Тег создан".to_owned())),
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            PromptKind::RenameTag { tag_id, expected } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        RenameTag {
                            space: space_id,
                            tag: tag_id,
                            name: trimmed,
                            expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => Ok(("tag.rename", "Тег переименован".to_owned())),
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
        };

        match result {
            Ok((cmd_name, status)) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command(cmd_name, elapsed_us);
                self.engine.prompt_modal = None;
                self.reload_spaces_and_board().await?;
                self.engine.restore_focus_by_label();
                self.engine.set_status(status);
                Ok(())
            }
            Err(err) => {
                let msg = error_label(err.code);
                if let Some(m) = self.engine.prompt_modal.as_mut() {
                    m.error = Some(msg.to_owned());
                }
                self.engine.set_status(msg);
                Err(err)
            }
        }
    }

    async fn submit_move_dialog(&mut self) -> Result<(), CommandError> {
        let Some(modal) = self.engine.move_modal.clone() else {
            return Ok(());
        };
        let outcome = match modal.kind {
            MoveKind::Card { card_id } => {
                self.move_card(&card_id, &modal.target_column_id, modal.before_id)
                    .await
            }
            MoveKind::Column { column_id } => self.move_column(&column_id, modal.before_id).await,
        };
        match outcome {
            Ok(()) => {
                self.engine.move_modal = None;
                self.engine.restore_focus_by_label();
                Ok(())
            }
            Err(err) => {
                if let Some(m) = self.engine.move_modal.as_mut() {
                    m.error = Some(error_label(err.code).to_owned());
                }
                self.engine.mark_dirty();
                Err(err)
            }
        }
    }

    async fn confirm_destructive_action(&mut self) -> Result<(), CommandError> {
        let Some(modal) = self.engine.confirm_modal.clone() else {
            return Ok(());
        };
        if modal.blocked_reason.is_some() || (modal.requires_checkbox && !modal.checked) {
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            });
        }
        let Some(key) = self.key.clone() else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
        let started = Instant::now();
        let outcome: Result<(&'static str, String), CommandError> = match modal.kind {
            ConfirmKind::TrashSpace { space_id } => match self
                .client
                .execute(
                    random_command_id(),
                    TrashSpace {
                        space: space_id.clone(),
                        expected: modal.expected,
                    },
                    &key,
                )
                .await
            {
                CommandResponse::Ok(_) => {
                    if self.space_id.as_deref() == Some(space_id.as_str()) {
                        self.space_id = None;
                    }
                    Ok((
                        "space.trash",
                        "Пространство перемещено в корзину".to_owned(),
                    ))
                }
                CommandResponse::Error(err) => Err(err.error),
            },
            ConfirmKind::TrashColumn { column_id } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        TrashColumn {
                            space: space_id,
                            column: column_id,
                            expected: modal.expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        Ok(("column.trash", "Колонка перемещена в корзину".to_owned()))
                    }
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            ConfirmKind::TrashCard { card_id } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        TrashCard {
                            space: space_id,
                            card: card_id.clone(),
                            expected: modal.expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        if self
                            .engine
                            .editor
                            .as_ref()
                            .is_some_and(|e| e.card_id == card_id)
                        {
                            self.engine.editor = None;
                        }
                        Ok(("card.trash", "Карточка перемещена в корзину".to_owned()))
                    }
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            ConfirmKind::DeleteTag { tag_id } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        DeleteTag {
                            space: space_id,
                            tag: tag_id,
                            expected: modal.expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => Ok(("tag.delete", "Тег удалён".to_owned())),
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            ConfirmKind::PurgeTrash { selection } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        PurgeTrash {
                            space: space_id,
                            selection,
                            expected: modal.expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        self.engine.trash.selected_columns.clear();
                        self.engine.trash.selected_cards.clear();
                        Ok(("trash.purge", "Корзина очищена навсегда".to_owned()))
                    }
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
            ConfirmKind::ClearHistory { card_id } => {
                let Some(space_id) = self.space_id.clone() else {
                    return Err(CommandError {
                        code: ErrorCode::NotFound,
                    });
                };
                match self
                    .client
                    .execute(
                        random_command_id(),
                        ClearHistory {
                            space: space_id,
                            card: card_id.clone(),
                            expected: modal.expected,
                        },
                        &key,
                    )
                    .await
                {
                    CommandResponse::Ok(_) => {
                        self.engine.history_modal = None;
                        Ok(("history.clear", "История текста очищена".to_owned()))
                    }
                    CommandResponse::Error(err) => Err(err.error),
                }
            }
        };

        match outcome {
            Ok((cmd_name, status)) => {
                let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                self.record_command(cmd_name, elapsed_us);
                self.engine.confirm_modal = None;
                self.reload_spaces_and_board().await?;
                self.engine.restore_focus_by_label();
                self.engine.set_status(status);
                Ok(())
            }
            Err(err) => {
                let msg = error_label(err.code);
                if let Some(m) = self.engine.confirm_modal.as_mut() {
                    m.error = Some(msg.to_owned());
                }
                self.engine.set_status(msg);
                Err(err)
            }
        }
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

    pub async fn shutdown(mut self) {
        self.persist_on_hide();
        let _ = self.draft_tx.send(None);
        drop(self.draft_tx);
        if let Some(worker) = self.draft_worker.take() {
            let _ = worker.await;
        }
    }
}
