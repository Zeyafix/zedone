#![cfg(windows)]
#![forbid(unsafe_code)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use zedone_adapters::secrets::{SecretStore, Slot};
use zedone_core::{
    backup_catalog::InspectBackupFolders,
    cards::{CreateCard, EditCard, ListCards, TrashCard},
    columns::CreateColumn,
    spaces::CreateSpace,
    wire::CommandResponse,
};
use zedone_shell::{
    application::{Action, Browser, SystemBrowser},
    desktop,
    instance::Instance,
    windows_host::{
        dialogs::probe_com_dialogs_ready,
        tray_icon::{ID_TRAY_HIDE, ID_TRAY_OPEN, ID_TRAY_STOP},
        window::{
            detect_system_theme, parse_apps_use_light_theme, run_with_ready_hook,
            run_with_theme_source_and_ready_hook,
        },
    },
};
use zedone_storage::client_state::{ClientStateStore, EditorDraft};
use zedone_ui::{
    DialogOutcome, HostBridge, HostSessionState, NativeSession, Theme, UiAction, random_command_id,
};

struct SecretsCleanupGuard {
    directory: PathBuf,
}

impl Drop for SecretsCleanupGuard {
    fn drop(&mut self) {
        let directory = self.directory.clone();
        let _ = std::thread::spawn(move || {
            if let Ok(Some(namespace)) =
                zedone_adapters::device_host::existing_namespace(&directory)
            {
                let store = zedone_adapters::secrets::windows::WindowsSecrets::new(
                    namespace,
                    &directory.join("host-locks"),
                );
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(async {
                        for slot in Slot::ALL {
                            let _ = store.remove(slot).await;
                        }
                    });
                }
            }
        })
        .join();
    }
}

fn raw_http_request(
    address: SocketAddr,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
) -> (u16, String, String) {
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut frame = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in extra_headers {
        frame.push_str(&format!("{name}: {value}\r\n"));
    }
    frame.push_str("\r\n");
    frame.push_str(body);
    stream.write_all(frame.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, payload) = text.split_once("\r\n\r\n").unwrap();
    let status = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    (status, head.to_owned(), payload.to_owned())
}

fn post_agent_command(address: SocketAddr, operation: &str, key: &str, body: &str) -> Value {
    let auth = format!("Bearer {key}");
    let (status, head, payload) = raw_http_request(
        address,
        "POST",
        &format!("/v1/commands/{operation}"),
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        body,
    );
    assert_eq!(status, 200, "{head}");
    serde_json::from_str(&payload).unwrap()
}

fn wait_until(timeout: Duration, mut predicate: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    predicate()
}

fn seed_board(directory: &Path) -> (String, String, String, String, String) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let storage = zedone_storage::Storage::open(directory.join("zedone.sqlite"))
            .await
            .unwrap();
        let access = zedone_storage::access::PendingAccess::generate().unwrap();
        let subject = access.subject().to_owned();
        let key: String = access
            .credential()
            .0
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        storage
            .transact(move |ctx| ctx.bootstrap_access(&access))
            .await
            .unwrap();
        let service = zedone_adapters::Service::new(storage.clone());
        let space = "1".repeat(32);
        let col1 = "2".repeat(32);
        let col2 = "3".repeat(32);
        let card1 = "4".repeat(32);
        assert!(matches!(
            service
                .execute(
                    [1; 16],
                    CreateSpace {
                        space: space.clone(),
                        name: "Native Board".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            service
                .execute(
                    [2; 16],
                    CreateColumn {
                        space: space.clone(),
                        column: col1.clone(),
                        name: "Inbox".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            service
                .execute(
                    [3; 16],
                    CreateColumn {
                        space: space.clone(),
                        column: col2.clone(),
                        name: "Done".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        assert!(matches!(
            service
                .execute(
                    [4; 16],
                    CreateCard {
                        space: space.clone(),
                        column: col1.clone(),
                        card: card1.clone(),
                        title: "Initial Card".to_owned(),
                        description: "First line\nSecond line".to_owned(),
                    },
                    &key,
                )
                .await,
            CommandResponse::Ok(_)
        ));
        storage.shutdown().await.unwrap();
        std::fs::write(
            directory.join("local-session.json"),
            serde_json::to_vec(&json!({ "subject": subject, "key": key })).unwrap(),
        )
        .unwrap();
        (key, space, col1, col2, card1)
    })
}

#[test]
fn native_windows_host_lifecycle_tray_focus_keyboard_uia_resize_dpi_and_agent_sync() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = SecretsCleanupGuard {
        directory: dir.path().to_path_buf(),
    };
    let (key, space, col1, _col2, _card1) = seed_board(dir.path());
    let hook_key = key.clone();
    let hook_space = space.clone();
    let dir_path = dir.path().to_path_buf();
    let (err_tx, err_rx) = mpsc::channel::<Result<(), String>>();

    let run_result = run_with_theme_source_and_ready_hook(
        dir.path().to_path_buf(),
        false,
        || Theme::Light,
        move |handle| {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let key = hook_key;
                let space = hook_space;
                assert!(handle.tray_active());
                assert!(!handle.is_visible());

                let status = handle
                    .runtime
                    .block_on(desktop::control(&dir_path, Action::Status, None))
                    .unwrap();
                let address: SocketAddr = status["url"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("http://")
                    .unwrap()
                    .parse()
                    .unwrap();

                for asset_path in ["/", "/app.js", "/index.css"] {
                    let (code, _, body) = raw_http_request(address, "GET", asset_path, &[], "");
                    assert_eq!(code, 200);
                    let parsed: Value = serde_json::from_str(&body).unwrap();
                    assert_eq!(parsed["error"]["code"], "invalid_request");
                }
                let (origin_code, _, _) = raw_http_request(
                    address,
                    "POST",
                    "/v1/commands/space.list",
                    &[("Origin", "http://127.0.0.1:12345")],
                    "{}",
                );
                assert_eq!(origin_code, 403);

                let denied = post_agent_command(
                address,
                "space.list",
                &"0".repeat(64),
                &json!({"id": vec![9u8; 16], "operation": "space.list", "parameters": {"include_trashed": false}}).to_string(),
            );
                assert_eq!(denied["error"]["code"], "access_denied");

                let hidden_card_id = "5".repeat(32);
                let created_hidden = post_agent_command(
                    address,
                    "card.create",
                    &key,
                    &json!({
                        "id": vec![10u8; 16],
                        "operation": "card.create",
                        "parameters": {
                            "space": space,
                            "column": col1,
                            "card": hidden_card_id,
                            "title": "Created while hidden",
                            "description": "Agent wrote with window closed"
                        }
                    })
                    .to_string(),
                );
                assert_eq!(created_hidden["status"], "ok");

                handle
                    .runtime
                    .block_on(desktop::control(&dir_path, Action::Open, None))
                    .unwrap();
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.is_visible()
                        && handle.current_frame().is_some_and(|f| {
                            f.semantics
                                .iter()
                                .any(|n| n.label == "Created while hidden")
                        })
                }));

                let uia = handle.inspect_uia(Some("Переключить тему: Тёмная"));
                assert!(uia.root_name.contains("Native Board"));
                assert!(uia.children.iter().any(|c| c.invokable));
                assert!(
                    uia.children
                        .iter()
                        .any(|c| c.name == "Created while hidden")
                );
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.theme == Theme::Dark)
                }));

                let _ = handle.inspect_uia(Some("Переключить тему: Светлая"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.theme == Theme::Light)
                }));

                handle.post_key(0x09);
                assert!(wait_until(Duration::from_secs(3), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.semantics.iter().any(|n| n.focused))
                }));
                let first_focused = handle
                    .current_frame()
                    .unwrap()
                    .semantics
                    .iter()
                    .find(|n| n.focused)
                    .map(|n| n.id);
                handle.post_key(0x09);
                assert!(wait_until(Duration::from_secs(3), || {
                    handle
                        .current_frame()
                        .and_then(|f| f.semantics.iter().find(|n| n.focused).map(|n| n.id))
                        != first_focused
                }));

                let before_paints = handle.paint_count();
                handle.resize(960, 640);
                assert!(wait_until(Duration::from_secs(3), || {
                    handle.paint_count() > before_paints
                        && handle
                            .current_frame()
                            .is_some_and(|f| (f.width - 960.0).abs() < 40.0)
                }));

                handle.simulate_dpi_change(144, 1440, 960);
                assert!(wait_until(Duration::from_secs(3), || {
                    (handle.current_dpi() - 144.0).abs() < 0.5
                }));
                let scaled_frame = handle.current_frame().unwrap();
                assert!(scaled_frame.width < 1100.0);

                handle.simulate_dpi_change(96, 1280, 800);
                assert!(wait_until(Duration::from_secs(3), || {
                    (handle.current_dpi() - 96.0).abs() < 0.5
                }));

                handle.post_close();
                assert!(wait_until(Duration::from_secs(3), || !handle.is_visible()));
                let status_while_hidden = handle
                    .runtime
                    .block_on(desktop::control(&dir_path, Action::Status, None))
                    .unwrap();
                assert_eq!(status_while_hidden["stopping"], false);

                let second_card_id = "6".repeat(32);
                let created_second = post_agent_command(
                    address,
                    "card.create",
                    &key,
                    &json!({
                        "id": vec![11u8; 16],
                        "operation": "card.create",
                        "parameters": {
                            "space": space,
                            "column": col1,
                            "card": second_card_id,
                            "title": "Second hidden card",
                            "description": "Created after WM_CLOSE"
                        }
                    })
                    .to_string(),
                );
                assert_eq!(created_second["status"], "ok");

                handle.post_tray_command(ID_TRAY_OPEN);
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.is_visible()
                        && handle.current_frame().is_some_and(|f| {
                            f.semantics.iter().any(|n| n.label == "Second hidden card")
                        })
                }));

                handle.post_tray_command(ID_TRAY_HIDE);
                assert!(wait_until(Duration::from_secs(3), || !handle.is_visible()));

                handle.post_tray_command(ID_TRAY_STOP);
            }));
            let _ = err_tx.send(outcome.map_err(|_| "live host hook panicked".to_owned()));
        },
    );

    assert!(run_result.is_ok(), "host failed: {run_result:?}");
    let hook_res = err_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(hook_res.is_ok(), "{hook_res:?}");

    assert!(!dir.path().join("zedone.instance.json").exists());
    let reacquired = Instance::acquire(dir.path()).unwrap();
    drop(reacquired);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let reopened = zedone_shell::open_shell(dir.path()).await;
        let client = reopened.command_client();
        let CommandResponse::Ok(cards) = client
            .execute(
                random_command_id(),
                ListCards {
                    space,
                    include_trashed: false,
                },
                &key,
            )
            .await
        else {
            panic!("expected cards after shutdown");
        };
        let titles: Vec<&str> = cards
            .result
            .cards
            .iter()
            .filter_map(|c| c.titles.first().map(String::as_str))
            .collect();
        assert!(titles.contains(&"Created while hidden"));
        assert!(titles.contains(&"Second hidden card"));
        reopened.shutdown().await.unwrap();
    });
}

#[test]
fn desktop_binary_second_launch_no_browser_agent_endpoints_and_clean_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = SecretsCleanupGuard {
        directory: dir.path().to_path_buf(),
    };
    let (key, space, col1, _col2, _card1) = seed_board(dir.path());
    let bin = env!("CARGO_BIN_EXE_zedone-desktop");

    let mut host = Command::new(bin)
        .args(["--data-directory"])
        .arg(dir.path())
        .arg("--no-browser")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let stdout = host.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(Duration::from_secs(15)).unwrap();
    let address: SocketAddr = line
        .trim()
        .strip_prefix("http://")
        .expect("expected loopback URL")
        .parse()
        .unwrap();

    let (code, _, root_body) = raw_http_request(address, "GET", "/", &[], "");
    assert_eq!(code, 200);
    let parsed_root: Value = serde_json::from_str(&root_body).unwrap();
    assert_eq!(parsed_root["error"]["code"], "invalid_request");

    let second_headless = Command::new(bin)
        .args(["--data-directory"])
        .arg(dir.path())
        .arg("--no-browser")
        .status()
        .unwrap();
    assert!(second_headless.success());

    let second_open = Command::new(bin)
        .args(["--data-directory"])
        .arg(dir.path())
        .status()
        .unwrap();
    assert!(second_open.success());

    let card_res = post_agent_command(
        address,
        "card.create",
        &key,
        &json!({
            "id": vec![21u8; 16],
            "operation": "card.create",
            "parameters": {
                "space": space,
                "column": col1,
                "card": "7".repeat(32),
                "title": "Agent with native window open",
                "description": "Shared service"
            }
        })
        .to_string(),
    );
    assert_eq!(card_res["status"], "ok");

    let denied_stop = Command::new(bin)
        .args(["--data-directory"])
        .arg(dir.path())
        .args(["--control", "stop", "--key-file"])
        .arg(dir.path().join("local-session.json"))
        .output()
        .unwrap();
    assert!(!denied_stop.status.success());

    let status_out = Command::new(bin)
        .args(["--data-directory"])
        .arg(dir.path())
        .args(["--control", "status"])
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let status_json: Value = serde_json::from_slice(&status_out.stdout).unwrap();
    assert_eq!(status_json["stopping"], false);

    let stop_out = Command::new(bin)
        .args(["--data-directory"])
        .arg(dir.path())
        .args(["--control", "stop"])
        .output()
        .unwrap();
    assert!(stop_out.status.success());

    let exited = wait_until(Duration::from_secs(15), || {
        host.try_wait().unwrap().is_some()
    });
    if !exited {
        let _ = host.kill();
    }
    let exit_status = host.wait().unwrap();
    assert!(exit_status.success());
    assert!(!dir.path().join("zedone.instance.json").exists());
}

struct SimulatedDialogBridge {
    state: HostSessionState,
    store: ClientStateStore,
    folder_outcome: DialogOutcome<String>,
    open_outcome: DialogOutcome<Vec<u8>>,
    save_outcome: DialogOutcome<String>,
}

impl HostBridge for SimulatedDialogBridge {
    fn session_state(&self) -> HostSessionState {
        self.state.clone()
    }

    fn client_state_store(&self) -> Option<ClientStateStore> {
        Some(self.store.clone())
    }

    fn select_backup_folder(&self) -> DialogOutcome<String> {
        self.folder_outcome.clone()
    }

    fn open_archive_file(&self) -> DialogOutcome<Vec<u8>> {
        self.open_outcome.clone()
    }

    fn save_archive_file(&self, _suggested_name: &str, _bytes: &[u8]) -> DialogOutcome<String> {
        self.save_outcome.clone()
    }

    fn request_hide_window(&self) {}
}

#[tokio::test]
async fn native_com_dialogs_persisted_backup_paths_secrets_and_restart_discovery() {
    probe_com_dialogs_ready().unwrap();

    let browser_err = SystemBrowser.open("http://127.0.0.1:41731").unwrap_err();
    assert_eq!(browser_err.kind(), std::io::ErrorKind::Unsupported);

    let dir = tempfile::tempdir().unwrap();
    let default_backups_dir = tempfile::tempdir().unwrap();
    let backup_dir = tempfile::tempdir().unwrap();
    let _cleanup = SecretsCleanupGuard {
        directory: dir.path().to_path_buf(),
    };
    let custom_backups = backup_dir.path().join("PersistedBackups");
    std::fs::create_dir_all(&custom_backups).unwrap();
    let custom_backups_str = custom_backups.to_string_lossy().into_owned();

    let shell = std::sync::Arc::new(
        zedone_shell::open_shell_with_backup_default(
            dir.path(),
            Some(std::fs::canonicalize(default_backups_dir.path()).unwrap()),
        )
        .await,
    );
    let bridge = zedone_shell::windows_host::ShellHostBridge::new(shell.clone(), None);
    let mut setup = zedone_ui::NativeSession::new("ZeDone", shell.command_client(), None);
    setup
        .apply_action(zedone_ui::UiAction::BootstrapAccess, &bridge)
        .await
        .unwrap();
    let zedone_ui::HostSessionState::Configured {
        credential: cred, ..
    } = bridge.session_state()
    else {
        panic!("bootstrap")
    };
    assert!(dir.path().join("local-session.json").is_file());
    setup.shutdown().await;
    drop(bridge);

    let client = shell.command_client();
    let space = "a".repeat(32);
    let col = "b".repeat(32);
    let card = "c".repeat(32);
    assert!(matches!(
        client
            .execute(
                [1; 16],
                CreateSpace {
                    space: space.clone(),
                    name: "Backup Space".to_owned(),
                },
                &cred.key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    assert!(matches!(
        client
            .execute(
                [2; 16],
                CreateColumn {
                    space: space.clone(),
                    column: col.clone(),
                    name: "Col".to_owned(),
                },
                &cred.key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    let created = match client
        .execute(
            [3; 16],
            CreateCard {
                space: space.clone(),
                column: col.clone(),
                card: card.clone(),
                title: "Persisted".to_owned(),
                description: "Body".to_owned(),
            },
            &cred.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("create card failed: {err:?}"),
    };

    let service = shell.current_service().unwrap();
    let _default_folder = service
        .select_backup_folder(&cred.key, None, true)
        .await
        .unwrap();
    let selected_folder = service
        .select_backup_folder(&cred.key, Some(custom_backups_str.clone()), true)
        .await
        .unwrap();
    assert!(selected_folder.writable);

    let store = shell.client_state_store().unwrap();
    let scope = shell.client_scope(&cred.subject).unwrap();
    let mut session = NativeSession::new("ZeDone", client.clone(), Some(store.clone()));
    let cancel_bridge = SimulatedDialogBridge {
        state: HostSessionState::Configured {
            credential: cred.clone(),
            scope: Some(scope.clone()),
        },
        store: store.clone(),
        folder_outcome: DialogOutcome::Cancelled,
        open_outcome: DialogOutcome::Cancelled,
        save_outcome: DialogOutcome::Unavailable,
    };
    session.refresh(&cancel_bridge).await.unwrap();
    assert!(
        session
            .apply_action(UiAction::SelectBackupFolder, &cancel_bridge)
            .await
            .unwrap()
    );
    assert!(
        session
            .apply_action(UiAction::ImportArchive, &cancel_bridge)
            .await
            .unwrap()
    );
    assert!(
        session
            .apply_action(UiAction::ExportArchive, &cancel_bridge)
            .await
            .is_err()
    );

    store
        .save_draft(
            &scope,
            &EditorDraft {
                id: card.clone(),
                subject: cred.subject.clone(),
                space: space.clone(),
                card: card.clone(),
                version: created.version,
                title: "Unsaved across restart".to_owned(),
                description: "Draft persisted".to_owned(),
                saved_title: "Persisted".to_owned(),
                saved_description: "Body".to_owned(),
            },
            None,
        )
        .unwrap();

    let backup_ready_deadline = Instant::now() + Duration::from_secs(10);
    let mut daily_ready = false;
    while Instant::now() < backup_ready_deadline {
        if let CommandResponse::Ok(inspect) = client
            .execute(
                random_command_id(),
                zedone_core::backups::InspectDailyBackups {
                    space: space.clone(),
                },
                &cred.key,
            )
            .await
            && !inspect.result.copies.is_empty()
        {
            daily_ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(daily_ready, "expected initial daily backup copy");

    let CommandResponse::Ok(loc_before) = client
        .execute(
            [28; 16],
            zedone_core::backup_catalog::InspectBackupLocation {},
            &cred.key,
        )
        .await
    else {
        panic!("inspect backup location failed");
    };
    let loc_after = match client
        .execute(
            [29; 16],
            zedone_core::backup_catalog::ChangeBackupLocation {
                folder: selected_folder.id.clone(),
                expected: loc_before.result.version,
            },
            &cred.key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok,
        CommandResponse::Error(err) => panic!("change backup location failed: {err:?}"),
    };
    assert_eq!(loc_after.result.folder, selected_folder.label);
    assert!(!loc_after.result.is_default);

    let namespace = zedone_adapters::device_host::namespace(dir.path()).unwrap();
    let secret_store = zedone_adapters::secrets::windows::WindowsSecrets::new(
        namespace,
        &dir.path().join("host-locks"),
    );
    secret_store
        .create(Slot::ChannelIdentity, b"native-windows-secret-check")
        .await
        .unwrap();

    session.shutdown().await;
    shell.shutdown().await.unwrap();
    drop(shell);

    let restarted = zedone_shell::open_shell_with_backup_default(
        dir.path(),
        Some(std::fs::canonicalize(default_backups_dir.path()).unwrap()),
    )
    .await;
    let restarted_client = restarted.command_client();
    let CommandResponse::Ok(restarted_loc) = restarted_client
        .execute(
            [30; 16],
            zedone_core::backup_catalog::InspectBackupLocation {},
            &cred.key,
        )
        .await
    else {
        panic!("expected backup location after restart");
    };
    assert_eq!(restarted_loc.result.folder, selected_folder.label);
    assert!(!restarted_loc.result.is_default);
    let CommandResponse::Ok(folders) = restarted_client
        .execute(random_command_id(), InspectBackupFolders {}, &cred.key)
        .await
    else {
        panic!("expected backup folders after restart");
    };
    assert!(
        folders
            .result
            .folders
            .iter()
            .any(|f| { f.label.to_ascii_lowercase().contains("persistedbackups") })
    );

    let CommandResponse::Ok(catalog) = restarted_client
        .execute(
            [31u8; 16],
            zedone_core::backup_catalog::CatalogFolder {
                folder: selected_folder.id,
            },
            &cred.key,
        )
        .await
    else {
        panic!("expected backup catalog after restart");
    };
    assert!(
        !catalog.result.copies.is_empty(),
        "expected discovered backups after restart"
    );

    let namespace_after = zedone_adapters::device_host::existing_namespace(dir.path())
        .unwrap()
        .expect("persisted namespace");
    let secret_after = zedone_adapters::secrets::windows::WindowsSecrets::new(
        namespace_after,
        &dir.path().join("host-locks"),
    );
    assert_eq!(
        secret_after
            .load(Slot::ChannelIdentity)
            .await
            .unwrap()
            .as_deref()
            .map(Vec::as_slice),
        Some(b"native-windows-secret-check".as_slice())
    );

    let restored_draft = restarted
        .client_state_store()
        .unwrap()
        .load_draft(&scope, &card)
        .unwrap()
        .expect("draft after restart");
    assert_eq!(restored_draft.title, "Unsaved across restart");

    restarted.shutdown().await.unwrap();
}

fn seed_219_workload(directory: &Path, count: usize) -> (String, String, Vec<String>, String) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let storage = zedone_storage::Storage::open(directory.join("zedone.sqlite"))
            .await
            .unwrap();
        let access = zedone_storage::access::PendingAccess::generate().unwrap();
        let subject = access.subject().to_owned();
        let secret = access.credential().0.to_vec();
        let key: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        let space = format!("{:032x}", 0x2190u64 + count as u64);
        let space_for_tx = space.clone();
        let (columns, first_card_id) = storage
            .timed_transact(move |ctx, clock| {
                ctx.bootstrap_access(&access)?;
                let credential = zedone_core::access::Credential(&secret);
                zedone_core::spaces::create(
                    ctx,
                    &credential,
                    clock,
                    &zedone_core::wire::CommandRequest {
                        id: random_command_id(),
                        operation: <CreateSpace as zedone_core::command::Command>::NAME.into(),
                        parameters: CreateSpace {
                            space: space_for_tx.clone(),
                            name: if count == 1000 {
                                "k1".to_owned()
                            } else {
                                "small".to_owned()
                            },
                        },
                    },
                )?;
                let mut columns = Vec::with_capacity(10);
                for c in 0..10usize {
                    let col_id = format!("{:032x}", 0x2191_0000u64 + c as u64);
                    zedone_core::columns::create(
                        ctx,
                        &credential,
                        clock,
                        &zedone_core::wire::CommandRequest {
                            id: random_command_id(),
                            operation: <CreateColumn as zedone_core::command::Command>::NAME.into(),
                            parameters: CreateColumn {
                                space: space_for_tx.clone(),
                                column: col_id.clone(),
                                name: format!("Колонка {}", c + 1),
                            },
                        },
                    )?;
                    columns.push(col_id);
                }
                let mut first_card_id = String::new();
                for i in 0..count {
                    let card_id = format!("{:032x}", 0x2192_0000u64 + i as u64);
                    if i == 0 {
                        first_card_id = card_id.clone();
                    }
                    let lines = if i % 10 == 0 { 200 } else { 20 };
                    let title = format!("Карточка {i:05} P09 k1");
                    let description = (1..=lines)
                        .map(|line| {
                            format!(
                                "{line:03} Контрольная заметка P09.01: мысли, задачи и точный исходный текст {i:05}."
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let col_idx = i % 10;
                    let edits = if (i / 10).is_multiple_of(5) { 10 } else { 0 };
                    let trash = i % 10 == 9;
                    let mut current = zedone_core::cards::create(
                        ctx,
                        &credential,
                        clock,
                        &zedone_core::wire::CommandRequest {
                            id: random_command_id(),
                            operation: <CreateCard as zedone_core::command::Command>::NAME.into(),
                            parameters: CreateCard {
                                space: space_for_tx.clone(),
                                column: columns[col_idx].clone(),
                                card: card_id.clone(),
                                title: title.clone(),
                                description: description.clone(),
                            },
                        },
                    )?
                    .result;
                    for edit in 1..=edits {
                        current = zedone_core::cards::edit(
                            ctx,
                            &credential,
                            clock,
                            &zedone_core::wire::CommandRequest {
                                id: random_command_id(),
                                operation: <EditCard as zedone_core::command::Command>::NAME.into(),
                                parameters: EditCard {
                                    space: space_for_tx.clone(),
                                    card: card_id.clone(),
                                    title: format!("{title} · {edit}"),
                                    description: description.clone(),
                                    expected: current.version,
                                },
                            },
                        )?
                        .result;
                    }
                    if trash {
                        zedone_core::cards::trash(
                            ctx,
                            &credential,
                            clock,
                            &zedone_core::wire::CommandRequest {
                                id: random_command_id(),
                                operation: <TrashCard as zedone_core::command::Command>::NAME
                                    .into(),
                                parameters: TrashCard {
                                    space: space_for_tx.clone(),
                                    card: card_id,
                                    expected: current.version,
                                },
                            },
                        )?;
                    }
                }
                Ok((columns, first_card_id))
            })
            .await
            .unwrap();
        storage.shutdown().await.unwrap();
        std::fs::write(
            directory.join("local-session.json"),
            serde_json::to_vec(&json!({ "subject": subject, "key": key })).unwrap(),
        )
        .unwrap();
        (key, space, columns, first_card_id)
    })
}

#[test]
fn native_windows_219_scenarios_virtualization_and_agent_parity() {
    for count in [10usize, 1000usize] {
        let dir = tempfile::tempdir().unwrap();
        let _cleanup = SecretsCleanupGuard {
            directory: dir.path().to_path_buf(),
        };
        let (key, space, columns, first_card_id) = seed_219_workload(dir.path(), count);
        let dir_path = dir.path().to_path_buf();
        let (err_tx, err_rx) = mpsc::channel::<Result<(), String>>();
        let expected_active = count - count / 10;

        let run_result = run_with_ready_hook(dir.path().to_path_buf(), true, move |handle| {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                assert!(wait_until(Duration::from_secs(10), || {
                    handle.is_visible()
                        && handle
                            .current_frame()
                            .is_some_and(|f| f.telemetry.total_cards == expected_active)
                }));

                let initial = handle.current_frame().unwrap();
                assert_eq!(initial.telemetry.total_columns, 10);
                assert_eq!(initial.telemetry.total_cards, expected_active);
                assert!(initial.telemetry.offscreen_columns_skipped >= 5);
                if count == 1000 {
                    assert!(initial.telemetry.offscreen_cards_skipped >= 850);
                    assert!(initial.telemetry.visible_cards < 40);
                }

                std::thread::sleep(Duration::from_millis(200));
                let idle_before = handle.paint_count();
                std::thread::sleep(Duration::from_millis(200));
                assert_eq!(handle.paint_count(), idle_before);

                if count != 1000 {
                    return;
                }

                let status = handle
                    .runtime
                    .block_on(desktop::control(&dir_path, Action::Status, None))
                    .unwrap();
                let address: SocketAddr = status["url"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("http://")
                    .unwrap()
                    .parse()
                    .unwrap();

                let first_title = "Карточка 00000 P09 k1 · 10";
                let _ = handle.inspect_uia(Some(&format!("Отметить выполненной: «{first_title}»")));
                assert!(wait_until(Duration::from_secs(5), || {
                    let read = post_agent_command(
                        address,
                        "card.read",
                        &key,
                        &json!({
                            "id": random_command_id().to_vec(),
                            "operation": "card.read",
                            "parameters": { "space": space, "card": first_card_id }
                        })
                        .to_string(),
                    );
                    read["status"] == "ok" && read["result"]["completed"] == json!([true])
                }));

                let _ = handle.inspect_uia(Some(&format!("Переместить «{first_title}» вправо")));
                assert!(wait_until(Duration::from_secs(5), || {
                    let read = post_agent_command(
                        address,
                        "card.read",
                        &key,
                        &json!({
                            "id": random_command_id().to_vec(),
                            "operation": "card.read",
                            "parameters": { "space": space, "card": first_card_id }
                        })
                        .to_string(),
                    );
                    read["status"] == "ok" && read["result"]["columns"] == json!([columns[1]])
                }));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.current_frame().is_some_and(|f| {
                        f.semantics
                            .iter()
                            .any(|n| n.label == format!("Переместить «{first_title}» влево"))
                    })
                }));

                let _ = handle.inspect_uia(Some(first_title));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.current_frame().is_some_and(|f| {
                        f.editor
                            .as_ref()
                            .is_some_and(|e| e.description.lines().count() == 200)
                    })
                }));

                let _ = handle.inspect_uia(Some("Просмотр Markdown"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.editor.as_ref().is_some_and(|e| e.read_only_preview))
                }));
                let _ = handle.inspect_uia(Some("Вернуться к редактированию"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.editor.as_ref().is_some_and(|e| !e.read_only_preview))
                }));
                let _ = handle.inspect_uia(Some("История карточки"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.current_frame().is_some_and(|f| {
                        f.semantics
                            .iter()
                            .any(|n| n.label.starts_with("Восстановить версию"))
                    })
                }));
                let _ = handle.inspect_uia(Some("Вернуться к карточке"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.current_frame().is_some_and(|f| {
                        f.semantics.iter().any(|n| n.label == "Отмена")
                            && !f
                                .semantics
                                .iter()
                                .any(|n| n.label.starts_with("Восстановить версию"))
                    })
                }));
                let _ = handle.inspect_uia(Some("Отмена"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.current_frame().is_some_and(|f| f.editor.is_none())
                }));

                for (button, expected) in [
                    ("Настройки", "Лицензии и авторство"),
                    ("Лицензии и авторство", "Сторонние компоненты"),
                    ("Назад", "Обновления"),
                    ("Резервные копии и восстановление", "Папки и каталог копий"),
                    ("Назад", "Очистка установки"),
                    ("Назад", "Список пространств"),
                    ("Доступ, устройства и конфликты", "Устройства и сопряжение"),
                    ("Устройства и сопряжение", "Начать приём подключений"),
                    ("Назад", "Ключи доступа"),
                    ("Ключи доступа", "Выдать ключ"),
                    ("Назад", "Конфликты"),
                    ("Назад", "Список пространств"),
                ] {
                    let _ = handle.inspect_uia(Some(button));
                    assert!(
                        wait_until(Duration::from_secs(5), || handle
                            .current_frame()
                            .is_some_and(|f| f.semantics.iter().any(|n| n.label == expected))),
                        "missing {expected}"
                    );
                }
                let _ = handle.inspect_uia(Some("Масштаб шрифта: 100%"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.telemetry.font_scale_pct == 125)
                }));

                handle.resize(360, 640);
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.width <= 380.0 && f.telemetry.visible_columns <= 2)
                }));
            }));
            handle.post_tray_command(ID_TRAY_STOP);
            let _ =
                err_tx.send(outcome.map_err(|_| format!("219 hook panicked for count={count}")));
        });

        assert!(
            run_result.is_ok(),
            "host failed for count={count}: {run_result:?}"
        );
        let hook_res = err_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(hook_res.is_ok(), "{hook_res:?}");
    }
}

async fn press_setting(session: &mut NativeSession, bridge: &dyn HostBridge, label: &str) {
    for _ in 0..50 {
        let frame = session.engine.render_now();
        if let Some(node) = frame
            .semantics
            .iter()
            .find(|n| n.focusable && n.label == label)
        {
            assert!(
                session
                    .apply_action(node.action.clone(), bridge)
                    .await
                    .unwrap_or_else(|e| panic!("{label}: {e:?}"))
            );
            return;
        }
        if !session.engine.scroll_by(0., 280., 100., 200.) {
            panic!(
                "missing {label} in {:?}",
                frame.semantics.iter().map(|n| &n.label).collect::<Vec<_>>()
            );
        }
    }
    panic!("missing {label}");
}

#[tokio::test]
async fn native_setup_maintenance_retry_and_cancelled_cleanup_keep_the_same_installation() {
    let dir = tempfile::tempdir().unwrap();
    let backups = tempfile::tempdir().unwrap();
    let _cleanup = SecretsCleanupGuard {
        directory: dir.path().to_owned(),
    };
    let shell = std::sync::Arc::new(
        zedone_shell::open_shell_with_backup_default(
            dir.path(),
            Some(std::fs::canonicalize(backups.path()).unwrap()),
        )
        .await,
    );
    let bridge = zedone_shell::windows_host::ShellHostBridge::new(shell.clone(), None);
    let mut session = NativeSession::new("ZeDone", shell.command_client(), None);
    session.engine.set_viewport(360., 640.);
    session.refresh(&bridge).await.unwrap();
    let file = dir.path().join("local-session.json");
    std::fs::File::create_new(&file).unwrap();
    assert!(
        session
            .apply_action(UiAction::BootstrapAccess, &bridge)
            .await
            .is_err()
    );
    assert!(session.key().is_none());
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 0);
    std::fs::remove_file(&file).unwrap();
    for label in ["Проверить ещё раз", "Создать администратора"]
    {
        press_setting(&mut session, &bridge, label).await;
    }
    let credential = std::fs::read(&file).unwrap();
    let key = session.key().unwrap().to_owned();
    let space = "6".repeat(32);
    assert!(matches!(
        session
            .client()
            .execute(
                random_command_id(),
                CreateSpace {
                    space: space.clone(),
                    name: "До очистки".into()
                },
                &key
            )
            .await,
        CommandResponse::Ok(_)
    ));
    session.refresh(&bridge).await.unwrap();
    for label in [
        "Настройки",
        "Обслуживание базы",
        "Перейти в служебный режим",
        "Подтвердить",
    ] {
        press_setting(&mut session, &bridge, label).await;
    }
    assert!(shell.current_service().is_none());
    assert!(session.key().is_none());
    assert!(session.engine.spaces.is_empty());
    for label in [
        "Повторить запуск базы",
        "Назад",
        "Очистка установки",
        "Только рабочие данные",
    ] {
        press_setting(&mut session, &bridge, label).await;
    }
    assert!(dir.path().join("zedone.sqlite").is_file());
    for label in [
        "Понимаю риск потери последней копии и подтверждаю состав",
        "Вернуться к составу",
        "Отменить подготовку очистки",
    ] {
        press_setting(&mut session, &bridge, label).await;
    }
    assert_eq!(session.space_id(), Some(space.as_str()));
    assert_eq!(session.engine.space_name, "До очистки");
    assert_eq!(
        std::fs::read(dir.path().join("local-session.json")).unwrap(),
        credential
    );
    session.shutdown().await;
    shell.shutdown().await.unwrap();
}

#[tokio::test]
async fn interrupted_full_recovery_and_rollback_wait_for_owner_after_restart() {
    use std::os::windows::fs::OpenOptionsExt;
    use zedone_core::{
        maintenance::{MaintenanceCommand, RecoveryPhase},
        spaces::SpaceStore,
    };
    use zedone_storage::{
        Storage, access::PendingAccess, migration_backup::BackupLimits, snapshot::SnapshotLimits,
    };

    let dir = tempfile::tempdir().unwrap();
    let _cleanup = SecretsCleanupGuard {
        directory: dir.path().to_owned(),
    };
    let path = dir.path().join("zedone.sqlite");
    let backups = dir.path().join("zedone.sqlite.backups");
    std::fs::create_dir(&backups).unwrap();
    let db = Storage::open(&path).await.unwrap();
    let owner = PendingAccess::generate().unwrap();
    let old_key: String = owner
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    db.transact(move |tx| {
        tx.bootstrap_access(&owner)?;
        tx.create_space(&"1".repeat(32), "Архив до сбоя", owner.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    let bundle = db
        .prepare_migration_backup(
            backups,
            123,
            BackupLimits {
                max_database_bytes: 1024 * 1024,
                max_spaces: 10,
                max_total_snapshot_bytes: 1024 * 1024,
                snapshot: SnapshotLimits {
                    max_bytes: 1024 * 1024,
                    max_changes: 1000,
                },
            },
        )
        .await
        .unwrap();
    drop(bundle);
    db.shutdown().await.unwrap();
    let damaged = b"damaged installation";
    std::fs::write(&path, damaged).unwrap();
    let mut expected = damaged.to_vec();
    for pass in 0..3 {
        let shell = std::sync::Arc::new(zedone_shell::open_shell(dir.path()).await);
        let bridge = zedone_shell::windows_host::ShellHostBridge::new(shell.clone(), None);
        let mut session = NativeSession::new("ZeDone", shell.command_client(), None);
        session.engine.set_viewport(440., 840.);
        session.refresh(&bridge).await.unwrap();
        assert!(session.key().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        let owner_key = bridge.owner_key().unwrap();
        for label in ["Настройки", "Обслуживание базы"] {
            press_setting(&mut session, &bridge, label).await;
        }
        if pass != 0 {
            let label = if pass == 1 {
                "Продолжить восстановление"
            } else {
                "Продолжить возврат состояния"
            };
            press_setting(&mut session, &bridge, label).await;
            assert_eq!(std::fs::read(&path).unwrap(), expected);
            press_setting(&mut session, &bridge, "Подтвердить").await;
            assert!(shell.current_service().is_none());
        }
        if pass != 1 {
            assert_eq!(std::fs::read(&path).unwrap(), damaged);
            let label = session
                .engine
                .render_now()
                .semantics
                .into_iter()
                .find(|n| n.label.starts_with("Проверить копию ·"))
                .unwrap()
                .label;
            press_setting(&mut session, &bridge, &label).await;
            if pass == 0 {
                press_setting(&mut session, &bridge, "Отменить подготовку").await;
                assert_eq!(std::fs::read(&path).unwrap(), damaged);
                press_setting(&mut session, &bridge, &label).await;
            }
            press_setting(&mut session, &bridge, "Восстановить базу").await;
        } else {
            press_setting(&mut session, &bridge, "Вернуть проблемное состояние").await;
        }
        if pass != 2 {
            expected = std::fs::read(&path).unwrap();
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .open(&path)
                .unwrap();
            let confirm = session
                .engine
                .render_now()
                .semantics
                .into_iter()
                .find(|n| n.label == "Подтвердить")
                .unwrap()
                .action;
            assert!(session.apply_action(confirm, &bridge).await.is_err());
            drop(lock);
            let CommandResponse::Ok(view) = session
                .client()
                .execute(
                    random_command_id(),
                    MaintenanceCommand::Inspect {},
                    &owner_key,
                )
                .await
            else {
                panic!()
            };
            assert_eq!(
                view.result.plan.unwrap().phase,
                if pass == 0 {
                    RecoveryPhase::Applying
                } else {
                    RecoveryPhase::Reverting
                }
            );
            assert!(!view.result.normal_ready);
            assert_eq!(std::fs::read(&path).unwrap(), expected);
            assert!(
                session
                    .engine
                    .render_now()
                    .semantics
                    .iter()
                    .any(|n| n.label.starts_with("Продолжить "))
            );
        } else {
            press_setting(&mut session, &bridge, "Подтвердить").await;
            press_setting(&mut session, &bridge, "Повторить запуск базы").await;
            assert_eq!(session.engine.space_name, "Архив до сбоя");
            assert_eq!(session.space_id(), Some("11111111111111111111111111111111"));
            assert_ne!(session.key().unwrap(), old_key);
            let CommandResponse::Error(denied) = session
                .client()
                .execute(
                    random_command_id(),
                    zedone_core::spaces::ListSpaces {
                        include_trashed: false,
                        include_contents: None,
                    },
                    &old_key,
                )
                .await
            else {
                panic!()
            };
            assert_eq!(
                denied.error.code,
                zedone_core::error::ErrorCode::AccessDenied
            );
        }
        session.shutdown().await;
        shell.shutdown().await.unwrap();
    }
}

#[test]
fn windows_host_follows_system_theme_and_preserves_manual_override() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    assert_eq!(parse_apps_use_light_theme(Some(0)), Theme::Dark);
    assert_eq!(parse_apps_use_light_theme(Some(1)), Theme::Light);
    assert_eq!(parse_apps_use_light_theme(Some(2)), Theme::Light);
    assert_eq!(parse_apps_use_light_theme(None), Theme::Light);
    let _ = detect_system_theme();

    let dir = tempfile::tempdir().unwrap();
    let _cleanup = SecretsCleanupGuard {
        directory: dir.path().to_path_buf(),
    };
    let _ = seed_board(dir.path());
    let dir_path = dir.path().to_path_buf();
    let os_dark = Arc::new(AtomicBool::new(true));
    let os_dark_source = os_dark.clone();
    let os_dark_hook = os_dark.clone();
    let (err_tx, err_rx) = mpsc::channel::<Result<(), String>>();

    let run_result = run_with_theme_source_and_ready_hook(
        dir.path().to_path_buf(),
        false,
        move || {
            if os_dark_source.load(Ordering::Acquire) {
                Theme::Dark
            } else {
                Theme::Light
            }
        },
        move |handle| {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                assert!(handle.dark_titlebar());
                assert!(wait_until(Duration::from_secs(5), || {
                    handle
                        .current_frame()
                        .is_some_and(|f| f.theme == Theme::Dark)
                }));

                handle
                    .runtime
                    .block_on(desktop::control(&dir_path, Action::Open, None))
                    .unwrap();
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.is_visible()
                        && handle.dark_titlebar()
                        && handle.current_frame().is_some_and(|f| {
                            f.theme == Theme::Dark
                                && f.semantics
                                    .iter()
                                    .any(|n| n.label == "Переключить тему: Светлая")
                        })
                }));

                os_dark_hook.store(false, Ordering::Release);
                handle.simulate_system_theme_change();
                assert!(wait_until(Duration::from_secs(5), || {
                    !handle.dark_titlebar()
                        && handle.current_frame().is_some_and(|f| {
                            f.theme == Theme::Light
                                && f.semantics
                                    .iter()
                                    .any(|n| n.label == "Переключить тему: Тёмная")
                        })
                }));

                let _ = handle.inspect_uia(Some("Переключить тему: Тёмная"));
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.dark_titlebar()
                        && handle
                            .current_frame()
                            .is_some_and(|f| f.theme == Theme::Dark)
                }));

                os_dark_hook.store(true, Ordering::Release);
                handle.simulate_system_theme_change();
                os_dark_hook.store(false, Ordering::Release);
                handle.simulate_system_theme_change();
                assert!(wait_until(Duration::from_secs(3), || {
                    handle.dark_titlebar()
                        && handle
                            .current_frame()
                            .is_some_and(|f| f.theme == Theme::Dark)
                }));

                let _ = handle.inspect_uia(Some("Переключить тему: Светлая"));
                assert!(wait_until(Duration::from_secs(5), || {
                    !handle.dark_titlebar()
                        && handle.current_frame().is_some_and(|f| {
                            f.theme == Theme::Light
                                && f.semantics
                                    .iter()
                                    .any(|n| n.label == "Переключить тему: Системная")
                        })
                }));

                let _ = handle.inspect_uia(Some("Переключить тему: Системная"));
                assert!(wait_until(Duration::from_secs(5), || {
                    !handle.dark_titlebar()
                        && handle.current_frame().is_some_and(|f| {
                            f.theme == Theme::Light
                                && f.semantics
                                    .iter()
                                    .any(|n| n.label == "Переключить тему: Тёмная")
                        })
                }));

                os_dark_hook.store(true, Ordering::Release);
                handle.simulate_system_theme_change();
                assert!(wait_until(Duration::from_secs(5), || {
                    handle.dark_titlebar()
                        && handle
                            .current_frame()
                            .is_some_and(|f| f.theme == Theme::Dark)
                }));

                handle.post_tray_command(ID_TRAY_STOP);
            }));
            let _ = err_tx.send(outcome.map_err(|_| "theme host hook panicked".to_owned()));
        },
    );

    assert!(run_result.is_ok(), "host failed: {run_result:?}");
    let hook_res = err_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(hook_res.is_ok(), "{hook_res:?}");
}

#[test]
fn windows_update_staging_validation_rejects_tampered_and_cross_channel_installers() {
    use zedone_adapters::updates::PreparedInstall;
    use zedone_core::updates::{UpdateChannel, UpdateFailure, UpdateTarget};
    use zedone_shell::installation::{
        WindowsUpdateInstaller, build_windows_installer_args, update_staging_directory,
    };

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let staging = update_staging_directory(&root).unwrap();
    assert_eq!(staging, root.join("Temp").join("updates"));

    let args = build_windows_installer_args(&root);
    let strings: Vec<String> = args
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        strings,
        vec![
            "/VERYSILENT".to_owned(),
            "/SUPPRESSMSGBOXES".to_owned(),
            "/NORESTART".to_owned(),
            format!("/DIR={}", root.display()),
            "/LAUNCH".to_owned(),
        ]
    );

    let file_name = UpdateTarget::WindowsX64.package_filename(UpdateChannel::Stable, "0.3.0.0");
    let staged_file = staging.join(&file_name);
    let payload = b"synthetic-windows-installer-bytes";
    std::fs::write(&staged_file, payload).unwrap();
    let sha = zedone_adapters::updates::verify::sha256_hex(payload);

    let prepared = PreparedInstall {
        job_id: 1,
        path: staged_file.clone(),
        file: file_name,
        version: "0.3.0.0".into(),
        channel: UpdateChannel::Stable,
        target: UpdateTarget::WindowsX64,
        bytes: payload.len() as u64,
        sha256: sha,
        certificate_sha256: None,
    };

    let installer =
        WindowsUpdateInstaller::new(Some(root.clone()), Some("stable".into()), staging.clone());
    assert_eq!(installer.validate_handoff(&prepared), Ok(root.clone()));

    let unpackaged = WindowsUpdateInstaller::new(None, None, staging.clone());
    assert_eq!(
        unpackaged.validate_handoff(&prepared),
        Err(UpdateFailure::InstallFailed)
    );

    let wrong_channel =
        WindowsUpdateInstaller::new(Some(root.clone()), Some("nightly".into()), staging.clone());
    assert_eq!(
        wrong_channel.validate_handoff(&prepared),
        Err(UpdateFailure::ChannelMismatch)
    );

    let mut wrong_target = prepared.clone();
    wrong_target.target = UpdateTarget::AndroidAarch64;
    assert_eq!(
        installer.validate_handoff(&wrong_target),
        Err(UpdateFailure::TargetMismatch)
    );

    let mut outside_path = prepared.clone();
    outside_path.path = root.join("outside.exe");
    assert_eq!(
        installer.validate_handoff(&outside_path),
        Err(UpdateFailure::TargetMismatch)
    );

    std::fs::write(&staged_file, b"tampered-installer-bytes-same-len").unwrap();
    assert_eq!(
        installer.validate_handoff(&prepared),
        Err(UpdateFailure::ChecksumMismatch)
    );
}
