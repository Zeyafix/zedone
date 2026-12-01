use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::sync::{Mutex, Notify, watch};
use zedone_core::updates::*;
use zedone_storage::{
    Storage,
    updates::{UpdateBuild, UpdateFeed},
};

mod github;
pub use github::GitHub;
pub type FeedResult = Result<UpdateFeed, (UpdateFailure, u64)>;
pub trait UpdateSource: Send + Sync {
    fn fetch(&self, etag: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>>;
}

pub struct Updates {
    pub build: UpdateBuild,
    wake: Arc<Notify>,
    stop: watch::Sender<bool>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}
impl Updates {
    pub fn start(storage: Storage, build: UpdateBuild, source: Arc<dyn UpdateSource>) -> Self {
        let wake = Arc::new(Notify::new());
        let notify = wake.clone();
        let (stop, mut stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            loop {
                if *stopped.borrow() {
                    break;
                }
                if let Ok(Some(attempt)) = storage.update_tick().await {
                    let fetched = tokio::select! {
                        _ = stopped.changed() => Err((UpdateFailure::Interrupted, 0)),
                        result = tokio::time::timeout(Duration::from_secs(15), source.fetch(attempt.etag.clone())) => result.unwrap_or(Err((UpdateFailure::Network,0))),
                    };
                    let _ = storage.update_finish(attempt, fetched).await;
                }
                if *stopped.borrow() {
                    break;
                }
                tokio::select! {
                    _ = stopped.changed() => break,
                    _ = notify.notified() => (),
                    _ = tokio::time::sleep(Duration::from_secs(30)) => (),
                }
            }
        });
        Self {
            build,
            wake,
            stop,
            task: Mutex::new(Some(task)),
        }
    }
    pub fn notify(&self) {
        self.wake.notify_one();
    }
    pub async fn shutdown(&self) {
        self.stop.send_replace(true);
        if let Some(task) = self.task.lock().await.take() {
            let _ = task.await;
        }
    }
}
impl Drop for Updates {
    fn drop(&mut self) {
        self.stop.send_replace(true);
        if let Some(task) = self.task.get_mut().take() {
            task.abort();
        }
    }
}
pub fn package_build() -> UpdateBuild {
    let version = env!("ZEDONE_PACKAGE_VERSION");
    let channel = env!("ZEDONE_PACKAGE_CHANNEL");
    if version.is_empty() && channel.is_empty() {
        return UpdateBuild::default();
    }
    UpdateBuild {
        version: version.into(),
        channel: channel.into(),
    }
}

#[cfg(test)]
mod tests;
