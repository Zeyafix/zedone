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
        assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
        assert_eq!(
            response.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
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

fn post_http(address: std::net::SocketAddr, operation: &str, key: &str, body: &str) -> Value {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let frame = format!(
        "POST /v1/commands/{operation} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(frame.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8(raw).unwrap();
    let (head, payload) = text.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
    serde_json::from_str(payload).unwrap()
}

#[tokio::test]
async fn agent_http_and_local_command_client_share_state_with_ui_closed() {
    use zedone_core::{
        cards::{CreateCard, EditCard, RestoreCard},
        error::ErrorCode,
        installation_setup::SetupCommand,
        maintenance::MaintenanceCommand,
        wire::CommandResponse,
    };
    let directory = tempfile::tempdir().unwrap();
    let db = zedone_storage::Storage::open(directory.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = zedone_storage::access::PendingAccess::generate().unwrap();
    let admin_key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    db.transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    db.shutdown().await.unwrap();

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
    let status = desktop::control(directory.path(), Action::Status, None)
        .await
        .unwrap();
    let address: std::net::SocketAddr = status["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(browser.opened.load(Ordering::SeqCst), 0);

    let space = "1".repeat(32);
    let column = "2".repeat(32);
    let card = "3".repeat(32);
    let create_space = json!({"id":vec![1;16],"operation":"space.create","parameters":{"space":space,"name":"Agent Space"}}).to_string();
    let create_column = json!({"id":vec![2;16],"operation":"column.create","parameters":{"space":space,"column":column,"name":"Inbox"}}).to_string();
    let create_card = json!({"id":vec![3;16],"operation":"card.create","parameters":{"space":space,"column":column,"card":card,"title":"From Agent","description":"Closed UI"}}).to_string();
    let key_clone = admin_key.clone();
    let http_card = tokio::task::spawn_blocking(move || {
        assert_eq!(
            post_http(address, "space.create", &key_clone, &create_space)["status"],
            "ok"
        );
        assert_eq!(
            post_http(address, "column.create", &key_clone, &create_column)["status"],
            "ok"
        );
        post_http(address, "card.create", &key_clone, &create_card)
    })
    .await
    .unwrap();
    assert_eq!(http_card["status"], "ok");
    assert_eq!(http_card["replayed"], false);

    let client = app.shell.command_client();
    let replayed = client
        .execute(
            [3; 16],
            CreateCard {
                space: space.clone(),
                column: column.clone(),
                card: card.clone(),
                title: "From Agent".into(),
                description: "Closed UI".into(),
            },
            &admin_key,
        )
        .await;
    let CommandResponse::Ok(replayed) = replayed else {
        panic!("expected replayed card creation");
    };
    assert!(replayed.replayed);
    assert_eq!(
        serde_json::to_value(&replayed.result).unwrap(),
        http_card["result"]
    );

    let edited = client
        .execute(
            [4; 16],
            EditCard {
                space: space.clone(),
                card: card.clone(),
                title: "Edited Locally".into(),
                description: "Typed dispatch".into(),
                expected: replayed.result.version,
            },
            &admin_key,
        )
        .await;
    let CommandResponse::Ok(edited) = edited else {
        panic!("expected local edit");
    };
    assert!(!edited.replayed);

    let trash_body = json!({"id":vec![5;16],"operation":"card.trash","parameters":{"space":space,"card":card,"expected":edited.result.version}}).to_string();
    let read_body =
        json!({"id":vec![6;16],"operation":"card.read","parameters":{"space":space,"card":card}})
            .to_string();
    let key_clone = admin_key.clone();
    let (read_after_edit, trashed) = tokio::task::spawn_blocking(move || {
        let read = post_http(address, "card.read", &key_clone, &read_body);
        let trashed = post_http(address, "card.trash", &key_clone, &trash_body);
        (read, trashed)
    })
    .await
    .unwrap();
    assert_eq!(
        read_after_edit["result"],
        serde_json::to_value(&edited.result).unwrap()
    );
    assert_eq!(trashed["status"], "ok");
    assert_eq!(trashed["result"]["state"], "trashed");

    let trashed_version: zedone_core::replay::StateVersion =
        serde_json::from_value(trashed["result"]["version"].clone()).unwrap();
    let restored = client
        .execute(
            [7; 16],
            RestoreCard {
                space: space.clone(),
                card: card.clone(),
                expected: trashed_version,
                column: None,
                expected_column: None,
            },
            &admin_key,
        )
        .await;
    let CommandResponse::Ok(restored) = restored else {
        panic!("expected restore");
    };
    assert_eq!(
        restored.result.state,
        zedone_core::spaces::SpaceState::Active
    );

    let owner = desktop::owner_key(directory.path()).unwrap();
    assert!(matches!(
        client
            .execute([8; 16], SetupCommand::Inspect {}, &owner)
            .await,
        CommandResponse::Ok(_)
    ));
    assert!(matches!(
        client
            .execute([9; 16], MaintenanceCommand::Inspect {}, &owner)
            .await,
        CommandResponse::Ok(_)
    ));
    assert!(matches!(
        client
            .execute([10; 16], MaintenanceCommand::Inspect {}, &admin_key)
            .await,
        CommandResponse::Error(err) if err.error.code == ErrorCode::AccessDenied
    ));

    assert_eq!(browser.opened.load(Ordering::SeqCst), 0);
    desktop::control(directory.path(), Action::Stop, None)
        .await
        .unwrap();
    host.await.unwrap().unwrap();
}
