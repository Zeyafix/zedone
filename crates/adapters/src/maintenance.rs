use crate::{Service, device_control::DeviceControl};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use zedone_core::{
    error::{CommandError, ErrorCode},
    maintenance::{MaintenanceCommand, MaintenanceView},
    replay::Execution,
    wire::{CommandRequest, CommandResponse},
};
use zedone_storage::{
    Storage,
    emergency::{Emergency, LocalSession},
};

mod cleanup;
mod setup;
pub use cleanup::{CleanupSecrets, SecretCleaner};

pub struct Maintenance {
    stopping: AtomicBool,
    engine: Arc<Mutex<Emergency>>,
    service: Mutex<Option<Service>>,
    path: PathBuf,
    operations: tokio::sync::Mutex<()>,
    generation: AtomicU64,
    devices: Mutex<Vec<Weak<dyn DeviceControl>>>,
    endpoint: Mutex<Option<String>>,
    cleanup_gate: AtomicBool,
    cleanup_secrets: Mutex<Option<Arc<dyn CleanupSecrets>>>,
    cleanup_background: bool,
    reopen_updates: bool,
    backup_default: Option<PathBuf>,
}
impl Maintenance {
    pub async fn shutdown(&self) -> Result<(), CommandError> {
        self.stopping.store(true, Ordering::Release);
        let _guard = self.operations.lock().await;
        let devices = self
            .devices
            .lock()
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?
            .iter()
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>();
        for device in devices {
            device.shutdown().await;
        }
        let service = self
            .service
            .lock()
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?
            .take();
        if let Some(service) = service {
            service.storage_shutdown().await?;
        }
        self.engine
            .lock()
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?
            .close();
        Ok(())
    }
    pub async fn owner_access(&self, key: &str) -> Result<(), CommandError> {
        let engine = self.engine.clone();
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .map_err(|_| zedone_storage::StorageError::Unavailable)?
                .owner_access(&key)
        })
        .await
        .map_err(|_| CommandError {
            code: ErrorCode::Unavailable,
        })?
        .map_err(CommandError::from)
    }
    pub async fn start_loopback(self: &Arc<Self>) -> Result<LocalListener, CommandError> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?;
        let address = listener.local_addr().map_err(|_| CommandError {
            code: ErrorCode::Unavailable,
        })?;
        let endpoint = format!("http://{address}");
        self.set_endpoint(endpoint.clone());
        let router = crate::http::maintenance_router(self.clone(), None);
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await;
        });
        Ok(LocalListener {
            endpoint,
            stop: Some(stop),
            task,
        })
    }
    pub async fn open(
        path: PathBuf,
        service: Option<Service>,
        failure: Option<String>,
    ) -> Result<Arc<Self>, CommandError> {
        Self::open_with_backup_default(path, service, failure, None).await
    }
    pub async fn open_with_backup_default(
        path: PathBuf,
        service: Option<Service>,
        failure: Option<String>,
        backup_default: Option<PathBuf>,
    ) -> Result<Arc<Self>, CommandError> {
        let cleanup_background = service.as_ref().is_some_and(Service::background_enabled);
        let reopen_updates = service.as_ref().is_some_and(Service::updates_enabled);
        let source = path.clone();
        let engine = tokio::task::spawn_blocking(move || {
            let mut value = Emergency::open(source)?;
            if let Some(reason) = failure
                && !value.cleanup_blocks_startup()?
            {
                value.activate_failed(reason)?;
            }
            Ok::<_, zedone_storage::StorageError>(value)
        })
        .await
        .map_err(|_| CommandError {
            code: ErrorCode::Unavailable,
        })?
        .map_err(CommandError::from)?;
        let cleanup_gate = engine.cleanup_busy().map_err(CommandError::from)?;
        Ok(Arc::new(Self {
            stopping: AtomicBool::new(false),
            engine: Arc::new(Mutex::new(engine)),
            service: Mutex::new(service),
            path,
            operations: tokio::sync::Mutex::new(()),
            generation: AtomicU64::new(0),
            devices: Mutex::new(Vec::new()),
            endpoint: Mutex::new(None),
            cleanup_gate: AtomicBool::new(cleanup_gate),
            cleanup_secrets: Mutex::new(None),
            cleanup_background,
            reopen_updates,
            backup_default,
        }))
    }
    pub fn service(&self) -> Option<Service> {
        if self.cleanup_gate.load(Ordering::Acquire) || self.stopping.load(Ordering::Acquire) {
            return None;
        }
        self.service.lock().ok()?.clone()
    }
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
    pub fn register_device(&self, device: Arc<dyn DeviceControl>) {
        if let Ok(mut hooks) = self.devices.lock() {
            hooks.retain(|w| w.strong_count() > 0);
            hooks.push(Arc::downgrade(&device));
        }
    }
    pub fn setup_delivery_pending(&self) -> Result<bool, CommandError> {
        self.engine
            .lock()
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?
            .setup_delivery_pending()
            .map_err(CommandError::from)
    }
    pub fn database_path(&self) -> &std::path::Path {
        &self.path
    }
    pub fn installation_identity(&self) -> Result<String, CommandError> {
        self.engine
            .lock()
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?
            .installation_identity()
            .map_err(CommandError::from)
    }
    pub fn local_session(&self) -> Result<LocalSession, CommandError> {
        self.engine
            .lock()
            .map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?
            .owner_session()
            .map_err(CommandError::from)
    }
    pub fn set_endpoint(&self, endpoint: String) {
        if let Ok(mut value) = self.endpoint.lock() {
            *value = Some(endpoint);
        }
    }
    pub async fn dispatch(
        self: &Arc<Self>,
        operation: &str,
        body: &[u8],
        key: &str,
    ) -> CommandResponse<serde_json::Value> {
        self.dispatch_as::<crate::ToValue>(operation, body, key)
            .await
    }

    pub async fn dispatch_json(
        self: &Arc<Self>,
        operation: &str,
        body: &[u8],
        key: &str,
    ) -> String {
        self.dispatch_as::<crate::ToJson>(operation, body, key)
            .await
    }

    pub(crate) async fn execute_maintenance(
        self: &Arc<Self>,
        request: CommandRequest<MaintenanceCommand>,
        key: &str,
    ) -> Result<Execution<MaintenanceView>, CommandError> {
        let value = self.clone();
        let key = key.to_owned();
        tokio::spawn(async move { value.run(key, request.id, request.parameters).await })
            .await
            .unwrap_or(Err(CommandError {
                code: ErrorCode::OutcomeUnknown,
            }))
    }
    async fn run(
        &self,
        key: String,
        id: [u8; 16],
        command: MaintenanceCommand,
    ) -> Result<Execution<MaintenanceView>, CommandError> {
        let _guard = self.operations.lock().await;
        if self.stopping.load(Ordering::Acquire) {
            return Err(CommandError {
                code: ErrorCode::Unavailable,
            });
        }
        let engine = self.engine.clone();
        let check_key = key.clone();
        let checked = command.clone();
        let cached = tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .map_err(|_| zedone_storage::StorageError::Unavailable)?
                .check(&check_key, id, &checked)
        })
        .await
        .map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })?
        .map_err(CommandError::from)?;
        if let Some(result) = cached {
            return Ok(result);
        }
        if matches!(command, MaintenanceCommand::Enter { .. }) {
            let devices = self
                .devices
                .lock()
                .map_err(|_| CommandError {
                    code: ErrorCode::Unavailable,
                })?
                .iter()
                .filter_map(Weak::upgrade)
                .collect::<Vec<_>>();
            for device in devices {
                device.shutdown().await;
            }
            let old = self
                .service
                .lock()
                .map_err(|_| CommandError {
                    code: ErrorCode::Unavailable,
                })?
                .take();
            if let Some(service) = old {
                service.storage_shutdown().await?;
            }
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        if matches!(command, MaintenanceCommand::Retry { .. }) && self.service().is_none() {
            let engine = self.engine.clone();
            let retry_key = key.clone();
            let retry_command = command.clone();
            tokio::task::spawn_blocking(move || {
                engine
                    .lock()
                    .map_err(|_| zedone_storage::StorageError::Unavailable)?
                    .release_for_retry(&retry_key, id, &retry_command)
            })
            .await
            .map_err(|_| CommandError {
                code: ErrorCode::OutcomeUnknown,
            })?
            .map_err(CommandError::from)?;
            match Storage::open_with_backup_default(self.path.clone(), self.backup_default.clone())
                .await
            {
                Ok(db) => {
                    if let Err(error) = db.recover_editing_sessions().await {
                        let _ = db.shutdown().await;
                        let engine = self.engine.clone();
                        let reason = format!("{error}");
                        let _ = tokio::task::spawn_blocking(move || {
                            engine
                                .lock()
                                .map_err(|_| zedone_storage::StorageError::Unavailable)?
                                .activate_failed(reason)
                        })
                        .await;
                        return Err(error.into());
                    }
                    let mut reopened = Service::new(db).with_daily_backups();
                    if self.reopen_updates {
                        reopened = reopened.with_github_updates();
                    }
                    *self.service.lock().map_err(|_| CommandError {
                        code: ErrorCode::Unavailable,
                    })? = Some(reopened);
                    self.generation.fetch_add(1, Ordering::AcqRel);
                }
                Err(error) => {
                    let engine = self.engine.clone();
                    let reason = format!("{error}");
                    let _ = tokio::task::spawn_blocking(move || {
                        engine
                            .lock()
                            .map_err(|_| zedone_storage::StorageError::Unavailable)?
                            .activate_failed(reason)
                    })
                    .await;
                    return Err(error.into());
                }
            }
        }
        let ready = self.service().is_some();
        let engine = self.engine.clone();
        let mut completed = tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .map_err(|_| zedone_storage::StorageError::Unavailable)?
                .execute(&key, id, command, ready)
        })
        .await
        .map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })?
        .map_err(CommandError::from)?;
        completed.result.endpoint = self.endpoint.lock().ok().and_then(|v| v.clone());
        Ok(completed)
    }
}

pub struct LocalListener {
    pub endpoint: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}
impl LocalListener {
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if tokio::time::timeout(std::time::Duration::from_secs(15), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            let _ = (&mut self.task).await;
        }
    }
}
impl Drop for LocalListener {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.task.abort();
    }
}
