use std::{
    fs,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, Notify, watch};
use zedone_core::updates::*;
use zedone_storage::{
    Storage,
    updates::{UpdateBuild, UpdateDownloadJob, UpdateFeed, UpdateInstallJob, VerifiedDownload},
};

mod github;
pub mod verify;

pub use github::GitHub;
pub type FeedResult = Result<UpdateFeed, (UpdateFailure, u64)>;
pub type DownloadResult = Result<(u64, [u8; 32]), UpdateFailure>;

pub trait UpdateSource: Send + Sync {
    fn fetch(&self, etag: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>>;
}

pub trait UpdateDownloader: Send + Sync {
    fn fetch_bytes(
        &self,
        url: String,
        max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, UpdateFailure>> + Send + '_>>;

    fn download_to_file(
        &self,
        url: String,
        destination: PathBuf,
        expected_bytes: u64,
        cancel: watch::Receiver<u64>,
        cancel_generation: u64,
        on_progress: Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
    ) -> Pin<Box<dyn Future<Output = DownloadResult> + Send + '_>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedInstall {
    pub job_id: u64,
    pub path: PathBuf,
    pub file: String,
    pub version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub bytes: u64,
    pub sha256: String,
    pub certificate_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Started,
    PermissionRequired,
    Completed,
    Cancelled,
    Failed(UpdateFailure),
}

pub trait UpdateInstaller: Send + Sync {
    fn install(
        &self,
        prepared: PreparedInstall,
    ) -> Pin<Box<dyn Future<Output = InstallOutcome> + Send + '_>>;
}

pub struct UnavailableInstaller;

impl UpdateInstaller for UnavailableInstaller {
    fn install(
        &self,
        _prepared: PreparedInstall,
    ) -> Pin<Box<dyn Future<Output = InstallOutcome> + Send + '_>> {
        Box::pin(async { InstallOutcome::Failed(UpdateFailure::InstallFailed) })
    }
}

pub struct Updates {
    pub build: UpdateBuild,
    storage: Storage,
    staging_dir: Option<PathBuf>,
    wake: Arc<Notify>,
    stop: watch::Sender<bool>,
    cancel_seq: watch::Sender<u64>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

fn safe_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\', '\0', '\r', '\n'])
        && name != "."
        && name != ".."
        && !name.contains("..")
}

fn is_safe_directory(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(windows)]
            let redirected = {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 != 0
            };
            #[cfg(not(windows))]
            let redirected = meta.file_type().is_symlink();
            !redirected && meta.is_dir()
        }
        Err(_) => false,
    }
}

fn ensure_staging_dir(path: &Path) -> Result<(), UpdateFailure> {
    if !path.exists() {
        fs::create_dir_all(path).map_err(|_| UpdateFailure::InstallFailed)?;
    }
    if !is_safe_directory(path) {
        return Err(UpdateFailure::InstallFailed);
    }
    Ok(())
}

fn cleanup_files_in(staging_dir: Option<&Path>, names: &[String]) {
    let Some(dir) = staging_dir else {
        return;
    };
    if !is_safe_directory(dir) {
        return;
    }
    for name in names {
        if safe_filename(name) {
            let path = dir.join(name);
            if verify::is_safe_regular_file(&path) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

fn cleanup_part_files(staging_dir: Option<&Path>) {
    let Some(dir) = staging_dir else {
        return;
    };
    if !is_safe_directory(dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.contains(".part-") && verify::is_safe_regular_file(&entry.path()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

async fn run_download_job(
    storage: &Storage,
    build: &UpdateBuild,
    downloader: &Arc<dyn UpdateDownloader>,
    staging_dir: Option<&Path>,
    job: UpdateDownloadJob,
    stopped: &mut watch::Receiver<bool>,
    cancel_rx: &mut watch::Receiver<u64>,
) -> Result<VerifiedDownload, UpdateFailure> {
    let Some(public_key) = build.update_public_key else {
        return Err(UpdateFailure::VerificationUnavailable);
    };
    let Some(dir) = staging_dir else {
        return Err(UpdateFailure::InstallFailed);
    };
    ensure_staging_dir(dir)?;

    let cancel_threshold = (*cancel_rx.borrow_and_update()).saturating_add(1);
    let manifest_bytes = tokio::select! {
        _ = stopped.changed() => return Err(UpdateFailure::Interrupted),
        _ = cancel_rx.changed() => {
            let _ = cancel_rx.borrow_and_update();
            return Err(UpdateFailure::Cancelled);
        }
        res = tokio::time::timeout(
            Duration::from_secs(30),
            downloader.fetch_bytes(job.manifest_url.clone(), MAX_MANIFEST_BYTES),
        ) => res.map_err(|_| UpdateFailure::Network)??,
    };
    let signature_bytes = tokio::select! {
        _ = stopped.changed() => return Err(UpdateFailure::Interrupted),
        _ = cancel_rx.changed() => {
            let _ = cancel_rx.borrow_and_update();
            return Err(UpdateFailure::Cancelled);
        }
        res = tokio::time::timeout(
            Duration::from_secs(30),
            downloader.fetch_bytes(job.signature_url.clone(), verify::MAX_SIGNATURE_BYTES),
        ) => res.map_err(|_| UpdateFailure::Network)??,
    };

    let expected = verify::ExpectedUpdate {
        installed_version: build.version.clone(),
        release_version: job.version.clone(),
        channel: job.channel,
        target: job.target,
        android_certificate_sha256: build.android_certificate_sha256.clone(),
    };
    let verified =
        verify::verify_manifest(&manifest_bytes, &signature_bytes, &public_key, &expected)?;
    if verified.file != job.package_name || !safe_filename(&verified.file) {
        return Err(UpdateFailure::TargetMismatch);
    }

    if !storage
        .update_download_progress(job.job_id, 0, Some(verified.bytes), false)
        .await
        .unwrap_or(false)
    {
        return Err(UpdateFailure::Cancelled);
    }

    let part_name = format!("{}.part-{}", verified.file, job.job_id);
    let part_path = dir.join(&part_name);
    let _ = fs::remove_file(&part_path);

    let progress_storage = storage.clone();
    let progress_job_id = job.job_id;
    let runtime_handle = tokio::runtime::Handle::current();
    let on_progress: Arc<dyn Fn(u64, Option<u64>) + Send + Sync> = Arc::new(move |dl, total| {
        let s = progress_storage.clone();
        runtime_handle.spawn(async move {
            let _ = s
                .update_download_progress(progress_job_id, dl, total, false)
                .await;
        });
    });

    let download_result = tokio::select! {
        _ = stopped.changed() => Err(UpdateFailure::Interrupted),
        res = tokio::time::timeout(
            Duration::from_secs(600),
            downloader.download_to_file(
                job.package_url.clone(),
                part_path.clone(),
                verified.bytes,
                cancel_rx.clone(),
                cancel_threshold,
                on_progress,
            ),
        ) => res.map_err(|_| UpdateFailure::Network).and_then(|inner| inner),
    };

    let (downloaded_bytes, digest) = match download_result {
        Ok(ok) => ok,
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    };

    if !storage
        .update_download_progress(job.job_id, downloaded_bytes, Some(verified.bytes), true)
        .await
        .unwrap_or(false)
    {
        let _ = fs::remove_file(&part_path);
        return Err(UpdateFailure::Cancelled);
    }

    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(actual_hex, "{b:02x}");
    }
    if downloaded_bytes != verified.bytes || actual_hex != verified.sha256 {
        let _ = fs::remove_file(&part_path);
        return Err(UpdateFailure::ChecksumMismatch);
    }
    if let Err(err) =
        verify::verify_file_sha256_and_size(&part_path, verified.bytes, &verified.sha256)
    {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    let final_path = dir.join(&verified.file);
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    if fs::rename(&part_path, &final_path).is_err() {
        let _ = fs::remove_file(&part_path);
        return Err(UpdateFailure::InstallFailed);
    }
    if let Err(err) =
        verify::verify_file_sha256_and_size(&final_path, verified.bytes, &verified.sha256)
    {
        let _ = fs::remove_file(&final_path);
        return Err(err);
    }

    Ok(VerifiedDownload {
        version: verified.version,
        channel: verified.channel,
        target: verified.target,
        bytes: verified.bytes,
        sha256: verified.sha256,
        certificate_sha256: verified.certificate_sha256,
        staged_file: verified.file,
    })
}

async fn run_install_job(
    build: &UpdateBuild,
    installer: &Arc<dyn UpdateInstaller>,
    staging_dir: Option<&Path>,
    job: UpdateInstallJob,
) -> InstallOutcome {
    let Some(dir) = staging_dir else {
        return InstallOutcome::Failed(UpdateFailure::InstallFailed);
    };
    if !is_safe_directory(dir) || !safe_filename(&job.staged_file) {
        return InstallOutcome::Failed(UpdateFailure::InstallFailed);
    }
    if build.installation_channel() != Some(job.channel) {
        return InstallOutcome::Failed(UpdateFailure::ChannelMismatch);
    }
    if build.target != Some(job.target) {
        return InstallOutcome::Failed(UpdateFailure::TargetMismatch);
    }
    if parse_version(&job.version)
        .zip(parse_version(&build.version))
        .is_none_or(|(cand, cur)| cand <= cur)
    {
        return InstallOutcome::Failed(UpdateFailure::DowngradeRejected);
    }
    let expected_name = job.target.package_filename(job.channel, &job.version);
    if job.staged_file != expected_name {
        return InstallOutcome::Failed(UpdateFailure::TargetMismatch);
    }
    if job.target.is_android() {
        let expected_cert = build.android_certificate_sha256.as_deref();
        if expected_cert.is_none() || job.certificate_sha256.as_deref() != expected_cert {
            return InstallOutcome::Failed(UpdateFailure::CertificateMismatch);
        }
    }
    let staged_path = dir.join(&job.staged_file);
    if let Err(err) = verify::verify_file_sha256_and_size(&staged_path, job.bytes, &job.sha256) {
        let _ = fs::remove_file(&staged_path);
        return InstallOutcome::Failed(err);
    }

    installer
        .install(PreparedInstall {
            job_id: job.job_id,
            path: staged_path,
            file: job.staged_file,
            version: job.version,
            channel: job.channel,
            target: job.target,
            bytes: job.bytes,
            sha256: job.sha256,
            certificate_sha256: job.certificate_sha256,
        })
        .await
}

impl Updates {
    pub fn start(storage: Storage, build: UpdateBuild, source: Arc<dyn UpdateSource>) -> Self {
        Self::start_with_runtime(
            storage,
            build,
            source,
            Arc::new(GitHub),
            Arc::new(UnavailableInstaller),
            None,
        )
    }

    pub fn start_with_runtime(
        storage: Storage,
        build: UpdateBuild,
        source: Arc<dyn UpdateSource>,
        downloader: Arc<dyn UpdateDownloader>,
        installer: Arc<dyn UpdateInstaller>,
        staging_dir: Option<PathBuf>,
    ) -> Self {
        let wake = Arc::new(Notify::new());
        let notify = wake.clone();
        let (stop, mut stopped) = watch::channel(false);
        let (cancel_seq, mut cancel_rx) = watch::channel(0u64);
        let task_storage = storage.clone();
        let task_build = build.clone();
        let task_staging = staging_dir.clone();
        let task = tokio::spawn(async move {
            if let Ok(files) = task_storage
                .update_reconcile_startup(task_build.clone())
                .await
            {
                cleanup_files_in(task_staging.as_deref(), &files);
            }
            cleanup_part_files(task_staging.as_deref());
            loop {
                if *stopped.borrow() {
                    break;
                }
                if let Ok(files) = task_storage.update_take_cleanup().await
                    && !files.is_empty()
                {
                    cleanup_files_in(task_staging.as_deref(), &files);
                }
                if let Ok(Some(attempt)) = task_storage.update_tick().await {
                    let fetched = tokio::select! {
                        _ = stopped.changed() => Err((UpdateFailure::Interrupted, 0)),
                        result = tokio::time::timeout(Duration::from_secs(15), source.fetch(attempt.etag.clone())) => result.unwrap_or(Err((UpdateFailure::Network, 0))),
                    };
                    let _ = task_storage.update_finish(attempt, fetched).await;
                }
                if *stopped.borrow() {
                    break;
                }
                if let Ok(Some(job)) = task_storage.update_download_claim().await {
                    let job_id = job.job_id;
                    let result = run_download_job(
                        &task_storage,
                        &task_build,
                        &downloader,
                        task_staging.as_deref(),
                        job,
                        &mut stopped,
                        &mut cancel_rx,
                    )
                    .await;
                    let staged_to_clean = result.as_ref().ok().map(|v| v.staged_file.clone());
                    let accepted = task_storage
                        .update_download_finish(job_id, result)
                        .await
                        .unwrap_or(false);
                    if !accepted && let Some(file) = staged_to_clean {
                        cleanup_files_in(task_staging.as_deref(), &[file]);
                    }
                    if let Ok(files) = task_storage.update_take_cleanup().await
                        && !files.is_empty()
                    {
                        cleanup_files_in(task_staging.as_deref(), &files);
                    }
                }
                if *stopped.borrow() {
                    break;
                }
                if let Ok(Some(install_job)) = task_storage.update_install_claim().await {
                    let job_id = install_job.job_id;
                    let outcome = run_install_job(
                        &task_build,
                        &installer,
                        task_staging.as_deref(),
                        install_job,
                    )
                    .await;
                    match outcome {
                        InstallOutcome::Started => {}
                        InstallOutcome::PermissionRequired => {
                            let _ = task_storage
                                .update_install_finish(
                                    Some(job_id),
                                    UpdateDownloadStatus::PermissionRequired,
                                    None,
                                )
                                .await;
                        }
                        InstallOutcome::Completed => {
                            let _ = task_storage
                                .update_install_finish(
                                    Some(job_id),
                                    UpdateDownloadStatus::Idle,
                                    None,
                                )
                                .await;
                        }
                        InstallOutcome::Cancelled => {
                            let _ = task_storage
                                .update_install_finish(
                                    Some(job_id),
                                    UpdateDownloadStatus::Ready,
                                    None,
                                )
                                .await;
                        }
                        InstallOutcome::Failed(reason) => {
                            let _ = task_storage
                                .update_install_finish(
                                    Some(job_id),
                                    UpdateDownloadStatus::Failed,
                                    Some(reason),
                                )
                                .await;
                        }
                    }
                    if let Ok(files) = task_storage.update_take_cleanup().await
                        && !files.is_empty()
                    {
                        cleanup_files_in(task_staging.as_deref(), &files);
                    }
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
            storage,
            staging_dir,
            wake,
            stop,
            cancel_seq,
            task: Mutex::new(Some(task)),
        }
    }

    pub fn notify(&self) {
        self.wake.notify_one();
    }

    pub fn cancel_download(&self) {
        self.cancel_seq.send_modify(|v| *v = v.saturating_add(1));
        self.wake.notify_one();
    }

    pub async fn report_install_permission(&self, granted: bool) {
        if granted {
            let _ = self
                .storage
                .update_install_finish(None, UpdateDownloadStatus::Ready, None)
                .await;
        } else {
            let _ = self
                .storage
                .update_install_finish(
                    None,
                    UpdateDownloadStatus::PermissionRequired,
                    Some(UpdateFailure::InstallPermissionDenied),
                )
                .await;
        }
        self.wake.notify_one();
    }

    pub async fn report_install_outcome(&self, job_id: Option<u64>, outcome: InstallOutcome) {
        match outcome {
            InstallOutcome::Started => {}
            InstallOutcome::PermissionRequired => {
                let _ = self
                    .storage
                    .update_install_finish(job_id, UpdateDownloadStatus::PermissionRequired, None)
                    .await;
            }
            InstallOutcome::Completed => {
                let _ = self
                    .storage
                    .update_install_finish(job_id, UpdateDownloadStatus::Idle, None)
                    .await;
            }
            InstallOutcome::Cancelled => {
                let _ = self
                    .storage
                    .update_install_finish(job_id, UpdateDownloadStatus::Ready, None)
                    .await;
            }
            InstallOutcome::Failed(reason) => {
                let _ = self
                    .storage
                    .update_install_finish(job_id, UpdateDownloadStatus::Failed, Some(reason))
                    .await;
            }
        }
        if let Ok(files) = self.storage.update_take_cleanup().await
            && !files.is_empty()
        {
            cleanup_files_in(self.staging_dir.as_deref(), &files);
        }
        self.wake.notify_one();
    }

    pub async fn shutdown(&self) {
        self.stop.send_replace(true);
        self.cancel_seq.send_modify(|v| *v = v.saturating_add(1));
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
    let pubkey = env!("ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY");
    let android_cert = env!("ZEDONE_PACKAGE_ANDROID_CERTIFICATE_SHA256");
    let update_public_key = verify::decode_hex_fixed::<32>(pubkey);
    let android_certificate_sha256 = verify::decode_hex_fixed::<32>(android_cert)
        .map(|_| android_cert.trim().to_ascii_lowercase());
    if version.is_empty() && channel.is_empty() {
        return UpdateBuild {
            update_public_key,
            android_certificate_sha256,
            ..UpdateBuild::default()
        };
    }
    UpdateBuild {
        version: version.into(),
        channel: channel.into(),
        target: UpdateTarget::current_platform(),
        update_public_key,
        android_certificate_sha256,
    }
}

#[cfg(test)]
mod tests;
