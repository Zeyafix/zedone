mod backups;
pub mod channel;
pub mod client_state;
pub use client_state::{DraftCommitOutcome, LocalClientState, PendingDelivery, ResumedDraft};
pub mod device_control;
pub mod device_host;
mod exchange;
pub mod http;
pub mod maintenance;
pub mod network;
pub mod pairing;
pub mod secrets;
pub mod updates;

use serde_json::Value;
mod dispatch;
pub use dispatch::{
    CommandClient, LocalCommand, MAINTENANCE_OPERATIONS, REGISTERED_OPERATIONS, SERVICE_OPERATIONS,
    is_maintenance_command,
};

pub use zedone_core::wire::{
    MAX_ARCHIVE_JSON_BYTES, MAX_ARCHIVE_UPLOAD_JSON_BYTES, MAX_EXCHANGE_BYTES, MAX_REQUEST_BYTES,
    request_limit,
};
use zedone_core::{
    error::{CommandError, ErrorCode},
    replay::Execution,
    snapshots,
    wire::CommandResponse,
};
use zedone_storage::Storage;

pub fn response_limit(operation: &str) -> usize {
    if operation.split_once('.').is_some_and(|(domain, _)| {
        matches!(
            domain,
            "space" | "column" | "card" | "tag" | "trash" | "history"
        )
    }) || matches!(operation, "backups.catalog.read")
    {
        MAX_ARCHIVE_JSON_BYTES
    } else {
        8 * 1024 * 1024
    }
}

#[derive(Clone)]
pub struct Service {
    storage: Storage,
    backups: Option<std::sync::Arc<backups::Worker>>,
    updates: Option<std::sync::Arc<updates::Updates>>,
}

impl Service {
    pub fn background_enabled(&self) -> bool {
        self.backups.is_some()
    }
    pub fn updates_enabled(&self) -> bool {
        self.updates.is_some()
    }
    pub fn updates_handle(&self) -> Option<std::sync::Arc<updates::Updates>> {
        self.updates.clone()
    }
    pub async fn settle_updates(&self) {
        if let Some(worker) = &self.updates {
            worker.notify();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(16), async {
                while self.storage.update_in_progress().await.unwrap_or(false) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await;
        }
    }
    pub async fn storage_shutdown(&self) -> Result<(), CommandError> {
        if let Some(updates) = &self.updates {
            updates.shutdown().await;
        }
        if let Some(backups) = &self.backups {
            backups.shutdown().await;
        }
        self.storage
            .clone()
            .shutdown()
            .await
            .map_err(CommandError::from)
    }
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            backups: None,
            updates: None,
        }
    }

    pub fn with_updates(
        mut self,
        build: zedone_storage::updates::UpdateBuild,
        source: std::sync::Arc<dyn updates::UpdateSource>,
    ) -> Self {
        self.updates = Some(std::sync::Arc::new(updates::Updates::start(
            self.storage.clone(),
            build,
            source,
        )));
        self
    }

    pub fn with_update_runtime(
        mut self,
        build: zedone_storage::updates::UpdateBuild,
        source: std::sync::Arc<dyn updates::UpdateSource>,
        downloader: std::sync::Arc<dyn updates::UpdateDownloader>,
        installer: std::sync::Arc<dyn updates::UpdateInstaller>,
        staging_dir: Option<std::path::PathBuf>,
    ) -> Self {
        self.updates = Some(std::sync::Arc::new(updates::Updates::start_with_runtime(
            self.storage.clone(),
            build,
            source,
            downloader,
            installer,
            staging_dir,
        )));
        self
    }

    pub fn with_github_updates(self) -> Self {
        self.with_updates(
            updates::package_build(),
            std::sync::Arc::new(updates::GitHub),
        )
    }

    pub fn with_github_updates_in(
        self,
        staging_dir: Option<std::path::PathBuf>,
        installer: std::sync::Arc<dyn updates::UpdateInstaller>,
    ) -> Self {
        self.with_update_runtime(
            updates::package_build(),
            std::sync::Arc::new(updates::GitHub),
            std::sync::Arc::new(updates::GitHub),
            installer,
            staging_dir,
        )
    }

    pub fn with_daily_backups(self) -> Self {
        self.with_daily_backups_delay(std::time::Duration::from_secs(2))
    }

    pub fn with_daily_backups_delay(mut self, startup_delay: std::time::Duration) -> Self {
        self.backups = Some(std::sync::Arc::new(backups::Worker::new(
            self.storage.clone(),
            startup_delay,
        )));
        self
    }

    pub async fn select_backup_folder(
        &self,
        key: &str,
        root: Option<String>,
        writable: bool,
    ) -> Result<zedone_core::backup_catalog::BackupFolder, CommandError> {
        self.storage
            .select_backup_folder(decode_key(key)?.to_vec(), root, writable)
            .await
            .map_err(CommandError::from)
    }

    pub async fn flush_daily_backups(&self) {
        let _ = self.storage.daily_tick(true).await;
    }

    pub async fn authorize_subject(&self, key: &str) -> Result<String, CommandError> {
        let secret = decode_key(key)?;
        self.storage
            .timed_transact(move |context, clock| {
                zedone_core::access::with_authorized(
                    context,
                    &zedone_core::access::Credential(&secret),
                    &[zedone_core::access::RequiredAccess::ActiveGrant],
                    clock,
                    |_, subject| Ok(subject.to_owned()),
                )
                .map_err(zedone_storage::StorageError::from)
            })
            .await
            .map_err(CommandError::from)
    }

    pub async fn dispatch(
        &self,
        operation: &str,
        body: &[u8],
        key: &str,
    ) -> CommandResponse<Value> {
        self.dispatch_as::<ToValue, _>(operation, body, key).await
    }

    pub async fn dispatch_json(&self, operation: &str, body: &[u8], key: &str) -> String {
        self.dispatch_as::<ToJson, _>(operation, body, key).await
    }

    pub async fn dispatch_json_owned(
        &self,
        operation: &str,
        body: impl AsRef<[u8]>,
        key: &str,
    ) -> String {
        self.dispatch_as::<ToJson, _>(operation, body, key).await
    }

    pub(crate) fn dispatch_invalid_payload(&self, key: &str) -> String {
        let error = match decode_key(key) {
            Ok(_) => CommandError {
                code: ErrorCode::InvalidRequest,
            },
            Err(error) => error,
        };
        ToJson::finish(Err(error))
    }

    pub(crate) async fn dispatch_import_predecoded(
        &self,
        id: zedone_core::replay::CommandId,
        raw: Vec<u8>,
        hex_digest: [u8; 32],
        key: &str,
    ) -> String {
        let result = async {
            let secret = decode_key(key)?;
            let execution = self
                .storage
                .execute_import_predecoded(secret, id, raw, hex_digest)
                .await
                .map_err(CommandError::from)?;
            ToJson::encode(execution)
        }
        .await;
        if result.is_ok()
            && let Some(worker) = &self.backups
        {
            worker.notify();
        }
        ToJson::finish(result)
    }
}

pub(crate) trait DispatchOutput {
    type Output;
    fn encode<T: serde::Serialize>(execution: Execution<T>) -> Result<Self::Output, CommandError>;
    fn encode_archive(
        execution: Execution<snapshots::SpaceArchive>,
    ) -> Result<Self::Output, CommandError> {
        Self::encode(execution)
    }
    fn finish(result: Result<Self::Output, CommandError>) -> Self::Output;
}

pub(crate) struct ToValue;
impl DispatchOutput for ToValue {
    type Output = CommandResponse<Value>;
    fn encode<T: serde::Serialize>(execution: Execution<T>) -> Result<Self::Output, CommandError> {
        Ok(Ok(value(execution)?).into())
    }
    fn finish(result: Result<Self::Output, CommandError>) -> Self::Output {
        result.unwrap_or_else(|error| Err(error).into())
    }
}

pub(crate) struct ToJson;
impl DispatchOutput for ToJson {
    type Output = String;
    fn encode<T: serde::Serialize>(execution: Execution<T>) -> Result<Self::Output, CommandError> {
        let response: CommandResponse<T> = Ok(execution).into();
        serde_json::to_string(&response).map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })
    }
    fn encode_archive(
        execution: Execution<snapshots::SpaceArchive>,
    ) -> Result<Self::Output, CommandError> {
        let mut s = execution.result.archive;
        if s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            let prefix = r#"{"status":"ok","result":{"archive":""#;
            let suffix = if execution.replayed {
                r#""},"replayed":true}"#
            } else {
                r#""},"replayed":false}"#
            };
            s.reserve(prefix.len() + suffix.len());
            s.insert_str(0, prefix);
            s.push_str(suffix);
            return Ok(s);
        }
        Self::encode(Execution {
            result: snapshots::SpaceArchive { archive: s },
            replayed: execution.replayed,
        })
    }
    fn finish(result: Result<Self::Output, CommandError>) -> Self::Output {
        result.unwrap_or_else(|error| {
            serde_json::to_string(&CommandResponse::<Value>::from(Err(error)))
                .expect("JSON error response is serializable")
        })
    }
}

fn value<T: serde::Serialize>(execution: Execution<T>) -> Result<Execution<Value>, CommandError> {
    Ok(Execution {
        result: serde_json::to_value(execution.result).map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })?,
        replayed: execution.replayed,
    })
}

pub fn decode_key(key: &str) -> Result<[u8; 32], CommandError> {
    let denied = || CommandError {
        code: ErrorCode::AccessDenied,
    };
    if key.len() != 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(denied());
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&key[index * 2..index * 2 + 2], 16).map_err(|_| denied())?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod archive_encode_tests {
    use super::{DispatchOutput, ToJson};
    use zedone_core::{replay::Execution, snapshots::SpaceArchive, wire::CommandResponse};

    #[test]
    fn fast_archive_json_encoding_matches_serde_for_fresh_and_replayed() {
        for replayed in [false, true] {
            for hex in ["", "00ff", "deadbeef0123456789abcdef"] {
                let exec = Execution {
                    result: SpaceArchive {
                        archive: hex.into(),
                    },
                    replayed,
                };
                let expected = serde_json::to_string(&CommandResponse::from(Ok(Execution {
                    result: SpaceArchive {
                        archive: hex.into(),
                    },
                    replayed,
                })))
                .unwrap();
                let actual = ToJson::encode_archive(exec).unwrap();
                assert_eq!(actual, expected);
            }
        }
    }

    #[tokio::test]
    async fn with_daily_backups_does_not_enable_github_updates_implicitly() {
        struct NoopSource;
        impl super::updates::UpdateSource for NoopSource {
            fn fetch(
                &self,
                _etag: Option<String>,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = super::updates::FeedResult> + Send + '_>,
            > {
                Box::pin(async {
                    Ok(zedone_storage::updates::UpdateFeed {
                        stable: None,
                        nightly: None,
                        etag: None,
                        unchanged: true,
                    })
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let db = zedone_storage::Storage::open(dir.path().join("service.db"))
            .await
            .unwrap();
        let backups_only = super::Service::new(db.clone()).with_daily_backups();
        assert!(backups_only.background_enabled());
        assert!(!backups_only.updates_enabled());
        let with_updates = backups_only.with_updates(
            super::updates::package_build(),
            std::sync::Arc::new(NoopSource),
        );
        assert!(with_updates.background_enabled());
        assert!(with_updates.updates_enabled());
        with_updates.storage_shutdown().await.unwrap();
    }
}
