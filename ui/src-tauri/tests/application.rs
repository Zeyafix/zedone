#![cfg(not(target_os = "android"))]
#![forbid(unsafe_code)]
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;
use zedone_shell::{
    application::{Action, Application, Browser},
    desktop,
};

#[derive(Default)]
struct BrowserProbe {
    opened: AtomicUsize,
    fail: bool,
}
impl Browser for BrowserProbe {
    fn open(&self, url: &str) -> std::io::Result<()> {
        assert!(url.starts_with("http://127.0.0.1:"));
        self.opened.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            Err(std::io::Error::other("no browser"))
        } else {
            Ok(())
        }
    }
}

#[tokio::test]
async fn owner_control_refuses_business_and_space_keys_and_browser_origins() {
    let directory = tempfile::tempdir().unwrap();
    let db = zedone_storage::Storage::open(directory.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = zedone_storage::access::PendingAccess::generate().unwrap();
    let business_key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    db.transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    db.shutdown().await.unwrap();
    let shell = Arc::new(zedone_shell::open_shell(directory.path()).await);
    let service = shell.current_service().unwrap();
    let create = json!({"id":vec![1;16],"operation":"space.create","parameters":{"space":"1".repeat(32),"name":"Board"}});
    assert_eq!(
        serde_json::to_value(
            service
                .dispatch("space.create", create.to_string().as_bytes(), &business_key)
                .await
        )
        .unwrap()["status"],
        "ok"
    );
    let member = zedone_storage::access::PendingAccess::generate().unwrap();
    let member_key: String = member
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let issue = json!({"id":vec![2;16],"operation":"access.issue","parameters":{"subject":member.subject(),"verifier":member.registration_verifier(),"scope":{"kind":"spaces","spaces":{"1".repeat(32):"read"}},"expires_at_unix_ms":null}});
    assert_eq!(
        serde_json::to_value(
            service
                .dispatch("access.issue", issue.to_string().as_bytes(), &business_key)
                .await
        )
        .unwrap()["status"],
        "ok"
    );
    let owner = shell.maintenance_session().unwrap().key;
    let browser = Arc::new(BrowserProbe::default());
    let app = Application::new(
        shell.clone(),
        "127.0.0.1:12345".parse().unwrap(),
        browser.clone(),
    );
    for key in [&business_key, &member_key, &"0".repeat(64)] {
        for action in [Action::Status, Action::Open, Action::Stop] {
            assert!(app.execute(action, key).await.is_err());
        }
    }
    for origin in [
        None,
        Some("http://127.0.0.1:12345"),
        Some("https://foreign.invalid"),
    ] {
        let mut request = Request::post("/v1/application")
            .header("host", "zedone.invalid")
            .header("authorization", format!("Bearer {owner}"))
            .header("content-type", "application/json");
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let response = app
            .router()
            .oneshot(request.body(Body::from(r#"{"action":"status"}"#)).unwrap())
            .await
            .unwrap();
        let value: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(
            value["status"],
            if origin.is_none() { "ok" } else { "error" }
        );
    }
    for body in [
        r#"{"action":"open","url":"https://foreign.invalid"}"#,
        r#"{"action":"unknown"}"#,
        r#"{}"#,
    ] {
        let response = app
            .router()
            .oneshot(
                Request::post("/v1/application")
                    .header("host", "zedone.invalid")
                    .header("authorization", format!("Bearer {owner}"))
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        let value: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(value["error"]["code"], "invalid_request");
    }
    app.execute(Action::Open, &owner).await.unwrap();
    assert_eq!(browser.opened.load(Ordering::SeqCst), 1);
    app.execute(Action::Stop, &owner).await.unwrap();
    app.stopped().await;
    assert!(app.execute(Action::Open, &owner).await.is_err());
    shell.shutdown().await.unwrap();
}

#[tokio::test]
async fn browser_failure_keeps_control_and_data_service_available() {
    let directory = tempfile::tempdir().unwrap();
    let shell = Arc::new(zedone_shell::open_shell(directory.path()).await);
    let owner = shell.maintenance_session().unwrap().key;
    let app = Application::new(
        shell.clone(),
        "127.0.0.1:12345".parse().unwrap(),
        Arc::new(BrowserProbe {
            fail: true,
            ..Default::default()
        }),
    );
    assert!(app.execute(Action::Open, &owner).await.is_err());
    assert_eq!(
        app.execute(Action::Status, &owner).await.unwrap()["stopping"],
        false
    );
    assert!(shell.current_service().is_some());
    shell.shutdown().await.unwrap();
}

#[tokio::test]
async fn simultaneous_launches_reuse_the_live_process_and_stale_pin_fails_closed() {
    let directory = tempfile::tempdir().unwrap();
    let browser = Arc::new(BrowserProbe::default());
    let (send, receive) = tokio::sync::oneshot::channel();
    let path = directory.path().to_owned();
    let probe = browser.clone();
    let host = tokio::spawn(async move {
        desktop::launch_with_browser(&path, probe, false, |app| {
            let _ = send.send(app);
        })
        .await
    });
    let app = receive.await.unwrap();
    let (first, second) = tokio::join!(
        desktop::launch_with_browser(directory.path(), browser.clone(), true, |_| panic!(
            "duplicate host"
        )),
        desktop::launch_with_browser(directory.path(), browser.clone(), true, |_| panic!(
            "duplicate host"
        ))
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(browser.opened.load(Ordering::SeqCst), 2);
    let discovery = directory.path().join("zedone.instance.json");
    let original = std::fs::read(&discovery).unwrap();
    let mut endpoint: desktop::Endpoint = serde_json::from_slice(&original).unwrap();
    endpoint.pin = [0; 32];
    std::fs::write(&discovery, serde_json::to_vec(&endpoint).unwrap()).unwrap();
    assert!(
        desktop::control(directory.path(), Action::Stop, None)
            .await
            .is_err()
    );
    assert_eq!(
        app.execute(
            Action::Status,
            &desktop::owner_key(directory.path()).unwrap()
        )
        .await
        .unwrap()["stopping"],
        false
    );
    std::fs::write(&discovery, original).unwrap();
    desktop::control(directory.path(), Action::Stop, None)
        .await
        .unwrap();
    host.await.unwrap().unwrap();
    assert!(!discovery.exists());
    let restarted = zedone_shell::open_shell(directory.path()).await;
    assert!(restarted.current_service().is_some());
    restarted.shutdown().await.unwrap();
}

#[tokio::test]
async fn damaged_owner_refuses_startup_before_publication_and_releases_the_instance() {
    let directory = tempfile::tempdir().unwrap();
    let shell = zedone_shell::open_shell(directory.path()).await;
    shell.shutdown().await.unwrap();
    drop(shell);
    let owner = directory
        .path()
        .join("zedone.sqlite.maintenance/owner.json");
    let saved = std::fs::read(&owner).unwrap();
    std::fs::write(&owner, b"{").unwrap();
    let ready = std::sync::atomic::AtomicBool::new(false);
    let instance = zedone_shell::instance::Instance::acquire(directory.path()).unwrap();
    let result = desktop::run_host(
        directory.path(),
        instance,
        Arc::new(BrowserProbe::default()),
        false,
        |app| {
            ready.store(true, Ordering::SeqCst);
            app.begin_shutdown();
        },
    )
    .await;
    assert!(result.is_err());
    assert!(!ready.load(Ordering::SeqCst));
    assert!(!directory.path().join("zedone.instance.json").exists());
    let _instance = zedone_shell::instance::Instance::acquire(directory.path()).unwrap();
    std::fs::write(&owner, saved).unwrap();
    let restarted = zedone_shell::open_shell(directory.path()).await;
    assert!(restarted.current_service().is_some());
    restarted.shutdown().await.unwrap();
}

#[tokio::test]
async fn occupied_or_invalid_saved_interface_address_refuses_before_opening_database() {
    let directory = tempfile::tempdir().unwrap();
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let saved = directory.path().join("zedone.http.json");
    for content in [
        json!({"port":occupied.local_addr().unwrap().port()}).to_string(),
        json!({"port":0}).to_string(),
        "{".into(),
    ] {
        std::fs::write(&saved, content).unwrap();
        let instance = zedone_shell::instance::Instance::acquire(directory.path()).unwrap();
        assert!(
            desktop::run_host(
                directory.path(),
                instance,
                Arc::new(BrowserProbe::default()),
                false,
                |_| panic!("refused startup exposed service")
            )
            .await
            .is_err()
        );
        assert!(!directory.path().join("zedone.sqlite").exists());
        assert!(!directory.path().join("zedone.instance.json").exists());
    }
}
