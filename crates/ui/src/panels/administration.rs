mod backups;
mod installation;
mod legal;
mod updates;

use super::{
    Action, CommandError, CommandResponse, ErrorCode, HostBridge, LocalCommand, NativeSession,
    Page, Result, UiAction, invalid, now, random_command_id, unavailable,
};
use backups::Backup;
use legal::Document;
use zedone_core::{
    installation_cleanup::CleanupCommand,
    installation_setup::{SetupCommand, SetupPhase},
    maintenance::MaintenanceCommand,
    updates::UpdateCommand,
};

#[derive(Clone)]
pub(super) enum Admin {
    Setup(SetupCommand),
    Maintenance(MaintenanceCommand),
    Cleanup(CleanupCommand),
    Loss(CleanupCommand),
    Backup(Backup),
    Updates(UpdateCommand),
    Release(String),
    Document(Document, usize),
    Components(usize),
}

impl From<Admin> for Action {
    fn from(value: Admin) -> Self {
        Self::Admin(value)
    }
}

impl NativeSession {
    pub(super) fn panel_home(&mut self) {
        if self.engine.panels.admin {
            self.settings()
        } else {
            self.hub()
        }
    }

    pub(super) fn settings(&mut self) {
        self.panels.job = None;
        self.panels.clear_input();
        self.panels.issued = None;
        self.panels.grant = None;
        self.engine.panels.admin = true;
        let mut p = Page::new("Настройки");
        p.home = true;
        if self.key().is_some() {
            p.button("Резервные копии и восстановление", Backup::Home);
            p.button("Обновления", Admin::Updates(UpdateCommand::Inspect {}));
        } else {
            p.button(
                "Настройка локального доступа",
                Admin::Setup(SetupCommand::Inspect {}),
            );
        }
        p.button(
            "Обслуживание базы",
            Admin::Maintenance(MaintenanceCommand::Inspect {}),
        );
        p.button(
            "Очистка установки",
            Admin::Cleanup(CleanupCommand::Inspect {}),
        );
        p.button(
            "Лицензии и авторство",
            Admin::Document(Document::License, 0),
        );
        self.show_page(p);
    }

    async fn owner_command<C: LocalCommand>(
        &self,
        bridge: &dyn HostBridge,
        id: [u8; 16],
        command: C,
    ) -> Result<C::Output> {
        let key = bridge.owner_key().ok_or_else(unavailable)?;
        match self.client().execute(id, command, &key).await {
            CommandResponse::Ok(ok) => Ok(ok.result),
            CommandResponse::Error(e) => Err(e.error),
        }
    }

    pub(crate) async fn bootstrap(&mut self, bridge: &dyn HostBridge) -> Result<()> {
        let result = self.initialize_access(bridge).await;
        if result.is_err() {
            self.engine.panels.admin = true;
            let _ = self
                .admin_action(Admin::Setup(SetupCommand::Inspect {}), bridge)
                .await;
        }
        result
    }

    async fn initialize_access(&self, bridge: &dyn HostBridge) -> Result<()> {
        let state = self
            .owner_command(bridge, random_command_id(), SetupCommand::Inspect {})
            .await?;
        let (id, expected) = match state.phase {
            SetupPhase::Available => (random_command_id(), state.version),
            SetupPhase::Pending => (
                state.initialization.ok_or_else(invalid)?.0,
                state.pending_expected.ok_or_else(invalid)?,
            ),
            SetupPhase::Initialized => return Ok(()),
            SetupPhase::Blocked => {
                return Err(CommandError {
                    code: ErrorCode::Conflict,
                });
            }
        };
        self.owner_command(
            bridge,
            id,
            SetupCommand::Initialize {
                expected,
                confirmed: true,
            },
        )
        .await?;
        Ok(())
    }

    pub(super) async fn admin_action(&mut self, a: Admin, bridge: &dyn HostBridge) -> Result<()> {
        match a {
            Admin::Setup(command) => {
                let state = self
                    .owner_command(bridge, random_command_id(), command)
                    .await?;
                let mut p = Page::new("Локальный доступ");
                match state.phase {
                    SetupPhase::Available => p.button(
                        "Создать администратора",
                        Action::Native(UiAction::BootstrapAccess),
                    ),
                    SetupPhase::Pending => {
                        p.note("Создание администратора прервано. Продолжение использует исходный запрос.");
                        p.button(
                            "Повторить настройку",
                            Action::Native(UiAction::BootstrapAccess),
                        );
                        p.confirm(
                            "Отменить настройку",
                            "Отменить незавершённую настройку этой установки?".into(),
                            Admin::Setup(SetupCommand::Cancel {
                                expected: state.version,
                                initialization: state.initialization.ok_or_else(invalid)?.0,
                            }),
                        );
                    }
                    SetupPhase::Initialized => {
                        p.note("Администратор уже создан. Проверьте локальный доступ к установке.")
                    }
                    SetupPhase::Blocked => {
                        p.note("Настройка недоступна. Проверьте локальный доступ и состояние базы в разделе обслуживания.");
                        p.button("Проверить ещё раз", Admin::Setup(SetupCommand::Inspect {}));
                    }
                }
                self.show_page(p);
            }
            Admin::Maintenance(command) => self.maintenance(bridge, command).await?,
            Admin::Cleanup(command) => self.cleanup(bridge, command).await?,
            Admin::Loss(command) => {
                let mut p = Page::new("Окончательная очистка");
                p.note("Возможно удаление последней копии данных. После начала удаления отменить очистку нельзя.");
                p.button("Очистить окончательно", Admin::Cleanup(command));
                p.button(
                    "Вернуться к составу",
                    Admin::Cleanup(CleanupCommand::Inspect {}),
                );
                self.show_page(p);
            }
            Admin::Backup(action) => self.backups(action).await?,
            Admin::Updates(command) => self.updates(command).await?,
            Admin::Release(url) => {
                if crate::safe_http_url(&url).is_none() || !bridge.open_external_url(&url) {
                    return Err(unavailable());
                }
            }
            Admin::Document(doc, offset) => self.show_page(legal::document(doc, offset)),
            Admin::Components(start) => self.show_page(legal::components(start)),
        }
        Ok(())
    }
}
