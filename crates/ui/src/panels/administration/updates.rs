use super::{Admin, NativeSession, Page, Result, UpdateCommand, now};
use zedone_core::updates::{UpdateChannel, UpdateDownloadStatus, UpdateFailure, UpdateStatus};

fn format_mb(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / (1024 * 1024);
    format!("{}.{}", tenths / 10, tenths % 10)
}

fn download_failure_message(failure: Option<&UpdateFailure>) -> &'static str {
    match failure {
        Some(UpdateFailure::UntrustedSignature) => {
            "Подпись обновления не прошла проверку. Установка заблокирована."
        }
        Some(UpdateFailure::ChecksumMismatch) => {
            "Контрольная сумма файла не совпала. Загруженный файл удалён."
        }
        Some(UpdateFailure::ChannelMismatch) => {
            "Выпуск принадлежит другому каналу и не может заменить текущую установку."
        }
        Some(UpdateFailure::TargetMismatch) => {
            "Пакет не соответствует текущей платформе или архитектуре."
        }
        Some(UpdateFailure::DowngradeRejected) => "Понижение версии запрещено.",
        Some(UpdateFailure::CertificateMismatch) => {
            "Сертификат подписи APK не соответствует каналу установки."
        }
        Some(UpdateFailure::VerificationUnavailable) => {
            "Автоматическая проверка подписи недоступна для этой сборки. Откройте выпуск вручную."
        }
        Some(UpdateFailure::InstallPermissionDenied) => {
            "Нет разрешения на установку обновлений из ZeDone."
        }
        Some(UpdateFailure::InstallFailed) => "Не удалось запустить установку обновления.",
        Some(UpdateFailure::Network) => {
            "Ошибка сети при загрузке обновления. Проверьте подключение."
        }
        Some(UpdateFailure::RateLimited) => "Сервер ограничил частоту запросов. Попробуйте позже.",
        Some(UpdateFailure::InvalidFeed) => {
            "Сведения о пакете обновления повреждены или некорректны."
        }
        Some(UpdateFailure::Cancelled) => "Загрузка обновления отменена.",
        Some(UpdateFailure::Interrupted) | None => "Загрузка или установка прервалась.",
    }
}

impl NativeSession {
    pub async fn refresh_updates_panel(&mut self) -> bool {
        if self.engine.screen == crate::ActiveScreen::Panel
            && self.engine.panels.title == "Обновления"
        {
            let _ = self.updates(UpdateCommand::Inspect {}).await;
            true
        } else {
            false
        }
    }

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

        let download_version = v
            .download
            .version
            .as_deref()
            .or_else(|| v.release.as_ref().map(|r| r.version.as_str()))
            .unwrap_or("");
        let download_busy = matches!(
            v.download.status,
            UpdateDownloadStatus::Downloading
                | UpdateDownloadStatus::Verifying
                | UpdateDownloadStatus::Installing
        );

        match v.download.status {
            UpdateDownloadStatus::Idle => {
                if v.can_download
                    && let Some(r) = &v.release
                {
                    p.button(
                        format!("Скачать обновление {}", r.version),
                        Admin::Updates(UpdateCommand::Download { expected }),
                    );
                }
            }
            UpdateDownloadStatus::Downloading => {
                let progress = match v.download.total_bytes {
                    Some(total) if total > 0 => {
                        let pct = v
                            .download
                            .downloaded_bytes
                            .saturating_mul(100)
                            .checked_div(total)
                            .unwrap_or(0)
                            .min(100);
                        format!(
                            "Загрузка {download_version}: {pct}% ({} / {} МБ)",
                            format_mb(v.download.downloaded_bytes),
                            format_mb(total)
                        )
                    }
                    _ => format!(
                        "Загрузка {download_version}: {} МБ",
                        format_mb(v.download.downloaded_bytes)
                    ),
                };
                p.note(progress);
                p.button(
                    "Отменить загрузку",
                    Admin::Updates(UpdateCommand::CancelDownload { expected }),
                );
                p.check_updates_at = Some(now() + 250);
            }
            UpdateDownloadStatus::Verifying => {
                p.note(format!(
                    "Проверка подписи и контрольной суммы {download_version}…"
                ));
                p.button(
                    "Отменить загрузку",
                    Admin::Updates(UpdateCommand::CancelDownload { expected }),
                );
                p.check_updates_at = Some(now() + 250);
            }
            UpdateDownloadStatus::Ready => {
                p.note(format!(
                    "Обновление {download_version} проверено и готово к установке"
                ));
                p.button(
                    format!("Установить обновление {download_version}"),
                    Admin::Updates(UpdateCommand::Install { expected }),
                );
                p.button(
                    "Удалить загруженное обновление",
                    Admin::Updates(UpdateCommand::CancelDownload { expected }),
                );
            }
            UpdateDownloadStatus::PermissionRequired => {
                p.note(
                    if v.download.failure == Some(UpdateFailure::InstallPermissionDenied) {
                        "Разрешение на установку приложений отклонено. Включите его в настройках Android и повторите установку."
                    } else {
                        "Разрешите установку обновлений из ZeDone в настройках Android, затем повторите установку."
                    },
                );
                p.button(
                    format!("Повторить установку {download_version}"),
                    Admin::Updates(UpdateCommand::Install { expected }),
                );
                p.button(
                    "Удалить загруженное обновление",
                    Admin::Updates(UpdateCommand::CancelDownload { expected }),
                );
                p.check_updates_at = Some(now() + 1000);
            }
            UpdateDownloadStatus::Installing => {
                p.note(format!("Запуск установки обновления {download_version}…"));
                p.check_updates_at = Some(now() + 500);
            }
            UpdateDownloadStatus::Failed => {
                p.note(download_failure_message(v.download.failure.as_ref()));
                p.button(
                    "Сбросить ошибку",
                    Admin::Updates(UpdateCommand::CancelDownload { expected }),
                );
                if v.can_download
                    && let Some(r) = &v.release
                {
                    p.button(
                        format!("Повторить загрузку {}", r.version),
                        Admin::Updates(UpdateCommand::Download { expected }),
                    );
                }
            }
        }

        if let Some(r) = v.release {
            p.button(
                format!("Открыть выпуск {}", r.version),
                Admin::Release(r.url),
            );
        }
        if v.status == UpdateStatus::Checking {
            p.check_updates_at = Some(now() + 1000);
        } else if !download_busy {
            let wait = v.manual_after_ms.saturating_sub(now() as u64);
            if wait == 0 {
                p.button("Проверить сейчас", Admin::Updates(UpdateCommand::Check {}));
            } else {
                p.note(format!(
                    "Повторная проверка через {} мин.",
                    wait.div_ceil(60000)
                ));
                if p.check_updates_at.is_none() {
                    p.check_updates_at = Some(v.manual_after_ms.min(i64::MAX as u64) as i64);
                }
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
