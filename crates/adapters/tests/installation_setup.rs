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
async fn setup_http_refuses_foreign_origins_credentials_and_nonlocal_routes_without_effects() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zedone.sqlite");
    let db = Storage::open(&path).await.unwrap();
    let service = Service::new(db.clone());
    let controller = Maintenance::open(path, Some(service.clone()), None)
        .await
        .unwrap();
    let owner = controller.local_session().unwrap();
    let bearer = format!("Bearer {}", owner.key);
    let origin = "http://127.0.0.1:37653";
    let router = zedone_adapters::http::maintenance_router(controller.clone(), Some(origin.into()));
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
            ("authorization", bearer.clone()),
        ],
        vec![
            ("authorization", bearer.clone()),
            ("origin", origin.into()),
            ("origin", origin.into()),
        ],
    ] {
        let reply = http_reply(router.clone(), inspect.clone(), &headers).await;
        assert_eq!(reply["error"]["code"], "access_denied", "{reply}");
        assert!(reply.get("result").is_none());
        assert!(!reply.to_string().contains(&owner.key));
    }
    let credentials = [("authorization", bearer.clone()), ("origin", origin.into())];
    let view = http_reply(router.clone(), inspect.clone(), &credentials).await;
    assert_eq!(view["result"]["phase"], "available");
    let public = http_reply(
        zedone_adapters::http::router(service),
        inspect,
        &[("authorization", bearer)],
    )
    .await;
    assert_eq!(public["status"], "error");
    for parameters in [
        json!({"action":"inspect","extra":true}),
        json!({"action":"initialize","confirmed":false,"expected":view["result"]["version"]}),
        json!({"action":"initialize","confirmed":true,"expected":vec![0;32]}),
    ] {
        assert_eq!(
            http_reply(
                router.clone(),
                request("installation.setup", 2, parameters),
                &credentials
            )
            .await["status"],
            "error"
        );
    }
    assert_eq!(
        http_reply(
            router,
            vec![b' '; zedone_adapters::MAX_REQUEST_BYTES + 1],
            &credentials
        )
        .await["status"],
        "error"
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
