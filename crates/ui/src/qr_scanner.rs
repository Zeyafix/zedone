#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrPhase {
    Idle,
    Permission,
    Scanning,
    Stopping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrPermission {
    Granted,
    Denied,
    Prompt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrDriverEffect {
    CheckPermission { generation: u64 },
    RequestPermission { generation: u64 },
    StartCamera { generation: u64 },
    StopCamera { generation: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrScannerState {
    pub phase: QrPhase,
    pub permission_pending: bool,
    pub blocked: bool,
    pub message: String,
    pub last_scanned: Option<String>,
}

impl Default for QrScannerState {
    fn default() -> Self {
        Self {
            phase: QrPhase::Idle,
            permission_pending: false,
            blocked: false,
            message: String::new(),
            last_scanned: None,
        }
    }
}

pub struct QrScannerMachine {
    state: QrScannerState,
    generation: u64,
    active_scan_generation: Option<u64>,
    stopping_generation: Option<u64>,
    pending_delivery: Option<(u64, String)>,
    disposed: bool,
}

impl Default for QrScannerMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl QrScannerMachine {
    pub fn new() -> Self {
        Self {
            state: QrScannerState::default(),
            generation: 0,
            active_scan_generation: None,
            stopping_generation: None,
            pending_delivery: None,
            disposed: false,
        }
    }

    pub fn state(&self) -> &QrScannerState {
        &self.state
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.state.phase, QrPhase::Idle)
    }

    pub fn start(&mut self) -> Vec<QrDriverEffect> {
        if self.disposed || self.state.phase != QrPhase::Idle {
            return Vec::new();
        }
        if self.state.blocked {
            self.state.message = "Остановка камеры не подтверждена. Перезапустите приложение перед новым сканированием. Ручной ввод доступен.".to_owned();
            return Vec::new();
        }
        if self.state.permission_pending || self.active_scan_generation.is_some() {
            self.state.message = "Предыдущее сканирование ещё завершается. Повторите позже или введите данные вручную.".to_owned();
            return Vec::new();
        }
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        self.state.phase = QrPhase::Permission;
        self.state.permission_pending = true;
        self.state.message =
            "Разрешите камеру для чтения QR. Можно отменить и ввести данные вручную.".to_owned();
        vec![QrDriverEffect::CheckPermission { generation }]
    }

    pub fn on_permission_checked(
        &mut self,
        generation: u64,
        permission: QrPermission,
    ) -> Vec<QrDriverEffect> {
        if generation != self.generation || self.disposed {
            self.state.permission_pending = false;
            return Vec::new();
        }
        match permission {
            QrPermission::Granted => self.begin_camera(generation),
            QrPermission::Prompt => vec![QrDriverEffect::RequestPermission { generation }],
            QrPermission::Denied => {
                self.state.permission_pending = false;
                self.state.phase = QrPhase::Idle;
                self.state.message = "Нет разрешения камеры. Введите адрес и код вручную или разрешите камеру в настройках Android и повторите.".to_owned();
                Vec::new()
            }
        }
    }

    pub fn on_permission_result(&mut self, generation: u64, granted: bool) -> Vec<QrDriverEffect> {
        if generation != self.generation || self.disposed {
            self.state.permission_pending = false;
            return Vec::new();
        }
        if granted {
            self.begin_camera(generation)
        } else {
            self.state.permission_pending = false;
            self.state.phase = QrPhase::Idle;
            self.state.message = "Нет разрешения камеры. Введите адрес и код вручную или разрешите камеру в настройках Android и повторите.".to_owned();
            Vec::new()
        }
    }

    fn begin_camera(&mut self, generation: u64) -> Vec<QrDriverEffect> {
        self.state.permission_pending = false;
        self.state.phase = QrPhase::Scanning;
        self.state.message =
            "Наведите камеру на QR другого устройства. Можно отменить и ввести данные вручную."
                .to_owned();
        self.active_scan_generation = Some(generation);
        vec![QrDriverEffect::StartCamera { generation }]
    }

    pub fn on_qr_decoded(&mut self, generation: u64, text: String) -> Vec<QrDriverEffect> {
        if self.disposed
            || self.state.phase != QrPhase::Scanning
            || self.active_scan_generation != Some(generation)
            || generation != self.generation
        {
            return Vec::new();
        }
        self.generation = self.generation.saturating_add(1);
        let delivery_gen = self.generation;
        self.pending_delivery = Some((delivery_gen, text));
        self.stop_with_message(
            "QR прочитан. Проверяем данные подключения.".to_owned(),
            true,
        )
    }

    pub fn on_camera_error(&mut self, generation: u64) -> Vec<QrDriverEffect> {
        if generation != self.generation && self.active_scan_generation != Some(generation) {
            return Vec::new();
        }
        self.pending_delivery = None;
        self.stop_with_message(
            "Сканер недоступен. Приглашение не проверялось. Введите адрес и код вручную или повторите после готовности камеры и распознавания."
                .to_owned(),
            false,
        )
    }

    pub fn on_scan_timeout(&mut self, generation: u64) -> Vec<QrDriverEffect> {
        if self.state.phase != QrPhase::Scanning || self.active_scan_generation != Some(generation)
        {
            return Vec::new();
        }
        self.pending_delivery = None;
        self.stop_with_message(
            "QR не прочитан за 20 секунд. Камера или распознавание могут быть недоступны. Введите данные вручную или повторите, когда распознавание будет готово."
                .to_owned(),
            false,
        )
    }

    pub fn cancel(&mut self) -> Vec<QrDriverEffect> {
        self.pending_delivery = None;
        self.stop_with_message(
            "Сканирование отменено. Можно ввести адрес и код вручную.".to_owned(),
            false,
        )
    }

    pub fn dispose(&mut self) -> Vec<QrDriverEffect> {
        self.disposed = true;
        self.pending_delivery = None;
        self.stop_with_message(String::new(), false)
    }

    fn stop_with_message(
        &mut self,
        message: String,
        preserve_delivery: bool,
    ) -> Vec<QrDriverEffect> {
        if !preserve_delivery {
            self.generation = self.generation.saturating_add(1);
            self.pending_delivery = None;
        }
        if !message.is_empty() {
            self.state.message = message;
        }
        if self.stopping_generation.is_some() {
            return Vec::new();
        }
        let Some(active_gen) = self.active_scan_generation else {
            self.state.phase = QrPhase::Idle;
            return Vec::new();
        };
        self.state.phase = QrPhase::Stopping;
        self.stopping_generation = Some(active_gen);
        vec![QrDriverEffect::StopCamera {
            generation: active_gen,
        }]
    }

    pub fn on_camera_stopped(&mut self, generation: u64, ok: bool) -> Option<String> {
        if self.stopping_generation != Some(generation) {
            return None;
        }
        self.stopping_generation = None;
        self.active_scan_generation = None;
        self.state.phase = QrPhase::Idle;
        if !ok {
            self.state.blocked = true;
            self.pending_delivery = None;
            self.state.message = "Остановка камеры не подтверждена. Перезапустите приложение перед новым сканированием. Ручной ввод доступен.".to_owned();
            return None;
        }
        let delivered = self
            .pending_delivery
            .take()
            .and_then(|(delivery_gen, text)| {
                if !self.disposed && delivery_gen == self.generation && !self.state.blocked {
                    Some(text)
                } else {
                    None
                }
            });
        if let Some(ref value) = delivered {
            self.state.last_scanned = Some(value.clone());
        }
        delivered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_denial_leaves_manual_input_available_without_scan() {
        let mut qr = QrScannerMachine::new();
        let fx = qr.start();
        assert_eq!(fx, vec![QrDriverEffect::CheckPermission { generation: 1 }]);
        let fx2 = qr.on_permission_checked(1, QrPermission::Denied);
        assert!(fx2.is_empty());
        assert_eq!(qr.state().phase, QrPhase::Idle);
        assert!(qr.state().message.contains("Нет разрешения"));
        assert!(qr.state().message.contains("вручную"));
    }

    #[test]
    fn cancelled_permission_blocks_late_camera_start() {
        let mut qr = QrScannerMachine::new();
        let _ = qr.start();
        let _ = qr.cancel();
        assert_eq!(qr.state().phase, QrPhase::Idle);
        assert!(qr.state().permission_pending);
        assert!(qr.start().is_empty());
        let late = qr.on_permission_checked(1, QrPermission::Granted);
        assert!(late.is_empty());
        assert!(!qr.state().permission_pending);
    }

    #[test]
    fn scanning_closes_camera_before_delivering_exact_text() {
        let mut qr = QrScannerMachine::new();
        let _ = qr.start();
        let prompt = qr.on_permission_checked(1, QrPermission::Prompt);
        assert_eq!(
            prompt,
            vec![QrDriverEffect::RequestPermission { generation: 1 }]
        );
        let cam = qr.on_permission_result(1, true);
        assert_eq!(cam, vec![QrDriverEffect::StartCamera { generation: 1 }]);
        assert_eq!(qr.state().phase, QrPhase::Scanning);
        let stop = qr.on_qr_decoded(1, " exact QR café 😀 ".to_owned());
        assert_eq!(stop, vec![QrDriverEffect::StopCamera { generation: 1 }]);
        assert_eq!(qr.state().phase, QrPhase::Stopping);
        assert!(qr.state().last_scanned.is_none());
        let delivered = qr.on_camera_stopped(1, true);
        assert_eq!(delivered.as_deref(), Some(" exact QR café 😀 "));
        assert_eq!(qr.state().phase, QrPhase::Idle);
    }

    #[test]
    fn cancel_during_teardown_suppresses_read_result() {
        let mut qr = QrScannerMachine::new();
        let _ = qr.start();
        let _ = qr.on_permission_checked(1, QrPermission::Granted);
        let _ = qr.on_qr_decoded(1, "secret".to_owned());
        let _ = qr.cancel();
        let delivered = qr.on_camera_stopped(1, true);
        assert!(delivered.is_none());
        assert!(qr.state().last_scanned.is_none());
    }

    #[test]
    fn failed_teardown_blocks_further_camera_use_and_keeps_manual_path() {
        let mut qr = QrScannerMachine::new();
        let _ = qr.start();
        let _ = qr.on_permission_checked(1, QrPermission::Granted);
        let _ = qr.cancel();
        let _ = qr.on_camera_stopped(1, false);
        assert!(qr.state().blocked);
        assert_eq!(qr.state().phase, QrPhase::Idle);
        assert!(qr.start().is_empty());
        assert!(qr.state().message.contains("Ручной ввод доступен"));
    }

    #[test]
    fn timeout_and_camera_error_return_to_manual_input() {
        let mut qr = QrScannerMachine::new();
        let _ = qr.start();
        let _ = qr.on_permission_checked(1, QrPermission::Granted);
        let fx = qr.on_scan_timeout(1);
        assert_eq!(fx, vec![QrDriverEffect::StopCamera { generation: 1 }]);
        assert!(qr.on_camera_stopped(1, true).is_none());
        assert!(!qr.state().blocked);
        assert!(qr.state().message.contains("вручную"));

        let _ = qr.start();
        let next_gen = qr.generation;
        let _ = qr.on_permission_checked(next_gen, QrPermission::Granted);
        let fx2 = qr.on_camera_error(next_gen);
        assert_eq!(
            fx2,
            vec![QrDriverEffect::StopCamera {
                generation: next_gen
            }]
        );
        assert!(qr.on_camera_stopped(next_gen, true).is_none());
        assert!(qr.state().message.contains("Приглашение не проверялось"));
    }
}
