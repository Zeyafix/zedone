use super::{Action, Admin, HostBridge, NativeSession, Page, Result, UiAction, random_command_id};
use zedone_core::{
    installation_cleanup::{CleanupCommand as Cleanup, CleanupPhase, CleanupSelection},
    maintenance::{MaintenanceCommand as Maintenance, RecoveryPhase},
    replay::StateVersion,
};

pub(super) fn timestamp(ms: u64) -> String {
    let minutes = ms / 60000;
    let days = minutes / 1440;
    let mut year = 1970 + days / 146097 * 400;
    let mut day = days % 146097;
    loop {
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let length = 365 + u64::from(leap);
        if day >= length {
            year += 1;
            day -= length;
            continue;
        }
        let mut month = 1;
        for count in [
            31,
            28 + u64::from(leap),
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ] {
            if day < count {
                break;
            }
            day -= count;
            month += 1;
        }
        return format!(
            "{:02}.{month:02}.{year} · {:02}:{:02} UTC",
            day + 1,
            minutes / 60 % 24,
            minutes % 60
        );
    }
}

impl NativeSession {
    pub async fn maintenance_folder_selected(
        &mut self,
        bridge: &dyn HostBridge,
        root: String,
        expected: StateVersion,
    ) -> Result<()> {
        self.maintenance(bridge, Maintenance::SelectFolder { root, expected })
            .await
            .map_err(|e| self.report_panel_error(e))
    }

    pub(super) async fn maintenance(
        &mut self,
        bridge: &dyn HostBridge,
        command: Maintenance,
    ) -> Result<()> {
        let inspect = matches!(command, Maintenance::Inspect {});
        let result = self
            .owner_command(bridge, random_command_id(), command)
            .await;
        if !inspect {
            self.refresh(bridge).await?;
        }
        let v = match result {
            Ok(v) => v,
            Err(error) if !inspect => {
                let state = self
                    .owner_command(bridge, random_command_id(), Maintenance::Inspect {})
                    .await?;
                self.show_maintenance(state);
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        self.show_maintenance(v);
        Ok(())
    }

    fn show_maintenance(&mut self, v: zedone_core::maintenance::MaintenanceView) {
        let mut p = Page::new("Обслуживание базы");
        let expected = v.version;
        p.button(
            "Обновить сведения",
            Admin::Maintenance(Maintenance::Inspect {}),
        );
        if v.normal_ready {
            p.note("База доступна. Для восстановления всей базы потребуется служебный режим.");
            if v.writable {
                p.confirm(
                    "Перейти в служебный режим",
                    "Остановить работу с пространствами на этом устройстве? Доступ возобновится после повторного запуска базы.".into(),
                    Admin::Maintenance(Maintenance::Enter { expected }),
                );
            }
        } else {
            if let Some(reason) = v.reason {
                p.note(match reason.as_str() {
                    "InvalidDatabase" => "База повреждена. Проверьте полную копию, прежде чем восстанавливать данные.",
                    "UnsupportedSchema" => "Эта версия ZeDone не поддерживает формат базы. Откройте базу в совместимой версии.",
                    "Unavailable" => "Нет доступа к базе. Проверьте доступность файлов и повторите запуск.",
                    "RetryRequired" => "Работа с базой приостановлена.",
                    _ => &reason,
                });
            }
            let mut busy = false;
            if let Some(plan) = &v.plan {
                let id = plan.id.clone();
                let summary = format!(
                    "{} · пространств {}",
                    timestamp(plan.created_at_unix_ms),
                    plan.spaces
                );
                match plan.phase {
                    RecoveryPhase::Prepared => {
                        busy = true;
                        p.note(format!("Копия проверена. {summary}"));
                        if v.writable {
                            p.button(
                                "Отменить подготовку",
                                Admin::Maintenance(Maintenance::Cancel {
                                    plan: id.clone(),
                                    expected,
                                }),
                            );
                            p.confirm(
                                "Восстановить базу",
                                format!("Заменить всю базу на устройстве? {summary}. Текущее состояние будет сохранено отдельно."),
                                Admin::Maintenance(Maintenance::Apply { plan: id, expected }),
                            );
                        }
                    }
                    RecoveryPhase::Applying | RecoveryPhase::Reverting => {
                        busy = true;
                        let label = if plan.phase == RecoveryPhase::Reverting {
                            "Продолжить возврат состояния"
                        } else {
                            "Продолжить восстановление"
                        };
                        p.note(format!("Операция прервана. {summary}"));
                        if v.owner {
                            p.confirm(
                                label,
                                format!("{label} для всей базы? {summary}"),
                                Admin::Maintenance(Maintenance::Continue { plan: id, expected }),
                            );
                        }
                    }
                    RecoveryPhase::Restored if v.writable && v.problems.contains(&plan.problem) => {
                        p.confirm(
                            "Вернуть проблемное состояние",
                            "Заменить восстановленную базу сохранённым проблемным состоянием?"
                                .into(),
                            Admin::Maintenance(Maintenance::Rollback { plan: id, expected }),
                        );
                    }
                    _ => {}
                }
            }
            if !busy {
                if v.writable {
                    p.button(
                        "Повторить запуск базы",
                        Admin::Maintenance(Maintenance::Retry { expected }),
                    );
                }
                if let Some(folder) = v.folder {
                    p.note(folder);
                }
                if v.owner {
                    p.button(
                        "Выбрать папку с полной копией",
                        Action::Native(UiAction::SelectMaintenanceFolder { expected }),
                    );
                }
                if !v.folder_available {
                    p.note("Папка полных копий недоступна");
                } else if v.copies.is_empty() {
                    p.note("Полные предмиграционные копии не найдены");
                }
                for copy in v.copies {
                    let label = format!(
                        "{} · пространств {}",
                        timestamp(copy.created_at_unix_ms),
                        copy.spaces
                    );
                    if v.writable {
                        p.button(
                            format!("Проверить копию · {label}"),
                            Admin::Maintenance(Maintenance::Prepare {
                                copy: copy.id,
                                expected,
                            }),
                        );
                    } else {
                        p.note(label);
                    }
                }
            }
            for (i, problem) in v.problems.into_iter().enumerate() {
                let name = format!("Сохранённое состояние {}", i + 1);
                p.note(format!("{name} · {problem}"));
                if v.writable
                    && !(busy && v.plan.as_ref().is_some_and(|plan| plan.problem == problem))
                {
                    p.confirm(
                        "Удалить сохранённое состояние",
                        format!("{name} будет удалено без возможности возврата. Продолжить?"),
                        Admin::Maintenance(Maintenance::DeleteProblem { problem, expected }),
                    );
                }
            }
        }
        self.engine.panels.admin = true;
        self.show_page(p);
    }

    pub(super) async fn cleanup(
        &mut self,
        bridge: &dyn HostBridge,
        command: Cleanup,
    ) -> Result<()> {
        let inspect = matches!(command, Cleanup::Inspect {});
        let result = self
            .owner_command(bridge, random_command_id(), command)
            .await;
        if !inspect {
            self.refresh(bridge).await?;
        }
        let v = result?;
        let expected = v.version;
        let mut p = Page::new("Очистка установки");
        let prepare = |selection| {
            Admin::Cleanup(Cleanup::Prepare {
                selection,
                expected,
            })
        };
        let mut active = false;
        if let Some(plan) = v.plan {
            let id = plan.id;
            match plan.phase {
                CleanupPhase::Cancelled => p.note("Подготовка отменена. Файлы не удалены."),
                CleanupPhase::Completed => p.note(format!(
                    "Очистка завершена. Удалено файлов · {}",
                    plan.removed_files
                )),
                phase => {
                    active = true;
                    let selection = plan.selection;
                    p.note(if selection.working_data {
                        "Удалить рабочие данные, доступы и локальные настройки"
                    } else {
                        "Сохранить рабочие данные и доступы"
                    });
                    p.note(if selection.automatic_copies {
                        "Удалить автоматические копии"
                    } else {
                        "Сохранить автоматические копии"
                    });
                    p.note(format!(
                        "Всего {} байт. Посторонних файлов останется · {}",
                        plan.total_bytes, plan.preserved_unknown_files
                    ));
                    if phase != CleanupPhase::Applying {
                        p.button(
                            "Отменить подготовку очистки",
                            Admin::Cleanup(Cleanup::Cancel {
                                plan: id.clone(),
                                expected,
                            }),
                        );
                    }
                    for item in plan.items {
                        p.note(format!(
                            "{} · {}\n{} байт · файлов {}",
                            match item.kind.as_str() {
                                "working_data" => "Рабочие данные",
                                "automatic_copy" => "Автоматическая копия",
                                "problem_state" => "Проблемное состояние",
                                "recovery_candidate" => "Подготовленные данные восстановления",
                                other => other,
                            },
                            item.location,
                            item.bytes,
                            item.files.len()
                        ));
                        for file in item.files {
                            p.note(file);
                        }
                    }
                    if phase == CleanupPhase::Preparing {
                        p.button("Повторить подготовку", prepare(selection));
                    } else {
                        let command = if phase == CleanupPhase::Applying {
                            p.note(format!(
                                "Очистка прервана. Удалено файлов · {}",
                                plan.removed_files
                            ));
                            Cleanup::Continue {
                                plan: id,
                                expected,
                                confirm_final_loss: true,
                            }
                        } else {
                            Cleanup::Apply {
                                plan: id,
                                expected,
                                confirm_final_loss: true,
                            }
                        };
                        p.button(
                            "Понимаю риск потери последней копии и подтверждаю состав",
                            Admin::Loss(command),
                        );
                    }
                }
            }
        }
        if !v.normal_ready && !active {
            p.button(
                "Перейти к запуску базы",
                Admin::Maintenance(Maintenance::Inspect {}),
            );
        }
        if !active {
            p.note("Сначала проверьте состав очистки. На этом шаге файлы не удаляются.");
            for (label, working_data, automatic_copies) in [
                ("Только рабочие данные", true, false),
                ("Только автоматические копии", false, true),
                ("Рабочие данные и копии", true, true),
            ] {
                p.button(
                    label,
                    prepare(CleanupSelection {
                        working_data,
                        automatic_copies,
                    }),
                );
            }
        }
        p.button("Обновить сведения", Admin::Cleanup(Cleanup::Inspect {}));
        self.engine.panels.admin = true;
        self.show_page(p);
        Ok(())
    }
}

#[test]
fn copy_dates_follow_gregorian_leap_years() {
    assert_eq!(timestamp(0), "01.01.1970 · 00:00 UTC");
    assert_eq!(timestamp(951782400000), "29.02.2000 · 00:00 UTC");
}
