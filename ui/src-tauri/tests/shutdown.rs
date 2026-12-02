#![forbid(unsafe_code)]
use serde_json::json;
use zedone_core::spaces::SpaceStore;

#[tokio::test]
async fn cleanup_retry_reapplies_installation_backup_default_to_the_new_database() {
    let directory = tempfile::tempdir().unwrap();
    let backups = directory.path().join("program/Backups");
    std::fs::create_dir_all(&backups).unwrap();
    std::fs::write(backups.join("foreign.txt"), b"keep").unwrap();
    let shell =
        zedone_shell::open_shell_with_backup_default(directory.path(), Some(backups.clone())).await;
    let key = shell.maintenance_session().unwrap().key;
    async fn call(
        shell: &zedone_shell::Shell,
        key: &str,
        operation: &str,
        id: u8,
        parameters: serde_json::Value,
    ) -> serde_json::Value {
        let result = serde_json::to_value(
            shell
                .dispatch(
                    operation,
                    json!({"id":vec![id;16],"operation":operation,"parameters":parameters})
                        .to_string()
                        .as_bytes(),
                    key,
                )
                .await,
        )
        .unwrap();
        assert_eq!(result["status"], "ok", "{result}");
        result["result"].clone()
    }
    let state = call(
        &shell,
        &key,
        "installation.cleanup",
        1,
        json!({"action":"inspect"}),
    )
    .await;
    let prepared = call(&shell, &key, "installation.cleanup", 2, json!({"action":"prepare","selection":{"working_data":true,"automatic_copies":false},"expected":state["version"]})).await;
    call(&shell, &key, "installation.cleanup", 3, json!({"action":"apply","plan":prepared["plan"]["id"],"expected":prepared["version"],"confirm_final_loss":true})).await;
    let state = call(
        &shell,
        &key,
        "maintenance.execute",
        4,
        json!({"action":"inspect"}),
    )
    .await;
    call(
        &shell,
        &key,
        "maintenance.execute",
        5,
        json!({"action":"retry","expected":state["version"]}),
    )
    .await;
    assert!(shell.current_service().is_some());
    shell.shutdown().await.unwrap();
    let db = zedone_storage::Storage::open(directory.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = std::sync::Arc::new(zedone_storage::access::PendingAccess::generate().unwrap());
    let boot = access.clone();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&boot)?;
        ctx.create_space(&"1".repeat(32), "After cleanup", boot.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    assert!(std::fs::read_dir(&backups).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("zedone-daily-")
    }));
    assert_eq!(std::fs::read(backups.join("foreign.txt")).unwrap(), b"keep");
    assert!(!directory.path().join("zedone.sqlite.backups").exists());
    db.shutdown().await.unwrap();
    let shell =
        zedone_shell::open_shell_with_backup_default(directory.path(), Some(backups.clone())).await;
    let key = shell.maintenance_session().unwrap().key;
    let state = call(
        &shell,
        &key,
        "installation.cleanup",
        6,
        json!({"action":"inspect"}),
    )
    .await;
    let prepared = call(&shell, &key, "installation.cleanup", 7, json!({"action":"prepare","selection":{"working_data":false,"automatic_copies":true},"expected":state["version"]})).await;
    call(&shell, &key, "installation.cleanup", 8, json!({"action":"apply","plan":prepared["plan"]["id"],"expected":prepared["version"],"confirm_final_loss":true})).await;
    assert_eq!(std::fs::read(backups.join("foreign.txt")).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
    shell.shutdown().await.unwrap();
    let db = zedone_storage::Storage::open(directory.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let space = db
        .transact(|ctx| Ok(ctx.space_snapshot(&"1".repeat(32))?))
        .await
        .unwrap();
    assert_eq!(space.names, ["After cleanup"]);
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_drains_accepted_storage_work_before_reopening_database() {
    let directory = tempfile::tempdir().unwrap();
    let db = zedone_storage::Storage::open(directory.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = zedone_storage::access::PendingAccess::generate().unwrap();
    let actor = access.subject().to_owned();
    db.transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    let service = zedone_adapters::Service::new(db.clone()).with_daily_backups();
    let shell =
        zedone_shell::Shell::new(Some(service), directory.path().join("local-session.json"));
    let (started, beginning) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel();
    let accepted = tokio::spawn(async move {
        db.transact(move |ctx| {
            let _ = started.send(());
            released.recv().unwrap();
            Ok(ctx.create_space(&"1".repeat(32), "Saved before shutdown", &actor)?)
        })
        .await
    });
    beginning.await.unwrap();
    let (stopped, ()) = tokio::join!(shell.shutdown(), async {
        release.send(()).unwrap();
    });
    stopped.unwrap();
    assert!(accepted.await.unwrap().is_ok());
    let reopened = zedone_storage::Storage::open(directory.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let value = reopened
        .transact(|ctx| Ok(ctx.space_snapshot(&"1".repeat(32))?))
        .await
        .unwrap();
    assert_eq!(value.names, vec!["Saved before shutdown"]);
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_closes_the_retried_generation_and_refuses_new_maintenance_work() {
    let directory = tempfile::tempdir().unwrap();
    let shell = zedone_shell::open_shell(directory.path()).await;
    let key = shell.maintenance_session().unwrap().key;
    async fn call(
        shell: &zedone_shell::Shell,
        key: &str,
        id: u8,
        parameters: serde_json::Value,
    ) -> serde_json::Value {
        serde_json::to_value(shell.dispatch("maintenance.execute", json!({"id":vec![id;16],"operation":"maintenance.execute","parameters":parameters}).to_string().as_bytes(), key).await).unwrap()
    }
    let initial = call(&shell, &key, 1, json!({"action":"inspect"})).await;
    let entered = call(
        &shell,
        &key,
        2,
        json!({"action":"enter","expected":initial["result"]["version"]}),
    )
    .await;
    assert_eq!(entered["status"], "ok");
    let retried = call(
        &shell,
        &key,
        3,
        json!({"action":"retry","expected":entered["result"]["version"]}),
    )
    .await;
    assert_eq!(retried["status"], "ok");
    assert!(shell.current_service().is_some());
    shell.shutdown().await.unwrap();
    assert!(shell.current_service().is_none());
    let stopped = call(&shell, &key, 4, json!({"action":"inspect"})).await;
    assert_eq!(stopped["error"]["code"], "unavailable");
}

#[tokio::test]
async fn stopped_service_mode_releases_exclusive_ownership_while_old_shell_is_retained() {
    let directory = tempfile::tempdir().unwrap();
    let old = zedone_shell::open_shell(directory.path()).await;
    let key = old.maintenance_session().unwrap().key;
    async fn call(
        shell: &zedone_shell::Shell,
        key: &str,
        id: u8,
        parameters: serde_json::Value,
    ) -> serde_json::Value {
        serde_json::to_value(shell.dispatch("maintenance.execute",json!({"id":vec![id;16],"operation":"maintenance.execute","parameters":parameters}).to_string().as_bytes(),key).await).unwrap()
    }
    let before = call(&old, &key, 1, json!({"action":"inspect"})).await;
    let entered = call(
        &old,
        &key,
        2,
        json!({"action":"enter","expected":before["result"]["version"]}),
    )
    .await;
    assert_eq!(entered["status"], "ok");
    old.shutdown().await.unwrap();
    let fresh = zedone_shell::open_shell(directory.path()).await;
    let inspect = call(&fresh, &key, 3, json!({"action":"inspect"})).await;
    let retried = call(
        &fresh,
        &key,
        4,
        json!({"action":"retry","expected":inspect["result"]["version"]}),
    )
    .await;
    assert_eq!(retried["status"], "ok");
    fresh.shutdown().await.unwrap();
    assert!(old.current_service().is_none());
}

#[tokio::test]
async fn an_unfinished_maintenance_http_body_cannot_hold_shutdown_forever() {
    use tokio::io::AsyncWriteExt;
    let directory = tempfile::tempdir().unwrap();
    let shell = zedone_shell::open_shell(directory.path()).await;
    let key = shell.maintenance_session().unwrap().key;
    let view=serde_json::to_value(shell.dispatch("maintenance.execute",json!({"id":vec![9;16],"operation":"maintenance.execute","parameters":{"action":"inspect"}}).to_string().as_bytes(),&key).await).unwrap();
    let endpoint = view["result"]["endpoint"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap();
    let mut client = tokio::net::TcpStream::connect(endpoint).await.unwrap();
    client.write_all(format!("POST /v1/commands/maintenance.execute HTTP/1.1\r\nHost: {endpoint}\r\nContent-Type: application/json\r\nContent-Length: 4096\r\n\r\n{{").as_bytes()).await.unwrap();
    tokio::task::yield_now().await;
    tokio::time::timeout(std::time::Duration::from_secs(20), shell.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert!(shell.current_service().is_none());
    drop(client);
}
