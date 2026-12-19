use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use tokio::sync::watch;

use zedone_adapters::CommandClient;
use zedone_core::{
    backup_catalog::{BackupFolder, InspectBackupFolders},
    card_history::{BeginCardEditing, FinishCardEditing},
    cards::{EditCard, ReadCard},
    columns::CreateColumn,
    error::{CommandError, ErrorCode},
    ordering::MoveCard,
    replay::CommandId,
    snapshots::{ExportSpace, ImportSpace, MAX_ARCHIVE_BYTES},
    spaces::{CreateSpace, ListSpaces, ReadSpace, SpaceState},
    wire::CommandResponse,
};
use zedone_storage::client_state::{ClientScope, ClientStateStore, EditorDraft};

use crate::{
    draw::{Frame, UiAction},
    layout::{CardItem, ColumnItem, EditorState, HostViewState, SpaceSummary, UiEngine},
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

fn error_label(code: ErrorCode) -> &'static str {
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
        match bridge.session_state() {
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
                self.key = Some(credential.key);
                self.scope = scope;
                self.engine.set_view_state(HostViewState::Board);
            }
        }
        self.reload_spaces_and_board().await?;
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
                    include_trashed: false,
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
            .into_iter()
            .filter(|s| s.state == SpaceState::Active)
            .map(|s| SpaceSummary {
                id: s.space,
                name: s
                    .names
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "Пространство".to_owned()),
            })
            .collect();
        let chosen = self
            .space_id
            .as_ref()
            .filter(|id| summaries.iter().any(|s| &s.id == *id))
            .cloned()
            .or_else(|| summaries.first().map(|s| s.id.clone()));
        self.space_id = chosen.clone();
        self.engine.set_spaces(summaries, chosen.clone());
        if let Some(space_id) = chosen {
            self.load_board(&space_id, &key).await
        } else {
            let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            self.record_command("space.list", elapsed_us);
            self.engine
                .set_board(self.engine.app_title.clone(), Vec::new(), HashMap::new());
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

    pub async fn apply_action(
        &mut self,
        action: UiAction,
        bridge: &dyn HostBridge,
    ) -> Result<bool, CommandError> {
        match action {
            UiAction::None => Ok(false),
            UiAction::ToggleTheme => {
                self.engine.toggle_theme();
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
                self.reload_spaces_and_board().await?;
                self.engine.set_status("Пространство создано");
                Ok(true)
            }
            UiAction::SelectSpace { space_id } => {
                if self.space_id.as_deref() == Some(space_id.as_str()) {
                    return Ok(false);
                }
                self.persist_on_hide();
                self.engine.editor = None;
                self.space_id = Some(space_id);
                self.reload_spaces_and_board().await?;
                let _ = self.restore_background_draft().await;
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
            UiAction::StartQrScan => {
                if bridge.request_start_qr_scan() {
                    Ok(true)
                } else {
                    self.engine
                        .set_status("Камера недоступна на этом устройстве");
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

    pub fn persist_on_hide(&mut self) {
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
        let state = EditorState::restore_draft(&card, None, draft.title, draft.description);
        self.engine.editor = Some(state);
        self.engine.focused_node_id = None;
        self.engine.set_status("Черновик восстановлен");
        Ok(true)
    }

    async fn open_card(&mut self, card_id: &str) -> Result<(), CommandError> {
        let (Some(key), Some(space_id)) = (self.key.clone(), self.space_id.clone()) else {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        };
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
                code: ErrorCode::NotFound,
            })?;
        let state = match (&self.client_state, &self.scope) {
            (Some(store), Some(scope)) => {
                match store.load_draft(scope, &draft_id_for_card(card_id)) {
                    Ok(Some(draft)) => EditorState::restore_draft(
                        &card,
                        Some(begin_hex),
                        draft.title,
                        draft.description,
                    ),
                    _ => EditorState::open(&card, Some(begin_hex)),
                }
            }
            _ => EditorState::open(&card, Some(begin_hex)),
        };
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
                self.engine.set_status(error_label(err.error.code));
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

        let new_title = updated.titles.first().cloned().unwrap_or_default();
        let new_desc = updated.descriptions.first().cloned().unwrap_or_default();
        if let Some(card) = self.engine.cards.get_mut(&editor.card_id) {
            card.update_text(new_title, new_desc, updated.version);
        }
        let _ = self.draft_tx.send(None);
        if let (Some(store), Some(scope)) = (&self.client_state, &self.scope) {
            let _ = store.discard_draft(scope, &draft_id_for_card(&editor.card_id), "native");
        }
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
        self.engine.focused_node_id = None;
        self.engine.set_status("Редактирование отменено");
        Ok(())
    }

    async fn move_card(&mut self, card_id: &str, target_column: &str) -> Result<(), CommandError> {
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
                    space: space_id,
                    card: card_id.to_owned(),
                    column: target_column.to_owned(),
                    before: target_first_card,
                    expected: card.version,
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

    pub async fn shutdown(mut self) {
        self.persist_on_hide();
        let _ = self.draft_tx.send(None);
        drop(self.draft_tx);
        if let Some(worker) = self.draft_worker.take() {
            let _ = worker.await;
        }
    }
}
