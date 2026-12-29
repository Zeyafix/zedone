use crate::{
    Storage, StorageError, StorageResult, WriteContext,
    internal_state::{self, UPDATE_CHECKS as KEY},
};
use serde::{Deserialize, Serialize};
use zedone_core::{
    access::{Clock, Credential, RequiredAccess, with_authorized},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, StateVersion, require_current},
    updates::*,
    wire::CommandRequest,
};

const MAX_STATE_BYTES: usize = 16384;
const CLAIM_TIMEOUT_MS: u64 = 30_000;
const DOWNLOAD_STALE_MS: u64 = 120_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DownloadRecord {
    job_id: u64,
    status: UpdateDownloadStatus,
    version: Option<String>,
    channel: Option<UpdateChannel>,
    target: Option<UpdateTarget>,
    manifest_url: Option<String>,
    signature_url: Option<String>,
    package_url: Option<String>,
    package_name: Option<String>,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    sha256: Option<String>,
    certificate_sha256: Option<String>,
    staged_file: Option<String>,
    claimed_at: Option<u64>,
    install_requested: bool,
    failure: Option<UpdateFailure>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    revision: u64,
    disabled: bool,
    channel: UpdateChannel,
    attempt: Option<u64>,
    success: Option<u64>,
    running: Option<u64>,
    claimed_at: Option<u64>,
    failure: Option<UpdateFailure>,
    stable: Option<UpdateRelease>,
    nightly: Option<UpdateRelease>,
    etag: Option<String>,
    retry_after: u64,
    #[serde(default)]
    next_job_id: u64,
    #[serde(default)]
    download: DownloadRecord,
    #[serde(default)]
    cleanup_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct UpdateBuild {
    pub version: String,
    pub channel: String,
    pub target: Option<UpdateTarget>,
    pub update_public_key: Option<[u8; 32]>,
    pub android_certificate_sha256: Option<String>,
}

impl UpdateBuild {
    pub fn installation_channel(&self) -> Option<UpdateChannel> {
        UpdateChannel::parse(&self.channel)
    }

    pub fn verification_configured(&self) -> bool {
        let Some(target) = self.target else {
            return false;
        };
        if self.update_public_key.is_none() {
            return false;
        }
        if target.is_android() {
            self.android_certificate_sha256
                .as_deref()
                .is_some_and(is_sha256_hex)
        } else {
            true
        }
    }
}

impl Default for UpdateBuild {
    fn default() -> Self {
        Self {
            version: "0.0.0.0".into(),
            channel: "development".into(),
            target: UpdateTarget::current_platform(),
            update_public_key: None,
            android_certificate_sha256: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UpdateAttempt {
    pub started_ms: u64,
    pub etag: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpdateFeed {
    pub stable: Option<UpdateRelease>,
    pub nightly: Option<UpdateRelease>,
    pub etag: Option<String>,
    pub unchanged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateDownloadJob {
    pub job_id: u64,
    pub version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub manifest_url: String,
    pub signature_url: String,
    pub package_url: String,
    pub package_name: String,
    pub expected_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedDownload {
    pub version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub bytes: u64,
    pub sha256: String,
    pub certificate_sha256: Option<String>,
    pub staged_file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInstallJob {
    pub job_id: u64,
    pub version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub bytes: u64,
    pub sha256: String,
    pub certificate_sha256: Option<String>,
    pub staged_file: String,
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn unavailable() -> StorageError {
    StorageError::Unavailable
}

fn now(clock: &impl Clock) -> StorageResult<u64> {
    Ok(crate::clock::millis(clock.now()?)? as u64)
}
fn load(ctx: &WriteContext<'_>) -> StorageResult<State> {
    Ok(internal_state::load_json(ctx.connection(), KEY, KEY, MAX_STATE_BYTES)?.unwrap_or_default())
}
fn save(ctx: &WriteContext<'_>, s: &State) -> StorageResult<()> {
    internal_state::save_json(ctx.connection(), KEY, KEY, s, MAX_STATE_BYTES)
}
fn version(s: &State) -> StateVersion {
    crate::state_version(&"updates.config.v1", &s.revision).expect("fixed integer serialization")
}

fn enqueue_cleanup(s: &mut State, file: Option<String>) {
    if let Some(name) = file
        && !name.is_empty()
        && !s.cleanup_files.contains(&name)
    {
        if s.cleanup_files.len() >= 16 {
            s.cleanup_files.remove(0);
        }
        s.cleanup_files.push(name);
    }
}

fn clear_download(s: &mut State) {
    let staged = s.download.staged_file.take();
    enqueue_cleanup(s, staged);
    s.download = DownloadRecord::default();
}

fn selected_release(s: &State, build: &UpdateBuild) -> Option<UpdateRelease> {
    let current = parse_version(&build.version).unwrap_or([u16::MAX; 4]);
    s.stable
        .iter()
        .chain(
            s.nightly
                .iter()
                .filter(|_| s.channel == UpdateChannel::Nightly),
        )
        .filter(|r| parse_version(&r.version).is_some_and(|v| v > current))
        .max_by_key(|r| {
            (
                parse_version(&r.version),
                r.channel == UpdateChannel::Stable,
            )
        })
        .cloned()
}

fn release_downloadable(release: &UpdateRelease, build: &UpdateBuild) -> Result<(), UpdateFailure> {
    let Some(target) = build.target else {
        return Err(UpdateFailure::TargetMismatch);
    };
    let Some(installed_channel) = build.installation_channel() else {
        return Err(UpdateFailure::ChannelMismatch);
    };
    if release.channel != installed_channel {
        return Err(UpdateFailure::ChannelMismatch);
    }
    let Some(current) = parse_version(&build.version) else {
        return Err(UpdateFailure::DowngradeRejected);
    };
    let Some(candidate) = parse_version(&release.version) else {
        return Err(UpdateFailure::InvalidFeed);
    };
    if candidate <= current {
        return Err(UpdateFailure::DowngradeRejected);
    }
    if !build.verification_configured() {
        return Err(UpdateFailure::VerificationUnavailable);
    }
    let expected_name = target.package_filename(release.channel, &release.version);
    if release.manifest_url.is_none()
        || release.signature_url.is_none()
        || release.package_url.is_none()
        || release.package_name.as_deref() != Some(expected_name.as_str())
    {
        return Err(UpdateFailure::VerificationUnavailable);
    }
    Ok(())
}

fn download_view(d: &DownloadRecord) -> UpdateDownload {
    UpdateDownload {
        status: d.status,
        version: d.version.clone(),
        channel: d.channel,
        target: d.target,
        downloaded_bytes: d.downloaded_bytes,
        total_bytes: d.total_bytes,
        sha256: d.sha256.clone(),
        failure: d.failure.clone(),
    }
}

fn view(s: &State, build: &UpdateBuild) -> UpdateView {
    let release = selected_release(s, build);
    let can_download = release
        .as_ref()
        .is_some_and(|r| release_downloadable(r, build).is_ok());
    let status = if s.running.is_some() {
        UpdateStatus::Checking
    } else if s.failure.is_some() {
        UpdateStatus::Failed
    } else if s.success.is_none() {
        UpdateStatus::Never
    } else if release.is_some() {
        UpdateStatus::Available
    } else {
        UpdateStatus::Current
    };
    UpdateView {
        version: version(s),
        automatic: !s.disabled,
        channel: s.channel,
        installed_version: build.version.clone(),
        installation_channel: build.channel.clone(),
        target: build.target,
        status,
        failure: s.failure.clone(),
        last_attempt_ms: s.attempt,
        last_success_ms: s.success,
        next_automatic_ms: (!s.disabled).then_some(
            s.attempt
                .map_or(0, |t| t.saturating_add(DAY_MS))
                .max(s.retry_after),
        ),
        manual_after_ms: s
            .attempt
            .map_or(0, |t| t.saturating_add(MANUAL_DELAY_MS))
            .max(s.retry_after),
        release,
        can_download,
        download: download_view(&s.download),
    }
}
fn admit(s: &mut State, time: u64, manual: bool) -> bool {
    if s.running.is_some() || time < s.retry_after || !manual && s.disabled {
        return false;
    }
    if s.attempt
        .is_some_and(|t| time < t.saturating_add(if manual { MANUAL_DELAY_MS } else { DAY_MS }))
    {
        return false;
    }
    s.attempt = Some(time);
    s.running = Some(time);
    s.claimed_at = None;
    s.failure = None;
    true
}

fn execute_update_command(
    ctx: &mut WriteContext<'_>,
    clock: &impl Clock,
    secret: &[u8],
    request: CommandRequest<UpdateCommand>,
    build: &UpdateBuild,
) -> StorageResult<Execution<UpdateView>> {
    if matches!(request.parameters, UpdateCommand::Inspect {}) {
        return Ok(with_authorized(
            ctx,
            &Credential(secret),
            &[RequiredAccess::ManageAccess],
            clock,
            |ctx, _| {
                Ok(Execution {
                    result: view(&load(ctx)?, build),
                    replayed: false,
                })
            },
        )?);
    }
    Ok(replay::execute(
        ctx,
        &Credential(secret),
        clock,
        &[RequiredAccess::ManageAccess],
        request.id,
        &request.parameters,
        |ctx| {
            let mut s = load(ctx)?;
            match request.parameters {
                UpdateCommand::Configure {
                    automatic,
                    channel,
                    expected,
                } => {
                    require_current(expected, version(&s))?;
                    if matches!(
                        s.download.status,
                        UpdateDownloadStatus::Downloading
                            | UpdateDownloadStatus::Verifying
                            | UpdateDownloadStatus::Installing
                    ) {
                        return Err(CommandError {
                            code: ErrorCode::Conflict,
                        });
                    }
                    s.revision = s.revision.checked_add(1).ok_or_else(unavailable)?;
                    s.disabled = !automatic;
                    if s.channel != channel {
                        s.channel = channel;
                        if s.download.channel.is_some_and(|c| c != channel) {
                            clear_download(&mut s);
                        }
                    }
                }
                UpdateCommand::Check {} => {
                    admit(&mut s, now(clock)?, true);
                }
                UpdateCommand::Download { expected } => {
                    require_current(expected, version(&s))?;
                    if matches!(
                        s.download.status,
                        UpdateDownloadStatus::Downloading
                            | UpdateDownloadStatus::Verifying
                            | UpdateDownloadStatus::Installing
                    ) {
                        return Err(CommandError {
                            code: ErrorCode::Conflict,
                        });
                    }
                    let Some(release) = selected_release(&s, build) else {
                        return Err(CommandError {
                            code: ErrorCode::InvalidRequest,
                        });
                    };
                    s.revision = s.revision.checked_add(1).ok_or_else(unavailable)?;
                    clear_download(&mut s);
                    match release_downloadable(&release, build) {
                        Ok(()) => {
                            s.next_job_id = s.next_job_id.checked_add(1).ok_or_else(unavailable)?;
                            s.download = DownloadRecord {
                                job_id: s.next_job_id,
                                status: UpdateDownloadStatus::Downloading,
                                version: Some(release.version),
                                channel: Some(release.channel),
                                target: build.target,
                                manifest_url: release.manifest_url,
                                signature_url: release.signature_url,
                                package_url: release.package_url,
                                package_name: release.package_name,
                                downloaded_bytes: 0,
                                total_bytes: release.package_bytes,
                                sha256: None,
                                certificate_sha256: None,
                                staged_file: None,
                                claimed_at: None,
                                install_requested: false,
                                failure: None,
                            };
                        }
                        Err(reason) => {
                            s.download = DownloadRecord {
                                job_id: s.next_job_id,
                                status: UpdateDownloadStatus::Failed,
                                version: Some(release.version),
                                channel: Some(release.channel),
                                target: build.target,
                                failure: Some(reason),
                                ..DownloadRecord::default()
                            };
                        }
                    }
                }
                UpdateCommand::CancelDownload { expected } => {
                    require_current(expected, version(&s))?;
                    s.revision = s.revision.checked_add(1).ok_or_else(unavailable)?;
                    s.next_job_id = s.next_job_id.checked_add(1).ok_or_else(unavailable)?;
                    clear_download(&mut s);
                }
                UpdateCommand::Install { expected } => {
                    require_current(expected, version(&s))?;
                    if !matches!(
                        s.download.status,
                        UpdateDownloadStatus::Ready | UpdateDownloadStatus::PermissionRequired
                    ) {
                        return Err(CommandError {
                            code: ErrorCode::Conflict,
                        });
                    }
                    let valid_channel = s.download.channel.is_some()
                        && s.download.channel == build.installation_channel();
                    let valid_target =
                        s.download.target.is_some() && s.download.target == build.target;
                    let valid_version = s
                        .download
                        .version
                        .as_deref()
                        .and_then(parse_version)
                        .zip(parse_version(&build.version))
                        .is_some_and(|(cand, cur)| cand > cur);
                    let valid_payload = s.download.sha256.as_deref().is_some_and(is_sha256_hex)
                        && s.download
                            .staged_file
                            .as_deref()
                            .is_some_and(|f| !f.is_empty());
                    if !valid_channel || !valid_target || !valid_version || !valid_payload {
                        s.revision = s.revision.checked_add(1).ok_or_else(unavailable)?;
                        clear_download(&mut s);
                        s.download.status = UpdateDownloadStatus::Failed;
                        s.download.failure = Some(if !valid_channel {
                            UpdateFailure::ChannelMismatch
                        } else if !valid_target {
                            UpdateFailure::TargetMismatch
                        } else if !valid_version {
                            UpdateFailure::DowngradeRejected
                        } else {
                            UpdateFailure::ChecksumMismatch
                        });
                    } else {
                        s.revision = s.revision.checked_add(1).ok_or_else(unavailable)?;
                        s.download.status = UpdateDownloadStatus::Installing;
                        s.download.install_requested = true;
                        s.download.failure = None;
                    }
                }
                UpdateCommand::Inspect {} => unreachable!(),
            }
            save(ctx, &s)?;
            Ok(view(&s, build))
        },
    )?)
}

impl Storage {
    pub async fn update_in_progress(&self) -> StorageResult<bool> {
        self.transact(|ctx| {
            let s = load(ctx)?;
            Ok(s.running.is_some()
                || matches!(
                    s.download.status,
                    UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying
                )
                || s.download.install_requested)
        })
        .await
    }
    pub async fn update_command(
        &self,
        secret: Vec<u8>,
        request: CommandRequest<UpdateCommand>,
        build: UpdateBuild,
    ) -> StorageResult<Execution<UpdateView>> {
        self.timed_transact(move |ctx, clock| {
            execute_update_command(ctx, clock, &secret, request, &build)
        })
        .await
    }

    #[cfg(test)]
    async fn update_command_with_source(
        &self,
        source: impl Fn() -> zedone_core::command::CommandResult<std::time::SystemTime> + Send + 'static,
        secret: Vec<u8>,
        request: CommandRequest<UpdateCommand>,
        build: UpdateBuild,
    ) -> StorageResult<Execution<UpdateView>> {
        self.timed_with_source(source, move |ctx, clock| {
            execute_update_command(ctx, clock, &secret, request, &build)
        })
        .await
    }

    pub async fn update_reconcile_startup(&self, build: UpdateBuild) -> StorageResult<Vec<String>> {
        self.background_timed_transact(move |ctx, _| {
            let mut s = load(ctx)?;
            let mut changed = false;
            if s.running.is_some() {
                s.running = None;
                s.claimed_at = None;
                s.failure = Some(UpdateFailure::Interrupted);
                changed = true;
            }
            let installed = parse_version(&build.version);
            let staged_ver = s.download.version.as_deref().and_then(parse_version);
            match s.download.status {
                UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying => {
                    clear_download(&mut s);
                    s.download.status = UpdateDownloadStatus::Failed;
                    s.download.failure = Some(UpdateFailure::Interrupted);
                    s.revision = s.revision.saturating_add(1);
                    changed = true;
                }
                UpdateDownloadStatus::Installing => {
                    let upgraded = installed
                        .zip(staged_ver)
                        .is_some_and(|(cur, target)| cur >= target);
                    if upgraded {
                        clear_download(&mut s);
                    } else {
                        s.download.install_requested = false;
                        if s.download.staged_file.is_some() && s.download.sha256.is_some() {
                            s.download.status = UpdateDownloadStatus::Ready;
                        } else {
                            clear_download(&mut s);
                            s.download.status = UpdateDownloadStatus::Failed;
                            s.download.failure = Some(UpdateFailure::Interrupted);
                        }
                    }
                    s.revision = s.revision.saturating_add(1);
                    changed = true;
                }
                UpdateDownloadStatus::Ready | UpdateDownloadStatus::PermissionRequired => {
                    let stale = installed
                        .zip(staged_ver)
                        .is_none_or(|(cur, target)| cur >= target)
                        || s.download.channel != build.installation_channel()
                        || s.download.target != build.target;
                    if stale {
                        clear_download(&mut s);
                        s.revision = s.revision.saturating_add(1);
                        changed = true;
                    }
                }
                UpdateDownloadStatus::Idle | UpdateDownloadStatus::Failed => {}
            }
            let files = std::mem::take(&mut s.cleanup_files);
            if changed || !files.is_empty() {
                save(ctx, &s)?;
            }
            Ok(files)
        })
        .await
    }

    pub async fn update_take_cleanup(&self) -> StorageResult<Vec<String>> {
        self.background_timed_transact(|ctx, _| {
            let mut s = load(ctx)?;
            if s.cleanup_files.is_empty() {
                return Ok(Vec::new());
            }
            let files = std::mem::take(&mut s.cleanup_files);
            save(ctx, &s)?;
            Ok(files)
        })
        .await
    }

    pub async fn update_tick(&self) -> StorageResult<Option<UpdateAttempt>> {
        self.background_timed_transact(|ctx, clock| {
            let mut s = load(ctx)?;
            if s.claimed_at.is_some_and(|t| {
                now(clock).is_ok_and(|time| time >= t.saturating_add(CLAIM_TIMEOUT_MS))
            }) {
                s.running = None;
                s.claimed_at = None;
                s.failure = Some(UpdateFailure::Interrupted);
                save(ctx, &s)?;
            }
            if s.running.is_some() && s.claimed_at.is_some() {
                return Ok(None);
            }
            if s.running.is_none() && !admit(&mut s, now(clock)?, false) {
                return Ok(None);
            }
            s.claimed_at = Some(now(clock)?);
            save(ctx, &s)?;
            Ok(s.running.map(|started_ms| UpdateAttempt {
                started_ms,
                etag: s.etag,
            }))
        })
        .await
    }

    pub async fn update_finish(
        &self,
        attempt: UpdateAttempt,
        result: Result<UpdateFeed, (UpdateFailure, u64)>,
    ) -> StorageResult<()> {
        self.background_timed_transact(move |ctx, clock| {
            let mut s = load(ctx)?;
            if s.running != Some(attempt.started_ms) {
                return Err(unavailable());
            }
            s.running = None;
            s.claimed_at = None;
            match result {
                Ok(feed) => {
                    if !feed.unchanged {
                        s.stable = feed.stable;
                        s.nightly = feed.nightly;
                        s.etag = feed.etag;
                    }
                    s.success = Some(now(clock)?);
                    s.failure = None;
                    s.retry_after = 0;
                }
                Err((failure, delay)) => {
                    s.failure = Some(failure);
                    s.retry_after = now(clock)?.saturating_add(delay);
                }
            }
            save(ctx, &s)
        })
        .await
    }

    pub async fn update_download_claim(&self) -> StorageResult<Option<UpdateDownloadJob>> {
        self.background_timed_transact(|ctx, clock| {
            let mut s = load(ctx)?;
            let time = now(clock)?;
            if matches!(
                s.download.status,
                UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying
            ) && s
                .download
                .claimed_at
                .is_some_and(|t| time >= t.saturating_add(DOWNLOAD_STALE_MS))
            {
                clear_download(&mut s);
                s.download.status = UpdateDownloadStatus::Failed;
                s.download.failure = Some(UpdateFailure::Interrupted);
                s.revision = s.revision.saturating_add(1);
                save(ctx, &s)?;
                return Ok(None);
            }
            if s.download.status != UpdateDownloadStatus::Downloading
                || s.download.claimed_at.is_some()
            {
                return Ok(None);
            }
            let (
                Some(version),
                Some(channel),
                Some(target),
                Some(manifest_url),
                Some(signature_url),
                Some(package_url),
                Some(package_name),
            ) = (
                s.download.version.clone(),
                s.download.channel,
                s.download.target,
                s.download.manifest_url.clone(),
                s.download.signature_url.clone(),
                s.download.package_url.clone(),
                s.download.package_name.clone(),
            )
            else {
                clear_download(&mut s);
                s.download.status = UpdateDownloadStatus::Failed;
                s.download.failure = Some(UpdateFailure::InvalidFeed);
                s.revision = s.revision.saturating_add(1);
                save(ctx, &s)?;
                return Ok(None);
            };
            s.download.claimed_at = Some(time);
            save(ctx, &s)?;
            Ok(Some(UpdateDownloadJob {
                job_id: s.download.job_id,
                version,
                channel,
                target,
                manifest_url,
                signature_url,
                package_url,
                package_name,
                expected_bytes: s.download.total_bytes,
            }))
        })
        .await
    }

    pub async fn update_download_progress(
        &self,
        job_id: u64,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        verifying: bool,
    ) -> StorageResult<bool> {
        self.background_timed_transact(move |ctx, clock| {
            let mut s = load(ctx)?;
            if s.download.job_id != job_id
                || !matches!(
                    s.download.status,
                    UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying
                )
            {
                return Ok(false);
            }
            s.download.downloaded_bytes = downloaded_bytes;
            if let Some(total) = total_bytes {
                s.download.total_bytes = Some(total);
            }
            if verifying {
                s.download.status = UpdateDownloadStatus::Verifying;
            }
            s.download.claimed_at = Some(now(clock)?);
            save(ctx, &s)?;
            Ok(true)
        })
        .await
    }

    pub async fn update_download_finish(
        &self,
        job_id: u64,
        result: Result<VerifiedDownload, UpdateFailure>,
    ) -> StorageResult<bool> {
        self.background_timed_transact(move |ctx, _| {
            let mut s = load(ctx)?;
            if s.download.job_id != job_id
                || !matches!(
                    s.download.status,
                    UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying
                )
            {
                return Ok(false);
            }
            s.download.claimed_at = None;
            s.revision = s.revision.saturating_add(1);
            match result {
                Ok(verified) => {
                    s.download.status = UpdateDownloadStatus::Ready;
                    s.download.version = Some(verified.version);
                    s.download.channel = Some(verified.channel);
                    s.download.target = Some(verified.target);
                    s.download.downloaded_bytes = verified.bytes;
                    s.download.total_bytes = Some(verified.bytes);
                    s.download.sha256 = Some(verified.sha256);
                    s.download.certificate_sha256 = verified.certificate_sha256;
                    s.download.staged_file = Some(verified.staged_file);
                    s.download.failure = None;
                }
                Err(UpdateFailure::Cancelled) => {
                    clear_download(&mut s);
                }
                Err(failure) => {
                    let version = s.download.version.clone();
                    let channel = s.download.channel;
                    let target = s.download.target;
                    clear_download(&mut s);
                    s.download.status = UpdateDownloadStatus::Failed;
                    s.download.version = version;
                    s.download.channel = channel;
                    s.download.target = target;
                    s.download.failure = Some(failure);
                }
            }
            save(ctx, &s)?;
            Ok(true)
        })
        .await
    }

    pub async fn update_install_claim(&self) -> StorageResult<Option<UpdateInstallJob>> {
        self.background_timed_transact(|ctx, _| {
            let mut s = load(ctx)?;
            if s.download.status != UpdateDownloadStatus::Installing
                || !s.download.install_requested
            {
                return Ok(None);
            }
            s.download.install_requested = false;
            let (
                Some(version),
                Some(channel),
                Some(target),
                Some(bytes),
                Some(sha256),
                Some(staged_file),
            ) = (
                s.download.version.clone(),
                s.download.channel,
                s.download.target,
                s.download.total_bytes,
                s.download.sha256.clone(),
                s.download.staged_file.clone(),
            )
            else {
                clear_download(&mut s);
                s.download.status = UpdateDownloadStatus::Failed;
                s.download.failure = Some(UpdateFailure::InstallFailed);
                s.revision = s.revision.saturating_add(1);
                save(ctx, &s)?;
                return Ok(None);
            };
            save(ctx, &s)?;
            Ok(Some(UpdateInstallJob {
                job_id: s.download.job_id,
                version,
                channel,
                target,
                bytes,
                sha256,
                certificate_sha256: s.download.certificate_sha256,
                staged_file,
            }))
        })
        .await
    }

    pub async fn update_install_finish(
        &self,
        job_id: Option<u64>,
        status: UpdateDownloadStatus,
        failure: Option<UpdateFailure>,
    ) -> StorageResult<()> {
        self.background_timed_transact(move |ctx, _| {
            let mut s = load(ctx)?;
            if let Some(expected_job) = job_id
                && s.download.job_id != expected_job
            {
                return Ok(());
            }
            if !matches!(
                s.download.status,
                UpdateDownloadStatus::Installing
                    | UpdateDownloadStatus::PermissionRequired
                    | UpdateDownloadStatus::Ready
            ) {
                return Ok(());
            }
            s.download.install_requested = false;
            s.revision = s.revision.saturating_add(1);
            match status {
                UpdateDownloadStatus::Idle => {
                    clear_download(&mut s);
                }
                UpdateDownloadStatus::Ready => {
                    s.download.status = UpdateDownloadStatus::Ready;
                    s.download.failure = None;
                }
                UpdateDownloadStatus::PermissionRequired => {
                    s.download.status = UpdateDownloadStatus::PermissionRequired;
                    s.download.failure = failure;
                }
                UpdateDownloadStatus::Installing => {
                    s.download.status = UpdateDownloadStatus::Installing;
                    s.download.failure = None;
                }
                UpdateDownloadStatus::Failed => {
                    let version = s.download.version.clone();
                    let channel = s.download.channel;
                    let target = s.download.target;
                    clear_download(&mut s);
                    s.download.status = UpdateDownloadStatus::Failed;
                    s.download.version = version;
                    s.download.channel = channel;
                    s.download.target = target;
                    s.download.failure = failure.or(Some(UpdateFailure::InstallFailed));
                }
                UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying => {}
            }
            save(ctx, &s)
        })
        .await
    }

    pub async fn update_download_active_job(&self) -> StorageResult<Option<u64>> {
        self.transact(|ctx| {
            let s = load(ctx)?;
            Ok(matches!(
                s.download.status,
                UpdateDownloadStatus::Downloading | UpdateDownloadStatus::Verifying
            )
            .then_some(s.download.job_id))
        })
        .await
    }
}

#[cfg(test)]
mod tests;
