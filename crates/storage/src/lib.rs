pub mod access;
pub mod access_session;
pub(crate) mod archive_stage;
pub mod backup_catalog;
pub mod backup_io;
mod card_history;
mod cards;
mod cleanup;
mod clock;
mod columns;
pub mod daily_backup;
mod document;
pub mod emergency;
mod initial_access;
pub mod installation_cleanup;
mod invitations;
pub mod migration_backup;
mod ordering;
mod ownership;
mod pairing;
pub mod problem_state;
mod recovery;
mod recovery_flags;
pub mod restore_backup;
mod schema;
pub mod snapshot;
mod space_index;
mod spaces;
pub mod startup;
pub mod sync_control;
pub mod sync_engine;
mod tags;
pub mod updates;
mod version;

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod tests;

use std::{fmt, panic::AssertUnwindSafe, path::PathBuf, thread};

use rusqlite::{Connection, TransactionBehavior};
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use zedone_core::error::{CommandError, ErrorCode};

pub use document::{ReadContext, RecordedResult, WriteContext};
pub use version::state_version;

pub type StorageResult<T> = Result<T, StorageError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    Unavailable,
    OutcomeUnknown,
    UnsupportedSchema,
    InvalidDatabase,
    RetryRequired,
    AlreadyRecorded,
    Rejected(CommandError),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for StorageError {}
impl From<rusqlite::Error> for StorageError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}
impl From<automerge::AutomergeError> for StorageError {
    fn from(_: automerge::AutomergeError) -> Self {
        Self::Unavailable
    }
}
impl From<CommandError> for StorageError {
    fn from(value: CommandError) -> Self {
        Self::Rejected(value)
    }
}
impl From<StorageError> for CommandError {
    fn from(value: StorageError) -> Self {
        match value {
            StorageError::Rejected(error) => error,
            StorageError::OutcomeUnknown => Self {
                code: ErrorCode::OutcomeUnknown,
            },
            _ => Self {
                code: ErrorCode::Unavailable,
            },
        }
    }
}

type Job = Box<dyn FnOnce(&mut Connection, &mut document::DocumentCache) + Send>;
enum Message {
    Run(Job),
    Stop(oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct Storage {
    sender: mpsc::Sender<Message>,
    registry: schema::Registry,
    clock_anchor: std::sync::Arc<std::sync::Mutex<Option<(std::time::Instant, i64)>>>,
}

struct Opening {
    sender: mpsc::Sender<Message>,
    ready: oneshot::Receiver<StorageResult<()>>,
}

impl Storage {
    pub async fn open(path: impl Into<PathBuf>) -> StorageResult<Self> {
        startup::Startup::new(path).automatic(None).await
    }

    pub async fn open_with_backup_default(
        path: impl Into<PathBuf>,
        backup_default: Option<PathBuf>,
    ) -> StorageResult<Self> {
        let storage = Self::open(path).await?;
        if let Some(root) = backup_default
            && let Err(error) = storage.configure_backup_default(root).await
        {
            let _ = storage.shutdown().await;
            return Err(error);
        }
        Ok(storage)
    }

    fn begin_open(
        path: PathBuf,
        options: Option<startup::MigrationOptions>,
        registry: schema::Registry,
    ) -> StorageResult<Opening> {
        let (sender, mut receiver) = mpsc::channel(32);
        let (ready, opened) = oneshot::channel();
        thread::Builder::new()
            .name("zedone-storage".into())
            .spawn(move || {
                let ownership = match ownership::Ownership::shared(&path) {
                    Ok(value) => value,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let initialized: StorageResult<Connection> = (|| {
                    emergency::admit(&path)?;
                    schema::preflight_with(&path, registry)?;
                    let mut connection = Connection::open(path)?;
                    emergency::validate_epoch(
                        std::path::Path::new(connection.path().ok_or(StorageError::Unavailable)?),
                        &connection,
                    )?;
                    startup::initialize(&mut connection, options.as_ref(), registry, |_| Ok(()))?;
                    emergency::complete_admission(std::path::Path::new(
                        connection.path().ok_or(StorageError::Unavailable)?,
                    ))?;
                    document::install_cache_triggers(&connection)?;
                    let _ = archive_stage::cleanup_on_startup(&connection);
                    Ok(connection)
                })();
                let mut connection = match initialized {
                    Ok(c) => c,
                    Err(error) => {
                        drop(ownership);
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                let mut cache = document::DocumentCache::new();
                let mut stopped = Vec::new();
                while let Some(message) = receiver.blocking_recv() {
                    match message {
                        Message::Run(job) => job(&mut connection, &mut cache),
                        Message::Stop(reply) => {
                            receiver.close();
                            stopped.push(reply);
                        }
                    }
                }
                drop(cache);
                drop(connection);
                drop(ownership);
                for reply in stopped {
                    let _ = reply.send(());
                }
            })
            .map_err(|_| StorageError::Unavailable)?;
        Ok(Opening {
            sender,
            ready: opened,
        })
    }

    async fn run_cached<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection, &mut document::DocumentCache) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        let (reply, response) = oneshot::channel();
        self.sender
            .send(Message::Run(Box::new(move |connection, cache| {
                let result =
                    match std::panic::catch_unwind(AssertUnwindSafe(|| work(connection, cache))) {
                        Ok(result) => result,
                        Err(_) => {
                            cache.clear();
                            Err(StorageError::OutcomeUnknown)
                        }
                    };
                let _ = reply.send(result);
            })))
            .await
            .map_err(|_| StorageError::Unavailable)?;
        response.await.map_err(|_| StorageError::OutcomeUnknown)?
    }

    #[cfg(test)]
    pub(crate) async fn set_slim_threshold(&self, bytes: usize) -> StorageResult<()> {
        self.run_cached(move |_, cache| {
            cache.clear();
            cache.set_slim_threshold(bytes);
            Ok(())
        })
        .await
    }

    async fn run<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        self.run_cached(move |connection, _| work(connection)).await
    }

    pub async fn read<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut ReadContext<'_>) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        let registry = self.registry;
        self.run_cached(move |connection, cache| {
            let tx = connection.transaction()?;
            registry.check_version(&tx)?;
            cache.begin_tx(&tx)?;
            let result = work(&mut ReadContext::new(&tx, Some(cache)))?;
            tx.commit()?;
            Ok(result)
        })
        .await
    }

    pub async fn write<R: Serialize + Send + 'static>(
        &self,
        key: Vec<u8>,
        request: Vec<u8>,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        self.write_checked(key, request, work, |_| Ok(())).await
    }

    async fn write_checked<R: Serialize + Send + 'static>(
        &self,
        key: Vec<u8>,
        request: Vec<u8>,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
        checkpoint: impl Fn(Stage) -> StorageResult<()> + Send + 'static,
    ) -> StorageResult<R> {
        let registry = self.registry;
        self.run_cached(move |connection, cache| {
            if key.is_empty() {
                return Err(StorageError::Unavailable);
            }
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            registry.check_version(&tx)?;
            let gen_before = cache.begin_tx(&tx)?;
            let mut context = WriteContext::new(&tx, Some(cache));
            if context.read().recorded(&key)?.is_some() {
                return Err(StorageError::AlreadyRecorded);
            }
            let result = work(&mut context)?;
            checkpoint(Stage::AfterWork)?;
            let flushed = context.flush()?;
            checkpoint(Stage::AfterChanges)?;
            let bytes = serde_json::to_vec(&result).map_err(|_| StorageError::Unavailable)?;
            let encoded_request = document::encode_recorded_blob(&request)?;
            let encoded_result = document::encode_recorded_blob(&bytes)?;
            tx.execute(
                "INSERT INTO command_results(key, request, result) VALUES (?1, ?2, ?3)",
                (&key, &encoded_request, &encoded_result),
            )?;
            checkpoint(Stage::AfterResult)?;
            checkpoint(Stage::BeforeCommit)?;
            let gen_after = document::doc_gen(&tx)?;
            if tx.commit().is_err() {
                cache.clear();
                return Err(StorageError::OutcomeUnknown);
            }
            let cleanup_uploads = flushed.cleanup_uploads;
            cache.commit_flushed(connection, flushed, gen_before, gen_after);
            checkpoint(Stage::AfterCommit).map_err(|_| StorageError::OutcomeUnknown)?;
            if cleanup_uploads {
                let _ = archive_stage::cleanup_consumed(connection);
            }
            Ok(result)
        })
        .await
    }

    pub async fn transact<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        self.transact_checked(work, |_| Ok(())).await
    }

    async fn transact_checked<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
        checkpoint: impl Fn(Stage) -> StorageResult<()> + Send + 'static,
    ) -> StorageResult<R> {
        let registry = self.registry;
        self.run_cached(move |connection, cache| {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            registry.check_version(&tx)?;
            let gen_before = cache.begin_tx(&tx)?;
            let mut context = WriteContext::new(&tx, Some(cache));
            let result = work(&mut context)?;
            checkpoint(Stage::AfterWork)?;
            let flushed = context.flush()?;
            checkpoint(Stage::AfterChanges)?;
            checkpoint(Stage::AfterResult)?;
            checkpoint(Stage::BeforeCommit)?;
            let gen_after = document::doc_gen(&tx)?;
            if tx.commit().is_err() {
                cache.clear();
                return Err(StorageError::OutcomeUnknown);
            }
            let cleanup_uploads = flushed.cleanup_uploads;
            cache.commit_flushed(connection, flushed, gen_before, gen_after);
            checkpoint(Stage::AfterCommit).map_err(|_| StorageError::OutcomeUnknown)?;
            if cleanup_uploads {
                let _ = archive_stage::cleanup_consumed(connection);
            }
            Ok(result)
        })
        .await
    }

    pub async fn cleanup_consumed_uploads(&self) -> StorageResult<()> {
        self.transact(|ctx| archive_stage::cleanup_consumed(ctx.connection()))
            .await
    }

    pub async fn cleanup_incomplete_uploads(&self) -> StorageResult<()> {
        self.transact(|ctx| archive_stage::cleanup_incomplete(ctx.connection()))
            .await
    }

    pub async fn shutdown(self) -> StorageResult<()> {
        let (reply, response) = oneshot::channel();
        self.sender
            .send(Message::Stop(reply))
            .await
            .map_err(|_| StorageError::Unavailable)?;
        response.await.map_err(|_| StorageError::Unavailable)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    AfterWork,
    AfterChanges,
    AfterResult,
    BeforeCommit,
    AfterCommit,
}
