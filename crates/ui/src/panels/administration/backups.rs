use super::{
    Action, Admin, HostBridge, NativeSession, Page, Result, UiAction, installation::timestamp,
    invalid,
};
use std::sync::Arc;
use zedone_core::{
    backup_catalog::{
        CatalogDelete, CatalogFolder, CatalogRead, ChangeBackupLocation, CleanupBackupLocation,
        ForgetBackupFolder, InspectBackupFolders, InspectBackupLocation,
    },
    backups::{
        DailyStatus, DeleteDailyBackup, InspectDailyBackups, ReadDailyBackup, RetryDailyBackup,
    },
    recovery::{
        InspectRecovery, ReadSafetyBackup, RecoveryPause, RestoreSnapshot,
        missing::{InspectMissingRecovery, RestoreMissingSnapshot},
    },
    replay::StateVersion,
    snapshots::MAX_ARCHIVE_BYTES,
};

#[derive(Clone)]
pub(in crate::panels) enum Source {
    Catalog(CatalogRead),
    Daily(String, String),
    Safety(String, String),
    File(Arc<Vec<u8>>),
}

#[derive(Clone)]
pub(in crate::panels) enum Backup {
    Home,
    Folders,
    DefaultFolder,
    ReviewMove(ChangeBackupLocation, String),
    Change(ChangeBackupLocation),
    Forget(String),
    Cleanup(StateVersion),
    Catalog(String),
    ReviewDelete(CatalogDelete, String),
    Delete(CatalogDelete),
    Daily(String),
    Retry(String, u64),
    DeleteDaily(String, String),
    Pause(String, bool, StateVersion),
    Preview(Source, Option<String>),
    Restore(Source, String, bool, StateVersion),
}

impl From<Backup> for Action {
    fn from(value: Backup) -> Action {
        Action::Admin(Admin::Backup(value))
    }
}

impl NativeSession {
    pub async fn accept_folder(
        &mut self,
        action: UiAction,
        bridge: &dyn HostBridge,
        root: String,
    ) -> Result<()> {
        match action {
            UiAction::SelectMaintenanceFolder { expected } => {
                self.maintenance_folder_selected(bridge, root, expected)
                    .await
            }
            UiAction::SelectBackupFolder => self
                .register_folder(Some(root))
                .await
                .map_err(|e| self.report_panel_error(e)),
            _ => Err(invalid()),
        }
    }

    async fn register_folder(&mut self, root: Option<String>) -> Result<()> {
        let folder = self
            .client()
            .select_backup_folder(self.key().ok_or_else(invalid)?, root)
            .await?;
        if self.engine.panels.admin {
            self.folders().await?;
        }
        self.engine
            .set_status(format!("Папка добавлена · {}", folder.label));
        Ok(())
    }

    pub async fn accept_archive(&mut self, action: UiAction, bytes: Vec<u8>) -> Result<bool> {
        match action {
            UiAction::ImportArchive => self.import_archive_bytes(&bytes).await,
            UiAction::RecoverArchive { target } => {
                if bytes.is_empty() || bytes.len() > MAX_ARCHIVE_BYTES {
                    self.engine.set_status("Архив пустой или превышает лимит");
                    return Err(invalid());
                }
                self.preview_copy(Source::File(Arc::new(bytes)), target)
                    .await
                    .map_err(|e| self.report_panel_error(e))?;
                Ok(true)
            }
            _ => Err(invalid()),
        }
    }

    pub(super) async fn backups(&mut self, action: Backup) -> Result<()> {
        match action {
            Backup::Home => {
                let mut p = Page::new("Резервные копии");
                p.button("Папки и каталог копий", Backup::Folders);
                p.button(
                    "Импортировать как новое пространство",
                    Action::Native(UiAction::ImportArchive),
                );
                p.button(
                    "Восстановить отсутствующее пространство из файла",
                    Action::Native(UiAction::RecoverArchive { target: None }),
                );
                if let Some(space) = self.space_id() {
                    p.note(format!("Текущее пространство · {}", self.engine.space_name));
                    p.button(
                        "Сохранить архив пространства",
                        Action::Native(UiAction::ExportArchive),
                    );
                    p.button(
                        "Ежедневные и страховочные копии",
                        Backup::Daily(space.into()),
                    );
                    p.button(
                        "Восстановить текущее пространство из файла",
                        Action::Native(UiAction::RecoverArchive {
                            target: Some(space.into()),
                        }),
                    );
                }
                self.show_page(p);
            }
            Backup::Folders => self.folders().await?,
            Backup::DefaultFolder => self.register_folder(None).await?,
            Backup::ReviewMove(command, details) => {
                let mut p = Page::new("Смена папки");
                p.note(details);
                p.note("После проверки копий служба переключит папку и удалит исходные файлы.");
                p.confirm(
                    "Перенести существующие копии",
                    "Подтвердить перенос и смену папки для новых копий?".into(),
                    Backup::Change(command),
                );
                p.button("Отмена", Backup::Folders);
                self.show_page(p);
            }
            Backup::ReviewDelete(command, title) => {
                let mut p = Page::new("Удаление копии");
                p.note(title);
                p.note("Это может быть последняя копия пространства. Удаление необратимо.");
                p.confirm(
                    "Подтверждаю выбор копии",
                    "Удалить выбранную копию без возможности восстановления?".into(),
                    Backup::Delete(command.clone()),
                );
                p.button("Отмена", Backup::Catalog(command.folder));
                self.show_page(p);
            }
            Backup::Change(command) => {
                self.command(command).await?;
                self.folders().await?;
            }
            Backup::Cleanup(expected) => {
                self.command(CleanupBackupLocation { expected }).await?;
                self.folders().await?;
            }
            Backup::Forget(folder) => {
                self.command(ForgetBackupFolder { folder }).await?;
                self.folders().await?;
            }
            Backup::Catalog(folder) => self.catalog_copies(folder).await?,
            Backup::Delete(command) => {
                let folder = command.folder.clone();
                self.command(command).await?;
                self.catalog_copies(folder).await?;
            }
            Backup::Daily(space) => self.daily(space).await?,
            Backup::Retry(space, failed_sequence) => {
                self.command(RetryDailyBackup {
                    space: space.clone(),
                    failed_sequence,
                })
                .await?;
                self.daily(space).await?;
            }
            Backup::DeleteDaily(space, copy) => {
                self.command(DeleteDailyBackup {
                    space: space.clone(),
                    copy,
                })
                .await?;
                self.daily(space).await?;
            }
            Backup::Pause(space, paused, expected) => {
                self.command(RecoveryPause {
                    space: space.clone(),
                    paused,
                    expected,
                })
                .await?;
                self.daily(space).await?;
            }
            Backup::Preview(source, target) => self.preview_copy(source, target).await?,
            Backup::Restore(source, space, missing, expected) => {
                let archive = self.read_copy(&source).await?;
                if missing {
                    self.command(RestoreMissingSnapshot {
                        space: space.clone(),
                        archive,
                        expected,
                    })
                    .await?;
                } else {
                    self.command(RestoreSnapshot {
                        space: space.clone(),
                        archive,
                        expected,
                    })
                    .await?;
                }
                self.open_recovered_space(space).await?;
            }
        }
        Ok(())
    }

    async fn folders(&mut self) -> Result<()> {
        let location = self.command(InspectBackupLocation {}).await?;
        self.engine
            .set_backup_folder_label(Some(location.folder.clone()));
        let mut p = Page::new("Папки копий");
        p.note(format!("Копии сохраняются в «{}»", location.folder));
        if location.cleanup_pending {
            p.confirm(
                "Завершить очистку",
                "Завершить удаление ранее отмеченных файлов?".into(),
                Backup::Cleanup(location.version),
            );
        }
        p.button(
            "Добавить папку",
            Action::Native(UiAction::SelectBackupFolder),
        );
        p.button("Добавить папку по умолчанию", Backup::DefaultFolder);
        for folder in self.command(InspectBackupFolders {}).await?.folders {
            p.button(
                format!("Открыть · {}", folder.label),
                Backup::Catalog(folder.id.clone()),
            );
            if folder.writable && !location.cleanup_pending {
                p.button(
                    format!("Перенести копии в «{}»", folder.label),
                    Backup::ReviewMove(
                        ChangeBackupLocation {
                            folder: folder.id.clone(),
                            expected: location.version,
                        },
                        format!("Из «{}» в «{}»", location.folder, folder.label),
                    ),
                );
            }
            p.confirm(
                &format!("Забыть папку «{}»", folder.label),
                format!(
                    "Забыть доступ к «{}»? Файлы останутся на месте.",
                    folder.label
                ),
                Backup::Forget(folder.id),
            );
        }
        self.show_page(p);
        Ok(())
    }

    async fn catalog_copies(&mut self, folder: String) -> Result<()> {
        let selected = self
            .command(InspectBackupFolders {})
            .await?
            .folders
            .into_iter()
            .find(|f| f.id == folder);
        let Some(selected) = selected else {
            self.folders().await?;
            self.engine.set_status("Папка больше не подключена");
            return Ok(());
        };
        let writable = selected.writable;
        let v = match self
            .command(CatalogFolder {
                folder: folder.clone(),
            })
            .await
        {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.code,
                    zedone_core::error::ErrorCode::Unavailable
                        | zedone_core::error::ErrorCode::NotFound
                ) =>
            {
                let mut p = Page::new("Папка недоступна");
                p.note(format!("Не удалось прочитать «{}». Проверьте подключение накопителя и разрешение на доступ.", selected.label));
                p.button(
                    "Выбрать папку заново",
                    Action::Native(UiAction::SelectBackupFolder),
                );
                p.button("Повторить чтение", Backup::Catalog(folder));
                p.button("Вернуться к папкам", Backup::Folders);
                self.show_page(p);
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let mut p = Page::new("Каталог копий");
        p.note(selected.label);
        p.button("Вернуться к папкам", Backup::Folders);
        if v.unreadable > 0 {
            p.note(format!("Не удалось прочитать файлов · {}", v.unreadable));
        }
        if v.copies.is_empty() {
            p.note("Доступных копий нет");
        }
        for copy in v.copies {
            let title = format!(
                "{} · {} · {}",
                copy.names.join(" / "),
                timestamp(copy.created_at_unix_ms),
                match copy.kind.as_str() {
                    "daily" => "Ежедневная",
                    "migration" => "Перед миграцией",
                    "safety" => "Страховочная",
                    other => other,
                }
            );
            p.note(&title);
            let read = CatalogRead {
                folder: folder.clone(),
                copy: copy.id.clone(),
                expected: copy.digest,
            };
            p.button(
                "Сохранить копию в файл",
                Action::Native(UiAction::ExportCopy {
                    folder: folder.clone(),
                    copy: copy.id.clone(),
                    expected: copy.digest,
                }),
            );
            p.button(
                "Проверить восстановление",
                Backup::Preview(Source::Catalog(read), Some(copy.space)),
            );
            if writable && copy.kind != "migration" {
                p.button(
                    "Удалить копию",
                    Backup::ReviewDelete(
                        CatalogDelete {
                            folder: folder.clone(),
                            copy: copy.id,
                            expected: copy.digest,
                        },
                        title,
                    ),
                );
            }
        }
        self.show_page(p);
        Ok(())
    }

    async fn daily(&mut self, space: String) -> Result<()> {
        let mut p = Page::new("Копии пространства");
        let state = self
            .command(InspectRecovery {
                space: space.clone(),
            })
            .await?;
        let daily = self
            .command(InspectDailyBackups {
                space: space.clone(),
            })
            .await?;
        p.note(match daily.status {
            DailyStatus::Ready => "Готово к ежедневному копированию",
            DailyStatus::Saved => "Ежедневная копия сохранена",
            DailyStatus::Unchanged => "С прошлого копирования изменений нет",
            DailyStatus::DailyLimit => "Сегодня копия уже создана",
            DailyStatus::Waiting => "Ожидание следующей попытки",
            DailyStatus::Unavailable => "Папка копий недоступна",
            DailyStatus::CalendarRollback => "Проверьте дату на устройстве",
            DailyStatus::Running => "Создаётся копия…",
        });
        if daily.cleanup_pending || state.cleanup_pending {
            p.note("Остались файлы для очистки");
        }
        if let Some(seq) = daily.failed_sequence {
            p.button("Повторить копирование", Backup::Retry(space.clone(), seq));
        }
        p.button("Обновить сведения", Backup::Daily(space.clone()));
        p.confirm(
            if state.paused {
                "Возобновить синхронизацию"
            } else {
                "Приостановить синхронизацию"
            },
            if state.paused {
                "Разрешить обмен изменениями с другими устройствами?"
            } else {
                "Остановить обмен изменениями для этого пространства?"
            }
            .into(),
            Backup::Pause(space.clone(), !state.paused, state.pause_version),
        );
        if let Some(copy) = state.backup {
            p.button(
                format!(
                    "Вернуть состояние до восстановления · {}",
                    timestamp(copy.created_at_unix_ms)
                ),
                Backup::Preview(Source::Safety(space.clone(), copy.id), Some(space.clone())),
            );
        }
        for copy in daily.copies {
            let date = timestamp(copy.created_at_unix_ms);
            p.button(
                format!("Восстановить · {date}"),
                Backup::Preview(
                    Source::Daily(space.clone(), copy.id.clone()),
                    Some(space.clone()),
                ),
            );
            p.confirm(
                "Удалить ежедневную копию",
                format!("Удалить копию от {date} без возможности возврата?"),
                Backup::DeleteDaily(space.clone(), copy.id),
            );
        }
        self.show_page(p);
        Ok(())
    }

    async fn read_copy(&self, source: &Source) -> Result<String> {
        Ok(match source {
            Source::Catalog(read) => self.command(read.clone()).await?.archive,
            Source::Daily(space, copy) => {
                self.command(ReadDailyBackup {
                    space: space.clone(),
                    copy: copy.clone(),
                })
                .await?
                .archive
            }
            Source::Safety(space, safety) => {
                self.command(ReadSafetyBackup {
                    space: space.clone(),
                    safety: safety.clone(),
                })
                .await?
                .archive
            }
            Source::File(bytes) => crate::session::hex_bytes(bytes),
        })
    }

    async fn preview_copy(&mut self, source: Source, target: Option<String>) -> Result<()> {
        let mut p = Page::new("Восстановление");
        let missing = if target.is_none() || matches!(source, Source::Catalog(_)) {
            let archive = self.read_copy(&source).await?;
            match self.command(InspectMissingRecovery { archive }).await {
                Ok(state) => Some(state),
                Err(e)
                    if target.is_some() && e.code == zedone_core::error::ErrorCode::StaleState =>
                {
                    None
                }
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        if let Some(state) = missing {
            p.note(format!(
                "Восстановить «{}» с исходным идентификатором {}?",
                state.names.join(" / "),
                state.space
            ));
            p.button(
                "Восстановить пространство",
                Backup::Restore(source, state.space, true, state.version),
            );
        } else {
            let space = target.ok_or_else(invalid)?;
            let state = self
                .command(InspectRecovery {
                    space: space.clone(),
                })
                .await?;
            let name = self
                .engine
                .spaces
                .iter()
                .find(|s| s.id == space)
                .map_or(space.as_str(), |s| &s.name);
            p.note(format!("Заменить содержимое «{name}»? Будет сохранена страховочная копия текущего состояния. Синхронизация остановится до ручного возобновления."));
            if state.backup.is_some() {
                p.note("Предыдущая страховочная копия будет заменена.");
            }
            p.button(
                "Заменить содержимое",
                Backup::Restore(source, space, false, state.version),
            );
        }
        p.button("Отмена", Backup::Home);
        self.engine.panels.admin = true;
        self.show_page(p);
        Ok(())
    }
}
