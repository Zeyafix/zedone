use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
use zedone_adapters::{Service, maintenance::Maintenance};
use zedone_storage::{Storage, emergency::LocalSession};

fn request(operation: &str, id: u8, parameters: Value) -> Vec<u8> {
    serde_json::to_vec(
        &json!({ "operation": operation, "id": vec![id; 16], "parameters": parameters }),
    )
    .unwrap()
}

#[tokio::test]
async fn confirmed_working_data_cleanup_allows_setup_only_after_explicit_empty_database_retry() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zedone.sqlite");
    let db = Storage::open(&path).await.unwrap();
    let controller = Maintenance::open(path.clone(), Some(Service::new(db)), None)
        .await
        .unwrap();
    let owner = controller.local_session().unwrap();
    async fn call(
        controller: &std::sync::Arc<Maintenance>,
        key: &str,
        operation: &str,
        id: u8,
        parameters: Value,
    ) -> Value {
        let reply = serde_json::to_value(
            controller
                .dispatch(operation, &request(operation, id, parameters), key)
                .await,
        )
        .unwrap();
        assert_eq!(reply["status"], "ok", "{reply}");
        reply["result"].clone()
    }
    let initial = call(
        &controller,
        &owner.key,
        "installation.setup",
        1,
        json!({"action":"inspect"}),
    )
    .await;
    let initialize = request(
        "installation.setup",
        2,
        json!({"action":"initialize","confirmed":true,"expected":initial["version"]}),
    );
    assert_eq!(
        serde_json::to_value(
            controller
                .dispatch("installation.setup", &initialize, &owner.key)
                .await
        )
        .unwrap()["status"],
        "ok"
    );
    let original = LocalSession::read_application(root.path())
        .unwrap()
        .unwrap();
    let before = call(
        &controller,
        &owner.key,
        "installation.cleanup",
        3,
        json!({"action":"inspect"}),
    )
    .await;
    let prepared = call(&controller, &owner.key, "installation.cleanup", 4, json!({"action":"prepare","expected":before["version"],"selection":{"working_data":true,"automatic_copies":false}})).await;
    call(
        &controller,
        &owner.key,
        "installation.cleanup",
        5,
        json!({"action":"cancel","expected":prepared["version"],"plan":prepared["plan"]["id"]}),
    )
    .await;
    assert_eq!(
        call(
            &controller,
            &owner.key,
            "installation.setup",
            6,
            json!({"action":"inspect"})
        )
        .await["phase"],
        "initialized"
    );
    let copies = call(
        &controller,
        &owner.key,
        "installation.cleanup",
        20,
        json!({"action":"inspect"}),
    )
    .await;
    let copies = call(&controller, &owner.key, "installation.cleanup", 21, json!({"action":"prepare","expected":copies["version"],"selection":{"working_data":false,"automatic_copies":true}})).await;
    let copies = call(&controller, &owner.key, "installation.cleanup", 22, json!({"action":"apply","expected":copies["version"],"plan":copies["plan"]["id"],"confirm_final_loss":true})).await;
    assert_eq!(copies["plan"]["phase"], "completed");
    assert_eq!(
        call(
            &controller,
            &owner.key,
            "installation.setup",
            23,
            json!({"action":"inspect"})
        )
        .await["phase"],
        "initialized"
    );
    assert_eq!(
        LocalSession::read_application(root.path())
            .unwrap()
            .unwrap()
            .subject,
        original.subject
    );
    let before = call(
        &controller,
        &owner.key,
        "installation.cleanup",
        7,
        json!({"action":"inspect"}),
    )
    .await;
    let prepared = call(&controller, &owner.key, "installation.cleanup", 8, json!({"action":"prepare","expected":before["version"],"selection":{"working_data":true,"automatic_copies":false}})).await;
    assert_eq!(
        call(
            &controller,
            &owner.key,
            "installation.setup",
            9,
            json!({"action":"inspect"})
        )
        .await["phase"],
        "blocked"
    );
    let applied = call(&controller, &owner.key, "installation.cleanup", 10, json!({"action":"apply","expected":prepared["version"],"plan":prepared["plan"]["id"],"confirm_final_loss":true})).await;
    assert_eq!(applied["plan"]["phase"], "completed");
    assert!(
        LocalSession::read_application(root.path())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        call(
            &controller,
            &owner.key,
            "installation.setup",
            11,
            json!({"action":"inspect"})
        )
        .await["phase"],
        "blocked"
    );
    let maintenance = call(
        &controller,
        &owner.key,
        "maintenance.execute",
        12,
        json!({"action":"inspect"}),
    )
    .await;
    call(
        &controller,
        &owner.key,
        "maintenance.execute",
        13,
        json!({"action":"retry","expected":maintenance["version"]}),
    )
    .await;
    let fresh = call(
        &controller,
        &owner.key,
        "installation.setup",
        14,
        json!({"action":"inspect"}),
    )
    .await;
    assert_eq!(fresh["phase"], "available");
    assert_ne!(fresh["version"], initial["version"]);
    assert_eq!(
        serde_json::to_value(
            controller
                .dispatch("installation.setup", &initialize, &owner.key)
                .await
        )
        .unwrap()["status"],
        "error"
    );
    call(
        &controller,
        &owner.key,
        "installation.setup",
        15,
        json!({"action":"initialize","confirmed":true,"expected":fresh["version"]}),
    )
    .await;
    let replacement = LocalSession::read_application(root.path())
        .unwrap()
        .unwrap();
    assert_ne!(replacement.subject, original.subject);
    assert_ne!(replacement.key, original.key);
    let old_access = controller
        .service()
        .unwrap()
        .dispatch(
            "space.list",
            &request("space.list", 16, json!({"include_trashed":false})),
            &original.key,
        )
        .await;
    assert_eq!(
        serde_json::to_value(old_access).unwrap()["error"]["code"],
        "access_denied"
    );
    controller.shutdown().await.unwrap();
}

async fn http_reply(router: axum::Router, bytes: Vec<u8>, headers: &[(&str, String)]) -> Value {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;
    let mut request =
        Request::post("/v1/commands/installation.setup").header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let response = router
        .oneshot(request.body(Body::from(bytes)).unwrap())
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap()).unwrap()
}

#[tokio::test]
async fn setup_http_refuses_browser_origins_bad_credentials_and_nonlocal_routes_without_effects() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zedone.sqlite");
    let db = Storage::open(&path).await.unwrap();
    let service = Service::new(db.clone());
    let controller = Maintenance::open(path, Some(service.clone()), None)
        .await
        .unwrap();
    let owner = controller.local_session().unwrap();
    let bearer = format!("Bearer {}", owner.key);
    let router = zedone_adapters::http::maintenance_router(controller.clone());
    let inspect = request("installation.setup", 1, json!({"action":"inspect"}));
    for headers in [
        vec![],
        vec![("authorization", "Bearer invalid".into())],
        vec![
            ("authorization", bearer.clone()),
            ("origin", "https://foreign.example".into()),
        ],
        vec![
            ("authorization", bearer.clone()),
            ("origin", "http://127.0.0.1:37653".into()),
        ],
        vec![
            ("authorization", bearer.clone()),
            ("authorization", bearer.clone()),
        ],
    ] {
        let reply = http_reply(router.clone(), inspect.clone(), &headers).await;
        assert_eq!(reply["error"]["code"], "access_denied", "{reply}");
        assert!(reply.get("result").is_none());
        assert!(!reply.to_string().contains(&owner.key));
    }
    let credentials = [("authorization", bearer.clone())];
    let view = http_reply(router.clone(), inspect.clone(), &credentials).await;
    assert_eq!(view["result"]["phase"], "available");
    let public = http_reply(
        zedone_adapters::http::router(service),
        inspect,
        &[("authorization", bearer)],
    )
    .await;
    assert_eq!(public["error"]["code"], "invalid_request");
    for (parameters, expected_code) in [
        (json!({"action":"inspect","extra":true}), "invalid_request"),
        (
            json!({"action":"initialize","confirmed":false,"expected":view["result"]["version"]}),
            "invalid_request",
        ),
        (
            json!({"action":"initialize","confirmed":true,"expected":vec![0;32]}),
            "stale_state",
        ),
    ] {
        assert_eq!(
            http_reply(
                router.clone(),
                request("installation.setup", 2, parameters),
                &credentials
            )
            .await["error"]["code"],
            expected_code
        );
    }
    assert_eq!(
        http_reply(
            router,
            vec![b' '; zedone_adapters::MAX_REQUEST_BYTES + 1],
            &credentials
        )
        .await["error"]["code"],
        "invalid_request"
    );
    assert!(db.read(|ctx| ctx.initial_access_available()).await.unwrap());
    assert!(
        LocalSession::read_application(root.path())
            .unwrap()
            .is_none()
    );
    controller.shutdown().await.unwrap();
    let stopped = controller
        .dispatch(
            "installation.setup",
            &request("installation.setup", 3, json!({"action":"inspect"})),
            &owner.key,
        )
        .await;
    assert_eq!(
        serde_json::to_value(stopped).unwrap()["error"]["code"],
        "unavailable"
    );
}

#[tokio::test]
async fn cli_and_local_controller_share_one_setup_and_normal_application_access() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zedone.sqlite");
    let service = Service::new(Storage::open(&path).await.unwrap());
    let controller = Maintenance::open(path.clone(), Some(service.clone()), None)
        .await
        .unwrap();
    let owner = controller.local_session().unwrap();
    let operation = "installation.setup";
    let inspect = request(operation, 1, json!({"action":"inspect"}));
    assert!(serde_json::to_value(service.dispatch(operation, &inspect, &owner.key).await).unwrap()["error"].is_object());
    let listener = controller.start_loopback().await.unwrap();
    let endpoint = listener.endpoint.clone();
    let key_path = root.path().join("zedone.sqlite.maintenance/owner.json");
    let view = tokio::task::spawn_blocking(move || {
        let executable = std::env::var_os("ZEDONE_TEST_CLI")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_zedone").into());
        let mut child = Command::new(executable)
            .arg("--setup-endpoint")
            .arg(endpoint)
            .arg("--key-file")
            .arg(key_path)
            .arg("--stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&inspect).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    })
    .await
    .unwrap();
    assert_eq!(view["result"]["phase"], "available");
    let version = &view["result"]["version"];
    let unconfirmed = request(
        operation,
        2,
        json!({"action":"initialize", "confirmed": false, "expected":version}),
    );
    assert!(
        serde_json::to_value(
            controller
                .dispatch(operation, &unconfirmed, &owner.key)
                .await
        )
        .unwrap()["error"]
            .is_object()
    );
    let initialize = request(
        operation,
        3,
        json!({"action":"initialize", "confirmed":true, "expected":version}),
    );
    let competing = request(
        operation,
        4,
        json!({"action":"initialize", "confirmed":true, "expected":version}),
    );
    let (a, b) = tokio::join!(
        controller.dispatch(operation, &initialize, &owner.key),
        controller.dispatch(operation, &competing, &owner.key)
    );
    let responses = [
        serde_json::to_value(a).unwrap(),
        serde_json::to_value(b).unwrap(),
    ];
    assert_eq!(
        responses
            .iter()
            .filter(|r| r["result"]["phase"] == "initialized")
            .count(),
        1
    );
    let session = LocalSession::read_application(root.path())
        .unwrap()
        .unwrap();
    let inspect = request(operation, 5, json!({"action":"inspect"}));
    let denied = controller.dispatch(operation, &inspect, &session.key).await;
    assert_eq!(
        serde_json::to_value(denied).unwrap()["error"]["code"],
        "access_denied"
    );
    let space = "1".repeat(32);
    let column = "2".repeat(32);
    let card = "3".repeat(32);
    for (index, (op, params)) in [
        ("space.create", json!({"space":space, "name":"First workspace"})),
        ("column.create", json!({"space":space, "column":column, "name":"To do"})),
        ("card.create", json!({"space":space, "column":column, "card":card, "title":"First task","description":""})),
    ].into_iter().enumerate() {
        let result = service.dispatch(op, &request(op, 9 + index as u8, params), &session.key).await;
        assert_eq!(serde_json::to_value(result).unwrap()["status"], "ok", "{op}");
    }
    listener.shutdown().await;
    controller.shutdown().await.unwrap();
    let reopened = Service::new(Storage::open(&path).await.unwrap());
    let result = reopened
        .dispatch(
            "card.read",
            &request("card.read", 15, json!({"space":space, "card":card})),
            &session.key,
        )
        .await;
    assert_eq!(
        serde_json::to_value(result).unwrap()["result"]["titles"],
        json!(["First task"])
    );
    reopened.storage_shutdown().await.unwrap();
}
