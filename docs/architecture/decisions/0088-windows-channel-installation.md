# ADR-0088 — Изоляция Windows-пакетов и безопасная замена

Дата: 2026-11-29. Техническое решение P08.02, продуктовые ограничения
[ADR-0017](0017-windows-per-user-installation.md),
[ADR-0087](0087-desktop-application-control.md). Результаты —
[EV-174](../../agent/verification/EV-174-windows-installer.md).

Уточнение от 2026-12-07 о явно выбранном корне и локальных путях Windows
поставки описано в [ADR-0099](0099-explicit-windows-installation-root.md).
Ниже описан исходный вариант установки.

`packaging/windows/channels.json` — единственный источник AppId, видимого
имени, суффикса каталогов и HTTP-порта stable/nightly. PowerShell сборка,
Vite title и Rust host читают тот же файл. Канал/четырёхкомпонентная версия
встраиваются при сборке; `--installation-info` позволяет проверить совпадение
до упаковки. Cargo отслеживает изменения обеих переменных окружения.
Неупакованный диагностический бинарник сохраняет явный `--data-directory`;
упакованный принимает только свой фиксированный каталог профиля.

Программа живёт в `%LOCALAPPDATA%\Programs\ZeDone\Stable|Nightly`, данные —
в `%LOCALAPPDATA%\ZeDone\Stable|Nightly`. Inno Setup 6.7.4 работает с
`PrivilegesRequired=lowest`, без override повышения, HKLM, автозапуска и
WebView. Чужой `/DIR` и неизвестная идентичность существующей программы
отклоняются. Ярлык, запись удаления, программный marker и название трея
относятся к своему каналу. Раздельные каталоги дают отдельные SQLite,
сессии владельца, device namespace и настройки копий; автоматического
переноса между каналами нет.

Пакет собирается для `x86_64-pc-windows-msvc` со статическим CRT:
`-C target-feature=+crt-static` передаётся всем target crates через
`CARGO_ENCODED_RUSTFLAGS`. После сборки `dumpbin /DEPENDENTS` должен
показать только явный allowlist Windows system DLL. Динамический
VCRUNTIME/MSVCP или другая внешняя DLL запрещает упаковку; локальная
наличность VC Redistributable не выдаётся за требование чистой Windows.
Это проверка зависимостей бинарника, не замена приёмке на чистой ОС.
Основание — [Rust CRT linkage](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes).

Порты 47635 (stable) и 47636 (nightly) закреплены за каналами и сохраняются
в прежнем `zedone.http.json`. Различие портов сохраняется даже при
поочерёдном запуске: выбор случайного свободного порта этого не гарантировал.
Занятый порт или несовпадение сохранённого адреса дают отказ до SQLite.
Нового origin, потери связи с browser queue и миграции Demo автоматически нет.
Другая программа на таком порту может отказать запуску; это явный безопасный
отказ, а не основание переносить очередь или повторять команды заново.

После получения прежнего OS instance lock Windows host держит read handle
`zedone.update.lock` с FILE_SHARE_READ до завершения shutdown. Проигравший
instance lock не создаёт этот файл. Установщик вызывает прежний установленный
бинарник с `--prepare-update`: общий owner control Stop, затем ожидание
освобождения instance lock. После выхода CLI Inno получает read/write handle
с share=0 на update file и держит до конца замены/удаления. Новый host либо
успел начать работу и установщик отказывается, либо не получает handle и
отказывается до открытия базы. Это не lease/PID/stale-file проверка: OS
освобождает handle при выходе/сбое. Нет force kill, Restart Manager и
отложенной замены файлов после reboot. Отказ control/прав или lock не
разрешает продолжать. Схема SQLite и общие прикладные права не меняются.

`zedone.package.ini` в каталоге данных сохраняет channel/version после
удаления программы. Установщик отклоняет чужую/повреждённую метаинформацию
и downgrade, в том числе после uninstall. Marker не заменяет startup gate
схемы P07 и не разрешает миграцию/откат данных. Программный `installation.ini`
удаляется вместе с программой; данные, копии и browser storage не включены
в uninstall log. Очистка и её подтверждение относятся к P08.05/ADR-0021.

Android получает собственные идентичности APK в P08.03; установочные механизмы
ОС различаются, прикладной API/хранилище остаются общими. Windows-specific
update handle не компилируется в Android. Изменение не объявляет полными
паритет поставки, чистую Windows-приёмку, T11 или готовность stable к выпуску.

Основания: [PrivilegesRequired](https://jrsoftware.org/ishelp/topic_setup_privilegesrequired.htm),
[PrepareToInstall](https://jrsoftware.org/ishelp/topic_scriptevents.htm),
[CloseApplications](https://jrsoftware.org/ishelp/topic_setup_closeapplications.htm),
[StrToVersion](https://jrsoftware.org/ishelp/topic_isxfunc_strtoversion.htm),
[CreateFileW sharing](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).
