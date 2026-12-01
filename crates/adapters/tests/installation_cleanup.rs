#![forbid(unsafe_code)]
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use std::{
    future::Future,
    io::Write,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tower::ServiceExt;
use zedone_adapters::{
    Service,
    maintenance::{CleanupSecrets, Maintenance},
};
use zedone_core::{
    error::{CommandError, ErrorCode},
    spaces::SpaceStore,
};
use zedone_storage::{Storage, access::PendingAccess};

struct Secrets {
    fail: AtomicBool,
    calls: AtomicUsize,
}
impl CleanupSecrets for Secrets {
    fn namespace(&self) -> [u8; 32] {
        [7; 32]
    }
    fn erase(&self) -> Pin<Box<dyn Future<Output = Result<(), CommandError>> + Send + '_>> {
        Box::pin(async {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                Err(CommandError {
                    code: ErrorCode::Unavailable,
                })
            } else {
                Ok(())
            }
        })
    }
}
struct Fixture {
    root: tempfile::TempDir,
    path: PathBuf,
    old_db: Storage,
    admin: String,
    owner: String,
    controller: Arc<Maintenance>,
    secrets: Arc<Secrets>,
}
async fn fixture(with_secrets: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zedone.sqlite");
    let db = Storage::open(&path).await.unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    let admin = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let boot = access.clone();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&boot)?;
        ctx.create_space(&"1".repeat(32), "До очистки", boot.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    std::fs::write(
        root.path().join("local-session.json"),
        serde_json::to_vec(&json!({"subject":access.subject(),"key":admin})).unwrap(),
    )
    .unwrap();
    std::fs::write(root.path().join("manual-export.bin"), b"preserved export").unwrap();
    if with_secrets {
        std::fs::write(root.path().join("host-namespace-v1"), [7; 32]).unwrap();
    }
    let controller = Maintenance::open(path.clone(), Some(Service::new(db.clone())), None)
        .await
        .unwrap();
    let owner = controller.local_session().unwrap().key;
    let secrets = Arc::new(Secrets {
        fail: AtomicBool::new(false),
        calls: AtomicUsize::new(0),
    });
    if with_secrets {
        controller.register_cleanup_secrets(secrets.clone());
    }
    Fixture {
        root,
        path,
        old_db: db,
        admin,
        owner,
        controller,
        secrets,
    }
}
fn body(id: u8, parameters: Value) -> Vec<u8> {
    serde_json::to_vec(
        &json!({"id":vec![id;16],"operation":"installation.cleanup","parameters":parameters}),
    )
    .unwrap()
}
async fn direct(f: &Fixture, id: u8, parameters: Value) -> Value {
    serde_json::to_value(
        f.controller
            .dispatch("installation.cleanup", &body(id, parameters), &f.owner)
            .await,
    )
    .unwrap()
}
async fn http(
    controller: Arc<Maintenance>,
    key: &str,
    bytes: Vec<u8>,
    origin: Option<&str>,
) -> Value {
    let mut request = Request::post("/v1/commands/installation.cleanup")
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json");
    if let Some(origin) = origin {
        request = request.header("origin", origin);
    }
    let response = zedone_adapters::http::maintenance_router(controller, None)
        .oneshot(request.body(Body::from(bytes)).unwrap())
        .await
        .unwrap();
    serde_json::from_slice(
        &to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap()
}
async fn state(f: &Fixture) -> Value {
    let value = direct(f, 1, json!({"action":"inspect"})).await;
    assert_eq!(value["status"], "ok", "{value}");
    value["result"].clone()
}
async fn prepare(f: &Fixture, working: bool, copies: bool) -> Value {
    let before = state(f).await;
    let value = direct(f, 2, json!({"action":"prepare","selection":{"working_data":working,"automatic_copies":copies},"expected":before["version"]})).await;
    assert_eq!(value["status"], "ok", "{value}");
    value["result"].clone()
}
fn apply(prepared: &Value) -> Vec<u8> {
    body(
        3,
        json!({"action":"apply","plan":prepared["plan"]["id"],"expected":prepared["version"],"confirm_final_loss":true}),
    )
}

#[tokio::test]
async fn a_second_controller_cannot_block_or_prepare_a_database_owned_by_a_running_service() {
    let f = fixture(false).await;
    let second = Maintenance::open(f.path.clone(), None, None).await.unwrap();
    let before = state(&f).await;
    let result = http(second.clone(), &f.owner, body(11, json!({"action":"prepare","selection":{"working_data":true,"automatic_copies":true},"expected":before["version"]})), None).await;
    assert_eq!(result["status"], "error", "{result}");
    assert!(f.controller.service().is_some());
    assert!(
        f.old_db
            .read(|ctx| Ok(ctx.document(&"1".repeat(32))?.get_heads()))
            .await
            .is_ok()
    );
    assert_eq!(state(&f).await["plan"], Value::Null);
    second.shutdown().await.unwrap();
    f.controller.shutdown().await.unwrap();
}

#[tokio::test]
async fn product_and_delegated_maintenance_access_cannot_inspect_or_prepare_installation_cleanup() {
    let f = fixture(false).await;
    for key in [&f.admin, &"f".repeat(64)] {
        assert_eq!(
            http(
                f.controller.clone(),
                key,
                body(1, json!({"action":"inspect"})),
                None
            )
            .await["error"]["code"],
            "access_denied"
        );
    }
    let inspect = |id, parameters| {
        serde_json::to_vec(
            &json!({"id":vec![id;16],"operation":"maintenance.execute","parameters":parameters}),
        )
        .unwrap()
    };
    let before = serde_json::to_value(
        f.controller
            .dispatch(
                "maintenance.execute",
                &inspect(8, json!({"action":"inspect"})),
                &f.owner,
            )
            .await,
    )
    .unwrap();
    let key = "a1".repeat(32);
    let verifier = zedone_storage::emergency::key_verifier(&key).unwrap();
    let issued = f.controller.dispatch("maintenance.execute", &inspect(9, json!({"action":"issue_access","label":"Recovery only","verifier":verifier,"writable":true,"expires_ms":null,"expected":before["result"]["version"]})), &f.owner).await;
    assert_eq!(serde_json::to_value(issued).unwrap()["status"], "ok");
    assert_eq!(
        http(
            f.controller.clone(),
            &key,
            body(1, json!({"action":"inspect"})),
            None
        )
        .await["error"]["code"],
        "access_denied"
    );
    assert_eq!(
        http(
            f.controller.clone(),
            &f.owner,
            body(1, json!({"action":"inspect"})),
            Some("https://evil.test")
        )
        .await["error"]["code"],
        "access_denied"
    );
    for parameters in [
        json!({"action":"inspect","extra":true}),
        json!({"action":"prepare","selection":{"working_data":true},"expected":before["result"]["version"]}),
    ] {
        assert_eq!(
            http(f.controller.clone(), &f.owner, body(1, parameters), None).await["error"]["code"],
            "invalid_request"
        );
    }
    assert!(f.controller.service().is_some());
    f.controller.shutdown().await.unwrap();
}

#[tokio::test]
async fn prepare_drains_all_storage_handles_and_cancel_reopens_without_deleting_or_replaying_a_new_scope()
 {
    let f = fixture(false).await;
    let before = f
        .old_db
        .read(|ctx| Ok(ctx.document(&"1".repeat(32))?.get_heads()))
        .await
        .unwrap();
    let prepared = prepare(&f, true, true).await;
    assert!(f.controller.service().is_none());
    assert!(f.old_db.read(|_| Ok(())).await.is_err());
    assert!(f.path.is_file());
    let missing = body(
        3,
        json!({"action":"apply","plan":prepared["plan"]["id"],"expected":prepared["version"],"confirm_final_loss":false}),
    );
    assert_eq!(
        http(f.controller.clone(), &f.owner, missing, None).await["error"]["code"],
        "invalid_request"
    );
    let cancelled = direct(
        &f,
        4,
        json!({"action":"cancel","plan":prepared["plan"]["id"],"expected":prepared["version"]}),
    )
    .await;
    assert_eq!(cancelled["result"]["plan"]["phase"], "cancelled");
    assert!(f.controller.service().is_some());
    let checked = Storage::open(&f.path).await.unwrap();
    let after = checked
        .read(|ctx| Ok(ctx.document(&"1".repeat(32))?.get_heads()))
        .await
        .unwrap();
    assert_eq!(after, before);
    checked.shutdown().await.unwrap();
    assert_eq!(
        http(f.controller.clone(), &f.owner, apply(&prepared), None).await["error"]["code"],
        "stale_state"
    );
    assert_eq!(
        std::fs::read(f.root.path().join("manual-export.bin")).unwrap(),
        b"preserved export"
    );
    f.controller.shutdown().await.unwrap();
}

#[tokio::test]
async fn http_local_cli_and_dispatch_share_receipts_across_restart_and_never_clear_new_data() {
    let f = fixture(false).await;
    let prepared = prepare(&f, true, true).await;
    let listener = f.controller.start_loopback().await.unwrap();
    let endpoint = listener.endpoint.clone();
    let keyfile = f.root.path().join("owner-key.json");
    std::fs::write(
        &keyfile,
        serde_json::to_vec(&f.controller.local_session().unwrap()).unwrap(),
    )
    .unwrap();
    let request = apply(&prepared);
    let bytes = request.clone();
    let via_cli = tokio::task::spawn_blocking(move || {
        let binary = std::env::var_os("ZEDONE_TEST_CLI")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_zedone").into());
        let mut child = std::process::Command::new(binary)
            .args([
                "--cleanup-endpoint",
                &endpoint,
                "--key-file",
                keyfile.to_str().unwrap(),
                "--stdin",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&bytes).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    })
    .await
    .unwrap();
    assert_eq!(via_cli["result"]["plan"]["phase"], "completed");
    assert!(!f.path.exists());
    let replay = http(f.controller.clone(), &f.owner, request.clone(), None).await;
    assert_eq!(replay["result"], via_cli["result"]);
    assert_eq!(replay["replayed"], true);
    listener.shutdown().await;
    f.controller.shutdown().await.unwrap();
    let controller = Maintenance::open(f.path.clone(), None, Some("RetryRequired".into()))
        .await
        .unwrap();
    let result = serde_json::to_value(
        controller
            .dispatch("installation.cleanup", &request, &f.owner)
            .await,
    )
    .unwrap();
    assert_eq!(result["result"], via_cli["result"]);
    assert_eq!(result["replayed"], true);
    let inspect = |id, parameters| {
        serde_json::to_vec(
            &json!({"id":vec![id;16],"operation":"maintenance.execute","parameters":parameters}),
        )
        .unwrap()
    };
    let current = serde_json::to_value(
        controller
            .dispatch(
                "maintenance.execute",
                &inspect(8, json!({"action":"inspect"})),
                &f.owner,
            )
            .await,
    )
    .unwrap();
    let result = serde_json::to_value(
        controller
            .dispatch(
                "maintenance.execute",
                &inspect(
                    9,
                    json!({"action":"retry","expected":current["result"]["version"]}),
                ),
                &f.owner,
            )
            .await,
    )
    .unwrap();
    assert_eq!(result["result"]["normal_ready"], true, "{result}");
    controller.shutdown().await.unwrap();
    let db = Storage::open(&f.path).await.unwrap();
    let fresh = Arc::new(PendingAccess::generate().unwrap());
    db.transact(move |ctx| {
        ctx.bootstrap_access(&fresh)?;
        ctx.create_space(&"2".repeat(32), "После очистки", fresh.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
    let before = std::fs::read(&f.path).unwrap();
    let controller = Maintenance::open(f.path.clone(), None, None).await.unwrap();
    assert_eq!(
        http(controller.clone(), &f.owner, request, None).await["replayed"],
        true
    );
    assert_eq!(std::fs::read(&f.path).unwrap(), before);
    assert_eq!(
        std::fs::read(f.root.path().join("manual-export.bin")).unwrap(),
        b"preserved export"
    );
    controller.shutdown().await.unwrap();
    std::fs::remove_file(&f.path).unwrap();
    assert!(Storage::open(&f.path).await.is_err());
    assert!(
        !f.path.exists(),
        "The empty-database allowance is consumed after explicit initialization"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn working_cleanup_erases_all_four_real_os_secret_slots_only_in_its_installation() {
    use zedone_adapters::{
        maintenance::SecretCleaner,
        secrets::{SecretStore, Slot, windows::WindowsSecrets},
    };
    let f = fixture(false).await;
    let namespace = zedone_storage::emergency::key_verifier(&f.owner).unwrap();
    let mut other_namespace = namespace;
    other_namespace[0] ^= 1;
    std::fs::write(f.root.path().join("host-namespace-v1"), namespace).unwrap();
    let store = Arc::new(WindowsSecrets::new(
        namespace,
        &f.root.path().join("own-locks"),
    ));
    let other = WindowsSecrets::new(other_namespace, &f.root.path().join("other-locks"));
    let slots = [
        Slot::PendingPairing,
        Slot::ConnectedPairing,
        Slot::OutgoingInvitation,
        Slot::ChannelIdentity,
    ];
    for slot in slots {
        store.create(slot, b"scoped cleanup probe").await.unwrap();
        other
            .create(slot, b"preserve other installation")
            .await
            .unwrap();
    }
    f.controller
        .register_cleanup_secrets(Arc::new(SecretCleaner::new(namespace, store.clone())));
    let prepared = prepare(&f, true, true).await;
    let result = http(f.controller.clone(), &f.owner, apply(&prepared), None).await;
    for slot in slots {
        let own = store.load(slot).await.unwrap();
        let foreign = other.load(slot).await.unwrap();
        store.remove(slot).await.unwrap();
        other.remove(slot).await.unwrap();
        assert!(own.is_none());
        assert_eq!(
            foreign.as_deref(),
            Some(&b"preserve other installation".to_vec())
        );
    }
    assert_eq!(result["result"]["plan"]["phase"], "completed", "{result}");
    f.controller.shutdown().await.unwrap();
}

#[tokio::test]
async fn unavailable_secret_store_blocks_file_deletion_and_original_apply_can_resume_idempotently()
{
    let f = fixture(true).await;
    f.secrets.fail.store(true, Ordering::SeqCst);
    let prepared = prepare(&f, true, false).await;
    let request = apply(&prepared);
    assert_eq!(
        http(f.controller.clone(), &f.owner, request.clone(), None).await["error"]["code"],
        "unavailable"
    );
    assert!(f.path.exists());
    assert!(f.root.path().join("host-namespace-v1").exists());
    assert_eq!(state(&f).await["plan"]["phase"], "applying");
    f.secrets.fail.store(false, Ordering::SeqCst);
    let result = http(f.controller.clone(), &f.owner, request.clone(), None).await;
    assert_eq!(result["result"]["plan"]["phase"], "completed", "{result}");
    assert!(!f.path.exists());
    assert!(!f.root.path().join("host-namespace-v1").exists());
    assert_eq!(f.secrets.calls.load(Ordering::SeqCst), 2);
    let replay = http(f.controller.clone(), &f.owner, request, None).await;
    assert_eq!(result["result"], replay["result"]);
    assert_eq!(f.secrets.calls.load(Ordering::SeqCst), 2);
    f.controller.shutdown().await.unwrap();
}
