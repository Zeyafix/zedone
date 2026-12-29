use super::*;
use crate::access::PendingAccess;
use std::sync::Arc;
use zedone_core::error::ErrorCode;

fn release(version: &str, channel: UpdateChannel) -> UpdateRelease {
    UpdateRelease {
        version: version.into(),
        channel,
        url: "https://github.com/Zeyafix/zedone/releases".into(),
        manifest_url: None,
        signature_url: None,
        package_url: None,
        package_name: None,
        package_bytes: None,
    }
}

fn signed_release(version: &str, channel: UpdateChannel, target: UpdateTarget) -> UpdateRelease {
    let tag = if channel == UpdateChannel::Stable {
        format!("v{}", &version[..version.len() - 2])
    } else {
        format!("nightly-v{version}")
    };
    let name = target.package_filename(channel, version);
    UpdateRelease {
        version: version.into(),
        channel,
        url: format!("https://github.com/Zeyafix/zedone/releases/tag/{tag}"),
        manifest_url: Some(format!(
            "https://github.com/Zeyafix/zedone/releases/download/{tag}/update-manifest.json"
        )),
        signature_url: Some(format!(
            "https://github.com/Zeyafix/zedone/releases/download/{tag}/update-manifest.sig"
        )),
        package_url: Some(format!(
            "https://github.com/Zeyafix/zedone/releases/download/{tag}/{name}"
        )),
        package_name: Some(name),
        package_bytes: Some(4096),
    }
}

#[test]
fn daily_manual_clock_and_inverse_settings() {
    let mut s = State::default();
    assert!(admit(&mut s, 10, false));
    assert!(!admit(&mut s, DAY_MS + 10, true));
    s.running = None;
    assert!(!admit(&mut s, 9, true));
    assert!(!admit(&mut s, DAY_MS + 9, false));
    assert!(admit(&mut s, DAY_MS + 10, false));
    s.running = None;
    s.disabled = true;
    assert!(!admit(&mut s, DAY_MS * 3, false));
    assert!(admit(&mut s, DAY_MS * 3, true));
    s.running = None;
    s.disabled = false;
    assert!(!admit(&mut s, DAY_MS * 3 + 59_999, true));
    assert!(admit(&mut s, DAY_MS * 3 + 60_000, true));
}

#[test]
fn stable_nightly_and_return_never_offer_downgrade_or_hide_failure() {
    let build = UpdateBuild {
        version: "0.1.0.2".into(),
        channel: "nightly".into(),
        ..UpdateBuild::default()
    };
    let mut s = State {
        stable: Some(release("0.1.0.1", UpdateChannel::Stable)),
        nightly: Some(release("0.2.0.1", UpdateChannel::Nightly)),
        success: Some(20),
        ..State::default()
    };
    assert_eq!(view(&s, &build).status, UpdateStatus::Current);
    s.channel = UpdateChannel::Nightly;
    assert_eq!(view(&s, &build).release.unwrap().version, "0.2.0.1");
    s.channel = UpdateChannel::Stable;
    assert!(view(&s, &build).release.is_none());
    s.failure = Some(UpdateFailure::Network);
    assert_eq!(view(&s, &build).status, UpdateStatus::Failed);
    assert_eq!(view(&s, &build).last_success_ms, Some(20));
    for v in [
        "1.2.3",
        "1.2.3.4.5",
        "01.2.3.4",
        "1.2.-3.4",
        "1.2.3.65536",
        "1.2.3.4x",
    ] {
        assert!(parse_version(v).is_none(), "{v}");
    }
}

async fn fixture() -> (tempfile::TempDir, Storage, Arc<PendingAccess>) {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    let a = access.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&a))
        .await
        .unwrap();
    (dir, storage, access)
}
async fn command(
    s: &Storage,
    a: &PendingAccess,
    id: u8,
    parameters: UpdateCommand,
) -> StorageResult<Execution<UpdateView>> {
    s.update_command(
        a.credential().0.to_vec(),
        CommandRequest {
            id: [id; 16],
            operation: "updates.execute".into(),
            parameters,
        },
        UpdateBuild::default(),
    )
    .await
}

#[tokio::test]
async fn configure_replay_stale_fresh_rights_and_restart() {
    let (dir, s, a) = fixture().await;
    let initial = command(&s, &a, 1, UpdateCommand::Inspect {})
        .await
        .unwrap()
        .result;
    let configure = UpdateCommand::Configure {
        automatic: false,
        channel: UpdateChannel::Nightly,
        expected: initial.version,
    };
    let first = command(&s, &a, 2, configure.clone()).await.unwrap();
    assert!(!first.result.automatic);
    assert_eq!(first.result.channel, UpdateChannel::Nightly);
    assert!(
        command(&s, &a, 2, configure.clone())
            .await
            .unwrap()
            .replayed
    );
    assert_eq!(
        command(&s, &a, 3, configure).await.unwrap_err(),
        StorageError::Rejected(zedone_core::error::CommandError {
            code: ErrorCode::StaleState
        })
    );
    assert!(command(&s, &a, 2, UpdateCommand::Check {}).await.is_err());
    s.shutdown().await.unwrap();
    let s = Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let state = command(&s, &a, 4, UpdateCommand::Inspect {})
        .await
        .unwrap()
        .result;
    assert_eq!(state.version, first.result.version);
    assert!(!state.automatic);
    let reverse = command(
        &s,
        &a,
        5,
        UpdateCommand::Configure {
            automatic: true,
            channel: UpdateChannel::Stable,
            expected: state.version,
        },
    )
    .await
    .unwrap();
    assert!(reverse.result.automatic);
    assert_eq!(reverse.result.channel, UpdateChannel::Stable);
    assert!(
        s.update_command(
            vec![0; 32],
            CommandRequest {
                id: [1; 16],
                operation: "updates.execute".into(),
                parameters: UpdateCommand::Inspect {}
            },
            UpdateBuild::default()
        )
        .await
        .is_err()
    );
    s.shutdown().await.unwrap();
}

#[tokio::test]
async fn persisted_admission_completion_error_rate_limit_and_interruption() {
    let (_dir, s, a) = fixture().await;
    let start = command(&s, &a, 1, UpdateCommand::Check {}).await.unwrap();
    assert_eq!(start.result.status, UpdateStatus::Checking);
    let attempt = s.update_tick().await.unwrap().unwrap();
    s.update_finish(attempt, Err((UpdateFailure::RateLimited, DAY_MS * 2)))
        .await
        .unwrap();
    assert!(s.update_tick().await.unwrap().is_none());
    let failed = command(&s, &a, 2, UpdateCommand::Inspect {})
        .await
        .unwrap()
        .result;
    assert_eq!(failed.status, UpdateStatus::Failed);
    assert_eq!(failed.failure, Some(UpdateFailure::RateLimited));
    assert!(failed.last_success_ms.is_none());
    assert_eq!(
        command(&s, &a, 1, UpdateCommand::Check {})
            .await
            .unwrap()
            .result
            .status,
        UpdateStatus::Checking
    );
    assert_eq!(
        command(&s, &a, 2, UpdateCommand::Inspect {})
            .await
            .unwrap()
            .result
            .status,
        UpdateStatus::Failed
    );
    s.transact(|ctx| {
        let mut state = load(ctx)?;
        state.running = Some(1);
        state.claimed_at = Some(1);
        save(ctx, &state)
    })
    .await
    .unwrap();
    s.update_tick().await.unwrap();
    assert_eq!(
        command(&s, &a, 3, UpdateCommand::Inspect {})
            .await
            .unwrap()
            .result
            .failure,
        Some(UpdateFailure::Interrupted)
    );
    s.shutdown().await.unwrap();
}

#[tokio::test]
async fn only_one_worker_claims_and_cached_success_survives_restart() {
    let (dir, s, a) = fixture().await;
    let attempt = s.update_tick().await.unwrap().unwrap();
    assert!(s.update_tick().await.unwrap().is_none());
    s.update_finish(
        attempt,
        Ok(UpdateFeed {
            stable: Some(release("0.2.0.1", UpdateChannel::Stable)),
            nightly: None,
            etag: Some("one".into()),
            unchanged: false,
        }),
    )
    .await
    .unwrap();
    let success = command(&s, &a, 1, UpdateCommand::Inspect {})
        .await
        .unwrap()
        .result;
    assert_eq!(success.status, UpdateStatus::Available);
    s.shutdown().await.unwrap();
    let s = Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    assert!(s.update_tick().await.unwrap().is_none());
    let restored = command(&s, &a, 2, UpdateCommand::Inspect {})
        .await
        .unwrap()
        .result;
    assert_eq!(restored.last_success_ms, success.last_success_ms);
    assert_eq!(restored.release, success.release);
    let two = s.clone();
    two.transact(|ctx| {
        let mut state = load(ctx)?;
        state.attempt = None;
        save(ctx, &state)
    })
    .await
    .unwrap();
    let attempt = s.update_tick().await.unwrap().unwrap();
    assert_eq!(attempt.etag.as_deref(), Some("one"));
    s.update_finish(
        attempt,
        Ok(UpdateFeed {
            stable: None,
            nightly: None,
            etag: None,
            unchanged: true,
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        command(&s, &a, 3, UpdateCommand::Inspect {})
            .await
            .unwrap()
            .result
            .release,
        success.release
    );
    s.shutdown().await.unwrap();
}

#[tokio::test]
async fn space_only_expired_and_revoked_admin_cannot_read_change_or_replay() {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, UNIX_EPOCH},
    };
    use zedone_core::access::{GrantScope, SpacePermission};
    fn clock_source(
        clock: Arc<AtomicU64>,
    ) -> impl Fn() -> zedone_core::command::CommandResult<std::time::SystemTime> + Send + 'static
    {
        move || Ok(UNIX_EPOCH + Duration::from_millis(clock.load(Ordering::SeqCst)))
    }
    async fn run(
        s: &Storage,
        clock: &Arc<AtomicU64>,
        a: &PendingAccess,
        id: u8,
        parameters: UpdateCommand,
    ) -> StorageResult<Execution<UpdateView>> {
        s.update_command_with_source(
            clock_source(clock.clone()),
            a.credential().0.to_vec(),
            CommandRequest {
                id: [id; 16],
                operation: "updates.execute".into(),
                parameters,
            },
            UpdateBuild::default(),
        )
        .await
    }
    let (_dir, s, admin) = fixture().await;
    let clock_ms = Arc::new(AtomicU64::new(2_000_000_000_000));
    let member = Arc::new(PendingAccess::generate().unwrap());
    let agent = Arc::new(PendingAccess::generate().unwrap());
    let expired = Arc::new(PendingAccess::generate().unwrap());
    let (a, m, g, e) = (
        admin.clone(),
        member.clone(),
        agent.clone(),
        expired.clone(),
    );
    let expires_at = UNIX_EPOCH + Duration::from_millis(clock_ms.load(Ordering::SeqCst) + 1000);
    s.timed_with_source(clock_source(clock_ms.clone()), move |ctx, clock| {
        ctx.create_document("a")?;
        ctx.issue_access(
            &a.credential(),
            clock,
            &m,
            &GrantScope::Spaces(BTreeMap::from([("a".into(), SpacePermission::ReadWrite)])),
            None,
        )?;
        ctx.issue_access(
            &a.credential(),
            clock,
            &g,
            &GrantScope::Administration,
            None,
        )?;
        ctx.issue_access(
            &a.credential(),
            clock,
            &e,
            &GrantScope::Administration,
            Some(expires_at),
        )
    })
    .await
    .unwrap();
    assert!(
        run(&s, &clock_ms, &member, 1, UpdateCommand::Inspect {})
            .await
            .is_err()
    );
    let initial = run(&s, &clock_ms, &agent, 2, UpdateCommand::Inspect {})
        .await
        .unwrap()
        .result;
    let config = UpdateCommand::Configure {
        automatic: false,
        channel: UpdateChannel::Nightly,
        expected: initial.version,
    };
    run(&s, &clock_ms, &agent, 3, config.clone()).await.unwrap();
    assert!(
        run(&s, &clock_ms, &member, 4, config.clone())
            .await
            .is_err()
    );
    let (a, g) = (admin.clone(), agent.clone());
    s.timed_with_source(clock_source(clock_ms.clone()), move |ctx, clock| {
        ctx.revoke_access(&a.credential(), clock, g.subject())
    })
    .await
    .unwrap();
    assert!(run(&s, &clock_ms, &agent, 3, config).await.is_err());
    assert!(
        run(&s, &clock_ms, &agent, 5, UpdateCommand::Check {})
            .await
            .is_err()
    );
    clock_ms.fetch_add(1100, Ordering::SeqCst);
    assert!(
        run(&s, &clock_ms, &expired, 6, UpdateCommand::Inspect {})
            .await
            .is_err()
    );
    s.shutdown().await.unwrap();
}

#[tokio::test]
async fn download_progress_cancel_ready_install_and_reconcile_state_machine() {
    let (_dir, s, a) = fixture().await;
    let build = UpdateBuild {
        version: "0.2.0.0".into(),
        channel: "stable".into(),
        target: Some(UpdateTarget::WindowsX64),
        update_public_key: Some([7u8; 32]),
        android_certificate_sha256: None,
    };
    let exec = |id: u8, parameters: UpdateCommand| {
        let s = s.clone();
        let secret = a.credential().0.to_vec();
        let build = build.clone();
        async move {
            s.update_command(
                secret,
                CommandRequest {
                    id: [id; 16],
                    operation: "updates.execute".into(),
                    parameters,
                },
                build,
            )
            .await
        }
    };

    let attempt = s.update_tick().await.unwrap().unwrap();
    s.update_finish(
        attempt,
        Ok(UpdateFeed {
            stable: Some(signed_release(
                "0.3.0.0",
                UpdateChannel::Stable,
                UpdateTarget::WindowsX64,
            )),
            nightly: Some(signed_release(
                "0.4.0.1",
                UpdateChannel::Nightly,
                UpdateTarget::WindowsX64,
            )),
            etag: None,
            unchanged: false,
        }),
    )
    .await
    .unwrap();

    let available = exec(1, UpdateCommand::Inspect {}).await.unwrap().result;
    assert!(available.can_download);
    assert_eq!(available.download.status, UpdateDownloadStatus::Idle);

    let started = exec(
        2,
        UpdateCommand::Download {
            expected: available.version,
        },
    )
    .await
    .unwrap()
    .result;
    assert_eq!(started.download.status, UpdateDownloadStatus::Downloading);
    assert!(s.update_in_progress().await.unwrap());
    assert!(
        exec(
            3,
            UpdateCommand::Configure {
                automatic: false,
                channel: UpdateChannel::Nightly,
                expected: started.version,
            },
        )
        .await
        .is_err()
    );

    let job = s.update_download_claim().await.unwrap().unwrap();
    assert!(s.update_download_claim().await.unwrap().is_none());
    assert!(
        s.update_download_progress(job.job_id, 2048, Some(4096), false)
            .await
            .unwrap()
    );
    let mid = exec(4, UpdateCommand::Inspect {}).await.unwrap().result;
    assert_eq!(mid.download.downloaded_bytes, 2048);

    let cancelled = exec(
        5,
        UpdateCommand::CancelDownload {
            expected: mid.version,
        },
    )
    .await
    .unwrap()
    .result;
    assert_eq!(cancelled.download.status, UpdateDownloadStatus::Idle);
    assert!(
        !s.update_download_progress(job.job_id, 4096, Some(4096), true)
            .await
            .unwrap()
    );

    let redownload = exec(
        6,
        UpdateCommand::Download {
            expected: cancelled.version,
        },
    )
    .await
    .unwrap()
    .result;
    let job2 = s.update_download_claim().await.unwrap().unwrap();
    assert!(
        s.update_download_progress(job2.job_id, 4096, Some(4096), true)
            .await
            .unwrap()
    );
    let verifying = exec(7, UpdateCommand::Inspect {}).await.unwrap().result;
    assert_eq!(verifying.download.status, UpdateDownloadStatus::Verifying);

    let sha = "a".repeat(64);
    assert!(
        s.update_download_finish(
            job2.job_id,
            Ok(VerifiedDownload {
                version: "0.3.0.0".into(),
                channel: UpdateChannel::Stable,
                target: UpdateTarget::WindowsX64,
                bytes: 4096,
                sha256: sha.clone(),
                certificate_sha256: None,
                staged_file: "ZeDone-stable-0.3.0.0-windows-x64.exe".into(),
            }),
        )
        .await
        .unwrap()
    );
    let ready = exec(8, UpdateCommand::Inspect {}).await.unwrap().result;
    assert_eq!(ready.download.status, UpdateDownloadStatus::Ready);
    assert_eq!(ready.download.sha256.as_deref(), Some(sha.as_str()));

    let installing = exec(
        9,
        UpdateCommand::Install {
            expected: ready.version,
        },
    )
    .await
    .unwrap()
    .result;
    assert_eq!(installing.download.status, UpdateDownloadStatus::Installing);
    let install_job = s.update_install_claim().await.unwrap().unwrap();
    assert_eq!(install_job.sha256, sha);
    assert!(s.update_install_claim().await.unwrap().is_none());

    s.update_install_finish(
        Some(install_job.job_id),
        UpdateDownloadStatus::PermissionRequired,
        Some(UpdateFailure::InstallPermissionDenied),
    )
    .await
    .unwrap();
    let perm = exec(10, UpdateCommand::Inspect {}).await.unwrap().result;
    assert_eq!(
        perm.download.status,
        UpdateDownloadStatus::PermissionRequired
    );

    let retry_install = exec(
        11,
        UpdateCommand::Install {
            expected: perm.version,
        },
    )
    .await
    .unwrap()
    .result;
    assert_eq!(
        retry_install.download.status,
        UpdateDownloadStatus::Installing
    );

    let upgraded_build = UpdateBuild {
        version: "0.3.0.0".into(),
        ..build.clone()
    };
    let cleanup = s.update_reconcile_startup(upgraded_build).await.unwrap();
    assert_eq!(cleanup, vec!["ZeDone-stable-0.3.0.0-windows-x64.exe"]);

    let cross_channel_cfg = exec(
        12,
        UpdateCommand::Configure {
            automatic: true,
            channel: UpdateChannel::Nightly,
            expected: exec(13, UpdateCommand::Inspect {})
                .await
                .unwrap()
                .result
                .version,
        },
    )
    .await
    .unwrap()
    .result;
    assert!(!cross_channel_cfg.can_download);
    let cross_dl = exec(
        14,
        UpdateCommand::Download {
            expected: cross_channel_cfg.version,
        },
    )
    .await
    .unwrap()
    .result;
    assert_eq!(cross_dl.download.status, UpdateDownloadStatus::Failed);
    assert_eq!(
        cross_dl.download.failure,
        Some(UpdateFailure::ChannelMismatch)
    );

    let _ = redownload;
    s.shutdown().await.unwrap();
}
