mod access;
mod administration;
use administration::Admin;
mod conflicts;
mod devices;
mod page;

use crate::{
    ActiveScreen, HostBridge, NativeSession, PromptKind, PromptModal, UiAction, error_label,
    random_command_id,
};
use access::{AccessAction, Grant};
use conflicts::ConflictAction;
use devices::DeviceAction;
pub(crate) use page::Page;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zedone_adapters::{LocalCommand, secrets::Secret};
use zedone_core::{
    error::{CommandError, ErrorCode},
    wire::CommandResponse,
};

type Result<T> = std::result::Result<T, CommandError>;
fn invalid() -> CommandError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
}
fn unavailable() -> CommandError {
    CommandError {
        code: ErrorCode::Unavailable,
    }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Clone)]
enum Action {
    Admin(Admin),
    Native(UiAction),
    Access(AccessAction),
    Device(DeviceAction),
    Conflict(ConflictAction),
    Confirm(String, Box<Action>),
    Cancel,
}

#[derive(Clone)]
enum Input {
    Listen,
    Manual,
    Label,
    Text(ConflictAction),
    Tag(ConflictAction),
}

#[derive(Default)]
pub(crate) struct Panels {
    pub subject: String,
    previous: Option<ActiveScreen>,
    input: Option<Input>,
    offer: Option<Secret>,
    address: String,
    issued: Option<(zedone_core::access_commands::AccessSnapshot, Secret)>,
    grant: Option<Grant>,
    generation: u64,
    job: Option<devices::Job>,
}

impl Panels {
    pub fn accept_code(&mut self, text: &str) -> bool {
        if matches!(self.input, Some(Input::Manual)) {
            self.offer = Some(Secret::new(text.trim().as_bytes().to_vec()));
            return true;
        }
        false
    }
    pub fn clear_input(&mut self) {
        self.input = None;
        self.offer = None;
        self.address.clear();
    }
}

impl NativeSession {
    pub(crate) async fn command<C: LocalCommand>(&self, parameters: C) -> Result<C::Output> {
        let key = self.key().ok_or(CommandError {
            code: ErrorCode::AccessDenied,
        })?;
        match self
            .client()
            .execute(random_command_id(), parameters, key)
            .await
        {
            CommandResponse::Ok(ok) => Ok(ok.result),
            CommandResponse::Error(err) => Err(err.error),
        }
    }

    pub async fn poll_panels(&mut self, bridge: &dyn HostBridge) -> bool {
        if self
            .engine
            .panels
            .check_updates_at
            .is_some_and(|deadline| deadline <= now())
        {
            if let Err(e) = self
                .updates(zedone_core::updates::UpdateCommand::Inspect {})
                .await
            {
                self.engine.panels.check_updates_at = None;
                self.report_panel_error(e);
            }
            return true;
        }
        self.poll_devices(bridge).await
    }
    pub(crate) fn protect_panels(&mut self) {
        if matches!(self.panels.input, Some(Input::Manual))
            || self.panels.issued.is_some()
            || self.panels.offer.is_some()
            || self.engine.panels.qr.is_some()
        {
            self.close_panels();
        }
    }

    fn show_page(&mut self, mut page: Page) {
        if self.engine.screen != ActiveScreen::Panel {
            self.panels.previous = Some(self.engine.screen);
            self.engine.capture_focus_return();
        }
        self.panels.generation = self.panels.generation.wrapping_add(1);
        page.admin = self.engine.panels.admin;
        page.generation = self.panels.generation;
        self.engine.panels = page;
        self.engine.screen = ActiveScreen::Panel;
        self.engine.focused_node_id = None;
        self.engine.set_status("");
        self.engine.mark_dirty();
    }

    pub(crate) fn close_panels(&mut self) {
        if self.engine.screen != ActiveScreen::Panel {
            return;
        }
        self.panels.clear_input();
        self.panels.job = None;
        self.panels.issued = None;
        self.panels.grant = None;
        self.engine.panels = Page::default();
        self.engine.prompt_modal = None;
        self.engine.screen = self.panels.previous.take().unwrap_or(ActiveScreen::Board);
        self.engine.restore_focus_by_label();
        self.engine.mark_dirty();
    }

    fn hub(&mut self) {
        self.engine.panels.admin = false;
        self.panels.job = None;
        self.panels.clear_input();
        self.panels.issued = None;
        self.panels.grant = None;
        let mut p = Page::new("Связь");
        p.home = true;
        p.button("Устройства и сопряжение", DeviceAction::Devices);
        p.button("Синхронизация пространств", DeviceAction::Peers);
        p.button("Ключи доступа", AccessAction::List);
        p.button("Конфликты", ConflictAction::Spaces);
        self.show_page(p);
    }

    fn prompt(
        &mut self,
        input: Input,
        title: &str,
        label: &str,
        value: String,
        secondary: Option<(&str, String)>,
        submit: &str,
    ) {
        self.panels.generation = self.panels.generation.wrapping_add(1);
        let secret_input = matches!(input, Input::Manual);
        self.panels.input = Some(input);
        self.engine.capture_focus_return();
        self.engine.prompt_modal = Some(PromptModal {
            kind: PromptKind::Connection { secret_input },
            title: title.into(),
            primary_label: label.into(),
            secondary_label: secondary.as_ref().map(|s| s.0.into()),
            submit_label: submit.into(),
            primary_value: value,
            secondary_value: secondary.map(|s| s.1).unwrap_or_default(),
            text_sync_revision: self.panels.generation,
            error: None,
        });
        self.engine.focused_node_id = None;
        self.engine.mark_dirty();
    }

    fn report_panel_error(&mut self, err: CommandError) -> CommandError {
        let message = if self.engine.panels.admin {
            error_label(err.code)
        } else {
            match err.code {
                ErrorCode::AccessDenied => "Проверьте права, срок доступа и приглашение",
                ErrorCode::Unavailable | ErrorCode::OutcomeUnknown => {
                    "Проверьте связь и обновите состояние перед повтором"
                }
                _ => error_label(err.code),
            }
        };
        if let Some(m) = self.engine.prompt_modal.as_mut() {
            m.error = Some(message.into())
        }
        self.engine.set_status(message);
        err
    }

    pub fn resolve_native_action(&self, action: UiAction) -> UiAction {
        if let UiAction::PanelRow { generation, index } = action
            && self.engine.screen == ActiveScreen::Panel
            && !self.engine.has_modal()
            && generation == self.engine.panels.generation
            && let Some(Action::Native(native)) = self.engine.panels.action(index)
        {
            return native;
        }
        action
    }

    pub(crate) async fn panel_action(
        &mut self,
        action: UiAction,
        bridge: &dyn HostBridge,
    ) -> Result<bool> {
        if self.engine.has_modal() && !matches!(action, UiAction::SubmitPromptDialog) {
            return Ok(false);
        }
        if matches!(action, UiAction::OpenAdministration) {
            self.settings();
            return Ok(true);
        }
        if self.key().is_none()
            && (!self.engine.panels.admin || matches!(action, UiAction::OpenConnections))
        {
            return Err(CommandError {
                code: ErrorCode::AccessDenied,
            });
        }
        let action = match action {
            UiAction::OpenConnections => {
                self.hub();
                return Ok(true);
            }
            UiAction::PanelBack => {
                if self.engine.panels.home {
                    self.close_panels()
                } else {
                    self.panel_home()
                }
                return Ok(true);
            }
            UiAction::PanelRow { generation, index }
                if self.engine.screen == ActiveScreen::Panel
                    && generation == self.engine.panels.generation
                    && !self.engine.has_modal() =>
            {
                let Some(action) = self.engine.panels.action(index) else {
                    return Ok(false);
                };
                action
            }
            UiAction::SubmitPromptDialog => {
                return self
                    .submit_connection(bridge)
                    .await
                    .map(|_| true)
                    .map_err(|e| self.report_panel_error(e));
            }
            _ => return Ok(false),
        };
        let result = match action {
            Action::Admin(a) => self.admin_action(a, bridge).await,
            Action::Native(_) => return Ok(false),
            Action::Access(a) => self.access_action(a, bridge).await,
            Action::Device(a) => self.device_action(a, bridge).await,
            Action::Conflict(a) => self.conflict_action(a).await,
            Action::Confirm(message, action) => {
                let mut p = Page::new("Подтверждение");
                p.note(message);
                p.button("Подтвердить", *action);
                p.button("Отмена", Action::Cancel);
                self.show_page(p);
                Ok(())
            }
            Action::Cancel => {
                self.panel_home();
                Ok(())
            }
        };
        result.map(|_| true).map_err(|e| self.report_panel_error(e))
    }

    async fn submit_connection(&mut self, bridge: &dyn HostBridge) -> Result<()> {
        let input = self.panels.input.clone().ok_or_else(invalid)?;
        let m = self.engine.prompt_modal.as_ref().ok_or_else(invalid)?;
        let value = m.primary_value.clone();
        if matches!(input, Input::Manual)
            && self
                .panels
                .offer
                .as_ref()
                .is_some_and(|s| s.first() == Some(&b'{'))
        {
            let text = self.panels.offer.as_ref().ok_or_else(invalid)?.clone();
            return self
                .receive_invitation(std::str::from_utf8(&text).map_err(|_| invalid())?, bridge)
                .await;
        }
        if value.trim().is_empty() {
            return Err(invalid());
        }
        match input {
            Input::Text(action) | Input::Tag(action) => {
                self.submit_conflict(action, value, m.secondary_value.clone())
                    .await?;
            }
            Input::Manual => {
                self.panels.address = value.trim().into();
                if self.panels.offer.as_ref().is_none_or(|s| s.is_empty()) {
                    return Err(invalid());
                }
                self.label_prompt();
                return Ok(());
            }
            Input::Listen => {
                self.device_action(DeviceAction::Listen(value.trim().into()), bridge)
                    .await?
            }
            Input::Label => self.prepare_peer(bridge, value.trim()).await?,
        }
        self.engine.prompt_modal = None;
        self.panels.clear_input();
        self.engine.mark_dirty();
        Ok(())
    }
}
