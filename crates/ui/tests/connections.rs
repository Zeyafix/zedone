use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use zedone_adapters::{
    CommandClient, Service,
    device_control::{Controller, DeviceControl},
    device_host::DeviceHost,
    secrets::{Secret, SecretError, SecretStore, Slot},
};
use zedone_core::{
    backup_catalog::BackupFolder,
    error::{CommandError, ErrorCode},
    wire::CommandResponse,
};
use zedone_storage::{Storage, access::PendingAccess, client_state::ClientStateStore};
use zedone_ui::{
    DialogOutcome, HostBridge, HostCredential, HostSessionState, NativeSession, UiAction,
    encode_frame, random_command_id,
};

#[derive(Default)]
struct Memory(Mutex<HashMap<&'static str, Secret>>);
impl SecretStore for Memory {
    async fn load(&self, slot: Slot) -> Result<Option<Secret>, SecretError> {
        Ok(self.0.lock().unwrap().get(slot.name()).cloned())
    }
    async fn create(&self, slot: Slot, value: &[u8]) -> Result<(), SecretError> {
        let mut map = self.0.lock().unwrap();
        if map.contains_key(slot.name()) {
            return Err(SecretError::AlreadyExists);
        }
        map.insert(slot.name(), Secret::new(value.to_vec()));
        Ok(())
    }
    async fn remove(&self, slot: Slot) -> Result<(), SecretError> {
        self.0.lock().unwrap().remove(slot.name());
        Ok(())
    }
}
struct Bridge {
    credential: HostCredential,
    controller: Arc<dyn DeviceControl>,
    copied: Mutex<String>,
}
impl HostBridge for Bridge {
    fn session_state(&self) -> HostSessionState {
        HostSessionState::Configured {
            credential: self.credential.clone(),
            scope: None,
        }
    }
    fn client_state_store(&self) -> Option<ClientStateStore> {
        None
    }
    fn bootstrap_local_access(&self) -> Result<HostCredential, CommandError> {
        unreachable!()
    }
    fn select_backup_folder(&self, _: &str) -> DialogOutcome<BackupFolder> {
        unreachable!()
    }
    fn open_archive_file(&self) -> DialogOutcome<Vec<u8>> {
        unreachable!()
    }
    fn save_archive_file(&self, _: &str, _: &[u8]) -> DialogOutcome<String> {
        unreachable!()
    }
    fn request_hide_window(&self) {}
    fn copy_to_clipboard(&self, text: &str) -> bool {
        *self.copied.lock().unwrap() = text.into();
        true
    }
    fn device_control(&self) -> Option<Arc<dyn DeviceControl>> {
        Some(self.controller.clone())
    }
}
const SPACE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
fn id(i: u8) -> String {
    format!("{i:032x}")
}
struct Client {
    ui: NativeSession,
    bridge: Bridge,
    _dir: tempfile::TempDir,
}
impl Client {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path().join("db")).await.unwrap();
        let access = PendingAccess::generate().unwrap();
        let subject = access.subject().to_owned();
        let key = access
            .credential()
            .0
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        storage
            .transact(move |tx| tx.bootstrap_access(&access))
            .await
            .unwrap();
        let service = Service::new(storage);
        let bridge = Bridge {
            credential: HostCredential { subject, key },
            controller: Arc::new(Controller::new(Arc::new(DeviceHost::new(
                service.clone(),
                Memory::default(),
            )))),
            copied: Mutex::default(),
        };
        let mut ui = NativeSession::new("ZeDone", CommandClient::service(service), None);
        ui.refresh(&bridge).await.unwrap();
        ui.engine.set_viewport(390., 780.);
        Self {
            ui,
            bridge,
            _dir: dir,
        }
    }
    async fn wire(&self, op: &str, p: Value, key: &str) -> Result<Value, ErrorCode> {
        let body = json!({"id":random_command_id(),"operation":op,"parameters":p});
        match self
            .ui
            .client()
            .dispatch_wire(op, body.to_string().as_bytes(), key)
            .await
        {
            CommandResponse::Ok(ok) => Ok(ok.result),
            CommandResponse::Error(e) => Err(e.error.code),
        }
    }
    async fn api(&self, op: &str, p: Value) -> Value {
        self.wire(op, p, &self.bridge.credential.key)
            .await
            .unwrap_or_else(|e| panic!("{op} {e:?}"))
    }
    async fn create(&mut self) {
        self.api("space.create", json!({"space":SPACE,"name":"Daily"}))
            .await;
        self.ui.refresh(&self.bridge).await.unwrap();
    }
    async fn host(&self, op: &str, p: Value) -> Value {
        match self
            .bridge
            .controller
            .dispatch(op, p.to_string().as_bytes(), &self.bridge.credential.key)
            .await
        {
            CommandResponse::Ok(ok) => ok.result,
            CommandResponse::Error(e) => panic!("{op} {:?}", e.error.code),
        }
    }
    fn find(&mut self, label: &str) -> UiAction {
        self.ui.engine.scroll_by(0., -100000., 0., 0.);
        loop {
            let frame = self.ui.engine.render_now();
            if let Some(n) = frame
                .semantics
                .iter()
                .find(|n| n.label.starts_with(label) && n.focusable)
            {
                return n.action.clone();
            }
            if !self.ui.engine.scroll_by(0., 360., 0., 0.) {
                panic!("missing {label} on {}", self.ui.engine.status_message)
            }
        }
    }
    async fn click(&mut self, label: &str) {
        let a = self.find(label);
        assert!(
            self.ui
                .apply_action(a, &self.bridge)
                .await
                .unwrap_or_else(|e| panic!("{label}: {:?}", e.code))
        );
    }
    async fn submit(&mut self, text: &str) {
        self.ui.update_primary_input(text.into());
        self.ui
            .apply_action(UiAction::SubmitPromptDialog, &self.bridge)
            .await
            .unwrap();
    }
    async fn wait(&mut self) {
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                if self.ui.poll_connections(&self.bridge).await {
                    let frame = self.ui.engine.render_now();
                    if !frame
                        .semantics
                        .iter()
                        .any(|n| n.label == "Прервать ожидание")
                    {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }
    async fn page(&mut self, name: &str) {
        self.click("Доступ, устройства").await;
        self.click(name).await;
    }
    fn check_secret(&mut self, secret: &str) {
        assert!(!secret.is_empty());
        let frame = self.ui.engine.render_now();
        assert!(!format!("{frame:?}").contains(secret));
        assert!(
            !encode_frame(&frame, &self.ui.telemetry)
                .windows(secret.len())
                .any(|s| s == secret.as_bytes())
        );
    }
    async fn sync(&mut self) {
        self.page("Синхронизация пространств").await;
        self.click("Получить список").await;
        self.wait().await;
        self.click("Синхронизировать").await;
        self.wait().await;
        assert!(
            self.ui
                .engine
                .render_now()
                .semantics
                .iter()
                .any(|n| n.label == "Изменения синхронизированы")
        );
    }
}

#[tokio::test]
async fn scoped_key_rotation_revocation_and_stale_actions_match_agent_authorization() {
    let mut a = Client::new().await;
    a.create().await;
    a.page("Ключи доступа").await;
    let stale = a.find("Выдать ключ");
    a.click("Выдать ключ").await;
    assert!(!a.ui.apply_action(stale, &a.bridge).await.unwrap());
    a.click("Daily").await;
    a.click("Создать ключ").await;
    a.click("Подтвердить").await;
    a.click("Скопировать ключ").await;
    let key = a.bridge.copied.lock().unwrap().clone();
    a.check_secret(&key);
    let read = json!({"space":SPACE});
    let write = json!({"space":SPACE,"column":id(1),"name":"Tasks"});
    assert!(a.wire("space.read", read.clone(), &key).await.is_ok());
    a.ui.override_key_for_test(key.clone());
    let restricted = a.find("Готово");
    assert_eq!(
        a.ui.apply_action(restricted, &a.bridge)
            .await
            .unwrap_err()
            .code,
        ErrorCode::AccessDenied
    );
    a.ui.override_key_for_test(a.bridge.credential.key.clone());
    assert_eq!(
        a.wire("column.create", write.clone(), &key)
            .await
            .unwrap_err(),
        ErrorCode::AccessDenied
    );
    let entries = a.api("access.list", json!({"after":null})).await;
    let subject = entries["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["subject"] != a.bridge.credential.subject)
        .unwrap()["subject"]
        .as_str()
        .unwrap();
    a.click("Готово").await;
    a.click(subject).await;
    a.click("Заменить ключ").await;
    a.click("Daily").await;
    a.click("Заменить ключ").await;
    a.click("Подтвердить").await;
    a.click("Скопировать ключ").await;
    let fresh = a.bridge.copied.lock().unwrap().clone();
    assert!(key != fresh);
    assert_eq!(
        a.wire("space.read", read.clone(), &key).await.unwrap_err(),
        ErrorCode::AccessDenied
    );
    a.wire("column.create", write, &fresh).await.unwrap();
    a.click("Готово").await;
    a.click(subject).await;
    a.click("Отозвать ключ").await;
    a.click("Подтвердить").await;
    assert_eq!(
        a.wire("space.read", read, &fresh).await.unwrap_err(),
        ErrorCode::AccessDenied
    );
    a.ui.shutdown().await;
}

async fn invite(a: &mut Client, b: &mut Client, qr: bool) {
    a.page("Устройства и сопряжение").await;
    a.click("Создать приглашение").await;
    let address = a.host("host.status", json!({})).await["address"].clone();
    a.click("Скопировать код").await;
    let code = a.bridge.copied.lock().unwrap().clone();
    a.check_secret(&code);
    if qr {
        a.click("Показать QR").await;
        let data = a.host("offer.qr", json!({"address":address})).await;
        a.check_secret(&code);
        let matrix: Vec<Vec<bool>> = serde_json::from_value(data["modules"].clone()).unwrap();
        let text = zedone_ui::qr_decode::decode_modules(&matrix).expect("decode invitation");
        b.ui.apply_action(UiAction::OpenConnections, &b.bridge)
            .await
            .unwrap();
        b.ui.apply_action(UiAction::StartQrScan, &b.bridge)
            .await
            .unwrap();
        b.ui.update_secondary_input(text);
        b.check_secret(&code);
        b.ui.apply_action(UiAction::SubmitPromptDialog, &b.bridge)
            .await
            .unwrap();
        b.check_secret(&code);
    } else {
        b.page("Устройства и сопряжение").await;
        b.click("Ввести адрес").await;
        b.ui.update_secondary_input(code.clone());
        b.check_secret(&code);
        b.submit(address.as_str().unwrap()).await;
    }
    b.submit("Android").await;
    b.wait().await;
}
async fn connect(a: &mut Client, b: &mut Client) {
    invite(a, b, true).await;
    a.page("Устройства и сопряжение").await;
    a.click("Настроить доступ").await;
    a.click("Daily").await;
    a.click("Daily").await;
    a.click("Подключить устройство").await;
    a.click("Подтвердить").await;
    b.click("Проверить состояние").await;
    b.wait().await;
    a.page("Устройства и сопряжение").await;
    a.click("Выбрать пространства").await;
    a.click("Выбрать для обмена").await;
    b.page("Синхронизация пространств").await;
    b.click("Получить список").await;
    b.wait().await;
    b.click("Выбрать для обмена").await;
    b.wait().await;
    b.click("Приостановить обмен").await;
    b.wait().await;
    b.click("Возобновить обмен").await;
    b.wait().await;
    b.click("Синхронизировать").await;
    b.click("Прервать ожидание").await;
    b.sync().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_cancel_qr_repair_bidirectional_exchange_and_conflict_decisions() {
    let mut a = Client::new().await;
    let mut b = Client::new().await;
    a.create().await;
    a.page("Устройства и сопряжение").await;
    a.click("Начать приём").await;
    a.submit("127.0.0.1:0").await;
    invite(&mut a, &mut b, false).await;
    b.click("Отменить запрос").await;
    b.click("Подтвердить").await;
    b.wait().await;
    connect(&mut a, &mut b).await;
    for (client, name) in [(&a, "Local"), (&b, "Remote")] {
        let space = client.api("space.read", json!({"space":SPACE})).await;
        client
            .api(
                "space.rename",
                json!({"space":SPACE,"expected":space["version"],"name":name}),
            )
            .await;
    }
    b.sync().await;
    a.page("Конфликты").await;
    a.click("Local").await;
    a.click("Оставить «Remote»").await;
    a.click("Отмена").await;
    assert_eq!(
        a.api("space.read", json!({"space":SPACE})).await["names"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    a.click("Конфликты").await;
    a.click("Local").await;
    a.click("Оставить «Remote»").await;
    let stale = a.find("Подтвердить");
    let before = a.api("space.read", json!({"space":SPACE})).await;
    a.api(
        "space.resolve_name",
        json!({"space":SPACE,"expected":before["version"],"name":"Remote"}),
    )
    .await;
    assert_eq!(
        a.ui.apply_action(stale, &a.bridge).await.unwrap_err().code,
        ErrorCode::StaleState
    );
    b.sync().await;
    assert_eq!(
        b.api("space.read", json!({"space":SPACE})).await["names"],
        json!(["Remote"])
    );
    b.page("Устройства и сопряжение").await;
    b.click("Проверить состояние").await;
    b.wait().await;
    b.click("Отключить устройство").await;
    b.click("Подтвердить").await;
    b.wait().await;
    assert_eq!(
        b.host("session.status", json!({})).await["status"],
        "unconfigured"
    );
    a.bridge.controller.shutdown().await;
    a.ui.shutdown().await;
    b.ui.shutdown().await;
}

async fn seed_board(a: &Client) {
    for n in 1..=3 {
        a.api(
            "column.create",
            json!({"space":SPACE,"column":id(n),"name":format!("C{n}")}),
        )
        .await;
    }
    for n in 4..=6 {
        a.api("card.create",json!({"space":SPACE,"card":id(n),"column":id(1),"title":format!("Task {n}"),"description":"start"})).await;
    }
    a.api(
        "tag.create",
        json!({"space":SPACE,"tag":id(7),"name":"Label"}),
    )
    .await;
}

async fn independent_edits(client: &Client, local: bool) {
    let suffix = if local { "A" } else { "B" };
    let destination = if local { id(2) } else { id(3) };
    let col = client
        .api("column.read", json!({"space":SPACE,"column":id(3)}))
        .await;
    client.api("column.move",json!({"space":SPACE,"column":id(3),"before":if local{id(1)}else{id(2)},"expected":col["version"]})).await;
    let tag = client
        .api("tag.read", json!({"space":SPACE,"tag":id(7)}))
        .await;
    client
        .api(
            "tag.rename",
            json!({"space":SPACE,"tag":id(7),"name":suffix,"expected":tag["version"]}),
        )
        .await;
    for n in 4..=6 {
        let c = client
            .api("card.read", json!({"space":SPACE,"card":id(n)}))
            .await;
        match n {
            4=>client.api("card.move",json!({"space":SPACE,"card":id(n),"column":destination,"before":null,"expected":c["version"]})).await,
            5 if local=>client.api("card.trash",json!({"space":SPACE,"card":id(n),"expected":c["version"]})).await,
            _=>client.api("card.edit",json!({"space":SPACE,"card":id(n),"title":format!("Edit {n} {suffix}"),"description":suffix,"expected":c["version"]})).await,
        };
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_order_placement_deletion_text_and_tag_choices_survive_reopen() {
    let mut a = Client::new().await;
    let mut b = Client::new().await;
    a.create().await;
    seed_board(&a).await;
    a.page("Устройства и сопряжение").await;
    a.click("Начать приём").await;
    a.submit("127.0.0.1:0").await;
    connect(&mut a, &mut b).await;
    independent_edits(&a, true).await;
    independent_edits(&b, false).await;
    b.sync().await;
    b.page("Конфликты").await;
    b.click("Daily").await;
    for choice in [
        "Переместить перед «C1»",
        "В «C2» в конец",
        "Сохранить объект",
    ] {
        b.click(choice).await;
        b.click("Подтвердить").await;
    }
    b.click("Объединить текст").await;
    b.ui.update_secondary_input("Both edits".into());
    b.ui.persist_on_hide();
    b.ui.on_reopen(&b.bridge).await.unwrap();
    assert_eq!(
        b.ui.engine.prompt_modal.as_ref().unwrap().secondary_value,
        "Both edits"
    );
    b.submit("Combined").await;
    b.click("Разрешить названия тегов").await;
    b.click("Тег 1").await;
    b.submit("Merged tag").await;
    b.click("Сохранить названия").await;
    b.click("Подтвердить").await;
    b.sync().await;
    for c in [&mut a, &mut b] {
        c.ui.on_reopen(&c.bridge).await.unwrap();
        c.page("Конфликты").await;
        c.click("Daily").await;
        assert!(
            c.ui.engine
                .render_now()
                .semantics
                .iter()
                .any(|n| n.label == "Нет нерешённых конфликтов")
        );
        let board = c.api("space.read", json!({"space":SPACE})).await;
        assert_eq!(board["contents"]["columns"][0]["column"], id(3));
        assert_eq!(board["contents"]["tags"][0]["names"], json!(["Merged tag"]));
        for n in 4..=6 {
            let card = c
                .api("card.read", json!({"space":SPACE,"card":id(n)}))
                .await;
            assert_eq!(card["state"], "active");
            if n == 4 {
                assert_eq!(card["columns"], json!([id(2)]))
            }
            if n == 6 {
                assert_eq!(card["titles"], json!(["Combined"]));
                assert_eq!(card["descriptions"], json!(["Both edits"]))
            }
        }
    }
    a.bridge.controller.shutdown().await;
    a.ui.shutdown().await;
    b.ui.shutdown().await;
}

#[cfg(target_os = "android")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn android_sync_peer() {
    let mut text = String::new();
    std::io::stdin().read_line(&mut text).unwrap();
    let mut b = Client::new().await;
    b.ui.receive_invitation(text.trim(), &b.bridge)
        .await
        .unwrap();
    b.submit("Android emulator").await;
    b.wait().await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while b.host("session.status", json!({})).await["status"] != "connected" {
            tokio::time::sleep(Duration::from_millis(200)).await;
            b.click("Проверить состояние").await;
            b.wait().await;
        }
    })
    .await
    .unwrap();
    b.page("Синхронизация пространств").await;
    b.click("Получить список").await;
    b.wait().await;
    b.click("Выбрать для обмена").await;
    b.wait().await;
    b.sync().await;
    let space = b.api("space.read", json!({"space":SPACE})).await;
    assert_eq!(space["names"], json!(["Daily"]));
    b.api(
        "space.rename",
        json!({"space":SPACE,"name":"From Android","expected":space["version"]}),
    )
    .await;
    b.sync().await;
    b.ui.shutdown().await;
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn windows_sync_with_android_emulator() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let serial =
        std::env::var("ZEDONE_ANDROID_TEST_SERIAL").expect("isolated Android emulator serial");
    assert!(serial.starts_with("emulator-"));
    let mut a = Client::new().await;
    a.create().await;
    a.page("Устройства и сопряжение").await;
    a.click("Начать приём").await;
    a.submit("127.0.0.1:0").await;
    a.click("Создать приглашение").await;
    let host = a.host("host.status", json!({})).await;
    let address = host["address"]
        .as_str()
        .unwrap()
        .replace("127.0.0.1", "10.0.2.2");
    let qr = a.host("offer.qr", json!({"address":address})).await;
    let matrix: Vec<Vec<bool>> = serde_json::from_value(qr["modules"].clone()).unwrap();
    let text = zedone_ui::qr_decode::decode_modules(&matrix).expect("read invitation");
    let mut peer = Command::new("adb")
        .args([
            "-s",
            &serial,
            "shell",
            "-T",
            "TMPDIR=/data/local/tmp",
            "/data/local/tmp/zedone-connections",
            "--ignored",
            "--exact",
            "android_sync_peer",
            "--nocapture",
        ])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(peer.stdin.take().unwrap(), "{text}").unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        while a.api("pairing.list", json!({"after":null})).await["entries"]
            .as_array()
            .unwrap()
            .is_empty()
        {
            assert!(peer.try_wait().unwrap().is_none(), "Android peer exited");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    a.click("Обновить устройства").await;
    a.click("Настроить доступ").await;
    a.click("Daily").await;
    a.click("Daily").await;
    a.click("Подключить устройство").await;
    a.click("Подтвердить").await;
    a.page("Устройства и сопряжение").await;
    a.click("Выбрать пространства").await;
    a.click("Выбрать для обмена").await;
    assert!(
        tokio::task::spawn_blocking(move || peer.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert_eq!(
        a.api("space.read", json!({"space":SPACE})).await["names"],
        json!(["From Android"])
    );
    a.bridge.controller.shutdown().await;
    a.ui.shutdown().await;
}

#[tokio::test]
async fn expired_administrator_cannot_manage_devices_or_access_from_ui_or_wire() {
    let mut client = Client::new().await;
    let access = PendingAccess::generate().unwrap();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let deadline = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 500;
    client.api("access.issue",json!({"subject":access.subject(),"verifier":access.registration_verifier(),"scope":{"kind":"administration"},"expires_at_unix_ms":deadline})).await;
    tokio::time::sleep(Duration::from_millis(510)).await;
    client.ui.override_key_for_test(key.clone());
    client.click("Доступ, устройства").await;
    for label in ["Ключи доступа", "Устройства и сопряжение"] {
        let action = client.find(label);
        assert_eq!(
            client
                .ui
                .apply_action(action, &client.bridge)
                .await
                .unwrap_err()
                .code,
            ErrorCode::AccessDenied
        );
    }
    assert_eq!(
        client
            .wire("access.list", json!({"after":null}), &key)
            .await
            .unwrap_err(),
        ErrorCode::AccessDenied
    );
    client.ui.shutdown().await;
}

#[tokio::test]
async fn keyboard_reaches_offscreen_actions_and_back_restores_board() {
    let mut client = Client::new().await;
    client.ui.engine.set_viewport(360., 250.);
    client.ui.engine.set_font_scale(1.5);
    client.click("Доступ, устройства").await;
    for _ in 0..12 {
        client.ui.engine.render_now();
        client.ui.engine.move_focus(true);
        let frame = client.ui.engine.render_now();
        if frame
            .semantics
            .iter()
            .any(|n| n.focused && n.label == "Конфликты")
        {
            assert!(client.ui.engine.move_focus(false));
            let frame = client.ui.engine.render_now();
            assert!(
                frame
                    .semantics
                    .iter()
                    .any(|n| n.focused && n.label == "Ключи доступа")
            );
            client.ui.handle_back(&client.bridge).await.unwrap();
            assert_eq!(client.ui.engine.screen, zedone_ui::ActiveScreen::Board);
            client.ui.shutdown().await;
            return;
        }
    }
    panic!("offscreen control unreachable")
}
