pub mod jni;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
        mpsc as std_mpsc,
    },
    time::Duration,
};

use tokio::sync::mpsc as tokio_mpsc;
use zedone_adapters::{
    device_control::Controller,
    device_host::{DeviceHost, existing_namespace, namespace},
    maintenance::SecretCleaner,
    secrets::{MAX_SECRET_BYTES, Secret, SecretError, SecretStore, Slot},
};
use zedone_core::{
    backup_catalog::BackupFolder,
    error::{CommandError, ErrorCode},
    installation_setup::{SetupCommand, SetupPhase},
    wire::CommandResponse,
};
use zedone_storage::{
    StorageError, StorageResult,
    backup_io::{TreeBackend, TreeReply, TreeRequest, register_tree_backend},
    client_state::{ClientStateStore, HandoffPhase},
};
use zedone_ui::{
    ActiveScreen, DialogOutcome, HostBridge, HostCredential, HostSessionState, HostViewState,
    NativeSession, QrDriverEffect, QrPermission, QrPhase, QrScannerMachine, Theme, UiAction,
    encode_frame, qr_decode, random_command_id, safe_http_url,
};

use crate::{Session, Shell, open_shell};

const SAF_KIND_FOLDER: i32 = 0;
const SAF_KIND_IMPORT: i32 = 1;
const SAF_KIND_EXPORT: i32 = 2;

const QR_EFFECT_CHECK_PERMISSION: i32 = 0;
const QR_EFFECT_REQUEST_PERMISSION: i32 = 1;
const QR_EFFECT_START_CAMERA: i32 = 2;
const QR_EFFECT_STOP_CAMERA: i32 = 3;

const QR_SCAN_TIMEOUT_SECS: u64 = 20;

enum SideEffect {
    CopyClipboard(String),
    OpenExternalUrl(String),
    LaunchSaf { kind: i32, suggested_name: String },
    QrEffect { effect: i32, generation: u64 },
}

struct Reply {
    frame: Option<Vec<u8>>,
    effects: Vec<SideEffect>,
}

impl Reply {
    fn none() -> Self {
        Self {
            frame: None,
            effects: Vec::new(),
        }
    }

    fn frame(frame: Option<Vec<u8>>) -> Self {
        Self {
            frame,
            effects: Vec::new(),
        }
    }

    fn with_effects(frame: Option<Vec<u8>>, effects: Vec<SideEffect>) -> Self {
        Self { frame, effects }
    }
}

fn dispatch_effects(effects: Vec<SideEffect>) {
    for effect in effects {
        match effect {
            SideEffect::CopyClipboard(text) => {
                let _ = jni::host_copy_to_clipboard(&text);
            }
            SideEffect::OpenExternalUrl(url) => {
                let _ = jni::host_open_external_url(&url);
            }
            SideEffect::LaunchSaf {
                kind,
                suggested_name,
            } => {
                let _ = jni::host_launch_saf(kind, &suggested_name);
            }
            SideEffect::QrEffect { effect, generation } => {
                jni::host_qr_effect(effect, generation);
            }
        }
    }
}

struct AndroidJniSecrets {
    namespace: String,
}

impl AndroidJniSecrets {
    fn new(namespace: [u8; 32]) -> Self {
        Self {
            namespace: namespace.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }

    async fn call(
        &self,
        op: &'static str,
        slot: Slot,
        data: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, SecretError> {
        let ns = self.namespace.clone();
        let slot_name = slot.name().to_owned();
        let raw = tokio::task::spawn_blocking(move || {
            let reply = jni::host_secret_access(op, &ns, &slot_name, data.as_deref());
            if let Some(mut sensitive) = data {
                sensitive.fill(0);
            }
            reply
        })
        .await
        .map_err(|_| SecretError::Unavailable)?
        .ok_or(SecretError::Unavailable)?;

        let Some((&status, payload)) = raw.split_first() else {
            return Err(SecretError::Unavailable);
        };
        match status {
            0 => Ok(payload.to_vec()),
            1 => Ok(Vec::new()),
            2 => Err(SecretError::AlreadyExists),
            3 => Err(SecretError::InvalidSecret),
            _ => Err(SecretError::Unavailable),
        }
    }
}

impl SecretStore for AndroidJniSecrets {
    async fn load(&self, slot: Slot) -> Result<Option<Secret>, SecretError> {
        let ns = self.namespace.clone();
        let slot_name = slot.name().to_owned();
        let raw = tokio::task::spawn_blocking(move || {
            jni::host_secret_access("load", &ns, &slot_name, None)
        })
        .await
        .map_err(|_| SecretError::Unavailable)?
        .ok_or(SecretError::Unavailable)?;
        let Some((&status, payload)) = raw.split_first() else {
            return Err(SecretError::Unavailable);
        };
        match status {
            0 => {
                if payload.is_empty() || payload.len() > MAX_SECRET_BYTES {
                    return Err(SecretError::InvalidSecret);
                }
                Ok(Some(Secret::new(payload.to_vec())))
            }
            1 => Ok(None),
            3 => Err(SecretError::InvalidSecret),
            _ => Err(SecretError::Unavailable),
        }
    }

    async fn create(&self, slot: Slot, bytes: &[u8]) -> Result<(), SecretError> {
        if bytes.is_empty() || bytes.len() > MAX_SECRET_BYTES {
            return Err(SecretError::InvalidSecret);
        }
        let _ = self.call("create", slot, Some(bytes.to_vec())).await?;
        Ok(())
    }

    async fn remove(&self, slot: Slot) -> Result<(), SecretError> {
        let _ = self.call("remove", slot, None).await?;
        Ok(())
    }
}

struct AndroidJniBackupTrees;

impl TreeBackend for AndroidJniBackupTrees {
    fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply> {
        let json = serde_json::to_string(&request).map_err(|_| StorageError::Unavailable)?;
        let raw = jni::host_backup_tree(&json).ok_or(StorageError::Unavailable)?;
        serde_json::from_str(&raw).map_err(|_| StorageError::Unavailable)
    }
}

struct AndroidBridge {
    shell: Arc<Shell>,
    runtime: tokio::runtime::Handle,
    devices: Option<Arc<dyn zedone_adapters::device_control::DeviceControl>>,
    pending_clipboard: Mutex<Option<String>>,
    pending_external_url: Mutex<Option<String>>,
}

impl AndroidBridge {
    fn new(shell: Arc<Shell>, runtime: tokio::runtime::Handle) -> Self {
        Self {
            shell,
            runtime,
            devices: None,
            pending_clipboard: Mutex::new(None),
            pending_external_url: Mutex::new(None),
        }
    }

    fn take_clipboard(&self) -> Option<String> {
        self.pending_clipboard.lock().ok()?.take()
    }

    fn take_external_url(&self) -> Option<String> {
        self.pending_external_url.lock().ok()?.take()
    }
}

impl HostBridge for AndroidBridge {
    fn session_state(&self) -> HostSessionState {
        match self.shell.session() {
            Session::Unconfigured => HostSessionState::Unconfigured,
            Session::Unavailable => HostSessionState::Unavailable {
                reason: "Локальное хранилище или конфигурация недоступны".to_owned(),
            },
            Session::Configured { credential } => {
                let scope = self.shell.client_scope(&credential.subject).ok();
                HostSessionState::Configured {
                    credential: HostCredential {
                        subject: credential.subject,
                        key: credential.key,
                    },
                    scope,
                }
            }
        }
    }

    fn client_state_store(&self) -> Option<ClientStateStore> {
        self.shell.client_state_store().ok()
    }

    fn bootstrap_local_access(&self) -> Result<HostCredential, CommandError> {
        let Some(owner) = self.shell.maintenance_session() else {
            return Err(CommandError {
                code: ErrorCode::Unavailable,
            });
        };
        let client = self.shell.command_client();
        let owner_key = owner.key;
        let handle = self.runtime.clone();
        let (tx, rx) = std_mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let res = handle.block_on(async move {
                let view = match client
                    .execute(random_command_id(), SetupCommand::Inspect {}, &owner_key)
                    .await
                {
                    CommandResponse::Ok(ok) => ok.result,
                    CommandResponse::Error(err) => return Err(err.error),
                };
                if view.phase == SetupPhase::Available {
                    match client
                        .execute(
                            random_command_id(),
                            SetupCommand::Initialize {
                                expected: view.version,
                                confirmed: true,
                            },
                            &owner_key,
                        )
                        .await
                    {
                        CommandResponse::Ok(_) => {}
                        CommandResponse::Error(err) => return Err(err.error),
                    }
                } else if view.phase != SetupPhase::Initialized {
                    return Err(CommandError {
                        code: ErrorCode::Conflict,
                    });
                }
                Ok(())
            });
            let _ = tx.send(res);
        });
        rx.recv().map_err(|_| CommandError {
            code: ErrorCode::Unavailable,
        })??;

        match self.shell.session() {
            Session::Configured { credential } => Ok(HostCredential {
                subject: credential.subject,
                key: credential.key,
            }),
            _ => Err(CommandError {
                code: ErrorCode::Unavailable,
            }),
        }
    }

    fn select_backup_folder(&self, _key: &str) -> DialogOutcome<BackupFolder> {
        DialogOutcome::Unavailable
    }

    fn open_archive_file(&self) -> DialogOutcome<Vec<u8>> {
        DialogOutcome::Unavailable
    }

    fn save_archive_file(&self, _suggested_name: &str, _bytes: &[u8]) -> DialogOutcome<String> {
        DialogOutcome::Unavailable
    }

    fn request_hide_window(&self) {}

    fn device_control(&self) -> Option<Arc<dyn zedone_adapters::device_control::DeviceControl>> {
        self.devices.clone()
    }

    fn copy_to_clipboard(&self, text: &str) -> bool {
        if let Ok(mut guard) = self.pending_clipboard.lock() {
            *guard = Some(text.to_owned());
            true
        } else {
            false
        }
    }

    fn open_external_url(&self, url: &str) -> bool {
        let Some(safe) = safe_http_url(url) else {
            return false;
        };
        if let Ok(mut guard) = self.pending_external_url.lock() {
            *guard = Some(safe);
            true
        } else {
            false
        }
    }

    fn request_start_qr_scan(&self) -> bool {
        true
    }

    fn request_cancel_qr_scan(&self) -> bool {
        true
    }
}

enum ActorMsg {
    Attach(std_mpsc::SyncSender<Reply>),
    SetViewport(f32, f32, std_mpsc::SyncSender<Reply>),
    RenderIfDirty(std_mpsc::SyncSender<Reply>),
    RenderForce(std_mpsc::SyncSender<Reply>),
    Scroll(f32, f32, f32, f32, std_mpsc::SyncSender<Reply>),
    Tap(f32, f32, std_mpsc::SyncSender<Reply>),
    InvokeNode(u32, std_mpsc::SyncSender<Reply>),
    FocusMove(bool, std_mpsc::SyncSender<Reply>),
    ActivateFocused(std_mpsc::SyncSender<Reply>),
    BackPressed(std_mpsc::SyncSender<Reply>),
    SetTheme(bool, std_mpsc::SyncSender<Reply>),
    SetFontScale(f32, std_mpsc::SyncSender<Reply>),
    EditorTextChanged(i32, String, std_mpsc::SyncSender<Reply>),
    EditorAction(i32, std_mpsc::SyncSender<Reply>),
    OnBackground(std_mpsc::SyncSender<Reply>),
    OnResume(std_mpsc::SyncSender<Reply>),
    SafFolderResult(i32, Option<String>, std_mpsc::SyncSender<Reply>),
    SafImportResult(i32, Option<Vec<u8>>, std_mpsc::SyncSender<Reply>),
    TakePendingExport(std_mpsc::SyncSender<Option<Vec<u8>>>),
    SafExportResult(i32, Option<String>, std_mpsc::SyncSender<Reply>),
    QrPermissionChecked(u64, QrPermission, std_mpsc::SyncSender<Reply>),
    QrPermissionResult(u64, bool, std_mpsc::SyncSender<Reply>),
    QrDecoded(u64, String, std_mpsc::SyncSender<Reply>),
    QrCameraError(u64, std_mpsc::SyncSender<Reply>),
    QrCameraStopped(u64, bool, std_mpsc::SyncSender<Reply>),
    QrScanTimeout(u64),
    DebugSnapshot(std_mpsc::SyncSender<String>),
    #[cfg(debug_assertions)]
    DebugExecuteCommand(String, String, std_mpsc::SyncSender<String>),
    #[cfg(debug_assertions)]
    Shutdown(std_mpsc::SyncSender<()>),
}

struct ActorState {
    shell: Arc<Shell>,
    directory: PathBuf,
    bridge: AndroidBridge,
    session: NativeSession,
    qr: QrScannerMachine,
    qr_phase_atomic: Arc<AtomicU8>,
    qr_timeout_task: Option<tokio::task::JoinHandle<()>>,
    tx_self: tokio_mpsc::UnboundedSender<ActorMsg>,
    pending_export: Option<Vec<u8>>,
    legacy_handoff_detected: bool,
    device_control: Option<Arc<Controller<AndroidJniSecrets>>>,
}

impl ActorState {
    fn wire_device_secrets(&mut self) {
        if let Some(maintenance) = &self.shell.maintenance
            && let Ok(Some(ns)) = existing_namespace(&self.directory)
        {
            let store = AndroidJniSecrets::new(ns);
            maintenance.register_cleanup_secrets(Arc::new(SecretCleaner::new(ns, store)));
        }
        if self.device_control.is_none()
            && let Some(service) = self.shell.current_service()
            && let Ok(ns) = namespace(&self.directory)
        {
            let store = AndroidJniSecrets::new(ns);
            let control = Arc::new(
                Controller::new(Arc::new(DeviceHost::new(service, store)))
                    .with_automatic(self.directory.join("local-session.json")),
            );
            if let Some(maintenance) = &self.shell.maintenance {
                maintenance.register_device(control.clone());
                let cleanup_store = AndroidJniSecrets::new(ns);
                maintenance
                    .register_cleanup_secrets(Arc::new(SecretCleaner::new(ns, cleanup_store)));
            }
            self.bridge.devices = Some(control.clone());
            self.device_control = Some(control);
        }
    }

    fn detect_legacy_handoff(&mut self, legacy_webview_dir: &str) {
        if legacy_webview_dir.is_empty() {
            return;
        }
        let legacy_path = Path::new(legacy_webview_dir);
        let has_legacy_files =
            legacy_path.join("Local Storage").exists() || legacy_path.join("IndexedDB").exists();
        if !has_legacy_files {
            return;
        }
        if let (Some(store), Some(scope)) = (self.session.client_state(), self.session.scope())
            && let Ok(status) = store.handoff_status(scope)
            && status.phase == HandoffPhase::NotAttempted
        {
            self.legacy_handoff_detected = true;
            if self.session.engine.status_message.is_empty() {
                self.session
                    .engine
                    .set_status("Обнаружены прежние локальные данные WebView");
            }
        }
    }

    fn render_if_dirty(&mut self) -> Option<Vec<u8>> {
        let frame = self.session.render_if_dirty()?;
        Some(encode_frame(&frame, &self.session.telemetry))
    }

    fn render_force(&mut self) -> Vec<u8> {
        self.session.engine.mark_dirty();
        let frame = self.session.engine.render_now();
        encode_frame(&frame, &self.session.telemetry)
    }

    fn sync_qr_to_engine(&mut self) {
        let phase_u8 = match self.qr.state().phase {
            QrPhase::Idle => 0,
            QrPhase::Permission => 1,
            QrPhase::Scanning => 2,
            QrPhase::Stopping => 3,
        };
        self.qr_phase_atomic.store(phase_u8, Ordering::Release);
        if self.qr.is_active() {
            self.session
                .engine
                .set_qr_scanner(Some(self.qr.state().clone()));
        } else {
            self.session.engine.set_qr_scanner(None);
            if !self.qr.state().message.is_empty() {
                self.session
                    .engine
                    .set_status(self.qr.state().message.clone());
            }
        }
    }

    fn convert_qr_effects(&mut self, driver_effects: Vec<QrDriverEffect>) -> Vec<SideEffect> {
        let mut out = Vec::with_capacity(driver_effects.len());
        for eff in driver_effects {
            match eff {
                QrDriverEffect::CheckPermission { generation } => {
                    out.push(SideEffect::QrEffect {
                        effect: QR_EFFECT_CHECK_PERMISSION,
                        generation,
                    });
                }
                QrDriverEffect::RequestPermission { generation } => {
                    out.push(SideEffect::QrEffect {
                        effect: QR_EFFECT_REQUEST_PERMISSION,
                        generation,
                    });
                }
                QrDriverEffect::StartCamera { generation } => {
                    if let Some(prev) = self.qr_timeout_task.take() {
                        prev.abort();
                    }
                    let tx = self.tx_self.clone();
                    self.qr_timeout_task = Some(tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(QR_SCAN_TIMEOUT_SECS)).await;
                        let _ = tx.send(ActorMsg::QrScanTimeout(generation));
                    }));
                    out.push(SideEffect::QrEffect {
                        effect: QR_EFFECT_START_CAMERA,
                        generation,
                    });
                }
                QrDriverEffect::StopCamera { generation } => {
                    if let Some(prev) = self.qr_timeout_task.take() {
                        prev.abort();
                    }
                    out.push(SideEffect::QrEffect {
                        effect: QR_EFFECT_STOP_CAMERA,
                        generation,
                    });
                }
            }
        }
        out
    }

    async fn dispatch_action(&mut self, action: UiAction) -> Reply {
        match action {
            UiAction::None => Reply::none(),
            UiAction::SelectBackupFolder => {
                if self.session.key().is_none() {
                    self.session.engine.set_status("Доступ отклонён");
                    return Reply::frame(self.render_if_dirty());
                }
                self.session
                    .engine
                    .set_status("Выбор папки резервных копий...");
                Reply::with_effects(
                    self.render_if_dirty(),
                    vec![SideEffect::LaunchSaf {
                        kind: SAF_KIND_FOLDER,
                        suggested_name: String::new(),
                    }],
                )
            }
            UiAction::ImportArchive => {
                if self.session.key().is_none() {
                    self.session.engine.set_status("Доступ отклонён");
                    return Reply::frame(self.render_if_dirty());
                }
                self.session
                    .engine
                    .set_status("Выбор архива для импорта...");
                Reply::with_effects(
                    self.render_if_dirty(),
                    vec![SideEffect::LaunchSaf {
                        kind: SAF_KIND_IMPORT,
                        suggested_name: String::new(),
                    }],
                )
            }
            UiAction::ExportArchive => match self.session.export_active_archive_bytes().await {
                Ok((suggested, bytes)) => {
                    self.pending_export = Some(bytes);
                    self.session
                        .engine
                        .set_status("Выбор файла для экспорта...");
                    Reply::with_effects(
                        self.render_if_dirty(),
                        vec![SideEffect::LaunchSaf {
                            kind: SAF_KIND_EXPORT,
                            suggested_name: suggested,
                        }],
                    )
                }
                Err(_) => Reply::frame(self.render_if_dirty()),
            },
            UiAction::StartQrScan => {
                let raw = self.qr.start();
                let effects = self.convert_qr_effects(raw);
                self.sync_qr_to_engine();
                Reply::with_effects(self.render_if_dirty(), effects)
            }
            UiAction::CancelQrScan => {
                let raw = self.qr.cancel();
                let effects = self.convert_qr_effects(raw);
                self.sync_qr_to_engine();
                Reply::with_effects(self.render_if_dirty(), effects)
            }
            UiAction::BootstrapAccess => {
                let _ = self.bootstrap_local_access_async().await;
                Reply::frame(self.render_if_dirty())
            }
            other => {
                let _ = self.session.apply_action(other, &self.bridge).await;
                let mut effects = Vec::new();
                if let Some(clip) = self.bridge.take_clipboard() {
                    effects.push(SideEffect::CopyClipboard(clip));
                }
                if let Some(url) = self.bridge.take_external_url() {
                    effects.push(SideEffect::OpenExternalUrl(url));
                }
                Reply::with_effects(self.render_if_dirty(), effects)
            }
        }
    }

    async fn bootstrap_local_access_async(&mut self) -> Result<(), CommandError> {
        let Some(owner) = self.shell.maintenance_session() else {
            self.session.engine.set_status("Служба временно недоступна");
            return Err(CommandError {
                code: ErrorCode::Unavailable,
            });
        };
        let client = self.shell.command_client();
        let owner_key = owner.key;
        let view = match client
            .execute(random_command_id(), SetupCommand::Inspect {}, &owner_key)
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(err) => {
                self.session.engine.set_status("Ошибка проверки доступа");
                return Err(err.error);
            }
        };
        if view.phase == SetupPhase::Available {
            match client
                .execute(
                    random_command_id(),
                    SetupCommand::Initialize {
                        expected: view.version,
                        confirmed: true,
                    },
                    &owner_key,
                )
                .await
            {
                CommandResponse::Ok(_) => {}
                CommandResponse::Error(err) => {
                    self.session.engine.set_status("Ошибка настройки доступа");
                    return Err(err.error);
                }
            }
        } else if view.phase != SetupPhase::Initialized {
            self.session.engine.set_status("Конфликт настройки доступа");
            return Err(CommandError {
                code: ErrorCode::Conflict,
            });
        }
        self.wire_device_secrets();
        self.session.refresh(&self.bridge).await?;
        self.session.engine.set_status("Локальный доступ настроен");
        Ok(())
    }

    async fn handle_saf_folder(&mut self, status: i32, root: Option<String>) -> Reply {
        if status == 1 {
            self.session.engine.set_status("Выбор папки отменён");
            return Reply::frame(self.render_if_dirty());
        }
        let (Some(root_uri), Some(key), Some(service)) = (
            root.filter(|r| !r.is_empty()),
            self.session.key().map(str::to_owned),
            self.shell.current_service(),
        ) else {
            self.session
                .engine
                .set_status("Не удалось выбрать папку резервных копий");
            return Reply::frame(self.render_if_dirty());
        };
        match service
            .select_backup_folder(&key, Some(root_uri), true)
            .await
        {
            Ok(folder) => {
                let label = folder.label.clone();
                self.session
                    .engine
                    .set_backup_folder_label(Some(label.clone()));
                self.session
                    .engine
                    .set_status(format!("Папка резервных копий: {label}"));
            }
            Err(_) => {
                self.session
                    .engine
                    .set_status("Папка резервных копий недоступна");
            }
        }
        Reply::frame(self.render_if_dirty())
    }

    async fn handle_saf_import(&mut self, status: i32, data: Option<Vec<u8>>) -> Reply {
        if status == 1 {
            self.session.engine.set_status("Импорт отменён");
            return Reply::frame(self.render_if_dirty());
        }
        if status != 0 {
            self.session.engine.set_status("Не удалось открыть архив");
            return Reply::frame(self.render_if_dirty());
        }
        let Some(bytes) = data else {
            self.session.engine.set_status("Не удалось открыть архив");
            return Reply::frame(self.render_if_dirty());
        };
        let _ = self.session.import_archive_bytes(&bytes).await;
        Reply::frame(self.render_if_dirty())
    }

    fn handle_saf_export(&mut self, status: i32, label: Option<String>) -> Reply {
        self.pending_export = None;
        match status {
            0 => {
                let target = label.unwrap_or_else(|| "архив".to_owned());
                self.session
                    .engine
                    .set_status(format!("Экспортировано: {target}"));
            }
            1 => {
                self.session.engine.set_status("Экспорт отменён");
            }
            _ => {
                self.session.engine.set_status("Не удалось сохранить архив");
            }
        }
        Reply::frame(self.render_if_dirty())
    }

    fn debug_snapshot(&self) -> String {
        let view_state = match &self.session.engine.view_state {
            HostViewState::Unconfigured => "unconfigured",
            HostViewState::Unavailable { .. } => "unavailable",
            HostViewState::Board => "board",
        };
        let qr_phase = match self.qr.state().phase {
            QrPhase::Idle => "idle",
            QrPhase::Permission => "permission",
            QrPhase::Scanning => "scanning",
            QrPhase::Stopping => "stopping",
        };
        let screen = match self.session.engine.screen {
            ActiveScreen::SpacesList => "spaces_list",
            ActiveScreen::Board => "board",
            ActiveScreen::Search => "search",
            ActiveScreen::Trash => "trash",
            ActiveScreen::Tags => "tags",
            ActiveScreen::Connections => "connections",
        };
        let modal = if self.qr.is_active() {
            "qr"
        } else if self.session.engine.confirm_modal.is_some() {
            "confirm"
        } else if self.session.engine.prompt_modal.is_some() {
            "prompt"
        } else if self.session.engine.move_modal.is_some() {
            "move"
        } else if self.session.engine.history_modal.is_some() {
            "history"
        } else if self.session.engine.editor.is_some() {
            "editor"
        } else {
            ""
        };
        let last_tel = self
            .session
            .engine
            .last_frame()
            .map(|f| f.telemetry.clone())
            .unwrap_or_default();
        let editor = self.session.engine.editor.as_ref();
        serde_json::json!({
            "view_state": view_state,
            "screen": screen,
            "modal": modal,
            "space_count": self.session.engine.spaces.len(),
            "column_count": self.session.engine.columns.len(),
            "card_count": self.session.engine.cards.len(),
            "tag_count": self.session.engine.tags.len(),
            "trashed_column_count": self.session.engine.trashed_columns.len(),
            "trashed_card_count": self.session.engine.trashed_cards.len(),
            "offscreen_columns_skipped": last_tel.offscreen_columns_skipped,
            "offscreen_cards_skipped": last_tel.offscreen_cards_skipped,
            "font_scale_pct": last_tel.font_scale_pct,
            "editor_open": editor.is_some(),
            "editor_card_id": editor.map(|e| e.card_id.as_str()).unwrap_or(""),
            "editor_title": editor.map(|e| e.title.as_str()).unwrap_or(""),
            "editor_description": editor.map(|e| e.description.as_str()).unwrap_or(""),
            "editor_dirty": editor.is_some_and(|e| e.is_dirty()),
            "editor_preview": editor.is_some_and(|e| e.preview_mode),
            "editor_discard_warning": editor.is_some_and(|e| e.discard_warning),
            "qr_phase": qr_phase,
            "qr_blocked": self.qr.state().blocked,
            "qr_last_scanned": self.qr.state().last_scanned.as_deref().unwrap_or(""),
            "qr_message": self.qr.state().message,
            "command_count": self.session.telemetry.total_commands,
            "last_command": self.session.telemetry.last_command,
            "frame_seq": self.session.engine.frame_seq(),
            "idle_skips": self.session.engine.idle_skips(),
            "legacy_handoff": self.legacy_handoff_detected,
            "backup_folder": self.session.engine.backup_folder_label.as_deref().unwrap_or(""),
            "status_message": self.session.engine.status_message,
            "theme": self.session.engine.theme.label(),
        })
        .to_string()
    }
}

struct HostClient {
    files_dir: String,
    tx: tokio_mpsc::UnboundedSender<ActorMsg>,
    qr_phase: Arc<AtomicU8>,
    #[cfg(debug_assertions)]
    thread: Option<std::thread::JoinHandle<()>>,
}

static HOST: Mutex<Option<HostClient>> = Mutex::new(None);

pub struct AndroidNativeHost;

impl AndroidNativeHost {
    pub fn open_or_attach(
        files_dir: String,
        legacy_webview_dir: String,
        app_title: String,
    ) -> Option<Vec<u8>> {
        let existing_tx = {
            let guard = HOST.lock().ok()?;
            guard.as_ref().and_then(|client| {
                if client.files_dir == files_dir {
                    Some(client.tx.clone())
                } else {
                    None
                }
            })
        };
        if let Some(tx) = existing_tx {
            let (rtx, rrx) = std_mpsc::sync_channel(1);
            if tx.send(ActorMsg::Attach(rtx)).is_ok()
                && let Ok(reply) = rrx.recv()
            {
                dispatch_effects(reply.effects);
                return reply.frame;
            }
        }

        let _ = register_tree_backend(Arc::new(AndroidJniBackupTrees));

        let (tx, mut rx) = tokio_mpsc::unbounded_channel::<ActorMsg>();
        let (init_tx, init_rx) = std_mpsc::sync_channel::<Option<Vec<u8>>>(1);
        let qr_phase = Arc::new(AtomicU8::new(0));
        let qr_phase_actor = qr_phase.clone();
        let tx_actor = tx.clone();
        let files_for_thread = files_dir.clone();

        let thread = std::thread::Builder::new()
            .name("zedone-android-rt".to_owned())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    let _ = init_tx.send(None);
                    return;
                };
                let handle = rt.handle().clone();
                rt.block_on(async move {
                    let directory = PathBuf::from(&files_for_thread).join("product");
                    let shell = Arc::new(open_shell(&directory).await);
                    let bridge = AndroidBridge::new(shell.clone(), handle);
                    let client_state = shell.client_state_store().ok();
                    let mut session =
                        NativeSession::new(app_title, shell.command_client(), client_state);
                    session.engine.show_hide_button = false;

                    let mut actor = ActorState {
                        shell,
                        directory,
                        bridge,
                        session,
                        qr: QrScannerMachine::new(),
                        qr_phase_atomic: qr_phase_actor,
                        qr_timeout_task: None,
                        tx_self: tx_actor,
                        pending_export: None,
                        legacy_handoff_detected: false,
                        device_control: None,
                    };
                    actor.wire_device_secrets();
                    let _ = actor.session.refresh(&actor.bridge).await;
                    actor.detect_legacy_handoff(&legacy_webview_dir);
                    let initial = actor.render_force();
                    let _ = init_tx.send(Some(initial));

                    let mut autosave_tick = tokio::time::interval(Duration::from_millis(500));
                    autosave_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                    loop {
                        let msg = tokio::select! {
                            incoming = rx.recv() => match incoming {
                                Some(m) => m,
                                None => break,
                            },
                            _ = autosave_tick.tick() => {
                                if actor.session.poll_connections(&actor.bridge).await || (actor.session.engine.editor.is_some()
                                    && actor.session.poll_autosave().await)
                                {
                                    jni::host_notify_frame();
                                }
                                continue;
                            }
                        };
                        match msg {
                            ActorMsg::Attach(reply) => {
                                let _ = reply.send(Reply::frame(Some(actor.render_force())));
                            }
                            ActorMsg::SetViewport(w, h, reply) => {
                                actor.session.engine.set_viewport(w, h);
                                let _ = reply.send(Reply::frame(actor.render_if_dirty()));
                            }
                            ActorMsg::RenderIfDirty(reply) => {
                                let _ = reply.send(Reply::frame(actor.render_if_dirty()));
                            }
                            ActorMsg::RenderForce(reply) => {
                                let _ = reply.send(Reply::frame(Some(actor.render_force())));
                            }
                            ActorMsg::Scroll(dx, dy, x, y, reply) => {
                                let out = if actor.session.engine.scroll_by(dx, dy, x, y) {
                                    actor.render_if_dirty()
                                } else {
                                    None
                                };
                                let _ = reply.send(Reply::frame(out));
                            }
                            ActorMsg::Tap(x, y, reply) => {
                                let action = actor.session.engine.hit_test(x, y);
                                let res = actor.dispatch_action(action).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::InvokeNode(node_id, reply) => {
                                let action = actor.session.engine.action_for_node(node_id);
                                let res = actor.dispatch_action(action).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::FocusMove(forward, reply) => {
                                let action = if forward {
                                    UiAction::FocusNext
                                } else {
                                    UiAction::FocusPrev
                                };
                                let res = actor.dispatch_action(action).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::ActivateFocused(reply) => {
                                let res = actor.dispatch_action(UiAction::ActivateFocused).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::BackPressed(reply) => {
                                let res = if actor.qr.is_active() {
                                    actor.dispatch_action(UiAction::CancelQrScan).await
                                } else if actor
                                    .session
                                    .handle_back(&actor.bridge)
                                    .await
                                    .unwrap_or(false)
                                {
                                    Reply::frame(actor.render_if_dirty())
                                } else {
                                    Reply::none()
                                };
                                let _ = reply.send(res);
                            }
                            ActorMsg::SetTheme(dark, reply) => {
                                actor.session.set_theme(if dark {
                                    Theme::Dark
                                } else {
                                    Theme::Light
                                });
                                let _ = reply.send(Reply::frame(actor.render_if_dirty()));
                            }
                            ActorMsg::SetFontScale(scale, reply) => {
                                actor.session.engine.set_font_scale(scale);
                                let _ = reply.send(Reply::frame(actor.render_if_dirty()));
                            }
                            ActorMsg::EditorTextChanged(field, text, reply) => {
                                let changed = match field {
                                    0 => actor.session.update_primary_input(text),
                                    1 => actor.session.update_secondary_input(text),
                                    _ => false,
                                };
                                let out = if changed {
                                    actor.render_if_dirty()
                                } else {
                                    None
                                };
                                let _ = reply.send(Reply::frame(out));
                            }
                            ActorMsg::EditorAction(action, reply) => {
                                let ui_action = match action {
                                    0 => UiAction::EditorUndo,
                                    1 => UiAction::EditorRedo,
                                    2 => UiAction::SaveEditor,
                                    3 => UiAction::CancelEditor,
                                    4 => UiAction::CopyEditorText,
                                    _ => UiAction::None,
                                };
                                let res = actor.dispatch_action(ui_action).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::OnBackground(reply) => {
                                actor.session.persist_on_hide();
                                let mut effects = Vec::new();
                                if actor.qr.is_active() {
                                    let raw = actor.qr.cancel();
                                    effects = actor.convert_qr_effects(raw);
                                    actor.sync_qr_to_engine();
                                }
                                let _ = reply.send(Reply::with_effects(None, effects));
                            }
                            ActorMsg::OnResume(reply) => {
                                let out = actor.render_if_dirty();
                                let _ = reply.send(Reply::frame(out));
                            }
                            ActorMsg::SafFolderResult(status, root, reply) => {
                                let res = actor.handle_saf_folder(status, root).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::SafImportResult(status, data, reply) => {
                                let res = actor.handle_saf_import(status, data).await;
                                let _ = reply.send(res);
                            }
                            ActorMsg::TakePendingExport(reply) => {
                                let _ = reply.send(actor.pending_export.take());
                            }
                            ActorMsg::SafExportResult(status, label, reply) => {
                                let res = actor.handle_saf_export(status, label);
                                let _ = reply.send(res);
                            }
                            ActorMsg::QrPermissionChecked(gen_id, perm, reply) => {
                                let raw = actor.qr.on_permission_checked(gen_id, perm);
                                let effects = actor.convert_qr_effects(raw);
                                actor.sync_qr_to_engine();
                                let _ = reply
                                    .send(Reply::with_effects(actor.render_if_dirty(), effects));
                            }
                            ActorMsg::QrPermissionResult(gen_id, granted, reply) => {
                                let raw = actor.qr.on_permission_result(gen_id, granted);
                                let effects = actor.convert_qr_effects(raw);
                                actor.sync_qr_to_engine();
                                let _ = reply
                                    .send(Reply::with_effects(actor.render_if_dirty(), effects));
                            }
                            ActorMsg::QrDecoded(gen_id, text, reply) => {
                                let raw = actor.qr.on_qr_decoded(gen_id, text);
                                let effects = actor.convert_qr_effects(raw);
                                actor.sync_qr_to_engine();
                                let _ = reply
                                    .send(Reply::with_effects(actor.render_if_dirty(), effects));
                            }
                            ActorMsg::QrCameraError(gen_id, reply) => {
                                let raw = actor.qr.on_camera_error(gen_id);
                                let effects = actor.convert_qr_effects(raw);
                                actor.sync_qr_to_engine();
                                let _ = reply
                                    .send(Reply::with_effects(actor.render_if_dirty(), effects));
                            }
                            ActorMsg::QrCameraStopped(gen_id, ok, reply) => {
                                let delivered = actor.qr.on_camera_stopped(gen_id, ok);
                                actor.sync_qr_to_engine();
                                if let Some(text) = delivered {
                                    let _=actor.session.receive_invitation(&text,&actor.bridge).await;
                                }
                                let _ = reply.send(Reply::frame(actor.render_if_dirty()));
                            }
                            ActorMsg::QrScanTimeout(gen_id) => {
                                let raw = actor.qr.on_scan_timeout(gen_id);
                                let effects = actor.convert_qr_effects(raw);
                                actor.sync_qr_to_engine();
                                dispatch_effects(effects);
                                jni::host_notify_frame();
                            }
                            ActorMsg::DebugSnapshot(reply) => {
                                let _ = reply.send(actor.debug_snapshot());
                            }
                            #[cfg(debug_assertions)]
                            ActorMsg::DebugExecuteCommand(op, body, reply) => {
                                let key =
                                    actor.session.key().map(str::to_owned).unwrap_or_default();
                                let out =
                                    actor.shell.dispatch_json(&op, body.as_bytes(), &key).await;
                                let _ = actor.session.reload_spaces_and_board().await;
                                let _ = reply.send(out);
                            }
                            #[cfg(debug_assertions)]
                            ActorMsg::Shutdown(reply) => {
                                if let Some(task) = actor.qr_timeout_task.take() {
                                    task.abort();
                                }
                                let _ = actor.qr.dispose();
                                actor.qr_phase_atomic.store(0, Ordering::Release);
                                actor.session.shutdown().await;
                                let _ = actor.shell.shutdown().await;
                                let _ = reply.send(());
                                break;
                            }
                        }
                    }
                });
            })
            .ok()?;

        let initial_frame = init_rx.recv().ok().flatten()?;
        if let Ok(mut guard) = HOST.lock() {
            *guard = Some(HostClient {
                files_dir,
                tx,
                qr_phase,
                #[cfg(debug_assertions)]
                thread: Some(thread),
            });
            #[cfg(not(debug_assertions))]
            let _ = thread;
        }
        Some(initial_frame)
    }

    pub fn with_live(work: impl FnOnce(LiveHandle) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
        let handle = {
            let guard = HOST.lock().ok()?;
            let client = guard.as_ref()?;
            LiveHandle {
                tx: client.tx.clone(),
                qr_phase: client.qr_phase.clone(),
            }
        };
        work(handle)
    }

    pub fn debug_snapshot() -> String {
        let tx = HOST
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|c| c.tx.clone()));
        let Some(tx) = tx else {
            return "{}".to_owned();
        };
        let (rtx, rrx) = std_mpsc::sync_channel(1);
        if tx.send(ActorMsg::DebugSnapshot(rtx)).is_ok() {
            rrx.recv().unwrap_or_else(|_| "{}".to_owned())
        } else {
            "{}".to_owned()
        }
    }

    #[cfg(debug_assertions)]
    pub fn debug_execute_command(operation: &str, body_json: &str) -> String {
        let tx = HOST
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|c| c.tx.clone()));
        let Some(tx) = tx else {
            return String::new();
        };
        let (rtx, rrx) = std_mpsc::sync_channel(1);
        if tx
            .send(ActorMsg::DebugExecuteCommand(
                operation.to_owned(),
                body_json.to_owned(),
                rtx,
            ))
            .is_ok()
        {
            rrx.recv().unwrap_or_default()
        } else {
            String::new()
        }
    }

    #[cfg(debug_assertions)]
    pub fn reset_for_test() {
        let client = HOST.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut client) = client {
            let (rtx, rrx) = std_mpsc::sync_channel(1);
            if client.tx.send(ActorMsg::Shutdown(rtx)).is_ok() {
                let _ = rrx.recv();
            }
            if let Some(thread) = client.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

pub struct LiveHandle {
    tx: tokio_mpsc::UnboundedSender<ActorMsg>,
    qr_phase: Arc<AtomicU8>,
}

impl LiveHandle {
    fn roundtrip(
        &self,
        make: impl FnOnce(std_mpsc::SyncSender<Reply>) -> ActorMsg,
    ) -> Option<Vec<u8>> {
        let (rtx, rrx) = std_mpsc::sync_channel(1);
        if self.tx.send(make(rtx)).is_err() {
            return None;
        }
        let reply = rrx.recv().ok()?;
        dispatch_effects(reply.effects);
        reply.frame
    }

    pub fn set_viewport(&self, w: f32, h: f32) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::SetViewport(w, h, r))
    }

    pub fn render_if_dirty(&self) -> Option<Vec<u8>> {
        self.roundtrip(ActorMsg::RenderIfDirty)
    }

    pub fn render_force(&self) -> Vec<u8> {
        self.roundtrip(ActorMsg::RenderForce).unwrap_or_default()
    }

    pub fn scroll(&self, dx: f32, dy: f32, x: f32, y: f32) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::Scroll(dx, dy, x, y, r))
    }

    pub fn tap(&self, x: f32, y: f32) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::Tap(x, y, r))
    }

    pub fn invoke_node(&self, node_id: u32) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::InvokeNode(node_id, r))
    }

    pub fn focus_move(&self, forward: bool) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::FocusMove(forward, r))
    }

    pub fn activate_focused(&self) -> Option<Vec<u8>> {
        self.roundtrip(ActorMsg::ActivateFocused)
    }

    pub fn back_pressed(&self) -> Option<Vec<u8>> {
        self.roundtrip(ActorMsg::BackPressed)
    }

    pub fn set_theme(&self, dark: bool) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::SetTheme(dark, r))
    }

    pub fn set_font_scale(&self, scale: f32) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::SetFontScale(scale, r))
    }

    pub fn editor_text_changed(&self, field: i32, text: String) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::EditorTextChanged(field, text, r))
    }

    pub fn editor_action(&self, action: i32) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::EditorAction(action, r))
    }

    pub fn on_background(&self) {
        let _ = self.roundtrip(ActorMsg::OnBackground);
    }

    pub fn on_resume(&self) -> Option<Vec<u8>> {
        self.roundtrip(ActorMsg::OnResume)
    }

    pub fn saf_folder_result(&self, status: i32, root: Option<String>) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::SafFolderResult(status, root, r))
    }

    pub fn saf_import_result(&self, status: i32, data: Option<Vec<u8>>) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::SafImportResult(status, data, r))
    }

    pub fn take_pending_export(&self) -> Option<Vec<u8>> {
        let (rtx, rrx) = std_mpsc::sync_channel(1);
        if self.tx.send(ActorMsg::TakePendingExport(rtx)).is_err() {
            return None;
        }
        rrx.recv().ok().flatten()
    }

    pub fn saf_export_result(&self, status: i32, label: Option<String>) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::SafExportResult(status, label, r))
    }

    pub fn qr_permission_checked(&self, generation: u64, perm: QrPermission) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::QrPermissionChecked(generation, perm, r))
    }

    pub fn qr_permission_result(&self, generation: u64, granted: bool) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::QrPermissionResult(generation, granted, r))
    }

    pub fn qr_frame(
        &self,
        generation: u64,
        luma: &[u8],
        width: usize,
        height: usize,
        row_stride: usize,
    ) -> Option<Vec<u8>> {
        if self.qr_phase.load(Ordering::Acquire) != 2
            || width < 21
            || height < 21
            || row_stride < width
        {
            return None;
        }
        let decoded = if row_stride == width {
            if luma.len() < width * height {
                return None;
            }
            qr_decode::decode_grayscale(&luma[..width * height], width, height)
        } else {
            if luma.len()
                < row_stride
                    .saturating_mul(height.saturating_sub(1))
                    .saturating_add(width)
            {
                return None;
            }
            let mut packed = Vec::with_capacity(width * height);
            for row in 0..height {
                let start = row * row_stride;
                packed.extend_from_slice(&luma[start..start + width]);
            }
            qr_decode::decode_grayscale(&packed, width, height)
        };
        let text = decoded?;
        self.roundtrip(|r| ActorMsg::QrDecoded(generation, text, r))
    }

    pub fn qr_camera_error(&self, generation: u64) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::QrCameraError(generation, r))
    }

    pub fn qr_camera_stopped(&self, generation: u64, ok: bool) -> Option<Vec<u8>> {
        self.roundtrip(|r| ActorMsg::QrCameraStopped(generation, ok, r))
    }
}
