use super::spaces::{cli, sid};
use super::*;
use zedone_adapters::{
    channel, network,
    secrets::{Secret, SecretError, SecretStore, Slot},
};

#[derive(Default)]
struct MemoryIdentity(std::sync::Mutex<Option<Secret>>);
impl SecretStore for MemoryIdentity {
    async fn load(&self, _: Slot) -> Result<Option<Secret>, SecretError> {
        Ok(self.0.lock().unwrap().clone())
    }
    async fn create(&self, _: Slot, secret: &[u8]) -> Result<(), SecretError> {
        let mut value = self.0.lock().unwrap();
        if value.is_some() {
            return Err(SecretError::AlreadyExists);
        }
        *value = Some(Secret::new(secret.to_vec()));
        Ok(())
    }
    async fn remove(&self, _: Slot) -> Result<(), SecretError> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

async fn call(service: &Service, secret: &str, id: u8, op: &str, p: Value) -> Value {
    post(service, op, &request(id, op, p), secret).await
}

pub(super) async fn tls_command_with_delayed_reply(
    service: &Service,
    admin: &PendingAccess,
    operation: &str,
    request: &str,
) -> Result<CommandResponse<Value>, zedone_core::error::ErrorCode> {
    tls_command_with_reply_delay(service, admin, operation, request, Duration::from_secs(16)).await
}

async fn tls_command_with_reply_delay(
    service: &Service,
    admin: &PendingAccess,
    operation: &str,
    request: &str,
    delay: Duration,
) -> Result<CommandResponse<Value>, zedone_core::error::ErrorCode> {
    let identity = channel::create_identity(&MemoryIdentity::default())
        .await
        .unwrap();
    let pin = identity.fingerprint();
    let dispatch_finished = Arc::new(tokio::sync::Notify::new());
    let release_response = Arc::new(tokio::sync::Notify::new());
    let router = http::router(service.clone()).layer(axum::middleware::from_fn({
        let dispatch_finished = dispatch_finished.clone();
        let release_response = release_response.clone();
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            let dispatch_finished = dispatch_finished.clone();
            let release_response = release_response.clone();
            async move {
                let response = next.run(request).await;
                dispatch_finished.notify_one();
                release_response.notified().await;
                response
            }
        }
    }));
    let listener =
        network::SecureListener::start("127.0.0.1:0".parse().unwrap(), Arc::new(identity), router)
            .await
            .unwrap();
    let path = format!("/v1/commands/{operation}");
    let credential = admin.credential();
    let (response, ()) = tokio::join!(
        network::command(
            listener.address,
            pin,
            &path,
            credential.0,
            request.as_bytes(),
        ),
        async {
            tokio::time::timeout(Duration::from_secs(10), dispatch_finished.notified())
                .await
                .unwrap();
            tokio::time::pause();
            tokio::time::advance(delay).await;
            tokio::time::resume();
            release_response.notify_one();
        },
    );
    listener.shutdown().await;
    response
}

#[tokio::test]
async fn tls_command_response_deadline_is_bounded() {
    let (_dir, storage, service, admin) = super::cards::setup_cards().await;
    let body = request(1, "space.read", json!({"space":sid(1)}));
    let completed = tls_command_with_delayed_reply(&service, &admin, "space.read", &body)
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(completed).unwrap()["status"], "ok");
    let expired = tls_command_with_reply_delay(
        &service,
        &admin,
        "space.read",
        &body,
        Duration::from_secs(61),
    )
    .await;
    assert_eq!(
        expired.unwrap_err(),
        zedone_core::error::ErrorCode::OutcomeUnknown
    );
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn tls_incomplete_command_body_keeps_connection_deadline() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    struct DropFlag(Arc<AtomicBool>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let (_dir, storage, service, admin) = super::cards::setup_cards().await;
    let identity = channel::create_identity(&MemoryIdentity::default())
        .await
        .unwrap();
    let pin = identity.fingerprint();
    let headers_received = Arc::new(tokio::sync::Notify::new());
    let server_dropped = Arc::new(AtomicBool::new(false));
    let router = http::router(service).layer(axum::middleware::from_fn({
        let received = headers_received.clone();
        let dropped = server_dropped.clone();
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            let received = received.clone();
            let dropped = dropped.clone();
            async move {
                let _guard = DropFlag(dropped);
                received.notify_one();
                next.run(request).await
            }
        }
    }));
    let listener =
        network::SecureListener::start("127.0.0.1:0".parse().unwrap(), Arc::new(identity), router)
            .await
            .unwrap();
    let started = tokio::time::Instant::now();
    let mut tls = channel::connect(network::connect(listener.address).await.unwrap(), pin)
        .await
        .unwrap();
    tls.write_all(format!("POST /v1/commands/card.history HTTP/1.1\r\nHost: zedone.invalid\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{{", key(&admin)).as_bytes()).await.unwrap();
    tls.flush().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), headers_received.notified())
        .await
        .unwrap();
    tokio::time::pause();
    let paused_at = tokio::time::Instant::now();
    let before_deadline = started + Duration::from_secs(14);
    if paused_at < before_deadline {
        tokio::time::sleep_until(before_deadline).await;
    }
    assert!(
        !server_dropped.load(Ordering::SeqCst),
        "Incomplete body closed before the connection deadline"
    );
    tokio::time::sleep_until(paused_at + Duration::from_secs(16)).await;
    assert!(
        server_dropped.load(Ordering::SeqCst),
        "Server kept incomplete body past the connection deadline"
    );
    tokio::time::resume();
    let mut response = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(1), tls.read_to_end(&mut response)).await;
    assert!(
        closed.is_ok(),
        "Incomplete body outlived the connection deadline"
    );
    assert!(response.is_empty());
    listener.shutdown().await;
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn space_trash_and_restore_confirm_after_standard_tls_deadline_and_replay_after_restart() {
    let (dir, storage, service, admin) = super::cards::setup_cards().await;
    let secret = key(&admin);
    let created = post(&service, "card.create", &super::cards::creation(), &secret).await;
    assert_eq!(created["status"], "ok");
    let before = call(&service, &secret, 2, "space.read", json!({"space": sid(1)})).await;
    let trash = request(
        3,
        "space.trash",
        json!({"space": sid(1), "expected": before["result"]["version"]}),
    );
    let reader = Arc::new(PendingAccess::generate().unwrap());
    let (a, r) = (admin.clone(), reader.clone());
    storage
        .timed_transact(move |ctx, clock| {
            ctx.issue_access(
                &a.credential(),
                clock,
                &r,
                &GrantScope::Spaces(BTreeMap::from([(sid(1), SpacePermission::Read)])),
                None,
            )
        })
        .await
        .unwrap();
    let denied = post(&service, "space.trash", &trash, &key(&reader)).await;
    assert_eq!(denied["error"]["code"], "access_denied");
    assert_eq!(
        call(&service, &secret, 4, "space.read", json!({"space": sid(1)})).await["result"],
        before["result"],
    );

    let trashed = serde_json::to_value(
        tls_command_with_delayed_reply(&service, &admin, "space.trash", &trash)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(trashed["status"], "ok");
    assert_eq!(trashed["replayed"], false);
    assert_eq!(trashed["result"]["space"], sid(1));
    assert_eq!(trashed["result"]["state"], "trashed");
    assert_eq!(
        trashed["result"]["contents"]["cards"][0]["state"],
        "trashed"
    );

    let restore = request(
        5,
        "space.restore",
        json!({"space": sid(1), "expected": trashed["result"]["version"]}),
    );
    let denied = post(&service, "space.restore", &restore, &key(&reader)).await;
    assert_eq!(denied["error"]["code"], "access_denied");
    assert_eq!(
        call(&service, &secret, 6, "space.read", json!({"space": sid(1)})).await["result"],
        trashed["result"],
    );

    let restored = serde_json::to_value(
        tls_command_with_delayed_reply(&service, &admin, "space.restore", &restore)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(restored["status"], "ok");
    assert_eq!(restored["replayed"], false);
    assert_eq!(restored["result"]["space"], sid(1));
    assert_eq!(restored["result"]["state"], "active");
    let card = call(
        &service,
        &secret,
        7,
        "card.read",
        json!({"space": sid(1), "card": sid(3)}),
    )
    .await;
    for field in ["card", "columns", "titles", "descriptions", "state"] {
        assert_eq!(card["result"][field], created["result"][field]);
    }

    storage.shutdown().await.unwrap();
    let replay = cli(&dir, &secret, "space.trash", &trash);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["result"], trashed["result"]);
    let replay = cli(&dir, &secret, "space.restore", &restore);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["result"], restored["result"]);
    let read = request(8, "space.read", json!({"space": sid(1)}));
    assert_eq!(
        cli(&dir, &secret, "space.read", &read)["result"],
        restored["result"]
    );
}

#[tokio::test]
async fn transfer_keeps_one_archive_and_one_import_across_transports_and_restart() {
    let (dir, storage, service, admin) = super::cards::setup_cards().await;
    let secret = key(&admin);
    let text = "0123456789abcdef".repeat(2500);
    let created = call(
        &service,
        &secret,
        1,
        "card.create",
        json!({
            "space":sid(1), "column":sid(2), "card":sid(3), "title":"Ёж 空間 😀", "description":text
        }),
    )
    .await;
    assert_eq!(created["status"], "ok");
    storage
        .transact(|ctx| {
            use zedone_core::spaces::SpaceStore;
            ctx.rename_space(&sid(1), &"x".repeat(5 * 1024 * 1024))?;
            Ok(())
        })
        .await
        .unwrap();
    let export = request(2, "space.export", json!({"space":sid(1)}));
    let original = post(&service, "space.export", &export, &secret).await;
    assert_eq!(original["status"], "ok");
    assert_eq!(original["replayed"], false);
    let archive = original["result"]["archive"].as_str().unwrap();
    assert!(archive.len() > 8 * 1024 * 1024);
    assert!(archive.len() / 2 <= zedone_core::snapshots::MAX_ARCHIVE_BYTES);
    let import = request(3, "space.import", json!({"archive":archive}));
    let copied = cli(&dir, &secret, "space.import", &import);
    assert_eq!(copied["status"], "ok");
    assert_eq!(copied["replayed"], false);
    let identity = channel::create_identity(&MemoryIdentity::default())
        .await
        .unwrap();
    let pin = identity.fingerprint();
    let listener = network::SecureListener::start(
        "127.0.0.1:0".parse().unwrap(),
        Arc::new(identity),
        http::router(service.clone()),
    )
    .await
    .unwrap();
    let remote = network::command(
        listener.address,
        pin,
        "/v1/commands/space.import",
        admin.credential().0,
        import.as_bytes(),
    )
    .await
    .unwrap();
    assert_eq!(
        serde_json::to_value(remote).unwrap(),
        json!({"status":"ok","replayed":true,"result":copied["result"]})
    );
    let remote = network::command(
        listener.address,
        pin,
        "/v1/commands/space.export",
        admin.credential().0,
        export.as_bytes(),
    )
    .await
    .unwrap();
    let remote = serde_json::to_value(remote).unwrap();
    assert_eq!(remote["status"], "ok");
    assert_eq!(remote["replayed"], false);
    assert!(remote["result"]["archive"].as_str().unwrap().len() > 8 * 1024 * 1024);
    listener.shutdown().await;
    let copy = copied["result"]["space"].as_str().unwrap();
    assert_ne!(copy, sid(1));
    let read = call(&service, &secret, 4, "space.read", json!({"space":copy})).await;
    let card = &read["result"]["contents"]["cards"][0];
    assert_ne!(card["card"], sid(3));
    assert_eq!(card["descriptions"], json!([text]));
    assert_eq!(card["titles"], json!(["Ёж 空間 😀"]));
    let renamed = call(&service, &secret, 5, "space.rename", json!({
        "space":sid(1), "name":"Changed", "expected":created_space_version(&service, &secret, 6, &sid(1)).await
    })).await;
    assert_eq!(renamed["status"], "ok");
    let repeated: Value =
        serde_json::from_str(&ipc::invoke(&service, "space.export", &export, &secret).await)
            .unwrap();
    assert_eq!(repeated["status"], "ok");
    assert_eq!(repeated["replayed"], false);
    assert_ne!(repeated["result"], original["result"]);
    let repeated = post(&service, "space.import", &import, &secret).await;
    assert_eq!(repeated["result"], copied["result"]);
    assert_eq!(repeated["replayed"], true);
    let second = call(
        &service,
        &secret,
        7,
        "space.import",
        json!({"archive":archive}),
    )
    .await;
    assert_ne!(second["result"]["space"], copy);
    let trashed = call(
        &service,
        &secret,
        8,
        "space.trash",
        json!({"space":copy,"expected":read["result"]["version"]}),
    )
    .await;
    assert_eq!(trashed["result"]["state"], "trashed");
    let restored = call(
        &service,
        &secret,
        9,
        "space.restore",
        json!({"space":copy,"expected":trashed["result"]["version"]}),
    )
    .await;
    assert_eq!(restored["result"]["state"], "active");
    storage.shutdown().await.unwrap();
    let storage = Storage::open(dir.path().join("device.db")).await.unwrap();
    let service = Service::new(storage.clone());
    let cli_export = cli(&dir, &secret, "space.export", &export);
    assert_eq!(cli_export["status"], "ok");
    assert_eq!(cli_export["replayed"], false);
    assert!(cli_export["result"]["archive"].as_str().unwrap().len() > 8 * 1024 * 1024);
    let repeated: Value =
        serde_json::from_str(&ipc::invoke(&service, "space.import", &import, &secret).await)
            .unwrap();
    assert_eq!(
        repeated,
        json!({"status":"ok","result":copied["result"],"replayed":true})
    );
    let all: Value = serde_json::from_str(
        &ipc::invoke(
            &service,
            "space.list",
            &request(10, "space.list", json!({"include_trashed":true})),
            &secret,
        )
        .await,
    )
    .unwrap();
    assert_eq!(all["result"]["spaces"].as_array().unwrap().len(), 3);
    storage.shutdown().await.unwrap();
}

#[test]
fn archive_budgets_cover_import_recovery_and_all_archive_responses_without_raising_sync() {
    use zedone_adapters::{
        MAX_ARCHIVE_JSON_BYTES, MAX_EXCHANGE_BYTES, MAX_REQUEST_BYTES, request_limit,
        response_limit,
    };
    assert_eq!(
        MAX_ARCHIVE_JSON_BYTES,
        2 * 128 * 1024 * 1024 + MAX_REQUEST_BYTES
    );
    for operation in [
        "space.import",
        "space.recovery.restore",
        "space.recovery.inspect_missing",
        "space.recovery.restore_missing",
    ] {
        assert_eq!(request_limit(operation), MAX_ARCHIVE_JSON_BYTES);
    }
    for operation in [
        "space.export",
        "space.backups.read",
        "backups.catalog.read",
        "space.recovery.read_backup",
        "space.list",
        "space.read",
        "card.list",
        "card.search",
        "column.list",
        "tag.list",
        "trash.inspect",
        "history.inspect",
    ] {
        assert_eq!(response_limit(operation), MAX_ARCHIVE_JSON_BYTES);
    }
    assert_eq!(
        request_limit("archive.upload.write"),
        zedone_adapters::MAX_ARCHIVE_UPLOAD_JSON_BYTES
    );
    assert_eq!(request_limit("archive.upload.abort"), MAX_REQUEST_BYTES);
    assert_eq!(request_limit("sync.push"), MAX_EXCHANGE_BYTES);
    assert_eq!(request_limit("space.create"), MAX_REQUEST_BYTES);
    assert_eq!(request_limit("unknown"), MAX_REQUEST_BYTES);
    assert_eq!(response_limit("backups.folders"), 8 * 1024 * 1024);
    assert_eq!(response_limit("sync.inspect"), 8 * 1024 * 1024);
}

#[tokio::test]
async fn network_reads_space_data_above_eight_mib_and_keeps_metadata_bounded() {
    let identity = channel::create_identity(&MemoryIdentity::default())
        .await
        .unwrap();
    let pin = identity.fingerprint();
    let body = serde_json::to_vec(&json!({
        "status":"ok", "replayed":false,
        "result":{"space":sid(1),"names":["x".repeat(9*1024*1024)],"state":"active", "deletion_groups":[],"empty":true,"version":vec![0;32]}
    })).unwrap();
    let router = axum::Router::new().route(
        "/{*path}",
        axum::routing::post(move || {
            let body = body.clone();
            async move { ([("content-type", "application/json")], body) }
        }),
    );
    let listener =
        network::SecureListener::start("127.0.0.1:0".parse().unwrap(), Arc::new(identity), router)
            .await
            .unwrap();
    let secret = vec![1; 32];
    let reply = network::command(
        listener.address,
        pin,
        "/v1/commands/space.read",
        &secret,
        request(1, "space.read", json!({"space":sid(1)})).as_bytes(),
    )
    .await
    .unwrap();
    let zedone_core::wire::CommandResponse::Ok(reply) = reply else {
        panic!("large read failed")
    };
    assert_eq!(
        reply.result["names"][0].as_str().unwrap().len(),
        9 * 1024 * 1024
    );
    assert_eq!(
        network::command(
            listener.address,
            pin,
            "/v1/commands/backups.folders",
            &secret,
            request(2, "backups.folders", json!({})).as_bytes()
        )
        .await
        .unwrap_err(),
        zedone_core::error::ErrorCode::OutcomeUnknown
    );
    listener.shutdown().await;
}

async fn created_space_version(service: &Service, secret: &str, id: u8, space: &str) -> Value {
    call(service, secret, id, "space.read", json!({"space":space})).await["result"]["version"]
        .clone()
}

#[tokio::test]
async fn transfer_rejects_invalid_bodies_and_reused_ids_without_creating_copies() {
    let (_dir, storage, service, admin) = super::cards::setup_cards().await;
    let secret = key(&admin);
    let original = call(
        &service,
        &secret,
        1,
        "space.export",
        json!({"space":sid(1)}),
    )
    .await;
    assert_eq!(
        call(
            &service,
            &secret,
            1,
            "space.export",
            json!({"space":sid(2)})
        )
        .await["error"]["code"],
        "access_denied"
    );
    let version = created_space_version(&service, &secret, 50, &sid(1)).await;
    assert_eq!(
        call(
            &service,
            &secret,
            1,
            "space.rename",
            json!({"space":sid(1),"name":"MismatchBase","expected":version})
        )
        .await["status"],
        "ok"
    );
    assert_eq!(
        call(
            &service,
            &secret,
            1,
            "space.import",
            json!({"archive":original["result"]["archive"]})
        )
        .await["error"]["code"],
        "command_mismatch"
    );
    for archive in [
        "".to_owned(),
        "0".into(),
        "GG".into(),
        "é".into(),
        "00".into(),
        "00".repeat(1024 * 1024 + 1),
    ] {
        let denied = call(
            &service,
            &secret,
            2,
            "space.import",
            json!({"archive":archive}),
        )
        .await;
        assert_eq!(denied["error"]["code"], "invalid_request");
    }
    for body in [
        request(
            2,
            "space.import",
            json!({"archive":original["result"]["archive"],"subject":admin.subject()}),
        ),
        request(2, "space.import", json!({"archive":[1,2]})),
        request(
            0,
            "space.import",
            json!({"archive":original["result"]["archive"]}),
        ),
        format!(
            "{{\"id\":{:?},\"operation\":\"space.import\",\"parameters\":{{\"archive\":\"00\",\"archive\":\"00\"}}}}",
            [2; 16]
        ),
    ] {
        assert_eq!(
            post(&service, "space.import", &body, &secret).await["error"]["code"],
            "invalid_request"
        );
    }
    let all = call(
        &service,
        &secret,
        3,
        "space.list",
        json!({"include_trashed":true}),
    )
    .await;
    assert_eq!(all["result"]["spaces"].as_array().unwrap().len(), 1);
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn read_access_can_export_and_import_but_replays_require_current_access() {
    let (dir, storage, service, admin) = super::cards::setup_cards().await;
    let member = Arc::new(PendingAccess::generate().unwrap());
    let (a, m) = (admin.clone(), member.clone());
    storage
        .timed_transact(move |ctx, clock| {
            ctx.issue_access(
                &a.credential(),
                clock,
                &m,
                &GrantScope::Spaces(BTreeMap::from([(sid(1), SpacePermission::Read)])),
                None,
            )
        })
        .await
        .unwrap();
    let secret = key(&member);
    let export = request(1, "space.export", json!({"space":sid(1)}));
    let original = post(&service, "space.export", &export, &secret).await;
    assert_eq!(original["status"], "ok");
    let import = request(
        2,
        "space.import",
        json!({"archive":original["result"]["archive"]}),
    );
    let copied = post(&service, "space.import", &import, &secret).await;
    assert_eq!(copied["status"], "ok");
    let copy = copied["result"]["space"].as_str().unwrap();
    assert_eq!(
        call(
            &service,
            &key(&admin),
            3,
            "space.read",
            json!({"space":copy})
        )
        .await["error"]["code"],
        "access_denied"
    );
    let denied = call(&service,&secret,3,"space.rename",json!({"space":sid(1),"name":"Denied","expected":created_space_version(&service,&secret,4,&sid(1)).await})).await;
    assert_eq!(denied["error"]["code"], "access_denied");
    let replacement = Arc::new(AccessKey::generate().unwrap());
    let (a, m, k) = (admin.clone(), member.clone(), replacement.clone());
    storage
        .timed_transact(move |ctx, clock| {
            ctx.replace_access(
                &a.credential(),
                clock,
                m.subject(),
                &k,
                &GrantScope::Spaces(BTreeMap::from([(sid(1), SpacePermission::Read)])),
                None,
            )
        })
        .await
        .unwrap();
    let secret: String = replacement
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        post(&service, "space.import", &import, &secret).await["error"]["code"],
        "access_denied"
    );
    let cli_export = cli(&dir, &secret, "space.export", &export);
    assert_eq!(cli_export["status"], "ok");
    assert_eq!(cli_export["replayed"], false);
    let (a, m) = (admin.clone(), member.clone());
    storage
        .timed_transact(move |ctx, clock| ctx.revoke_access(&a.credential(), clock, m.subject()))
        .await
        .unwrap();
    assert_eq!(
        post(&service, "space.export", &export, &secret).await["error"]["code"],
        "access_denied"
    );
    assert_eq!(
        post(&service, "space.import", &import, &secret).await["error"]["code"],
        "access_denied"
    );
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn staged_upload_and_summary_list_work_across_http_ipc_cli_and_tls() {
    let (dir, storage, service, admin) = super::cards::setup_cards().await;
    let secret = key(&admin);
    let created = call(
        &service,
        &secret,
        1,
        "card.create",
        json!({
            "space": sid(1), "column": sid(2), "card": sid(3), "title": "Staged", "description": "Payload"
        }),
    )
    .await;
    assert_eq!(created["status"], "ok");
    let exported = call(
        &service,
        &secret,
        2,
        "space.export",
        json!({"space": sid(1)}),
    )
    .await;
    let archive = exported["result"]["archive"].as_str().unwrap();
    let split = (archive.len() / 2) & !1;
    let upload_cli = sid(10);
    let part1 = cli(
        &dir,
        &secret,
        "archive.upload.write",
        &request(
            3,
            "archive.upload.write",
            json!({"upload": upload_cli, "offset": 0, "chunk": &archive[..split], "final": false}),
        ),
    );
    assert_eq!(part1["status"], "ok");
    assert_eq!(part1["result"]["finalized"], false);
    let part2 = cli(
        &dir,
        &secret,
        "archive.upload.write",
        &request(
            4,
            "archive.upload.write",
            json!({"upload": upload_cli, "offset": split / 2, "chunk": &archive[split..], "final": true}),
        ),
    );
    assert_eq!(part2["status"], "ok");
    assert_eq!(part2["result"]["finalized"], true);
    let staged = json!({
        "upload": upload_cli,
        "bytes": part2["result"]["bytes"],
        "sha256": part2["result"]["sha256"],
    });
    let import_body = request(5, "space.import", json!({"upload": staged}));
    let imported: Value =
        serde_json::from_str(&ipc::invoke(&service, "space.import", &import_body, &secret).await)
            .unwrap();
    assert_eq!(imported["status"], "ok");
    assert_eq!(imported["replayed"], false);
    let copy = imported["result"]["space"].as_str().unwrap().to_owned();
    assert_ne!(copy, sid(1));
    assert!(
        !dir.path()
            .join("device.db.uploads")
            .join(format!("{upload_cli}.bin"))
            .exists()
    );

    let replayed = tls_command_with_delayed_reply(&service, &admin, "space.import", &import_body)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(replayed).unwrap(),
        json!({"status": "ok", "replayed": true, "result": imported["result"]})
    );
    let upload_abort = sid(11);
    let staged_abort = post(
        &service,
        "archive.upload.write",
        &request(
            6,
            "archive.upload.write",
            json!({"upload": upload_abort, "offset": 0, "chunk": archive, "final": true}),
        ),
        &secret,
    )
    .await;
    assert_eq!(staged_abort["status"], "ok");
    let aborted = post(
        &service,
        "archive.upload.abort",
        &request(7, "archive.upload.abort", json!({"upload": upload_abort})),
        &secret,
    )
    .await;
    assert_eq!(aborted["status"], "ok");
    assert_eq!(aborted["result"]["deleted"], true);
    let list_summary = call(
        &service,
        &secret,
        8,
        "space.list",
        json!({"include_trashed": true, "include_contents": false}),
    )
    .await;
    assert_eq!(list_summary["status"], "ok");
    let spaces = list_summary["result"]["spaces"].as_array().unwrap();
    assert_eq!(spaces.len(), 2);
    assert!(spaces.iter().all(|item| item.get("contents").is_none()));
    storage.shutdown().await.unwrap();
}

struct ChunkedBody {
    data: Vec<u8>,
    pos: usize,
    step: usize,
}

impl hyper::body::Body for ChunkedBody {
    type Data = axum::body::Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        if self.pos >= self.data.len() {
            return std::task::Poll::Ready(None);
        }
        let end = (self.pos + self.step).min(self.data.len());
        let chunk = axum::body::Bytes::copy_from_slice(&self.data[self.pos..end]);
        self.pos = end;
        std::task::Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))))
    }
}

async fn post_chunked(
    service: &Service,
    operation: &str,
    body: &str,
    secret: &str,
    step: usize,
) -> Value {
    let chunked = ChunkedBody {
        data: body.as_bytes().to_vec(),
        pos: 0,
        step,
    };
    let response = http::router(service.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/commands/{operation}"))
                .header("authorization", format!("Bearer {secret}"))
                .header("content-type", "application/json")
                .body(Body::new(chunked))
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn http_and_tls_streaming_space_import_matches_serde_for_chunked_reordered_escaped_and_invalid_bodies()
 {
    let (_dir, storage, service, admin) = super::cards::setup_cards().await;
    let secret = key(&admin);
    let exported = call(
        &service,
        &secret,
        1,
        "space.export",
        json!({"space": sid(1)}),
    )
    .await;
    assert_eq!(exported["status"], "ok");
    let archive = exported["result"]["archive"].as_str().unwrap().to_owned();

    let created_other = call(
        &service,
        &secret,
        2,
        "space.create",
        json!({"space": sid(2), "name": "Other"}),
    )
    .await;
    assert_eq!(created_other["status"], "ok");
    let other_archive = call(
        &service,
        &secret,
        3,
        "space.export",
        json!({"space": sid(2)}),
    )
    .await["result"]["archive"]
        .as_str()
        .unwrap()
        .to_owned();

    let reordered = format!(
        "{{ \"parameters\" : {{ \"archive\" : \"{archive}\" }} , \"operation\" : \"space.import\" , \"id\" : [10,10,10,10,10,10,10,10,10,10,10,10,10,10,10,10] }}"
    );
    let imported = post_chunked(&service, "space.import", &reordered, &secret, 7).await;
    assert_eq!(imported["status"], "ok");
    assert_eq!(imported["replayed"], false);
    let space_id = imported["result"]["space"].as_str().unwrap().to_owned();

    let replayed = post_chunked(&service, "space.import", &reordered, &secret, 1).await;
    assert_eq!(replayed["status"], "ok");
    assert_eq!(replayed["replayed"], true);
    assert_eq!(replayed["result"]["space"], space_id);

    let mismatched = format!(
        "{{\"id\":[10,10,10,10,10,10,10,10,10,10,10,10,10,10,10,10],\"operation\":\"space.import\",\"parameters\":{{\"archive\":\"{other_archive}\"}}}}"
    );
    let mismatch_reply = post_chunked(&service, "space.import", &mismatched, &secret, 7).await;
    assert_eq!(mismatch_reply["status"], "error");
    assert_eq!(mismatch_reply["error"]["code"], "command_mismatch");

    let first_byte = archive.as_bytes()[0];
    let escaped_body = format!(
        "{{\"id\":[11,11,11,11,11,11,11,11,11,11,11,11,11,11,11,11],\"operation\":\"space.import\",\"parameters\":{{\"archive\":\"\\u00{first_byte:02x}{}\"}}}}",
        &archive[1..]
    );
    let escaped_reply = post_chunked(&service, "space.import", &escaped_body, &secret, 5).await;
    assert_eq!(escaped_reply["status"], "ok");
    assert_eq!(escaped_reply["replayed"], false);

    let invalid_hex = request(12, "space.import", json!({"archive": "zzzz"}));
    let invalid_reply = post_chunked(&service, "space.import", &invalid_hex, &secret, 3).await;
    assert_eq!(invalid_reply["status"], "error");
    assert_eq!(invalid_reply["error"]["code"], "invalid_request");

    let bad_key_reply = post_chunked(&service, "space.import", &invalid_hex, "not-a-key", 3).await;
    assert_eq!(bad_key_reply["status"], "error");
    assert_eq!(bad_key_reply["error"]["code"], "access_denied");

    let odd_hex = request(13, "space.import", json!({"archive": "abc"}));
    assert_eq!(
        post_chunked(&service, "space.import", &odd_hex, &secret, 2).await["error"]["code"],
        "invalid_request"
    );

    let empty_hex = request(14, "space.import", json!({"archive": ""}));
    assert_eq!(
        post_chunked(&service, "space.import", &empty_hex, &secret, 2).await["error"]["code"],
        "invalid_request"
    );

    let dup_archive = format!(
        "{{\"id\":[15,15,15,15,15,15,15,15,15,15,15,15,15,15,15,15],\"operation\":\"space.import\",\"parameters\":{{\"archive\":\"{archive}\",\"archive\":\"{archive}\"}}}}"
    );
    assert_eq!(
        post_chunked(&service, "space.import", &dup_archive, &secret, 11).await["error"]["code"],
        "invalid_request"
    );

    let both_fields = request(
        16,
        "space.import",
        json!({"archive": archive, "upload": {"upload": sid(9), "bytes": 1, "sha256": "0".repeat(64)}}),
    );
    assert_eq!(
        post_chunked(&service, "space.import", &both_fields, &secret, 7).await["error"]["code"],
        "invalid_request"
    );

    let unknown_field = format!(
        "{{\"id\":[17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17],\"operation\":\"space.import\",\"parameters\":{{\"archive\":\"{archive}\",\"extra\":1}}}}"
    );
    assert_eq!(
        post_chunked(&service, "space.import", &unknown_field, &secret, 7).await["error"]["code"],
        "invalid_request"
    );

    let identity = channel::create_identity(&MemoryIdentity::default())
        .await
        .unwrap();
    let pin = identity.fingerprint();
    let listener = network::SecureListener::start(
        "127.0.0.1:0".parse().unwrap(),
        Arc::new(identity),
        http::router(service.clone()),
    )
    .await
    .unwrap();
    let tls_body = request(18, "space.import", json!({"archive": archive}));
    let tls_first = serde_json::to_value(
        network::command(
            listener.address,
            pin,
            "/v1/commands/space.import",
            admin.credential().0,
            tls_body.as_bytes(),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(tls_first["status"], "ok");
    assert_eq!(tls_first["replayed"], false);
    let tls_space = tls_first["result"]["space"].as_str().unwrap().to_owned();

    let tls_replay = serde_json::to_value(
        network::command(
            listener.address,
            pin,
            "/v1/commands/space.import",
            admin.credential().0,
            tls_body.as_bytes(),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(tls_replay["status"], "ok");
    assert_eq!(tls_replay["replayed"], true);
    assert_eq!(tls_replay["result"]["space"], tls_space);

    let read_back = call(
        &service,
        &secret,
        19,
        "space.read",
        json!({"space": tls_space}),
    )
    .await;
    assert_eq!(read_back["status"], "ok");
    let trashed = call(
        &service,
        &secret,
        20,
        "space.trash",
        json!({"space": tls_space, "expected": read_back["result"]["version"]}),
    )
    .await;
    assert_eq!(trashed["status"], "ok");
    let restored = call(
        &service,
        &secret,
        21,
        "space.restore",
        json!({"space": tls_space, "expected": trashed["result"]["version"]}),
    )
    .await;
    assert_eq!(restored["status"], "ok");

    listener.shutdown().await;
    storage.shutdown().await.unwrap();
}
