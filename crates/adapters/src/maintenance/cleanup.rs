use super::*;
use crate::secrets::{SecretStore, Slot};
use std::{future::Future, pin::Pin};
use zedone_core::installation_cleanup::{CleanupCommand, CleanupView};

pub trait CleanupSecrets: Send + Sync {
    fn namespace(&self) -> [u8; 32];
    fn erase(&self) -> Pin<Box<dyn Future<Output = Result<(), CommandError>> + Send + '_>>;
}
pub struct SecretCleaner<S> {
    namespace: [u8; 32],
    store: S,
}
impl<S> SecretCleaner<S> {
    pub fn new(namespace: [u8; 32], store: S) -> Self {
        Self { namespace, store }
    }
}
impl<S: SecretStore> CleanupSecrets for SecretCleaner<S> {
    fn namespace(&self) -> [u8; 32] {
        self.namespace
    }
    fn erase(&self) -> Pin<Box<dyn Future<Output = Result<(), CommandError>> + Send + '_>> {
        Box::pin(async {
            for slot in [
                Slot::PendingPairing,
                Slot::ConnectedPairing,
                Slot::OutgoingInvitation,
                Slot::ChannelIdentity,
            ] {
                self.store.remove(slot).await.map_err(|_| unavailable())?;
            }
            Ok(())
        })
    }
}
fn unavailable() -> CommandError {
    CommandError {
        code: ErrorCode::Unavailable,
    }
}

impl Maintenance {
    pub fn register_cleanup_secrets(&self, cleaner: Arc<dyn CleanupSecrets>) {
        if let Ok(mut value) = self.cleanup_secrets.lock() {
            *value = Some(cleaner);
        }
    }
    pub(super) async fn dispatch_cleanup(
        self: &Arc<Self>,
        body: &[u8],
        key: &str,
    ) -> CommandResponse<serde_json::Value> {
        if body.len() > crate::MAX_REQUEST_BYTES {
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            })
            .into();
        }
        let request = match decode_request::<CleanupCommand>(body) {
            Ok(r) => r,
            Err(e) => return Err(e).into(),
        };
        let value = self.clone();
        let key = key.to_owned();
        let result =
            tokio::spawn(
                async move { value.run_cleanup(key, request.id, request.parameters).await },
            )
            .await
            .unwrap_or(Err(CommandError {
                code: ErrorCode::OutcomeUnknown,
            }));
        result
            .and_then(|e| {
                Ok(Execution {
                    result: serde_json::to_value(e.result).map_err(|_| unavailable())?,
                    replayed: e.replayed,
                })
            })
            .into()
    }
    async fn quiesce_cleanup(&self) -> Result<(), CommandError> {
        self.cleanup_gate.store(true, Ordering::Release);
        let devices = self
            .devices
            .lock()
            .map_err(|_| unavailable())?
            .iter()
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>();
        for device in devices {
            device.shutdown().await;
        }
        let old = self.service.lock().map_err(|_| unavailable())?.take();
        if let Some(service) = old {
            service.storage_shutdown().await?;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
    async fn run_cleanup(
        &self,
        key: String,
        id: [u8; 16],
        command: CleanupCommand,
    ) -> Result<Execution<CleanupView>, CommandError> {
        let _guard = self.operations.lock().await;
        if self.stopping.load(Ordering::Acquire) {
            return Err(unavailable());
        }
        let engine = self.engine.clone();
        let checked = command.clone();
        let secret = key.clone();
        let ready = self.service().is_some();
        let cached = tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .map_err(|_| zedone_storage::StorageError::Unavailable)?
                .check_cleanup(&secret, id, &checked, ready)
        })
        .await
        .map_err(|_| unavailable())?
        .map_err(CommandError::from)?;
        if let Some(result) = cached {
            return Ok(result);
        }
        if matches!(command, CleanupCommand::Prepare { .. }) {
            self.quiesce_cleanup().await?;
            let engine = self.engine.clone();
            let begin = command.clone();
            let secret = key.clone();
            let started = tokio::task::spawn_blocking(move || {
                engine
                    .lock()
                    .map_err(|_| zedone_storage::StorageError::Unavailable)?
                    .begin_cleanup(&secret, id, &begin)
            })
            .await
            .map_err(|_| unavailable())?
            .map_err(CommandError::from);
            if let Err(error) = started {
                if !self
                    .engine
                    .lock()
                    .map_err(|_| unavailable())?
                    .cleanup_busy()
                    .map_err(CommandError::from)?
                {
                    self.resume_cleanup_service().await?;
                }
                return Err(error);
            }
            let engine = self.engine.clone();
            return tokio::task::spawn_blocking(move || {
                engine
                    .lock()
                    .map_err(|_| zedone_storage::StorageError::Unavailable)?
                    .prepare_cleanup(&key, id, &command)
            })
            .await
            .map_err(|_| CommandError {
                code: ErrorCode::OutcomeUnknown,
            })?
            .map_err(CommandError::from);
        }
        self.quiesce_cleanup().await?;
        if matches!(
            command,
            CleanupCommand::Apply { .. } | CleanupCommand::Continue { .. }
        ) {
            let engine = self.engine.clone();
            let apply = command.clone();
            let secret = key.clone();
            let namespace = tokio::task::spawn_blocking(move || {
                engine
                    .lock()
                    .map_err(|_| zedone_storage::StorageError::Unavailable)?
                    .start_cleanup_apply(&secret, id, &apply)
            })
            .await
            .map_err(|_| unavailable())?
            .map_err(CommandError::from)?;
            if let Some(namespace) = namespace {
                let cleaner = self
                    .cleanup_secrets
                    .lock()
                    .map_err(|_| unavailable())?
                    .clone()
                    .filter(|c| c.namespace() == namespace)
                    .ok_or_else(unavailable)?;
                cleaner.erase().await?;
            }
            let engine = self.engine.clone();
            let secret = key.clone();
            tokio::task::spawn_blocking(move || {
                engine
                    .lock()
                    .map_err(|_| zedone_storage::StorageError::Unavailable)?
                    .cleanup_secrets_cleared(&secret)
            })
            .await
            .map_err(|_| unavailable())?
            .map_err(CommandError::from)?;
        }
        let engine = self.engine.clone();
        let result = tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .map_err(|_| zedone_storage::StorageError::Unavailable)?
                .finish_cleanup(&key, id, &command)
        })
        .await
        .map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })?
        .map_err(CommandError::from)?;
        self.resume_cleanup_service().await?;
        Ok(result)
    }
    async fn resume_cleanup_service(&self) -> Result<(), CommandError> {
        let reopen = self
            .engine
            .lock()
            .map_err(|_| unavailable())?
            .cleanup_can_reopen()
            .map_err(CommandError::from)?;
        if reopen {
            match Storage::open(self.path.clone()).await {
                Ok(db) => {
                    if db.recover_editing_sessions().await.is_err() {
                        let _ = db.shutdown().await;
                        self.engine
                            .lock()
                            .map_err(|_| unavailable())?
                            .cleanup_reopen_failed()
                            .map_err(CommandError::from)?;
                    } else {
                        let service = Service::new(db);
                        *self.service.lock().map_err(|_| unavailable())? =
                            Some(if self.cleanup_background {
                                service.with_daily_backups()
                            } else {
                                service
                            });
                        self.generation.fetch_add(1, Ordering::AcqRel);
                    }
                }
                Err(_) => self
                    .engine
                    .lock()
                    .map_err(|_| unavailable())?
                    .cleanup_reopen_failed()
                    .map_err(CommandError::from)?,
            }
        }
        self.cleanup_gate.store(false, Ordering::Release);
        Ok(())
    }
}
