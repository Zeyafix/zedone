use super::*;
use std::collections::BTreeMap;
use zedone_core::{
    access_commands::{
        AccessMode, AccessScope, AccessSnapshot, InspectAccess, IssueAccess, ListAccess,
        ReplaceAccess, RevokeAccess,
    },
    pairing::{ConfirmPairing, PairingSnapshot},
};
use zedone_storage::access::{AccessKey, PendingAccess};

#[derive(Clone)]
pub(super) enum AccessAction {
    List,
    Inspect(String),
    Issue,
    Replace(AccessSnapshot),
    Revoke(AccessSnapshot),
    Pair(PairingSnapshot),
    Admin,
    Space(String),
    Expiry,
    Save,
    Copy,
}
impl From<AccessAction> for Action {
    fn from(a: AccessAction) -> Self {
        Self::Access(a)
    }
}

#[derive(Default)]
pub(super) struct Grant {
    replace: Option<AccessSnapshot>,
    pair: Option<PairingSnapshot>,
    admin: bool,
    spaces: BTreeMap<String, AccessMode>,
    until: Option<i64>,
}

fn mode(value: Option<&AccessMode>) -> &'static str {
    match value {
        None => "нет доступа",
        Some(AccessMode::Read) => "чтение",
        Some(AccessMode::ReadWrite) => "чтение и запись",
    }
}
fn expiry(time: Option<i64>) -> String {
    match time {
        None => "Без ограничения срока".into(),
        Some(t) if t <= now() => "Срок истёк".into(),
        Some(t) => format!("Осталось {} мин.", (t - now() + 59999) / 60000),
    }
}
impl Grant {
    fn from_snapshot(s: &AccessSnapshot) -> Self {
        let spaces = match &s.scope {
            AccessScope::Administration(_) => BTreeMap::new(),
            AccessScope::Spaces(v) => v.spaces.clone(),
            AccessScope::AdministrationAndSpaces(v) => v.spaces.clone(),
        };
        Self {
            admin: !matches!(s.scope, AccessScope::Spaces(_)),
            spaces,
            until: s.expires_at_unix_ms,
            replace: Some(s.clone()),
            pair: None,
        }
    }
    fn scope(&self) -> AccessScope {
        match (self.admin, self.spaces.is_empty()) {
            (true, true) => AccessScope::administration(),
            (true, false) => AccessScope::administration_and_spaces(self.spaces.clone()),
            _ => AccessScope::spaces(self.spaces.clone()),
        }
    }
}

impl NativeSession {
    async fn access_list(&mut self) -> Result<()> {
        let mut p = Page::new("Ключи доступа");
        p.button("Выдать ключ", AccessAction::Issue);
        let mut after = None;
        loop {
            let list = self.command(ListAccess { after }).await?;
            for s in list.entries {
                let status = if s.revoked {
                    "Отозван".into()
                } else {
                    expiry(s.expires_at_unix_ms)
                };
                p.button(
                    format!("{} · {status}", s.subject),
                    AccessAction::Inspect(s.subject),
                );
            }
            after = list.next;
            if after.is_none() {
                break;
            }
        }
        self.connections.issued = None;
        self.show_page(p);
        Ok(())
    }
    async fn inspect_access(&mut self, subject: String) -> Result<()> {
        let s = self.command(InspectAccess { subject }).await?;
        let mut p = Page::new("Права доступа");
        p.note(s.subject.clone());
        let g = Grant::from_snapshot(&s);
        if g.admin {
            p.note("Администрирование")
        }
        for (id, m) in &g.spaces {
            p.note(format!("{} · {}", self.space_label(id), mode(Some(m))));
        }
        if s.revoked {
            p.note("Ключ отозван")
        } else {
            p.note(expiry(g.until));
            if s.subject == self.connections.subject {
                p.note("Ключ текущего сеанса")
            } else {
                p.button("Заменить ключ и права", AccessAction::Replace(s.clone()));
                p.confirm("Отозвать ключ",format!("Доступ {} будет прекращён. Для повторного подключения понадобится новый ключ.",s.subject),AccessAction::Revoke(s));
            }
        }
        p.button("К списку ключей", AccessAction::List);
        self.show_page(p);
        Ok(())
    }

    fn space_label(&self, id: &str) -> String {
        self.engine
            .spaces
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| id.into())
    }

    fn grant_page(&mut self) -> Result<()> {
        let g = self.connections.grant.as_ref().ok_or_else(invalid)?;
        let mut p = Page::new("Настройка прав");
        let (label, question) = if let Some(peer) = &g.pair {
            p.note(format!("{} · {}", peer.label, peer.request));
            ("Подключить устройство", "Разрешить подключение устройства")
        } else if let Some(s) = &g.replace {
            p.note(format!("Замена ключа {} отключит старый ключ.", s.subject));
            ("Заменить ключ", "Отключить старый ключ и выдать новый")
        } else {
            ("Создать ключ", "Выдать ключ")
        };
        p.button(
            if g.admin {
                "Администрирование включено"
            } else {
                "Администрирование выключено"
            },
            AccessAction::Admin,
        );
        p.button(format!("Срок · {}", expiry(g.until)), AccessAction::Expiry);
        p.note("Нажмите на пространство, чтобы изменить права.");
        let mut ids: Vec<_> = self
            .engine
            .active_spaces()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        for id in g.spaces.keys() {
            if !ids.contains(id) {
                ids.push(id.clone())
            }
        }
        for id in ids {
            p.button(
                format!("{} · {}", self.space_label(&id), mode(g.spaces.get(&id))),
                AccessAction::Space(id),
            );
        }
        if (g.admin || !g.spaces.is_empty()) && g.until.is_none_or(|t| t > now()) {
            let mut summary = format!(
                "{question}? {}. {}",
                if g.admin {
                    "Администрирование включено"
                } else {
                    "Без администрирования"
                },
                expiry(g.until)
            );
            for (id, m) in &g.spaces {
                summary.push_str(&format!("\n{} · {}", self.space_label(id), mode(Some(m))))
            }
            p.confirm(label, summary, AccessAction::Save);
        }
        p.button("Отмена", Action::Cancel);
        self.show_page(p);
        Ok(())
    }

    async fn save_grant(&mut self) -> Result<()> {
        let g = self.connections.grant.as_ref().ok_or_else(invalid)?;
        let scope = g.scope();
        let expires_at_unix_ms = g.until;
        if let Some(peer) = &g.pair {
            self.command(ConfirmPairing {
                request: peer.request.clone(),
                expected: peer.version,
                scope,
                expires_at_unix_ms,
            })
            .await?;
            self.hub();
            self.engine.set_status("Устройство подключено");
            return Ok(());
        }
        let (snapshot, key) = if let Some(s) = &g.replace {
            let key = AccessKey::generate().map_err(|_| unavailable())?;
            let snapshot = self
                .command(ReplaceAccess {
                    subject: s.subject.clone(),
                    expected: s.version,
                    verifier: key.registration_verifier(),
                    scope,
                    expires_at_unix_ms,
                })
                .await?;
            (snapshot, Secret::new(key.credential().0.to_vec()))
        } else {
            let pending = PendingAccess::generate().map_err(|_| unavailable())?;
            let snapshot = self
                .command(IssueAccess {
                    subject: pending.subject().into(),
                    verifier: pending.registration_verifier(),
                    scope,
                    expires_at_unix_ms,
                })
                .await?;
            (snapshot, Secret::new(pending.credential().0.to_vec()))
        };
        let mut p = Page::new("Ключ создан");
        p.note(snapshot.subject.clone());
        p.note(
            "Скопируйте ключ до выхода с экрана. Передавайте его только доверенному получателю.",
        );
        p.button("Скопировать ключ", AccessAction::Copy);
        p.button("Готово", AccessAction::List);
        self.connections.grant = None;
        self.connections.issued = Some((snapshot, key));
        self.show_page(p);
        Ok(())
    }

    pub(super) async fn access_action(
        &mut self,
        a: AccessAction,
        bridge: &dyn HostBridge,
    ) -> Result<()> {
        use AccessAction::*;
        match a {
            List => return self.access_list().await,
            Inspect(id) => return self.inspect_access(id).await,
            Revoke(s) => {
                self.command(RevokeAccess {
                    subject: s.subject,
                    expected: s.version,
                })
                .await?;
                return self.access_list().await;
            }
            Issue => self.connections.grant = Some(Grant::default()),
            Pair(peer) => {
                self.connections.grant = Some(Grant {
                    pair: Some(peer),
                    ..Default::default()
                })
            }
            Replace(s) => self.connections.grant = Some(Grant::from_snapshot(&s)),
            Save => return self.save_grant().await,
            Copy => {
                let (issued, key) = self.connections.issued.as_ref().ok_or_else(invalid)?;
                let s = self
                    .command(InspectAccess {
                        subject: issued.subject.clone(),
                    })
                    .await?;
                if s.version != issued.version
                    || s.revoked
                    || s.expires_at_unix_ms.is_some_and(|t| t <= now())
                {
                    return Err(CommandError {
                        code: ErrorCode::AccessDenied,
                    });
                }
                if !bridge.copy_to_clipboard(&crate::session::hex_bytes(key)) {
                    return Err(unavailable());
                }
                self.engine.set_status("Ключ скопирован");
                return Ok(());
            }
            other => {
                let g = self.connections.grant.as_mut().ok_or_else(invalid)?;
                match other {
                    Admin => g.admin = !g.admin,
                    Expiry => {
                        let remaining = g.until.map(|t| t - now());
                        g.until = match remaining {
                            None => Some(now() + 3_600_000),
                            Some(d) if d <= 3_600_000 => Some(now() + 86_400_000),
                            Some(d) if d <= 86_400_000 => Some(now() + 2_592_000_000),
                            _ => None,
                        };
                    }
                    Space(id) => match g.spaces.remove(&id) {
                        None => {
                            g.spaces.insert(id, AccessMode::Read);
                        }
                        Some(AccessMode::Read) => {
                            g.spaces.insert(id, AccessMode::ReadWrite);
                        }
                        Some(AccessMode::ReadWrite) => {}
                    },
                    _ => return Err(invalid()),
                }
            }
        }
        self.grant_page()
    }
}
