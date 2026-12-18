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

#[tokio::test]
#[ignore]
async fn github_live_https_probe() {
    let result = tokio::time::timeout(Duration::from_secs(15), GitHub.fetch(None))
        .await
        .unwrap()
        .unwrap();
    assert!(!result.unchanged);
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
