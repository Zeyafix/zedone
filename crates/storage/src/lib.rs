pub mod access;
pub mod access_session;
pub(crate) mod archive_stage;
pub mod backup_catalog;
pub mod backup_io;
mod card_history;
mod cards;
mod cleanup;
pub mod client_state;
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
mod impact_counters;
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
    Checkpoint,
    Stop(oneshot::Sender<()>),
}

struct Signal {
    pending: std::sync::Mutex<bool>,
    ready: std::sync::Condvar,
}

impl Signal {
    fn new() -> Self {
        Self {
            pending: std::sync::Mutex::new(false),
            ready: std::sync::Condvar::new(),
        }
    }

    fn notify(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = true;
            self.ready.notify_one();
        }
    }

    fn wait(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            while !*pending {
                pending = match self.ready.wait(pending) {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
            *pending = false;
        }
    }
}

struct DropSignal(std::sync::Arc<Signal>);

impl Drop for DropSignal {
    fn drop(&mut self) {
        self.0.notify();
    }
}

struct WorkerChannels {
    foreground: mpsc::Sender<Message>,
    background: mpsc::Sender<Message>,
    signal: DropSignal,
}

#[derive(Clone)]
pub(crate) struct WorkerSender(std::sync::Arc<WorkerChannels>);

impl WorkerSender {
    async fn send_foreground(&self, message: Message) -> StorageResult<()> {
        self.0
            .foreground
            .send(message)
            .await
            .map_err(|_| StorageError::Unavailable)?;
        self.0.signal.0.notify();
        Ok(())
    }

    pub(crate) async fn send_background(&self, message: Message) -> StorageResult<()> {
        self.0
            .background
            .send(message)
            .await
            .map_err(|_| StorageError::Unavailable)?;
        self.0.signal.0.notify();
        Ok(())
    }

    pub(crate) fn try_send_background(&self, message: Message) {
        if self.0.background.try_send(message).is_ok() {
            self.0.signal.0.notify();
        }
    }

    #[cfg(test)]
    pub(crate) async fn send(&self, message: Message) -> StorageResult<()> {
        self.send_foreground(message).await
    }

    #[cfg(test)]
    pub(crate) fn is_closed(&self) -> bool {
        self.0.foreground.is_closed()
    }
}

#[derive(Clone)]
pub struct Storage {
    sender: WorkerSender,
    registry: schema::Registry,
    clock_anchor: std::sync::Arc<std::sync::Mutex<Option<(std::time::Instant, i64)>>>,
    path: std::sync::Arc<PathBuf>,
    backup_transfer_lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

struct Opening {
    sender: WorkerSender,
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
        let (fg_tx, mut fg_rx) = mpsc::channel(32);
        let (bg_tx, mut bg_rx) = mpsc::channel(16);
        let signal = std::sync::Arc::new(Signal::new());
        let worker_signal = signal.clone();
        let sender = WorkerSender(std::sync::Arc::new(WorkerChannels {
            foreground: fg_tx,
            background: bg_tx,
            signal: DropSignal(signal),
        }));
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
                let mut bg_checkpoint: Option<thread::JoinHandle<()>> = None;
                let mut stopped = Vec::new();
                let mut fg_closed = false;
                let mut bg_closed = false;
                loop {
                    let message = match fg_rx.try_recv() {
                        Ok(msg) => Some(msg),
                        Err(mpsc::error::TryRecvError::Empty) => match bg_rx.try_recv() {
                            Ok(msg) => Some(msg),
                            Err(mpsc::error::TryRecvError::Empty) => None,
                            Err(mpsc::error::TryRecvError::Disconnected) => {
                                bg_closed = true;
                                None
                            }
                        },
                        Err(mpsc::error::TryRecvError::Disconnected) => {
                            fg_closed = true;
                            match bg_rx.try_recv() {
                                Ok(msg) => Some(msg),
                                Err(mpsc::error::TryRecvError::Empty) => None,
                                Err(mpsc::error::TryRecvError::Disconnected) => {
                                    bg_closed = true;
                                    None
                                }
                            }
                        }
                    };
                    let Some(message) = message else {
                        if fg_closed && bg_closed {
                            break;
                        }
                        worker_signal.wait();
                        continue;
                    };
                    match message {
                        Message::Run(job) => job(&mut connection, &mut cache),
                        Message::Checkpoint => {
                            if bg_checkpoint.as_ref().is_some_and(|h| h.is_finished())
                                && let Some(handle) = bg_checkpoint.take()
                            {
                                let _ = handle.join();
                            }
                            if bg_checkpoint.is_none()
                                && let Some(raw_path) = connection.path()
                                && !raw_path.is_empty()
                            {
                                let db_path = PathBuf::from(raw_path);
                                bg_checkpoint = thread::Builder::new()
                                    .name("zedone-wal-checkpoint".into())
                                    .spawn(move || {
                                        if let Ok(conn) = Connection::open_with_flags(
                                            &db_path,
                                            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                                                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
                                        ) {
                                            let _ = conn.busy_timeout(std::time::Duration::ZERO);
                                            let _ = conn.query_row(
                                                "PRAGMA wal_checkpoint(PASSIVE)",
                                                [],
                                                |_| Ok(()),
                                            );
                                        }
                                    })
                                    .ok();
                            }
                        }
                        Message::Stop(reply) => {
                            fg_rx.close();
                            bg_rx.close();
                            stopped.push(reply);
                        }
                    }
                }
                if let Some(handle) = bg_checkpoint.take() {
                    let _ = handle.join();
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

    async fn run_cached_priority<R: Send + 'static>(
        &self,
        background: bool,
        work: impl FnOnce(&mut Connection, &mut document::DocumentCache) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        let (reply, response) = oneshot::channel();
        let message = Message::Run(Box::new(move |connection, cache| {
            let result =
                match std::panic::catch_unwind(AssertUnwindSafe(|| work(connection, cache))) {
                    Ok(result) => result,
                    Err(_) => {
                        cache.clear();
                        Err(StorageError::OutcomeUnknown)
                    }
                };
            let _ = reply.send(result);
        }));
        if background {
            self.sender.send_background(message).await?;
        } else {
            self.sender.send_foreground(message).await?;
        }
        response.await.map_err(|_| StorageError::OutcomeUnknown)?
    }

    async fn run_cached<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection, &mut document::DocumentCache) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        self.run_cached_priority(false, work).await
    }

    async fn run_cached_background<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection, &mut document::DocumentCache) -> StorageResult<R>
        + Send
        + 'static,
    ) -> StorageResult<R> {
        self.run_cached_priority(true, work).await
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

    pub(crate) async fn background_read<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut ReadContext<'_>) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        let registry = self.registry;
        self.run_cached_background(move |connection, cache| {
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
        let sender = self.sender.clone();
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
            let defer_checkpoint = flushed.defer_wal_checkpoint;
            let cleanup_uploads = flushed.cleanup_uploads;
            let restore_ckpt = begin_deferred_checkpoint(&tx, defer_checkpoint);
            let committed = tx.commit();
            if committed.is_err() {
                finish_deferred_checkpoint(connection, restore_ckpt);
                cache.clear();
                return Err(StorageError::OutcomeUnknown);
            }
            cache.commit_flushed(connection, flushed, gen_before, gen_after);
            if cleanup_uploads {
                let _ = archive_stage::cleanup_consumed(connection);
            }
            finish_deferred_checkpoint(connection, restore_ckpt);
            if defer_checkpoint {
                sender.try_send_background(Message::Checkpoint);
            }
            checkpoint(Stage::AfterCommit).map_err(|_| StorageError::OutcomeUnknown)?;
            Ok(result)
        })
        .await
    }

    pub async fn transact<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        self.transact_checked_with_priority(false, work, |_| Ok(()))
            .await
    }

    pub(crate) async fn background_transact<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
    ) -> StorageResult<R> {
        self.transact_checked_with_priority(true, work, |_| Ok(()))
            .await
    }

    #[cfg(test)]
    async fn transact_checked<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
        checkpoint: impl Fn(Stage) -> StorageResult<()> + Send + 'static,
    ) -> StorageResult<R> {
        self.transact_checked_with_priority(false, work, checkpoint)
            .await
    }

    async fn transact_checked_with_priority<R: Send + 'static>(
        &self,
        background: bool,
        work: impl FnOnce(&mut WriteContext<'_>) -> StorageResult<R> + Send + 'static,
        checkpoint: impl Fn(Stage) -> StorageResult<()> + Send + 'static,
    ) -> StorageResult<R> {
        let registry = self.registry;
        let sender = self.sender.clone();
        self.run_cached_priority(background, move |connection, cache| {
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
            let defer_checkpoint = flushed.defer_wal_checkpoint;
            let cleanup_uploads = flushed.cleanup_uploads;
            let restore_ckpt = begin_deferred_checkpoint(&tx, defer_checkpoint);
            let committed = tx.commit();
            if committed.is_err() {
                finish_deferred_checkpoint(connection, restore_ckpt);
                cache.clear();
                return Err(StorageError::OutcomeUnknown);
            }
            cache.commit_flushed(connection, flushed, gen_before, gen_after);
            if cleanup_uploads {
                let _ = archive_stage::cleanup_consumed(connection);
            }
            finish_deferred_checkpoint(connection, restore_ckpt);
            if defer_checkpoint {
                sender.try_send_background(Message::Checkpoint);
            }
            checkpoint(Stage::AfterCommit).map_err(|_| StorageError::OutcomeUnknown)?;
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
        self.sender.send_foreground(Message::Stop(reply)).await?;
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

pub(crate) fn begin_deferred_checkpoint(
    tx: &rusqlite::Transaction<'_>,
    defer: bool,
) -> Option<i64> {
    if !defer {
        return None;
    }
    let original: i64 = tx
        .pragma_query_value(None, "wal_autocheckpoint", |r| r.get(0))
        .unwrap_or(1000);
    if tx.pragma_update(None, "wal_autocheckpoint", 0).is_ok() {
        Some(original)
    } else {
        None
    }
}

pub(crate) fn finish_deferred_checkpoint(connection: &Connection, restore: Option<i64>) {
    if let Some(original) = restore {
        let _ = connection.pragma_update(None, "wal_autocheckpoint", original);
    }
}
