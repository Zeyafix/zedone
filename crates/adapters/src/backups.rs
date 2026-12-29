use std::sync::atomic::{AtomicBool, Ordering};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, Notify},
    task::JoinHandle,
};
use zedone_storage::Storage;
pub(crate) struct Worker {
    wake: Arc<Notify>,
    task: Mutex<Option<JoinHandle<()>>>,
    stopping: Arc<AtomicBool>,
}
impl Worker {
    pub(crate) fn new(storage: Storage, startup_delay: Duration) -> Self {
        let wake = Arc::new(Notify::new());
        let notify = wake.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let stopped = stopping.clone();
        let task = tokio::spawn(async move {
            tokio::select! {
                _ = notify.notified() => (),
                _ = tokio::time::sleep(startup_delay) => (),
            }
            if stopped.load(Ordering::Acquire) {
                return;
            }
            let _ = storage.cleanup_backup_location().await;
            let _ = storage.initialize_daily_backups().await;
            let _ = storage.cleanup_daily_backups().await;
            let mut changed = true;
            let mut failed = true;
            let mut last_day = None;
            let mut cleanup = std::time::Instant::now();
            while !stopped.load(Ordering::Acquire) {
                if cleanup.elapsed() >= Duration::from_secs(300) {
                    let _ = storage.cleanup_backup_location().await;
                    let _ = storage.retry_daily_cleanup().await;
                    cleanup = std::time::Instant::now();
                }
                let day = zedone_storage::daily_backup::local_day().ok();
                let calendar = day != last_day;
                if changed || calendar || failed {
                    failed = storage
                        .daily_tick(changed || calendar)
                        .await
                        .unwrap_or(true);
                }
                last_day = day;
                tokio::select! {
                    _=notify.notified()=>changed=true,
                    _=tokio::time::sleep(Duration::from_secs(1))=>changed=false,
                }
            }
        });
        Self {
            wake,
            task: Mutex::new(Some(task)),
            stopping,
        }
    }
    pub(crate) async fn shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        self.wake.notify_one();
        let mut task = self.task.lock().await;
        if let Some(task) = task.take() {
            let _ = task.await;
        }
    }
    pub(crate) fn notify(&self) {
        self.wake.notify_one();
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(task) = self.task.get_mut().take() {
            task.abort();
        }
    }
}
