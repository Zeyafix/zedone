use super::*;
use crate::Service;
use std::sync::atomic::{AtomicUsize, Ordering};
use zedone_core::wire::CommandResponse;
use zedone_storage::access::PendingAccess;

struct Source {
    calls: AtomicUsize,
    fail: bool,
}

struct Stalled(Arc<Notify>);
impl UpdateSource for Stalled {
    fn fetch(&self, _: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>> {
        Box::pin(async {
            self.0.notify_one();
            std::future::pending().await
        })
    }
}
#[tokio::test(start_paused = true)]
async fn shutdown_cancels_stalled_network_without_waiting_for_next_tick() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("zedone.sqlite");
    let storage = Storage::open(&path).await.unwrap();
    let fetching = Arc::new(Notify::new());
    let updates = Updates::start(
        storage.clone(),
        UpdateBuild::default(),
        Arc::new(Stalled(fetching.clone())),
    );
    fetching.notified().await;
    let shutdown_at = tokio::time::Instant::now();
    updates.shutdown().await;
    assert_eq!(tokio::time::Instant::now(), shutdown_at);
    assert!(!storage.update_in_progress().await.unwrap());
    storage.shutdown().await.unwrap();
}
impl UpdateSource for Source {
    fn fetch(&self, _: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if self.fail {
                return Err((UpdateFailure::Network, 0));
            }
            Ok(UpdateFeed {
                stable: Some(UpdateRelease {
                    version: "0.2.0.1".into(),
                    channel: UpdateChannel::Stable,
                    url: "https://github.com/Zeyafix/zedone/releases/tag/v0.2.0.1".into(),
                    manifest_url: None,
                    signature_url: None,
                    package_url: None,
                    package_name: None,
                    package_bytes: None,
                }),
                nightly: None,
                etag: Some("\"one\"".into()),
                unchanged: false,
            })
        })
    }
}
fn feed() -> UpdateFeed {
    UpdateFeed {
        stable: None,
        nightly: None,
        etag: None,
        unchanged: false,
    }
}

#[tokio::test]
async fn conditional_cache_pagination_limits_rate_limit_and_malformed_feed() {
    use axum::body::Bytes;
    use hyper::{HeaderMap, StatusCode};
    let cached = github::fetch_pages(Some("\"cached\"".into()), |_, tag| async move {
        assert_eq!(tag.as_deref(), Some("\"cached\""));
        Ok((HeaderMap::new(), StatusCode::NOT_MODIFIED, Bytes::new()))
    })
    .await
    .unwrap();
    assert!(cached.unchanged);
    for count in [99, 100] {
        let result=github::fetch_pages(None, move |_,_| async move {
            let mut headers=HeaderMap::new();headers.insert("etag","\"one\"".parse().unwrap());
            let rows=vec![serde_json::json!({"tag_name":"draft","draft":true,"prerelease":false,"html_url":""});count];
            Ok((headers,StatusCode::OK,Bytes::from(serde_json::to_vec(&rows).unwrap())))
        }).await.unwrap();
        assert_eq!(
            result.etag.is_some(),
            count < 100,
            "a full page must not hide a new later page behind 304"
        );
    }
    let pages=github::fetch_pages(None, |path,tag| async move {
        assert!(tag.is_none());
        let mut headers=HeaderMap::new();
        if !path.contains("&page=") {
            headers.insert("link", "<https://api.github.com/repos/Zeyafix/zedone/releases?per_page=100&page=2>; rel=\"next\"".parse().unwrap());
            Ok((headers,StatusCode::OK,Bytes::from_static(b"[]")))
        } else {
            Ok((headers,StatusCode::OK,Bytes::from_static(br#"[{"tag_name":"v0.2.0.1","draft":false,"prerelease":false,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/v0.2.0.1"}]"#)))
        }
    }).await.unwrap();
    assert_eq!(pages.stable.unwrap().version, "0.2.0.1");
    assert!(pages.etag.is_none());
    let limited = github::fetch_pages(None, |_, _| async {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "3600".parse().unwrap());
        Ok((headers, StatusCode::TOO_MANY_REQUESTS, Bytes::new()))
    })
    .await
    .unwrap_err();
    assert_eq!(limited, (UpdateFailure::RateLimited, 3_600_000));
    let looped=github::fetch_pages(None, |_,_| async {
        let mut headers=HeaderMap::new();
        headers.insert("link","<https://api.github.com/repos/Zeyafix/zedone/releases?per_page=100&page=2>; rel=\"next\"".parse().unwrap());
        Ok((headers,StatusCode::OK,Bytes::from_static(b"[]")))
    }).await;
    assert_eq!(looped.unwrap_err().0, UpdateFailure::InvalidFeed);
    assert!(
        github::fetch_pages(None, |_, _| async {
            Ok((
                HeaderMap::new(),
                StatusCode::OK,
                Bytes::from_static(b"not json"),
            ))
        })
        .await
        .is_err()
    );
    let mut h = HeaderMap::new();
    h.insert(
        "link",
        "<http://evil.invalid/?page=2>; rel=\"next\""
            .parse()
            .unwrap(),
    );
    assert!(github::next_page(&h).is_err());
}

#[test]
fn releases_are_numeric_channel_filtered_and_link_safe() {
    let mut result = feed();
    let releases = serde_json::json!([
        {"tag_name":"v0.9.0.1","draft":false,"prerelease":false,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/v0.9.0.1"},
        {"tag_name":"v0.10.0.1","draft":false,"prerelease":false,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/v0.10.0.1"},
        {"tag_name":"nightly-v0.11.0.1","draft":false,"prerelease":true,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/nightly-v0.11.0.1"},
        {"tag_name":"v99.0.0.1","draft":true,"prerelease":false,"html_url":"javascript:bad"},
        {"tag_name":"v98.0.0.1","draft":false,"prerelease":true,"html_url":"javascript:bad"},
        {"tag_name":"v97.0.0.01","draft":false,"prerelease":false,"html_url":"javascript:bad"}
    ]);
    github::select(&serde_json::to_vec(&releases).unwrap(), &mut result).unwrap();
    assert_eq!(result.stable.unwrap().version, "0.10.0.1");
    assert_eq!(result.nightly.unwrap().version, "0.11.0.1");
    assert!(github::select(br#"[{"tag_name":"v1.0.0.1","draft":false,"prerelease":false,"html_url":"https://other.invalid"}]"#,&mut feed()).is_err());
    assert!(github::select(b"{}", &mut feed()).is_err());
}

#[tokio::test]
async fn stable_release_tags_match_four_component_packages_without_losing_legacy_tags() {
    use axum::body::Bytes;
    use hyper::{HeaderMap, StatusCode};
    let fetched = github::fetch_pages(None, |_, _| async {
        Ok((HeaderMap::new(), StatusCode::OK, Bytes::from_static(br#"[
            {"tag_name":"v0.2.0","draft":false,"prerelease":false,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/v0.2.0"},
            {"tag_name":"v0.1.0.9","draft":false,"prerelease":false,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/v0.1.0.9"},
            {"tag_name":"nightly-v0.3.0","draft":false,"prerelease":true,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/nightly-v0.3.0"},
            {"tag_name":"v01.2.0","draft":false,"prerelease":false,"html_url":"https://github.com/Zeyafix/zedone/releases/tag/v01.2.0"}
        ]"#)))
    }).await.unwrap();
    let candidate = fetched.stable.unwrap();
    assert_eq!(candidate.version, "0.2.0.0");
    assert_eq!(
        candidate.url,
        "https://github.com/Zeyafix/zedone/releases/tag/v0.2.0"
    );
    assert!(fetched.nightly.is_none());
    for (tag, expected) in [("v0.2.0", "0.2.0.0"), ("v0.2.0.1", "0.2.0.1")] {
        let mut feed = feed();
        let bytes = serde_json::to_vec(&serde_json::json!([{"tag_name": tag, "draft":false,"prerelease":false,"html_url":format!("https://github.com/Zeyafix/zedone/releases/tag/{tag}")}])).unwrap();
        github::select(&bytes, &mut feed).unwrap();
        assert_eq!(feed.stable.unwrap().version, expected);
    }
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    let captured = access.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&captured))
        .await
        .unwrap();
    let attempt = storage.update_tick().await.unwrap().unwrap();
    storage
        .update_finish(
            attempt,
            Ok(UpdateFeed {
                stable: Some(candidate),
                nightly: None,
                etag: None,
                unchanged: false,
            }),
        )
        .await
        .unwrap();
    let service = Service::new(storage.clone());
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let request = serde_json::to_vec(&serde_json::json!({"id":([8;16]),"operation":"updates.execute","parameters":{"action":"inspect"}})).unwrap();
    let CommandResponse::Ok(reply) = service.dispatch("updates.execute", &request, &key).await
    else {
        panic!("inspect");
    };
    assert_eq!(reply.result["release"]["version"], "0.2.0.0");
    assert_eq!(
        reply.result["release"]["url"],
        "https://github.com/Zeyafix/zedone/releases/tag/v0.2.0"
    );
    service.storage_shutdown().await.unwrap();
}

#[tokio::test]
async fn automatic_manual_receipt_and_network_failure_keep_core_available() {
    for fail in [false, true] {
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
        let key: String = access
            .credential()
            .0
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let source = Arc::new(Source {
            calls: AtomicUsize::new(0),
            fail,
        });
        let service =
            Service::new(storage.clone()).with_updates(UpdateBuild::default(), source.clone());
        let inspect = |id: u8| {
            serde_json::to_vec(&serde_json::json!({"id":([id;16]),"operation":"updates.execute","parameters":{"action":"inspect"}})).unwrap()
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let CommandResponse::Ok(r) =
                    service.dispatch("updates.execute", &inspect(1), &key).await
                else {
                    panic!("inspect");
                };
                if r.result["status"] == if fail { "failed" } else { "available" } {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
        let body=serde_json::to_vec(&serde_json::json!({"id":([2;16]),"operation":"updates.execute","parameters":{"action":"check"}})).unwrap();
        let CommandResponse::Ok(r) = service.dispatch("updates.execute", &body, &key).await else {
            panic!("manual");
        };
        assert!(!r.replayed);
        let CommandResponse::Ok(r) = service.dispatch("updates.execute", &body, &key).await else {
            panic!("replay");
        };
        assert!(r.replayed);
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
        assert!(matches!(
            service
                .dispatch("updates.execute", &inspect(3), &"00".repeat(32))
                .await,
            CommandResponse::Error(_)
        ));
        let body=serde_json::to_vec(&serde_json::json!({"id":([4;16]),"operation":"space.list","parameters":{"include_trashed":false}})).unwrap();
        assert!(matches!(
            service.dispatch("space.list", &body, &key).await,
            CommandResponse::Ok(_)
        ));
        service.storage_shutdown().await.unwrap();
    }
}

fn hex_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn signed_fixture(
    channel: UpdateChannel,
    version: &str,
    tag: &str,
    target: UpdateTarget,
    payload: &[u8],
    android_cert: Option<&str>,
) -> (
    ring::signature::Ed25519KeyPair,
    [u8; 32],
    Vec<u8>,
    Vec<u8>,
    String,
) {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use sha2::{Digest, Sha256};

    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let public_key: [u8; 32] = keypair.public_key().as_ref().try_into().unwrap();
    let sha = hex_string(&Sha256::digest(payload));
    let file = target.package_filename(channel, version);
    let mut packages = std::collections::BTreeMap::new();
    packages.insert(
        target.as_str().to_owned(),
        verify::ManifestPackage {
            file,
            bytes: payload.len() as u64,
            sha256: sha.clone(),
            certificate_sha256: android_cert.map(str::to_owned),
        },
    );
    let manifest = verify::SignedManifest {
        schema: 1,
        repository: "Zeyafix/zedone".into(),
        channel,
        version: version.into(),
        tag: tag.into(),
        source: "a".repeat(40),
        tree: "b".repeat(40),
        packages,
    };
    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
    let sig_hex = format!("{}\n", hex_string(keypair.sign(&manifest_bytes).as_ref()));
    (
        keypair,
        public_key,
        manifest_bytes,
        sig_hex.into_bytes(),
        sha,
    )
}

#[test]
fn manifest_verification_rejects_tampered_wrong_key_wrong_channel_wrong_abi_downgrade_and_bad_cert()
{
    let payload = b"synthetic-windows-installer-payload";
    let (_, pubkey, manifest_bytes, sig_bytes, sha) = signed_fixture(
        UpdateChannel::Stable,
        "0.3.0.0",
        "v0.3.0",
        UpdateTarget::WindowsX64,
        payload,
        None,
    );
    let expected = verify::ExpectedUpdate {
        installed_version: "0.2.0.0".into(),
        release_version: "0.3.0.0".into(),
        channel: UpdateChannel::Stable,
        target: UpdateTarget::WindowsX64,
        android_certificate_sha256: None,
    };
    let ok = verify::verify_manifest(&manifest_bytes, &sig_bytes, &pubkey, &expected).unwrap();
    assert_eq!(ok.sha256, sha);
    assert_eq!(ok.bytes, payload.len() as u64);

    let mut tampered_manifest = manifest_bytes.clone();
    tampered_manifest[2] ^= 0x01;
    assert_eq!(
        verify::verify_manifest(&tampered_manifest, &sig_bytes, &pubkey, &expected),
        Err(UpdateFailure::UntrustedSignature)
    );

    let wrong_pubkey = [pubkey[0] ^ 0xff; 32];
    assert_eq!(
        verify::verify_manifest(&manifest_bytes, &sig_bytes, &wrong_pubkey, &expected),
        Err(UpdateFailure::UntrustedSignature)
    );

    let wrong_channel = verify::ExpectedUpdate {
        channel: UpdateChannel::Nightly,
        ..expected.clone()
    };
    assert_eq!(
        verify::verify_manifest(&manifest_bytes, &sig_bytes, &pubkey, &wrong_channel),
        Err(UpdateFailure::ChannelMismatch)
    );

    let wrong_target = verify::ExpectedUpdate {
        target: UpdateTarget::AndroidAarch64,
        android_certificate_sha256: Some("c".repeat(64)),
        ..expected.clone()
    };
    assert_eq!(
        verify::verify_manifest(&manifest_bytes, &sig_bytes, &pubkey, &wrong_target),
        Err(UpdateFailure::TargetMismatch)
    );

    for installed in ["0.3.0.0", "0.4.0.0"] {
        let downgrade = verify::ExpectedUpdate {
            installed_version: installed.into(),
            ..expected.clone()
        };
        assert_eq!(
            verify::verify_manifest(&manifest_bytes, &sig_bytes, &pubkey, &downgrade),
            Err(UpdateFailure::DowngradeRejected)
        );
    }

    let cert = "7".repeat(64);
    let (_, apk_pub, apk_manifest, apk_sig, _) = signed_fixture(
        UpdateChannel::Stable,
        "0.3.0.0",
        "v0.3.0",
        UpdateTarget::AndroidAarch64,
        b"synthetic-apk",
        Some(&cert),
    );
    let apk_expected = verify::ExpectedUpdate {
        installed_version: "0.2.0.0".into(),
        release_version: "0.3.0.0".into(),
        channel: UpdateChannel::Stable,
        target: UpdateTarget::AndroidAarch64,
        android_certificate_sha256: Some(cert.clone()),
    };
    assert!(verify::verify_manifest(&apk_manifest, &apk_sig, &apk_pub, &apk_expected).is_ok());

    let bad_cert = verify::ExpectedUpdate {
        android_certificate_sha256: Some("8".repeat(64)),
        ..apk_expected.clone()
    };
    assert_eq!(
        verify::verify_manifest(&apk_manifest, &apk_sig, &apk_pub, &bad_cert),
        Err(UpdateFailure::CertificateMismatch)
    );
}

#[test]
fn github_asset_parser_and_download_host_allowlist_enforce_boundaries() {
    let mut feed = feed();
    let releases = serde_json::json!([{
        "tag_name": "v0.3.0",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/Zeyafix/zedone/releases/tag/v0.3.0",
        "assets": [
            {
                "name": "update-manifest.json",
                "browser_download_url": "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.json",
                "size": 512
            },
            {
                "name": "update-manifest.sig",
                "browser_download_url": "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.sig",
                "size": 129
            },
            {
                "name": "ZeDone-stable-0.3.0.0-windows-x64.exe",
                "browser_download_url": "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/ZeDone-stable-0.3.0.0-windows-x64.exe",
                "size": 9000000
            }
        ]
    }]);
    github::select_for_target(
        &serde_json::to_vec(&releases).unwrap(),
        &mut feed,
        Some(UpdateTarget::WindowsX64),
    )
    .unwrap();
    let stable = feed.stable.unwrap();
    assert_eq!(stable.version, "0.3.0.0");
    assert_eq!(
        stable.package_name.as_deref(),
        Some("ZeDone-stable-0.3.0.0-windows-x64.exe")
    );
    assert!(stable.manifest_url.is_some());
    assert!(stable.signature_url.is_some());

    assert!(
        github::parse_allowed_https_url(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.json"
        )
        .is_ok()
    );
    assert!(
        github::parse_allowed_https_url("https://objects.githubusercontent.com/blob/123").is_ok()
    );
    assert!(
        github::parse_allowed_https_url("https://release-assets.githubusercontent.com/asset/1")
            .is_ok()
    );
    for bad in [
        "http://github.com/Zeyafix/zedone/releases/download/v0.3.0/file",
        "https://evil.invalid/file",
        "https://user@github.com/file",
        "https://github.com:444/file",
    ] {
        assert_eq!(
            github::parse_allowed_https_url(bad),
            Err(UpdateFailure::InvalidFeed),
            "{bad}"
        );
    }
}

struct MockDownloader {
    manifest: Vec<u8>,
    signature: Vec<u8>,
    payload: Vec<u8>,
    stall_before_finish: Option<Arc<Notify>>,
}

impl UpdateDownloader for MockDownloader {
    fn fetch_bytes(
        &self,
        url: String,
        _max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, UpdateFailure>> + Send + '_>> {
        let data = if url.ends_with("update-manifest.json") {
            self.manifest.clone()
        } else {
            self.signature.clone()
        };
        Box::pin(async move { Ok(data) })
    }

    fn download_to_file(
        &self,
        _url: String,
        destination: PathBuf,
        expected_bytes: u64,
        mut cancel: watch::Receiver<u64>,
        cancel_generation: u64,
        on_progress: Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
    ) -> Pin<Box<dyn Future<Output = DownloadResult> + Send + '_>> {
        let payload = self.payload.clone();
        let stall = self.stall_before_finish.clone();
        Box::pin(async move {
            use sha2::{Digest, Sha256};
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
                .map_err(|_| UpdateFailure::InstallFailed)?;
            let mid = payload.len() / 2;
            f.write_all(&payload[..mid])
                .map_err(|_| UpdateFailure::InstallFailed)?;
            on_progress(mid as u64, Some(expected_bytes));
            if let Some(notify) = stall {
                notify.notify_one();
                loop {
                    if *cancel.borrow() >= cancel_generation {
                        return Err(UpdateFailure::Cancelled);
                    }
                    if cancel.changed().await.is_err() {
                        return Err(UpdateFailure::Cancelled);
                    }
                }
            }
            if *cancel.borrow() >= cancel_generation {
                return Err(UpdateFailure::Cancelled);
            }
            f.write_all(&payload[mid..])
                .map_err(|_| UpdateFailure::InstallFailed)?;
            f.sync_all().map_err(|_| UpdateFailure::InstallFailed)?;
            on_progress(payload.len() as u64, Some(expected_bytes));
            let digest: [u8; 32] = Sha256::digest(&payload).into();
            Ok((payload.len() as u64, digest))
        })
    }
}

struct RecordingInstaller {
    calls: Mutex<Vec<PreparedInstall>>,
    outcome: InstallOutcome,
}

impl UpdateInstaller for RecordingInstaller {
    fn install(
        &self,
        prepared: PreparedInstall,
    ) -> Pin<Box<dyn Future<Output = InstallOutcome> + Send + '_>> {
        Box::pin(async move {
            self.calls.lock().await.push(prepared);
            self.outcome.clone()
        })
    }
}

struct StaticFeed(UpdateRelease);
impl UpdateSource for StaticFeed {
    fn fetch(&self, _: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>> {
        let rel = self.0.clone();
        Box::pin(async move {
            Ok(UpdateFeed {
                stable: Some(rel),
                nightly: None,
                etag: None,
                unchanged: false,
            })
        })
    }
}

#[tokio::test]
async fn verified_download_cancel_tamper_rejection_and_install_handoff() {
    let payload = b"zedone-verified-installer-binary-content".to_vec();
    let (_, pubkey, manifest_bytes, sig_bytes, expected_sha) = signed_fixture(
        UpdateChannel::Stable,
        "0.3.0.0",
        "v0.3.0",
        UpdateTarget::WindowsX64,
        &payload,
        None,
    );
    let release = UpdateRelease {
        version: "0.3.0.0".into(),
        channel: UpdateChannel::Stable,
        url: "https://github.com/Zeyafix/zedone/releases/tag/v0.3.0".into(),
        manifest_url: Some(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.json"
                .into(),
        ),
        signature_url: Some(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/update-manifest.sig".into(),
        ),
        package_url: Some(
            "https://github.com/Zeyafix/zedone/releases/download/v0.3.0/ZeDone-stable-0.3.0.0-windows-x64.exe"
                .into(),
        ),
        package_name: Some("ZeDone-stable-0.3.0.0-windows-x64.exe".into()),
        package_bytes: Some(payload.len() as u64),
    };
    let build = UpdateBuild {
        version: "0.2.0.0".into(),
        channel: "stable".into(),
        target: Some(UpdateTarget::WindowsX64),
        update_public_key: Some(pubkey),
        android_certificate_sha256: None,
    };

    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("Temp/updates");
    let storage = Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    let a = access.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&a))
        .await
        .unwrap();
    let key = hex_string(access.credential().0);

    let stalled_notify = Arc::new(Notify::new());
    let cancel_service = Service::new(storage.clone()).with_update_runtime(
        build.clone(),
        Arc::new(StaticFeed(release.clone())),
        Arc::new(MockDownloader {
            manifest: manifest_bytes.clone(),
            signature: sig_bytes.clone(),
            payload: payload.clone(),
            stall_before_finish: Some(stalled_notify.clone()),
        }),
        Arc::new(UnavailableInstaller),
        Some(staging.clone()),
    );

    let inspect_view = |svc: &Service, id: u8| {
        let key = key.clone();
        let svc = svc.clone();
        async move {
            let CommandResponse::Ok(r) =
                svc.execute([id; 16], UpdateCommand::Inspect {}, &key).await
            else {
                panic!("inspect");
            };
            r.result
        }
    };

    let avail = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let v = inspect_view(&cancel_service, 1).await;
            if v.status == UpdateStatus::Available {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(avail.can_download);

    let CommandResponse::Ok(dl_started) = cancel_service
        .execute(
            [2; 16],
            UpdateCommand::Download {
                expected: avail.version,
            },
            &key,
        )
        .await
    else {
        panic!("download");
    };
    assert_eq!(
        dl_started.result.download.status,
        UpdateDownloadStatus::Downloading
    );
    stalled_notify.notified().await;

    let CommandResponse::Ok(cancelled) = cancel_service
        .execute(
            [3; 16],
            UpdateCommand::CancelDownload {
                expected: dl_started.result.version,
            },
            &key,
        )
        .await
    else {
        panic!("cancel");
    };
    assert_eq!(cancelled.result.download.status, UpdateDownloadStatus::Idle);
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let entries = std::fs::read_dir(&staging).map(|r| r.count()).unwrap_or(0);
            if entries == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    cancel_service.updates_handle().unwrap().shutdown().await;

    let mut corrupted_payload = payload.clone();
    corrupted_payload[0] ^= 0xff;
    let corrupt_service = Service::new(storage.clone()).with_update_runtime(
        build.clone(),
        Arc::new(StaticFeed(release.clone())),
        Arc::new(MockDownloader {
            manifest: manifest_bytes.clone(),
            signature: sig_bytes.clone(),
            payload: corrupted_payload,
            stall_before_finish: None,
        }),
        Arc::new(UnavailableInstaller),
        Some(staging.clone()),
    );
    let pre_corrupt = inspect_view(&corrupt_service, 4).await;
    let CommandResponse::Ok(_) = corrupt_service
        .execute(
            [5; 16],
            UpdateCommand::Download {
                expected: pre_corrupt.version,
            },
            &key,
        )
        .await
    else {
        panic!("download corrupt");
    };
    let failed_view = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let v = inspect_view(&corrupt_service, 6).await;
            if v.download.status == UpdateDownloadStatus::Failed {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        failed_view.download.failure,
        Some(UpdateFailure::ChecksumMismatch)
    );
    assert_eq!(
        std::fs::read_dir(&staging).map(|r| r.count()).unwrap_or(0),
        0
    );
    corrupt_service.updates_handle().unwrap().shutdown().await;

    let installer = Arc::new(RecordingInstaller {
        calls: Mutex::new(Vec::new()),
        outcome: InstallOutcome::Started,
    });
    let good_service = Service::new(storage.clone()).with_update_runtime(
        build.clone(),
        Arc::new(StaticFeed(release.clone())),
        Arc::new(MockDownloader {
            manifest: manifest_bytes,
            signature: sig_bytes,
            payload: payload.clone(),
            stall_before_finish: None,
        }),
        installer.clone(),
        Some(staging.clone()),
    );
    let CommandResponse::Ok(cleared) = good_service
        .execute(
            [7; 16],
            UpdateCommand::CancelDownload {
                expected: failed_view.version,
            },
            &key,
        )
        .await
    else {
        panic!("clear error");
    };
    let CommandResponse::Ok(_) = good_service
        .execute(
            [8; 16],
            UpdateCommand::Download {
                expected: cleared.result.version,
            },
            &key,
        )
        .await
    else {
        panic!("download good");
    };
    let ready = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let v = inspect_view(&good_service, 9).await;
            if v.download.status == UpdateDownloadStatus::Ready {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        ready.download.sha256.as_deref(),
        Some(expected_sha.as_str())
    );
    let staged_path = staging.join("ZeDone-stable-0.3.0.0-windows-x64.exe");
    assert!(staged_path.is_file());

    let CommandResponse::Ok(_) = good_service
        .execute(
            [10; 16],
            UpdateCommand::Install {
                expected: ready.version,
            },
            &key,
        )
        .await
    else {
        panic!("install");
    };
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if !installer.calls.lock().await.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let recorded = installer.calls.lock().await;
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].sha256, expected_sha);
    assert_eq!(recorded[0].path, staged_path);
    drop(recorded);

    good_service.storage_shutdown().await.unwrap();
}
