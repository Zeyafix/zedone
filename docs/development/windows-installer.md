# Локальная упаковка Windows

P08.02 подготавливает установщик; это не опубликованный выпуск и не приёмка
P08/P09. Начальная настройка доступа остаётся прежней: чистый host показывает
«Доступ не настроен». Приёмочные данные подготавливает отдельный fixture,
он не входит в установщик. Публикация, подпись продукта, итоговые уведомления
зависимостей и поставляемая матрица относятся к P08.06/P09.

## Средства сборки

Нужны Windows x64, Rust/Bun и зависимости проекта из
`scripts/environment-versions.json`, C++ linker/Windows SDK и Inno Setup 6.7.4.
Само приложение не требует Rust, Bun, Inno Setup, SDK или WebView2.

Inno Setup устанавливать из официального
[immutable release 6.7.4](https://github.com/jrsoftware/issrc/releases/tag/is-6_7_4).
SHA-256 исходного `innosetup-6.7.4.exe` закреплён в
`scripts/environment-versions.json`; перед запуском сверить хеш и действительную
Authenticode-подпись издателя Pyrsys B.V. Версия компилятора дополнительно
проверяется самим `.iss` через `VER`. Не использовать плавающий latest.
[Лицензия Inno Setup](https://jrsoftware.org/files/is/license.txt) сохраняет
условия upstream; инструмент не включается в программу как отдельная зависимость.

Из корня проекта:

```powershell
.\scripts\build-windows-installer.ps1 -Channel nightly -Version 0.1.0.1 `
  -Compiler 'C:\Tools\Inno Setup 6\ISCC.exe'
```

`-Channel` принимает только `nightly`/`stable`. Четыре числовых компонента
версии имеют диапазон 0–65535, без ведущих нулей. Версия относится к пакету,
а не схеме SQLite и не объявляет stable выпущенным. Повторная сборка требует
нового каталога вывода (`-OutputDirectory`); прежние артефакты не затираются.

Скрипт выполняет frozen install, Vite и locked/offline release Cargo build,
закрепляя `x86_64-pc-windows-msvc` и статический CRT. `dumpbin /DEPENDENTS`
проверяет только разрешённые Windows system DLL из
`packaging/windows/system-dlls.json`; зависимость от VC Redistributable
останавливает упаковку. Список native imports сохраняется в receipt/log.
Затем скрипт
проверяет скомпилированную идентичность, вызывает Inno Setup и сохраняет
`receipt.json`: канал/версию, source SHA/dirty, SHA-256 binary/installer и
параметры канала. Dirty SHA не заменяет commit проверенного выпуска.
Окружение package channel/version/target-dir/encoded rust flags восстанавливается при выходе.
Результаты по умолчанию находятся в ignored `docs/reports/windows-packages`.
Бинарник в `payload/` использует тот же канал и каталог, что EXE-установщик;
это не переносимая установка с выбираемым каталогом данных.

## Установка и проверка

Идентичности каналов определяются только `packaging/windows/channels.json`.
Четыре постоянных компонента версии не переопределяют эти идентичности.
Ярлыки и регистрация удаления создаются только для текущего пользователя;
каталог установки фиксирован, переданный чужой `/DIR` отклоняется.
Обновление/удаление используют общий owner CLI и exclusive update handle.
Принудительного завершения, Restart Manager и замены после перезагрузки нет.
Сохранённая версия канала запрещает downgrade и после удаления программы.

```powershell
bun scripts/check-windows-installer.mjs `
  --initial 'PATH\ZeDone-nightly-0.1.0.1-windows-x64.exe' `
  --update 'PATH\ZeDone-nightly-0.1.0.2-windows-x64.exe' `
  --stable 'PATH\ZeDone-stable-0.1.0.1-windows-x64.exe' `
  --fixture 'ui\src-tauri\target\debug\examples\shell-fixture.exe' `
  --report 'docs\reports\windows-installer-acceptance'
```

Запускать из обычной учётной записи. Runner отказывается от существующих
каталогов обоих каналов; использует только новые синтетические данные,
настоящие установщики, API/CLI и persistent Chromium profile. Он проверяет
обновление работающего host, отказ control, downgrade, удаление и повторную
установку, изоляцию данных/очередей и точный replay. `retained-backup.bin` —
синтетический файловый sentinel, а не доказательство восстановления снимка.
Реальные миграции и копии подтверждаются своей матрицей P07.

После успеха программы удаляются штатно, fixture OS secrets очищаются,
синтетические данные архивируются с проверкой каждого файла по SHA-256
и только затем убираются из тестовых каталогов профиля. При отказе
неизвестные/предыдущие данные не очищаются. Логи и session files приватны,
остаются в ignored reports. Встроенная проверка регистрации подтверждает
настоящий запуск ярлыка, per-user регистрацию и отсутствие HKLM-записей.
Этот runner на машине
разработчика не заменяет проверку без SDK на чистой Windows-системе.

Общие host проверки:

```powershell
cargo test --manifest-path ui/src-tauri/Cargo.toml --locked --offline
cargo clippy --manifest-path ui/src-tauri/Cargo.toml --locked --offline --all-targets -- -D warnings
bun test ./tests/source-comments.test.mjs
```

Решение — [ADR-0088](../architecture/decisions/0088-windows-channel-installation.md),
результаты — [EV-174](../agent/verification/EV-174-windows-installer.md).
