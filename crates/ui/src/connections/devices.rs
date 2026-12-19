use super::*;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use zedone_core::{
    invitations::{CancelInvitation, InvitationSnapshot},
    pairing::{ListPairings, PairingSnapshot, PairingStatus, RejectPairing, UnlinkPairing},
    sync::{InspectSync, PauseSync, SelectSync, SyncCatalog, SyncControl},
};

#[derive(Clone)]
pub(super) enum DeviceAction {
    Devices,
    Start,
    Listen(String),
    Stop,
    Invite,
    Copy,
    Qr,
    Cancel(InvitationSnapshot),
    Manual,
    Reject(PairingSnapshot),
    Unlink(PairingSnapshot),
    Network(Request),
    Peers,
    Local(String),
    Select(SyncControl, bool),
    Pause(SyncControl, bool),
}

impl From<DeviceAction> for Action {
    fn from(a: DeviceAction) -> Self {
        Self::Device(a)
    }
}

#[derive(Clone)]
pub(super) struct Request {
    operation: &'static str,
    body: Value,
}
impl Request {
    fn new(operation: &'static str, body: Value) -> Self {
        Self { operation, body }
    }
}
pub(super) struct Job {
    request: Request,
    task: tokio::task::JoinHandle<Result<Value>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort()
    }
}

#[derive(Deserialize)]
struct Listener {
    address: Option<String>,
}
#[derive(Deserialize)]
struct Outgoing {
    offer: Option<String>,
    invitation: Option<InvitationSnapshot>,
}
#[derive(Deserialize)]
struct Remote {
    status: String,
    request: Option<String>,
    address: Option<String>,
}
#[derive(Deserialize)]
struct Invitation {
    address: String,
    offer: String,
}
#[derive(Deserialize)]
struct Presentation {
    modules: Vec<Vec<bool>>,
    invitation: InvitationSnapshot,
}

fn suggested_address() -> Option<String> {
    let route = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    route.connect("192.0.2.1:9").ok()?;
    let std::net::IpAddr::V4(ip) = route.local_addr().ok()?.ip() else {
        return None;
    };
    ip.is_private().then(|| format!("{ip}:0"))
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|_| unavailable())
}

impl NativeSession {
    async fn host<T: DeserializeOwned>(
        &self,
        bridge: &dyn HostBridge,
        op: &str,
        body: Value,
    ) -> Result<T> {
        let control = bridge.device_control().ok_or_else(unavailable)?;
        match control
            .dispatch(
                op,
                body.to_string().as_bytes(),
                self.key().ok_or_else(invalid)?,
            )
            .await
        {
            CommandResponse::Ok(ok) => decode(ok.result),
            CommandResponse::Error(e) => Err(e.error),
        }
    }
    fn network(&mut self, bridge: &dyn HostBridge, request: Request) -> Result<()> {
        let control = bridge.device_control().ok_or_else(unavailable)?;
        let key = self.key().ok_or_else(invalid)?.to_owned();
        let Request { operation, body } = request.clone();
        let task = tokio::spawn(async move {
            let response = tokio::time::timeout(
                Duration::from_secs(30),
                control.dispatch(operation, body.to_string().as_bytes(), &key),
            )
            .await
            .map_err(|_| CommandError {
                code: ErrorCode::OutcomeUnknown,
            })?;
            match response {
                CommandResponse::Ok(ok) => Ok(ok.result),
                CommandResponse::Error(e) => Err(e.error),
            }
        });
        self.connections.job = Some(Job { request, task });
        let mut p = Page::new("Подключение");
        p.note("Ожидаем ответ устройства. При прерывании уже сохранённые изменения останутся на устройстве.");
        p.button("Прервать ожидание", Action::Cancel);
        self.show_page(p);
        Ok(())
    }

    pub async fn poll_connections(&mut self, bridge: &dyn HostBridge) -> bool {
        if self
            .engine
            .connections
            .qr
            .as_ref()
            .is_some_and(|(_, t)| *t <= now())
        {
            self.hub();
            self.engine.set_status("Срок приглашения истёк");
            return true;
        }
        if !self
            .connections
            .job
            .as_ref()
            .is_some_and(|j| j.task.is_finished())
        {
            return false;
        }
        let Some(mut job) = self.connections.job.take() else {
            return false;
        };
        let result = match (&mut job.task).await.unwrap_or_else(|_| Err(unavailable())) {
            Ok(data) => self.finish_network(bridge, &job.request, data).await,
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            let mut p = Page::new("Нет подтверждения");
            p.note(error_label(e.code));
            p.button("Повторить", DeviceAction::Network(job.request.clone()));
            p.button("Проверить подключение", DeviceAction::Devices);
            self.show_page(p);
        }
        true
    }
    async fn finish_network(
        &mut self,
        bridge: &dyn HostBridge,
        req: &Request,
        data: Value,
    ) -> Result<()> {
        match req.operation {
            "exchange.catalog" => self.catalog(decode(data)?).await?,
            "exchange.run" => {
                self.reload_spaces_and_board().await?;
                let mut p = Page::new("Обмен");
                p.note(match data["state"].as_str() {
                    Some("up_to_date") => "Изменения синхронизированы",
                    Some("read_only") => {
                        "Изменения получены. На другом устройстве разрешено только чтение."
                    }
                    Some("remote_paused") => "Обмен приостановлен на другом устройстве",
                    Some("remote_unselected") => "Выберите пространство на другом устройстве",
                    Some("in_progress") => "Часть изменений сохранена. Продолжите обмен.",
                    _ => return Err(unavailable()),
                });
                p.button("Повторить обмен", DeviceAction::Network(req.clone()));
                p.button(
                    "К пространствам",
                    DeviceAction::Network(Request::new("exchange.catalog", json!({}))),
                );
                self.show_page(p);
            }
            "session.cancel" | "session.unlink" => {
                self.network(bridge, Request::new("session.refresh", json!({})))?
            }
            _ => {
                let peer: PairingSnapshot = decode(data)?;
                let mut p = Page::new("Подключение");
                p.note(format!("{} · {}", peer.label, peer.request));
                let change = match peer.status {
                    PairingStatus::Pending => {
                        p.note("Ожидает подтверждения на другом устройстве");
                        Some(("Отменить запрос", "session.cancel"))
                    }
                    PairingStatus::Confirmed => {
                        p.note("Устройство подключено");
                        p.button("Синхронизация пространств", DeviceAction::Peers);
                        Some(("Отключить устройство", "session.unlink"))
                    }
                    _ => {
                        p.note("Подключение завершено");
                        None
                    }
                };
                if let Some((label, op)) = change {
                    p.button(
                        "Проверить состояние",
                        DeviceAction::Network(Request::new("session.refresh", json!({}))),
                    );
                    p.confirm(
                        label,
                        format!("{label} «{}»?", peer.label),
                        DeviceAction::Network(Request::new(
                            op,
                            json!({"id":random_command_id(),"expected":peer.version}),
                        )),
                    );
                }
                p.button("К устройствам", DeviceAction::Devices);
                self.show_page(p);
            }
        }
        Ok(())
    }

    async fn pairings(&self) -> Result<Vec<PairingSnapshot>> {
        let mut after = None;
        let mut peers = Vec::new();
        loop {
            let list = self.command(ListPairings { after }).await?;
            peers.extend(list.entries);
            after = list.next;
            if after.is_none() {
                return Ok(peers);
            }
        }
    }

    async fn devices(&mut self, bridge: &dyn HostBridge) -> Result<()> {
        use DeviceAction::*;
        let listener: Listener = self.host(bridge, "host.status", json!({})).await?;
        let remote: Remote = self.host(bridge, "session.status", json!({})).await?;
        let mut p = Page::new("Устройства");
        p.button("Обновить устройства", Devices);
        if let Some(address) = listener.address {
            p.note(format!("Адрес этого устройства · {address}"));
            p.button("Остановить приём", Stop);
            let outgoing: Outgoing = self.host(bridge, "offer.read", json!({})).await?;
            if let (Some(_), Some(inv)) = (outgoing.offer, outgoing.invitation) {
                p.button("Показать QR", Qr);
                p.button("Скопировать код приглашения", Copy);
                p.confirm(
                    "Отменить приглашение",
                    "Старый код перестанет действовать.".into(),
                    Cancel(inv),
                );
            } else {
                p.button("Создать приглашение", Invite)
            }
        } else {
            p.button("Начать приём подключений", Start)
        }
        if remote.status == "unconfigured" {
            p.button("Ввести адрес и код", Manual);
        } else {
            p.note(format!(
                "{} · {}",
                remote.address.unwrap_or_default(),
                if remote.status == "pending" {
                    "Запрос сохранён"
                } else {
                    "Подключено"
                }
            ));
            if remote.status == "pending" {
                p.button(
                    "Повторить отправку",
                    Network(Request::new("session.submit", json!({}))),
                )
            }
            p.button(
                "Проверить состояние",
                Network(Request::new("session.refresh", json!({}))),
            );
        }
        for peer in self.pairings().await? {
            match peer.status {
                PairingStatus::Pending => {
                    p.note(format!(
                        "Новый запрос · {}\nСверьте номер на обоих устройствах\n{}",
                        peer.label, peer.request
                    ));
                    p.button("Настроить доступ", AccessAction::Pair(peer.clone()));
                    p.confirm(
                        "Отклонить запрос",
                        format!("Отклонить запрос «{}»?", peer.label),
                        Reject(peer),
                    );
                }
                PairingStatus::Confirmed => {
                    p.note(format!("Подключено · {}\n{}", peer.label, peer.request));
                    p.button("Выбрать пространства", Local(peer.request.clone()));
                    p.confirm(
                        "Отключить устройство",
                        format!(
                            "Прекратить доступ «{}»? Локальные данные сохранятся.",
                            peer.label
                        ),
                        Unlink(peer),
                    );
                }
                _ => {}
            }
        }
        self.show_page(p);
        Ok(())
    }

    pub(crate) fn open_qr_input(&mut self) {
        self.hub();
        self.prompt(
            Input::Manual,
            "Подключение",
            "Адрес для ручного кода",
            String::new(),
            Some(("Код приглашения или текст QR", String::new())),
            "Далее",
        );
    }
    pub async fn receive_invitation(&mut self, text: &str, bridge: &dyn HostBridge) -> Result<()> {
        let decoded: Invitation = self
            .host(bridge, "session.decode_qr", json!({"text":text}))
            .await
            .map_err(|e| self.report_connection_error(e))?;
        self.hub();
        self.connections.address = decoded.address;
        self.connections.offer = Some(Secret::new(decoded.offer.into_bytes()));
        self.label_prompt();
        Ok(())
    }
    pub(super) fn label_prompt(&mut self) {
        self.prompt(
            Input::Label,
            "Сопряжение",
            &format!("Имя для {}", self.connections.address),
            String::new(),
            None,
            "Отправить запрос",
        );
    }
    pub(super) async fn prepare_peer(
        &mut self,
        bridge: &dyn HostBridge,
        label: &str,
    ) -> Result<()> {
        let code = std::str::from_utf8(self.connections.offer.as_ref().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        let _: Remote = self
            .host(
                bridge,
                "session.prepare",
                json!({"address":self.connections.address,"offer":code,"label":label}),
            )
            .await?;
        self.network(bridge, Request::new("session.submit", json!({})))
    }

    async fn peers(&mut self, bridge: &dyn HostBridge) -> Result<()> {
        let mut p = Page::new("Синхронизация");
        p.button("Устройства и сопряжение", DeviceAction::Devices);
        let remote: Remote = self.host(bridge, "session.status", json!({})).await?;
        if remote.status == "connected" {
            p.button(
                "Получить список пространств",
                DeviceAction::Network(Request::new("exchange.catalog", json!({}))),
            );
            if let Some(pairing) = remote.request {
                p.button("Настроить без сети", DeviceAction::Local(pairing))
            }
        }
        for peer in self.pairings().await? {
            if peer.status == PairingStatus::Confirmed {
                p.button(
                    format!("{} · {}", peer.label, peer.request),
                    DeviceAction::Local(peer.request),
                )
            }
        }
        self.show_page(p);
        Ok(())
    }
    async fn control_row(
        &self,
        p: &mut Page,
        space: String,
        pairing: String,
        remote: bool,
    ) -> Result<()> {
        let c = self
            .command(InspectSync {
                space: space.clone(),
                pairing,
            })
            .await?;
        p.button(
            if c.selected {
                "Исключить из обмена"
            } else {
                "Выбрать для обмена"
            },
            DeviceAction::Select(c.clone(), remote),
        );
        if c.selected {
            if remote && !c.paused {
                p.button(
                    "Синхронизировать",
                    DeviceAction::Network(Request::new("exchange.run", json!({"space":space}))),
                )
            }
            p.button(
                if c.paused {
                    "Возобновить обмен"
                } else {
                    "Приостановить обмен"
                },
                DeviceAction::Pause(c, remote),
            );
        }
        Ok(())
    }
    async fn local(&mut self, pairing: String) -> Result<()> {
        let mut p = Page::new("Обмен на устройстве");
        p.note("Выберите пространства на обоих устройствах.");
        for s in self.engine.active_spaces() {
            p.note(s.name.clone());
            self.control_row(&mut p, s.id.clone(), pairing.clone(), false)
                .await?;
        }
        self.show_page(p);
        Ok(())
    }
    async fn catalog(&mut self, catalog: SyncCatalog) -> Result<()> {
        let mut p = Page::new("Общий доступ");
        if catalog.spaces.is_empty() {
            p.note("Нет доступных пространств. Проверьте права на другом устройстве.")
        }
        for entry in catalog.spaces {
            let status = if !entry.selected {
                "не выбрано"
            } else if entry.paused {
                "на паузе"
            } else if entry.writable {
                "чтение и запись"
            } else {
                "чтение"
            };
            p.note(format!(
                "{} · на другом устройстве {status}",
                entry.names.join(" / ")
            ));
            self.control_row(&mut p, entry.space, catalog.pairing.clone(), true)
                .await?;
        }
        self.show_page(p);
        Ok(())
    }
    pub(super) async fn device_action(
        &mut self,
        a: DeviceAction,
        bridge: &dyn HostBridge,
    ) -> Result<()> {
        use DeviceAction::*;
        match a {
            Devices => {}
            Peers => return self.peers(bridge).await,
            Network(req) => return self.network(bridge, req),
            Local(pairing) => return self.local(pairing).await,
            Select(ref c, remote) | Pause(ref c, remote) => {
                if matches!(a, Select(..)) {
                    self.command(SelectSync {
                        space: c.space.clone(),
                        pairing: c.pairing.clone(),
                        selected: !c.selected,
                        expected: c.selection_version,
                    })
                    .await?;
                } else {
                    self.command(PauseSync {
                        space: c.space.clone(),
                        pairing: c.pairing.clone(),
                        paused: !c.paused,
                        expected: c.pause_version,
                    })
                    .await?;
                }
                if remote {
                    return self.network(bridge, Request::new("exchange.catalog", json!({})));
                }
                return self.local(c.pairing.clone()).await;
            }
            Start => {
                self.prompt(
                    Input::Listen,
                    "Приём подключений",
                    "IP и порт, например 192.168.1.5:0",
                    suggested_address().unwrap_or_default(),
                    None,
                    "Начать приём",
                );
                return Ok(());
            }
            Manual => {
                self.prompt(
                    Input::Manual,
                    "Подключение",
                    "IP и порт устройства",
                    String::new(),
                    Some(("Код приглашения", String::new())),
                    "Далее",
                );
                return Ok(());
            }
            Listen(address) => {
                let _: Listener = self
                    .host(bridge, "host.start", json!({"address":address}))
                    .await?;
            }
            Stop => {
                let _: Listener = self.host(bridge, "host.stop", json!({})).await?;
            }
            Invite => {
                let _: Outgoing = self.host(bridge, "offer.create", json!({})).await?;
            }
            Copy => {
                let data: Outgoing = self.host(bridge, "offer.read", json!({})).await?;
                if !bridge.copy_to_clipboard(&data.offer.ok_or_else(invalid)?) {
                    return Err(unavailable());
                }
                self.engine.set_status("Код скопирован");
                return Ok(());
            }
            Qr => {
                let status: Listener = self.host(bridge, "host.status", json!({})).await?;
                let address = status.address.ok_or_else(invalid)?;
                let data: Presentation = self
                    .host(bridge, "offer.qr", json!({"address":address}))
                    .await?;
                let mut p = Page::new("Приглашение");
                p.qr = Some((data.modules, data.invitation.expires_at_unix_ms));
                p.note(address);
                p.button("Скрыть QR", Devices);
                self.show_page(p);
                return Ok(());
            }
            Cancel(inv) => {
                self.command(CancelInvitation {
                    invitation: inv.invitation,
                    expected: inv.version,
                })
                .await?;
            }
            Reject(peer) => {
                self.command(RejectPairing {
                    request: peer.request,
                    expected: peer.version,
                })
                .await?;
            }
            Unlink(peer) => {
                self.command(UnlinkPairing {
                    request: peer.request,
                    expected: peer.version,
                })
                .await?;
            }
        }
        self.devices(bridge).await
    }
}
