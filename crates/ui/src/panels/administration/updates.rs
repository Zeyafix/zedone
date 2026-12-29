use super::{Admin, NativeSession, Page, Result, UpdateCommand, now};
use zedone_core::updates::{UpdateChannel, UpdateFailure, UpdateStatus};

impl NativeSession {
    pub(in crate::panels) async fn updates(&mut self, command: UpdateCommand) -> Result<()> {
        let v = self.command(command).await?;
        let expected = v.version;
        let mut p = Page::new("Обновления");
        p.note(format!(
            "Установлено {} · {}",
            v.installed_version, v.installation_channel
        ));
        let (channel, other) = match v.channel {
            UpdateChannel::Stable => ("Стабильный", UpdateChannel::Nightly),
            UpdateChannel::Nightly => ("Nightly", UpdateChannel::Stable),
        };
        p.note(format!("Канал обновлений · {channel}"));
        p.note(match v.status {
            UpdateStatus::Never => "Проверок ещё не было",
            UpdateStatus::Checking => "Проверяем обновления…",
            UpdateStatus::Current => "Установлена актуальная версия",
            UpdateStatus::Available => "Доступно обновление",
            UpdateStatus::Failed => match v.failure {
                Some(UpdateFailure::Network) => {
                    "Нет связи с сервером обновлений. Проверьте подключение."
                }
                Some(UpdateFailure::InvalidFeed) => "Сервер вернул некорректные сведения о выпуске",
                Some(UpdateFailure::RateLimited) => "Сервер ограничил частоту запросов",
                _ => "Проверка прервалась",
            },
        });
        if let Some(r) = v.release {
            p.button(
                format!("Открыть выпуск {}", r.version),
                Admin::Release(r.url),
            );
        }
        if v.status == UpdateStatus::Checking {
            p.check_updates_at = Some(now() + 1000);
        } else {
            let wait = v.manual_after_ms.saturating_sub(now() as u64);
            if wait == 0 {
                p.button("Проверить сейчас", Admin::Updates(UpdateCommand::Check {}));
            } else {
                p.note(format!(
                    "Повторная проверка через {} мин.",
                    wait.div_ceil(60000)
                ));
                p.check_updates_at = Some(v.manual_after_ms.min(i64::MAX as u64) as i64);
            }
            p.button(
                if v.automatic {
                    "Отключить автоматическую проверку"
                } else {
                    "Включить автоматическую проверку"
                },
                Admin::Updates(UpdateCommand::Configure {
                    automatic: !v.automatic,
                    channel: v.channel,
                    expected,
                }),
            );
            p.button(
                if other == UpdateChannel::Stable {
                    "Выбрать стабильный канал"
                } else {
                    "Выбрать Nightly"
                },
                Admin::Updates(UpdateCommand::Configure {
                    automatic: v.automatic,
                    channel: other,
                    expected,
                }),
            );
        }
        p.button(
            "Обновить сведения",
            Admin::Updates(UpdateCommand::Inspect {}),
        );
        self.show_page(p);
        Ok(())
    }
}
