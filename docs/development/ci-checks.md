# Проверки PR и кэши сборки

Текущие настройки P08.00.2.2: default nightly с четырьмя обязательными
platform gates; main требует те же четыре и exact-head `release-source`.
BUG-012 transport исправлен PR139/4e20dce, real positive source подтверждён
trusted workflow46193663308. Автоматически отменённые старые runs не являются
прошедшим CI: их strict gates корректно fail на cancelled, актуальные runs
проверяются перед merge. GitHub может учитывать отдельные required push/PR
suites на одном SHA, даже если сводка показывает только последние PR checks.
При native отказе читать checks head/test-merge и сохранять исходный
cancelled run до адресного повтора; успешная PR матрица не отменяет push отказ.
Возврат settings/readback/reapply, ordinary/nightly promotion/hotfix/return
и pinned release-source проверены: P08.00 принят в scope EV-170/EV-171.
Полная поставка/критерий T11 остаются последующими шагами, без нового UI claim.

## Оптимизация тестов, кэшей и матрицы CI — CI.20

CI.20 сокращает полную применимую матрицу с 39 до 23 outcomes (11 host, 9 Android,
3 Windows environment) и число активных параллельных runner jobs с 31 до 16
(4 Linux без `max-parallel: 2`, 4 Windows, 7 Android, 1 Windows environment),
чтобы не упираться в лимит 20 одновременных runners, без ослабления проверок,
strict aggregates, SHA-pinning, `contents: read`, `--locked --offline` и запрета
`unsafe_code`. Четыре обязательных gate (`check (ubuntu-24.04)`,
`check (windows-2025)`, `android`, `environment (windows-2025)`) и пути workflow
сохранены.

- **Удалены устаревшие prototype CI jobs**: после завершения P01–P08 сняты
  обязательные `prototype-ui`, `prototype-native` и `prototype-arm64`; активные
  guards (`check-host-ci-suites.mjs`, `check-android-ci-suites.mjs`,
  `check-android-webview-target.mjs`) перенесены в `scripts/check-product.mjs`
  (`--host-tests` и полный режим). Локальные команды `prototypes/` сохранены.
- **Сжата матрица Android (20 → 7 suites)**:
  - `product-native`: владелец Android infra controls, negative control отказа
    компилятора, записи SDK-кэша, всех 4 ABI probes и перекрытия
    `--android-prepare` с загрузкой эмулятора;
  - `product-arm64`: запускает `--android-abi` (`aarch64` release + `checkUnsafe`
    для `aarch64-linux-android` и `x86_64-linux-android`, без дублирующего
    `product-x86_64` и без `setup-java`);
  - `shell` и `shell-arm64`: прежний UI/ARM64 APK; `:app:assemble*AndroidTest`
    пропускается для `--pairing-acceptance` и `--no-android-test`;
  - три парных suite вместо двенадцати (`pairing-standard`, `pairing-tags` через
    `--ci-tags`, `pairing-positions-agent`) сохраняют все сценарии, тайм-ауты
    240s/25s, TLS/права/replay/restart/reverse и SHA-restoration/cleanup;
    `prepare-android-shell-ci.sh` перекрывает сборку production/acceptance APK,
    хост-теста `zedone-adapters` и `zedone` CLI с загрузкой эмулятора (`-cores 4`,
    целевые Rust targets по suite).
- **Кэши и подготовка инструментов**:
  - введены однописательские пространства `zedone-rust-v2` на host и 4
    изолированных Android-пространства (`android-product-native`,
    `android-product-arm64`, `android-shell-x86_64` с писателем `pairing-standard`,
    `android-shell-arm64`);
  - Gradle `cache-dependency-path` исправлен на `ui/src-tauri/`; Tauri CLI
    оставлен только для `shell`/`pairing-*` (`shell` — единственный писатель);
  - `setup-node` пропущен в `product`/`product-build`; на Windows Playwright
    ставит `--only-shell chromium` без `--with-deps` (на Linux `--with-deps`
    сохранён).
- **Сборка и параллелизация тестов без потери assertions**:
  - `scripts/comment-policy.json` сузил область `ui/src-tauri/gen/android/app/src`
    до отслеживаемых путей (`main/java`, `main/res`, `main/AndroidManifest.xml`,
    `androidTest`), чтобы сгенерированные `jniLibs/` и `assets/` не вызывали
    повторную сборку `crates/core/build.rs` внутри Gradle `android-studio-script`;
    `scripts/source-comments.mjs` объединяет проверку `.ps1` в один вызов `pwsh`
    с прежней `XDG_*`-изоляцией и узким `cargo:rerun-if-changed`;
  - `scripts/check-product.mjs` собирает release с `--lib --bins` (тестовые цели
    остаются под `clippy --all-targets`, `cargo test` и `checkUnsafe`), а
    `checkUnsafe()` проверяет все bin/test цели одним параллельным `cargo check
    --workspace --bins --tests --all-features --keep-going` по имени цели и
    каноническому пути файла;
  - `scripts/check-ui.mjs` в `--conflicts` собирает только `--example shell-fixture`,
    в `--main` собирает `zedone` через `ui/src-tauri/Cargo.toml` для переиспользования
    скомпилированных крейтов и запускает `check-ui-large-import.mjs` на уже
    собранном `debug/examples/shell-fixture` (с `opt-level = 2` у `automerge` и
    `miniz_oxide`, без повторной `--release`-пересборки `shell-fixture`);
  - в `crates/storage` `busy_timeout` для основных и preflight-соединений SQLite
    согласован с `daily_backup` (`5s` вместо `1s`) для устойчивости при дисковой
    нагрузке; защитные потолки `timeout-minutes` для холодных прогонов сохранены
    (15m для Android и Windows `product`/`shell`, 12m для Windows `product-build`/
    `shell-conflicts`, 10m для Linux);
  - `[profile.dev.package.automerge]` и `[profile.dev.package.miniz_oxide]`
    получили `opt-level = 2` (крейты workspace остаются в полном debug);
    из `crates/storage/src/snapshot/tests.rs` убраны неиспользуемые вызовы
    `doc.get_change_by_hash()` при сохранении всех 42 577 изменений и проверок;
    два последовательных цикла в `crates/adapters/tests/commands/acceptance.rs`
    разделены на 26 параллельных `#[tokio::test]`; `check-ui-browser.mjs`
    разбивает `--main` на 5 параллельных срезов (`setup`, `workspace`, `editor`,
    `board`, `touch`) и выполняет 12 изолированных `--conflicts` сценариев с
    параллелизмом 3; `check-ui-installation-cleanup.mjs` переиспользует браузер
    на каждый `executablePath` (параллелизм 3); `prototypes/scripts/check-ci-rust.mjs`
    выполняет 30 PowerShell-кейсов в одном запуске `pwsh`.

Локальные проверки и замеры компонентов зафиксированы в
[EV-227](../agent/verification/EV-227-ci-test-optimization.md); фактическое
wall-time `< 10` минут в GitHub Actions подтверждается удалённым прогоном CI
после публикации ветки (с прогревом новых кэшей `zedone-rust-v2` на первом прогоне).

## Android tags: отдельные бюджеты трёх fixtures — FIX.17

PR161/head9fe6e6a дважды исчерпал15m общего `pairing-tags`: все три
изолированных child suites и SHA-restorations прошли, но завершение job
не уложилось в бюджет. Исходные failures сохранены; это не принятый CI.
FIX.17 заменяет один matrix job тремя обязательными владельцами существующих
selectors: `pairing-tags-convergence` → `--tags-convergence`,
`pairing-tags-names` → `--tags-names`, `pairing-tags-deletion` → `--tags-deletion`.
Каждый сохраняет подготовку production/acceptance APK, свой полный fixture,
TLS/права/replay/restart/reverse/SHA-restoration/OS-key/rule/outer cleanup.

Сценарии, таймауты240s/25s и15m на job не меняются. `--tags`, полный default
и служебный dispatcher `pairing-tags` сохраняют совместимость. Guard
проверяет точное объединение трёх CI selectors с прежним `--tags`, полный
порядок подготовки и отказ/сигнал каждого шага. Итоговый Android gate требует
все20 suites; при полной применимости ожидается39 outcomes (22 Android,
14 host,3 Windows environment), четыре required gates прежние. Подготовка
трёх jobs повторяется, поэтому уменьшение общих runner-минут не обещается.
Фактическое время/новый полный CI и интеграция проверяются отдельно;
[EV-186](../agent/verification/EV-186-android-tag-ci-slices.md).
LOG-1123: FIX.17 принят PR162/head581920e → nightlyea5d5e3 после всех39
SUCCESS/required4; три actual tags jobs со всей restoration/cleanup завершены
в прежних15m. GAP-048 resolved в scope объединённого job; исходные отказы
сохранены, будущая длительность и экономия runner-минут не гарантируются.

## Источник PR main — P08.00.2.1

Отдельный [trusted metadata workflow](../../.github/workflows/release-source.yml)
готовит exact-head `release-source` status по [ADR-0085](../architecture/decisions/0085-release-source-status.md).
Он не исполняет PR head, не использует project dependencies/cache/secrets и
имеет contents:read/pull-requests:read/statuses:write. Controls выполняются вместе с
маршрутизацией: `bun test tests/ci-routing.test.mjs tests/release-source.test.mjs`.
Gate становится обязательным для main только в .2.2 после интеграции и
реальной проверки permissions/binding/positive-negative PRs. Четыре platform
gates и их матрицы сохраняются. Исходный PR самого workflow не является
доказательством работы pull_request_target из ещё не интегрированного default.

## Подготовка main/nightly — P08.00.1

Конфигурация событий, docs-only gates, cache scopes и будущий возврат настроек
описаны в [процессе разработки и выпуска](release-workflow.md).
Новые события не ограничиваются paths; три routing jobs выбирают прежние
полные матрицы, четыре итоговых checks завершаются и при ожидаемом пропуске.
До FIX.17 при всех затронутых областях ожидалось 37 jobs: прежние 32,
отдельная Windows environment suite/gate и три routing jobs. Текущий состав
после разделения tags описан выше. Ниже сохранена история исходных матриц
и измерений.

## Linux shell: основные UI и conflicts/pairing отдельно — FIX.08

Два Linux shell jobs PR129/7be4018 превышали10m: исходный остановлен в
pairing, единственный recovery завершил сценарии, но достиг лимита на cleanup.
Обе причины подтверждены GitHub annotations; отмены остаются failures evidence.
Linux теперь использует прежние режимы Windows: `shell` вызывает
`bun run ui:check --main`, `shell-conflicts` — `bun run ui:check --conflicts`.
Второй включает весь conflicts/positions и pairing. Полный локальный
`bun run ui:check` сохранён; тела проверок и assertions не меняются.

Оба Linux jobs имеют прежние10m, max-parallel2/fail-fast false и общий
strict aggregate требует успеха всей матрицы. Существующий shell-conflicts
namespace получает read-only seed от shell; cache keys/owners/writer policy
прежние. Подготовка двух jobs повторяется, экономия runner-minutes не обещается.
Исходная матрица FIX.08 содержала32: пять Linux, шесть Windows, восемнадцать Android,
три strict aggregates. Routing guard проверяет union режимов, ошибки/сигналы
каждого шага, точные команды обеих ОС и aggregate. Оба раздельных Linux UI jobs
и полный CI32 SUCCESS на671180a, PR129 интегрированa41e762; wall/runner-minutes
benchmark этим не заявляется. [EV-162](../agent/verification/EV-162-reinstallation-recovery.md).

## Парные fields/history: отдельные fixtures — FIX.06

FIX.07 уточняет fields после подтверждённого timeout на `session.unlink`:
`pairing-fields` вызывает `--fields-card` (текст + порядок card→column→space),
`pairing-fields-space` — `--fields-space`, `pairing-fields-column` — `--fields-column`.
Каждый имеет полный общий lifecycle/cleanup и прежние240s/15m. Тело каждого
case/assertions прежнее; helper/guard доказывает все три порядка и choice vectors
ровно по одному разу. Режимы `--fields`/`--standard` сохраняют полный локальный
охват. До FIX.08 матрица содержала31 checks; [EV-160](../agent/verification/EV-160-pairing-field-case-slices.md).

Android `pairing-fields` проверяет текстовые/комбинированные конфликты,
`pairing-history` — прежнюю независимую матрицу истории. У каждого собственные
APK/host fixture и прежний лимит 240s (UI-режимы сохраняют 600s), job 15m.
`--standard` по-прежнему содержит все пять exchange-групп; routing guard
доказывает точное объединение fields/history/placements без пропуска сценариев.
Общие права, transport recovery, отмена/отзыв/истечение/cleanup остаются
обязательными в каждом выбранном runner. До FIX.07 матрица содержала29 checks.

При отказе диагностируются только operation/host-or-Android/exit/elapsed,
без параметров, адресов, ключей и содержимого ответа. Rust host test запускается
с `--nocapture`, но stdout/stderr сохраняются в private reports; в публичный log
попадает только безопасная классификация. Иначе Rust test harness прячет panic
в stdout, и чтение stderr ошибочно даёт `unclassified`. Этот механизм и настоящий
timeout240s воспроизведены локально; причина исходного старого access_denied
GAP-047 этим не устанавливается. [EV-159](../agent/verification/EV-159-pairing-fields-history-slices.md).
Полный Android CI нового head обязателен до вердикта.

## Linux product: отдельные тесты и release — FIX.05

После двух отмен объединённого Linux product по 10m на PR #126 тесты/контракт
и release/guards выполняются разными jobs: `product` вызывает
`bun scripts/check-product.mjs --host-tests`, `product-build` — `--host-build`.
Используется прежняя схема Windows, без изменения самих команд, assertions,
профилей или тайм-аутов. Общий локальный запуск без аргумента сохранён.

Linux matrix: product/product-build/shell/shell-conflicts/prototype-ui, max-parallel 2,
fail-fast false, каждый job 10m. Aggregate требует `success` всей матрицы.
Разделённый build использует существующий isolated namespace и read-only seed
из product cache; новые правила сохранения кэшей не вводятся. Guard сверяет
объединение двух режимов с полным запуском, включая search/client/contract,
unsafe/comment probes, остановку при ошибке и сигнале. Реальный CI нового head
пока ожидается; причины прежних длительностей и GAP-042 остаются открыты.
[EV-158](../agent/verification/EV-158-linux-product-slices.md).

## Обязательная парная матрица удаления

Android job `pairing-container-deletion` выполняет прежний production APK
bootstrap, acceptance build и `check-pairing-app.mjs --container-deletion`.
Он включает одиночное удаление карточки, восстановление в другую колонку,
удаление колонки/пространства, отказ очистке при конфликте и минимальное
восстановление поздних правок. Default pairing runner тоже запускает этот
селектор отдельным стендом с собственным восстановлением APK/данных/ключей.

Прежние проверки сохранены, ожидается 27 checks: 15 Android, 3 Linux,
6 Windows и три strict aggregates. Fixture без UI-паузы по-прежнему 240 секунд,
Android job — 15 минут. Routing guard проверяет точный маршрут и отказ
bootstrap/build/runtime, signals и всех пяти верхних default children;
shell preparation guard проверяет прежние сборки для нового suite.
CI PR #120/d25f673 принят после всех27 SUCCESS;
локальные результаты и ограничения —
[EV-144](../agent/verification/EV-144-current-exchange-acceptance.md).
GAP-051 закрыт после проверки нового job и интеграции; оптимизация CI остаётся
на паузе. Прежние 26 SUCCESS PR #119 не включают этот новый job.

## Отдельный search probe CI.18

Поиск по 1000 карточкам остаётся обязательным с прежним реальным временем
<30s и полным набором проверок результата. Обычный cargo test пропускает этот
ignored probe; полный `check-product.mjs`/`--host-tests` запускает его отдельно
после workspace tests и client peer. Native Android runtime после обычных
test binaries запускает тот же probe из zedone_storage. В обоих случаях —
ignored/exact/nocapture/test-threads=1, ровно один passed test обязателен.
Debug profile, graph и threshold прежние; других тестов в его процессе нет.
Missing binary, нулевой count, ошибка или сигнал не превращаются в SUCCESS.
Проверка и ограничения — [EV-124](../agent/verification/EV-124-ci-isolated-search-probe.md).

## Группировка по времени и очереди CI.17

Windows сохраняет шесть срезов, Android — двенадцать. Linux запускает три
полных pipeline: product, shell, prototype-ui. Последний включает весь
prototype, включая native checks. Одновременно выполняются не более двух
Linux jobs, длинные product/shell перечислены первыми. Это уменьшает
конкуренцию host с Android и повторную подготовку; квота аккаунта не меняется.

Полный `ui:check` выполняет parallel main, conflicts и pairing после одной
types/build/native подготовки. Explicit `--main`/`--conflicts` сохраняются.
Все уникальные проверки обоих срезов обязательны и в полной команде.
Новый набор — 24 checks с прежними тремя strict aggregate names. Порогов
и исключений continue-on-error нет; фактическое полное время зависит и от
очереди runners. Полнота и failures проверяются host routing guard.
Приёмка и замеры — [EV-123](../agent/verification/EV-123-ci-linux-capacity.md).

## Подготовка Android во время boot CI.16/CI.19

`prototype-ui` запускает прежние host release endpoint и x86_64 APK с
instrumentation через `prepare-android-prototype-ci.sh` во время boot AVD.
`shell` и четыре `pairing-*` suite тем же способом запускают прежнюю x86_64
APK-сборку через `prepare-android-shell-ci.sh <suite>`. Только `shell` также
собирает host browser fixture; paired API проверки его не используют.
Помощник принимает ровно один разрешённый suite и работает только в CI.
`check-android-environment.sh --prepare command -- runtime command` доступен
только в CI. Он ждёт успешной подготовки и всех прежних проверок устройства
перед runtime. При ошибке или сигнале cleanup завершает собственные build и
emulator process groups с descendants; коды отказов не теряются. Остальные
suites и default без prepare сохраняют последовательный путь.

Синтетические lifecycle fixtures `bash scripts/check-android-preparation.sh`
выполняются в prototype-native до SDK install. Нужны Linux, jq и setsid;
настоящий SDK/AVD они не открывают. Проверяются оба порядка завершения,
build/boot/runtime failure, сигнал и cleanup. Версии, профили сборки,
instrumentation, negative controls и текущие 24 обязательных checks сохраняются.
`bash scripts/check-android-shell-preparation.sh` проверяет реальные argv,
порядок и владельцев сборок, отказ без CI/с неверным suite и передачу ошибок
до запуска последующих команд. Shell/paired runtime, production bootstrap,
acceptance APK rebuild и восстановление данных остаются последовательными
после обеих успешных подготовок. Workflow входит в SDK cache fingerprint:
его изменение даёт новый cold key, который проверяется как раньше.
Результаты и непроверенный охват — [EV-122](../agent/verification/EV-122-ci-android-preparation.md).
Продолжение — [EV-125](../agent/verification/EV-125-ci-shell-preparation.md).

## Параллельные main browser-сценарии CI.15

В существующих host shell jobs `check-ui-browser.mjs --main` запускает три
независимых slice: lifecycle/editor, desktop board/navigation и touch. Каждый получает
свой каталог fixture/SQLite/session, HTTP origin и browser/contexts. Бинарник
и собранные assets общие, только для чтения. Все 20 вызовов сценариев остаются
обязательными; их внутренние assertions и временные границы не сокращаются.
Снимки desktop/mobile принадлежат только board/navigation slice.

Dispatcher ждёт завершения и cleanup каждого slice, включая случай отказа
другого. Sync/async ошибки собираются в общий failure. Full/default и
`--conflicts` сохраняют последовательный путь. Матрица из 27 checks,
strict aggregates и budgets прежние. Host routing guard проверяет точное
покрытие main/full и ожидание всех peers при отказе. Tab-навигация остаётся
после desktop accessibility на той же page с прежней подготовкой состояния
и проверкой перехода на radio. Изменение не затрагивает Android runtime.

Локальные результаты и ограничения измерений — в
[EV-121](../agent/verification/EV-121-ci-parallel-browser.md).

## Подготовка инструментов CI.14

Матрица CI.13 (27 checks) и все сценарии/лимиты сохранены. Android SDK
восстанавливается только по ключу OS/arch + fingerprints versions/setup/verifier;
при miss исполняется прежняя полная установка с проверкой архивных SHA-256.
Общий `check-android-sdk.sh` на miss и hit проверяет SHA CLI, успешную
инициализацию, отдельное точное чтение версии и все package revisions.
Runtime preflight использует тот же verifier; Rust targets, KVM/AVD/probes,
builds и negative controls выполняются по-прежнему. Corrupt/missing SDK
означает failure, а не пропуск проверки. Один SDK writer — prototype-native
после всех его успешных checks. Кэшируется только SDK, без AVD/app data/keys.

Host browser cache раздельный для shell/prototype, OS/arch и фактически
установленной Playwright version. Writer каждой family один; scopes PR/main
сохраняют [ограничения GitHub](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache).
После hit по-прежнему выполняется install --with-deps --only-shell chromium:
все CI launch используют headless, поэтому full Chromium не загружается.
OS dependencies не считаются кэшированными. Browser path — собственный каталог
RUNNER_TEMP; локальные команды без CI env сохраняют обычный путь Playwright.
Host Cargo fetch ограничен фактической host triple из pinned rustc; --locked,
all-targets/all-features checks и offline builds прежние. Node setup пропускается
только в product-build, где Node-команды не исполняются.

Windows matrix начинает с длинного shell slice, затем shell-conflicts;
это приоритет запуска при очереди, а не изменение обязательного состава.

Playwright [не рекомендует browser cache по умолчанию](https://playwright.dev/docs/ci#caching-browsers),
поскольку restore может стоить столько же, сколько download. Здесь конкретный
Windows download занимал около трёх минут; выигрыша заранее не обещаем.
SDK/browser keys не имеют restore-prefix fallback. Новые tool caches могут
сохраняться в PR merge-ref scope для измерения повторной подготовки; main
не читает PR caches, Rust/Tauri/Gradle writer policy не меняется. Размер новых
entries и eviction требуется измерить: исходно 19 entries/9.025 GiB, включая
старые ключи. Квота/платные настройки не меняются. При cache miss/corruption
запуск не выдаётся за warm benchmark. Cold/hit сравниваются на одном head,
со всеми attempts/очередями/runner work; [EV-120](../agent/verification/EV-120-ci-tool-caches.md).

## Текущее распределение CI.13

Холодная подготовка Linux SDK устанавливает закреплённые Platform Tools
из официального versioned-архива, указанного в
`android.linux_platform_tools_archive`/`android.linux_platform_tools_sha256`.
SHA-256 проверяется до распаковки, `source.properties` — против прежнего
`platform-tools@37.0.1` из `android.packages`. CLI не получает повторную
команду установки этого пакета: текущий каталог может уже не содержать URL
закреплённой версии. Общая проверка SDK остаётся обязательной на cold/hit;
версии, полная матрица, проверки и бюджеты не меняются. Отказ загрузки,
неверный hash, отсутствие metadata и неверная revision проверяются отдельно.
Исходный CI-отказ и новый запуск — EV-140/GAP-045.

В проверке `prototype-native` на Windows тестовый ZIP создаёт и распаковывает
модуль Python `zipfile`. Временная команда `unzip` проверяет аргументы из
workflow и доступна только внутри теста. Это позволяет запускать проверку
в Git Bash без установленного `unzip`. В Linux используется штатный `unzip`.
Тест сверяет содержимое извлечённого файла и при ошибках метаданных,
а при несовпадении SHA-256 проверяет, что распаковка не началась.

P06.12 добавляет самостоятельный `pairing-agent`: прямой CLI/HTTP-доступ
с ПК к Service открытого APK собственным ограниченным ключом, без обмена.
Команда — `bun scripts/check-pairing-app.mjs --agent`; общая подготовка,
production install и acceptance build прежние, Android budget 15m,
fixture 240s и strict aggregate сохранены. Локальная Device UI-проверка
включается отдельно и имеет прежний checkpoint 300s. Новый ожидаемый набор —
26 checks: 11 host и 15 Android с агрегатами. Это состав будущего CI,
не утверждение об успешном запуске. [EV-140](../agent/verification/EV-140-direct-apk-agent-access.md).

Чтобы уменьшить критический путь jobs >10m, независимые группы запускаются
на отдельных runners. Тела сценариев, assertions, профили, API и временные
пороги сохранены. Полный локальный запуск остаётся доступен без аргументов.

| Workflow | Suite | Команда / назначение |
| --- | --- | --- |
| Windows/Linux | product | `bun scripts/check-product.mjs --host-tests`: fmt/Clippy/Rust/client/contract/types |
| Windows/Linux | product-build | `bun scripts/check-product.mjs --host-build`: release all-targets/all-features, unsafe/comment rejection и recovery |
| Windows/Linux | shell | `bun run ui:check --main`: QR/types/build/native и основной desktop/touch UI |
| Windows/Linux | shell-conflicts | `bun run ui:check --conflicts`: все workspace/conflicts/positions и pairing browser сценарии |
| Android | product-native | `--android-runtime`: native Rust, release CLI/exporter, host/device contract и оба paired probes |
| Android | product-x86_64 | `--android-x86_64`: release all-targets/all-features и unsafe/comment guards без AVD |
| Android | prototype-ui / prototype-arm64 | Прежний x86_64 APK/WebView/instrumentation runtime / отдельная arm64 APK/instrumentation сборка |
| Android | pairing-fields / pairing-history / pairing-placements / pairing-positions-cross / pairing-positions-same | Самостоятельные text/fields, history, card/column placements, combined positions suites |

Host prototype-native/prototype-ui и Android product-arm64/prototype-native/
shell/shell-arm64 сохраняются. Всего 32 checks: 6 Windows + 5 Linux + 18 Android
и 3 aggregates. Каждый aggregate требует успеха всей своей матрицы;
`fail-fast: false`, без `continue-on-error`. Лимиты прежние: Linux 10m,
Windows 20m, Android 15m, aggregates 1m. Ручные полные команды, включая
`--android-native`, старый `pairing` dispatcher и `--standard`, совместимы.

Каждый pairing runner собирает обычный production APK, устанавливает его
в собственный AVD, затем собирает acceptance APK и запускает явный selector.
Четыре combined-position случая делятся по cross/same-column, в каждом
сохраняются оба порядка решений. Полный --positions остаётся совместимым.
При отказе host fixture выводятся только exit, классификация fixture_timeout/
unclassified и elapsed_ms; сырой stderr с возможными ключами не печатается.
240s без UI env, job/scenario budgets и failure assertions прежние.
Общие TLS/rights/replay/recovery/restart/reverse/SHA-256 restoration/OS cleanup
выполняются в каждом срезе с прежними бюджетами. Неиспользуемый browser
`shell-fixture` в pairing больше не собирается; shell сохраняет его.
Product runtime исполняет release CLI и exporter; полный x86_64 release
all-targets/unsafe — отдельный обязательный владелец. Прототипная arm64
сборка не требует AVD; проверка WebView остаётся в prototype-ui.

Новые host suites пишут каждый в свой main cache namespace; первый запуск
может получить seed прежнего владельца product/shell. Это не обмен артефактами
между непроверенными jobs и не основание пропустить проверку. Android Rust
cache сохраняет единственного writer product-native. Дополнительные runners
повторяют setup/build, поэтому уменьшение wall time не означает экономии
суммарных runner minutes. Новый GitHub runtime пока не измерен; результаты
предыдущего head не доказывают все jobs <10m. [EV-119](../agent/verification/EV-119-ci-critical-path.md).
Нижеследующие описания CI.01–CI.12 сохраняют историю прежнего распределения.

Host shell записывает ошибку общего touch-набора до закрытия его browser context:
`UI failure state` содержит label `host touch`, конкретный stage, состояние
этой страницы и до 30 метаданных чтений, включая tag.list. Запросы/headers,
ключи и сохранённые намерения не выводятся. Ошибка диагностики не заменяет
исходный error, повторов действий нет. Основная страница не используется
как состояние отказавшего touch окна. Постоянный host negative control
проверяет реальные разные страницы, исходный TimeoutError, ограничение
метаданных и отсутствие секрета в отчёте; [EV-094](../agent/verification/EV-094-host-touch-diagnostics.md).
GAP-028 отслеживает исходный tags refresh timeout: улучшение диагностики
само по себе не доказывает его причину или устранение.

CI.09 добавляет `readLifecycle` для той же touch-страницы: до 30 последних
чтений `/host/session` и space.list/read, column.list, card.list, tag.list.
Для каждого сохраняются локальный порядковый номер, фиксированный path без
query, started/headers/finished/failed, HTTP-код, длительности и результат
проверки тела API по производной схеме (pending/valid/invalid/unreadable).
Исходное тело/ошибка разбора не выводятся; новый observer не читает тело
host/session. Так видны также запросы без ответа или с незавершённым телом,
которых нет в прежнем списке готовых JSON-ответов. Время ожидания, одна
попытка, исходный TimeoutError и весь набор проверок прежние.
Постоянный control проверяет состояния/лимит/исключение секрета, настоящий
перехваченный pending→failed запрос и сохранение исходной ошибки при отказе
reporter; [EV-096](../agent/verification/EV-096-host-read-lifecycle.md).
Повторный trash timeout PR #91 связан с GAP-028 как наблюдение;
общая причина с первым отказом и устранение исходного сбоя не доказаны.

Android setup отдельно закрепляет исполняемый Android CLI: `android.cli`
задаёт версию, `android.linux_cli_sha256` — SHA-256 Linux x86_64 файла из
версионированного URL Google. После распаковки command-line tools workflow
заменяет их `android` launcher проверенным файлом до первой команды SDK.
Launcher из архива сам получает `latest`, поэтому одного SHA-256 архива
недостаточно для воспроизводимой версии CLI. Первый успешный запуск отдельно
распаковывает встроенные инструменты и выводит установочное сообщение; следующий
вызов должен вернуть только точную требуемую версию. Перед SDK install и при preflight
сохраняется точное сравнение версии; при отказе preflight показывает
ожидаемую/фактическую строку и найденную команду. Версии SDK/NDK/эмулятора
и прежние архивные хэши этим не меняются; [EV-088](../agent/verification/EV-088-android-cli-preflight.md).

Все три workflow запускаются для PR в `main`/`nightly`, при push в эти ветки
и вручную через **Actions → Run workflow** с выбором ветки. Отдельный push
feature-ветки не запускает второй набор jobs; до открытия PR доступны обычные
локальные команды и ручной запуск. `pull_request` с обычным checkout проверяет
[пробное слияние с базовой веткой](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#pull_request).
Выбор проверок выполняется общей маршрутизацией внутри workflows; event paths
удалены. Отмена устаревшего запуска той же ветки/PR сохранена. Изменение базы
PR обрабатывается `edited`; редактирование его описания также создаёт запуск.

Полный `bun run check` выполняется на Windows/Linux; Android собирает APK
и instrumentation для x86_64 и arm64, проверяет host-пробник Automerge,
нативные процессы/тесты и APK/WebView/HTTP/lifecycle на AOSP API 33/x86_64.
Кэш не является результатом проверки: после восстановления выполняются
те же команды, проверки точных версий и контракта, `--locked`/`--offline`.
Человек и агент используют общий набор команд из [прототипов](prototypes.md)
и [Android CI](android-environment-ci.md).

Для продукта добавлен отдельный [product-check](product-core.md) из корня:
Windows/Linux выполняют `bun scripts/check-product.mjs`; существующий Android
emulator callback — ту же команду с `--android`. Проверяются контракт и отказ
unsafe во всех собственных Cargo-targets, обе Android ABI и нативные x86_64-тесты.
P03.02 добавляет те же тесты атомарного хранения и crash/reopen на обеих
платформах; bundled SQLite собирается NDK C-компилятором, тестовые базы
живут только в удаляемом sandbox. APK/WebView этим не заменяются.
Корневые Cargo/crates/api/драйвер добавлены в paths; root workspace → `target`
кэшируется рядом с независимым `prototypes` → `target`. Готовность прототипов
не подменяет эти проверки продукта.

## Что переиспользуется

P05.01 добавляет `ui/**` в paths. Shell — отдельный Cargo workspace, но его
штатные драйверы используют общий с ядром корневой `target/`.
Windows/Linux выполняют `bun run ui:check`: общий UI,
host framing/security и реальные команды через HTTP в Chromium. Android
собирает debug APK обеих ABI, а последний CI emulator callback проверяет
сеанс/навигацию/темы/Back в новом APK. Локально этот драйвер запрещён — требуется
Device. Готовность CI определять по финальному head; первые отменённые/упавшие
запуски и замена увеличения timeout оптимизацией описаны в EV-064.
Команды и ограничения — [ui-shell.md](ui-shell.md), EV-064.

Android выполняет семь независимых наборов параллельно на стандартных runners:
`product-native` (x86_64 release/guards и все native tests),
`product-arm64` (arm64 release/guards), `prototype-native` (host/Android Automerge),
`prototype-ui` (обе APK и
instrumentation прототипа, host HTTP endpoint и весь UI/lifecycle-набор),
`shell` (production x86_64 APK оболочки и её UI-набор),
`pairing` (production и acceptance x86_64 APK, полный парный TLS/API/CLI-набор),
`shell-arm64` (production arm64 APK без положительного emulator callback).
Каждый job владеет отдельным SDK; runtime suites также владеют отдельным AVD.
Все сохраняют лимит 15 минут. Общие installer/compiler-failure negative
controls выполняются один раз в обязательном `prototype-native`; реальные
tool checks и очистка своих runtime ресурсов остаются в каждом владельце.
`product-arm64` выполняет build/guards напрямую без x86_64 AVD; оба build-only
jobs также не готовят KVM/emulator libraries. Host client tests остаются в
Windows/Linux product; standalone Android host contract/TS — в product-native.
Этот же обязательный владелец controls запускает Android routing guard внутри
Android workflow, включая изменения только его YAML без запуска host workflow.
Результаты удаления повторов и границы проверки — [EV-118](../agent/verification/EV-118-test-deduplication.md).
`fail-fast: false` сохраняет диагностику остальных наборов при одном отказе.
Итоговый стабильный check `android` с `if: always()` требует успеха всей матрицы:
failure/cancelled/skipped не принимаются как успех. Прежний аргумент `native`
dispatcher сохраняет оба нативных набора последовательно. Без аргумента dispatcher
сохраняет все прежние команды и последовательный порядок; неизвестный набор
отклоняется. Цель CI.03 — не более 10 минут ожидания Android workflow —
достигнута в запуске `42264208567` head `84677ce`: 9:23 от старта
workflow до завершения (включая aggregate), все шесть PR checks SUCCESS.
Сумма Android job time — 23:47; подготовка трёх сред увеличила расход runner
времени. Все сценарии сохранены. Это измерение с cache hits, не гарантия
холодного или будущего времени; подробности и ограничения — EV-064/LOG-316.

Rust cache paths/namespace остаются прежними, единственный writer на main —
`product-native`; остальные jobs только читают, чтобы разные подмножества результатов
не конкурировали за один immutable cache key. Это сохраняет fallback прежнего
main-кэша; наличие shell build artifacts в кэше не гарантируется.
Разделение product/prototype native добавлено в P04.02 после двух таймаутов
совмещённого job на head aada64a: продуктовые тесты/ABI прошли, но прежний
прототипный набор не успел завершиться. Все пять исходных команд и их порядок
в полном dispatcher сохранены. Каждый native runner готовит только собственные
JS/Cargo зависимости, host Automerge проверяется в prototype-native.
Исторически объём SDK/проверки environment/negative-cleanup и лимиты сохранялись.
В CI.12 повторы общих controls убраны с сохранением одного обязательного владельца.
P04.06 запускал независимые клиентские delivery-тесты параллельно нативной
product-сборке в том же job: они не используют эмулятор или Cargo output.
Драйвер ждёт оба результата и сохраняет все отказы через AggregateError;
ранняя ошибка одного набора не оставляет другой без ожидания и cleanup.
С CI.12 эта параллельность нужна только host product: Android jobs не повторяют
те же host Bun tests, работающие вне Android.
Это убирает последовательное ожидание клиентских таймаутов из критического
пути; достижение прежнего лимита подтверждается только новым CI, не предполагается.
Дополнительный runner может увеличить суммарное машинное время; результат
по времени всего workflow определяется новым запуском, не предполагается заранее.
P04.10 разделяет продукт по ABI между двумя hosts: dispatcher `product-native`
вызывает `bun scripts/check-product.mjs --android-native`, `product-arm64` —
ту же команду с `--android-arm64`. Каждый проверяет выбранную release ABI и
семь unsafe guards; x86_64-срез также выполняет все 273 native tests и экспорт
контракта. Суммарно сохраняются обе ABI и все 14 guards; aggregate требует
успеха обоих срезов и остальных трёх наборов. Полный `--android` остаётся
последовательным; standalone/default/native dispatcher сохраняет прежние команды.
Маршрутизация всех наборов, старые вызовы и строгие отказы проверяются
`bun prototypes/scripts/check-android-ci-suites.mjs` в штатном host-check.
Совместное исполнение native tests и arm64-компиляции на одном host отменено:
в CI a344278 timing guard поиска превысил прежние 30 секунд (BUG-008).
Порог не увеличен. Разделение добавляет runner и его setup/SDK/AVD, увеличивая
суммарное машинное время. Лимит каждого job по-прежнему 10 минут; достижение
времени всего workflow подтверждается новым CI, не предполагается заранее.
Итоговый d3f98eb прошёл все восемь checks, включая оба product-среза и весь
прежний набор; BUG-008 resolved, PR #77/67c8e12, EV-076/LOG-376. Все пять
Android jobs завершились в прежнем лимите. Это наблюдение одного запуска
с кэшем, не гарантия будущего или холодного времени.

Сохраняются прежние host budgets: каждый Linux suite 10 минут, Windows suite 20.
Цель ожидания Windows ≤10 минут не заменяет бюджет холодной сборки.
Повышение Linux до 20 отклонено разработчиком. Shell не собирает Android-only
tauri-build при host-проверке. Отдельный shell runner каждой ОС использует
собственный кэш корневого target. Набор fmt/Clippy/tests/release/контракт/UI не сокращается.

### Параллельные host-проверки Windows и Linux

`Prototype foundation` выполняет по четыре jobs на отдельных `windows-2025`
и `ubuntu-24.04` runners с `fail-fast: false`. Обе ОС используют одинаковые
наборы; прежние команды сохраняются целиком:

| Suite | Команда | Подготовка |
| --- | --- | --- |
| `product` | `bun scripts/check-product.mjs` из корня | Корневые Cargo/JS-зависимости; браузер не требуется |
| `prototype-native` | `bun run check --host-native` из `prototypes/` | Cargo/JS прототипа; fmt/Clippy/tests, debug restart-пробник и генерируемые контракты; браузер не требуется |
| `prototype-ui` | `bun run check --host-ui` из `prototypes/` | Cargo/JS прототипа и Playwright Chromium с OS-зависимостями; прежняя release-сборка workspace, Vue/Vite/HTTP и Android driver guards |
| `shell` | `bun run ui:check` из корня | Cargo workspace `ui/src-tauri`, корневые JS и Playwright Chromium с OS-зависимостями |

Общий history-сценарий desktop/touch/native перед вводом ждёт подтверждённое
«Сохранено» после открытия редактора: начальные `begin_editing` и фокус должны
завершиться до сценария автосохранения. В host-сценариях настоящий ответ
autosave удерживается: кнопки неразрешённого результата отсутствуют, переход
к истории обязан ждать ответ, после его освобождения проверяется одна точная
новая версия/удаление черновика. Native проверяет тот же переход с реальным IPC/IME.
Ожидание подтверждения запроса ограничено 10s; ошибка доставки завершает
проверку. При cleanup удержанный обработчик завершается до снятия route,
чтобы не отправить тот же запрос повторно и не скрыть исходный отказ.
Успешное автосохранение не добавляет/удаляет временные recovery-кнопки в
редакторе; они показываются только при pending + blocked, когда исход требует
вмешательства. Это исключает уменьшение scrollHeight и сдвиг цели касания.
Failure trace сохраняет ограниченные события/геометрию без ввода/ключей.
Механизм промаха и локальное воспроизведение — [EV-089](../agent/verification/EV-089-history-transition-diagnostics.md).

Подготовка вынесена в локальный composite action
[prepare-host-check](../../.github/actions/prepare-host-check/action.yml).
Он читает закреплённые версии из `environment-versions.json`, проверяет имя
набора и ошибки CLI, устанавливает только нужные зависимости. Изменение
action входит в paths обоих событий. Режим `all` сохраняет для совместимости
последовательность product → prototype → shell и прежний Rust namespace/paths;
workflow обеих ОС использует четыре отдельных suite.
Браузер теперь готовится до первого набора; команды самих проверок не меняются.
Android workflow и его dispatcher не затронуты.

Прежние required checks `check (windows-2025)` и `check (ubuntu-24.04)`
сохранены как отдельные aggregates с `needs: windows-checks`/`linux-checks`
и `if: always()`. Результат всей матрицы соответствующей ОС должен быть ровно
`success`: `failure`, `cancelled`, `skipped` и отсутствие результата
не принимаются как успех. Aggregates работают на Ubuntu с лимитом 1 минута
и проверяют результат своих runners, сохраняя независимость двух ОС.

У suites каждой ОС отдельные Rust namespaces `prototype-host-product`,
`prototype-host-prototype-native`, `prototype-host-prototype-ui`,
`prototype-host-shell`. Каждый сохраняется только
своим успешным main job: разные подмножества не конкурируют за один immutable
key. Кэшируются registry/git и target выбранного workspace. Shell metadata
учитывает собственные `ui/src-tauri/Cargo.toml`/`Cargo.lock`, а физический
output остаётся общим корневым `target/`, как в штатном драйвере.
Перед первым restore нового namespace выбранной ОС выполняется metadata-only
lookup собственного архива. Если его нет, `actions/cache/restore` читает
прежний общий main-архив с namespace `prototype-host` до подготовки
`rust-cache`; затем обычный suite restore/save работает как прежде.
У lookup и fallback только restore, PR-запись кэша не включается. При наличии
собственного архива старый лишний раз не скачивается. Отсутствие обоих
архивов оставляет обычную холодную сборку без пропуска проверок.
Для старого архива передаются прежние четыре абсолютных пути, в прежнем
порядке: Cargo registry/git, корневой target, prototype target; Zstd и
archive version соответствующей платформы должны совпасть. Это чтение старых зависимостей,
а не перенос результата тестов: Cargo проверяет units, а все команды идут
с прежними флагами и версиями. Совпадение archive version проверено по API/
алгоритму toolkit для Windows; настоящий restore всех четырёх suites подтверждён CI `ed512db`.

Linux fallback использует префикс `Linux-x64`, Windows — прежний
`Windows_NT-x64`. На `f723d52` все четыре Linux suites реально восстановили
прежний main cache, PR save отключён; aggregate прошёл через 4:05 от старта
workflow. Все 17 Windows/Linux/Android checks SUCCESS, PR #82 интегрирован
в `1a71b72` (EV-082/LOG-453). Это один cached запуск; future main suite-cache
save/restore и полностью холодное время ещё не подтверждены.

Linux разделён в P05.05 после повторного исчерпания последовательного
10-минутного бюджета PR #82. На `dd84aac` attempt 3 остальные 12 checks
прошли, Linux был отменён во время shell UI-набора; GitHub явно указал
job timeout. Каждый новый Linux suite сохраняет лимит 10 минут, проверок
и сценарных timeout изменений нет. Новый полный PR-набор содержит 17 checks:
14 suites и три обязательных aggregates. Текущий head прошёл весь CI;
холодное время не принимается этим замером, подготовка отдельных runners может
увеличить суммарные runner-минуты. Доказательства и ограничения —
[EV-082](../agent/verification/EV-082-board-moves-ui.md).

Цель CI.04 — ≤10 минут **от старта workflow до завершения Windows aggregate**,
включая очередь runners, подготовку и post/cache steps. Короткая длительность
самого aggregate не является ускорением. Сумму job time считать отдельно:
повторная подготовка и восстановление кэшей могут увеличить runner-минуты.
Сравнивать cold/warm запуски одного SHA с одинаковым охватом; rerun
неуспешной части не заменяет измерение полного запуска.
Исходный PR #78: Windows job 19:29 при полном Rust cache hit, 19:32 от старта
workflow. На `ed512db` все 12 checks passed: Windows от старта workflow до
aggregate **6:32**, весь CI **9:31**, Linux job 9:23. Все четыре Windows jobs
восстановили прежний main cache; собственные suite-архивы ещё отсутствовали.
Цель достигнута в этом одном запуске с кэшем. Полностью холодное время и
будущие main suite-cache save/restore не подтверждены. Сумма четырёх Windows
jobs — 22:33, поэтому сокращение ожидания не означает сокращение машинного
времени. Предыдущие неуспешные/медленные замеры, локальные проверки и ограничения —
[EV-079](../agent/verification/EV-079-parallel-windows-checks.md).

Первоначальные три Windows suites оставляли холодный prototype слишком
долгим: на `addb9c4` он исполнялся более 14 минут до отмены новым head,
а HTTP/UI часть ещё не началась. Поэтому prototype разделён ещё раз.
`--host-native` выполняет debug tests/Automerge/контракты; `--host-ui`
владеет прежней полной release-сборкой и browser-набором. Default
`bun run check` сохраняет прежние команды и порядок плюс новый routing guard.
`check-host-ci-suites.mjs` исполняет настоящий драйвер на подставной границе
CLI/import/write: объединение двух срезов равно полному набору команд
ровно по одному разу; legacy modes, неверные аргументы и остановка при
ошибке/сигнале также проверяются. Guard входит в full/native host-check.
Без миграционного restore первый полный запуск четырёх suites занял 13:54
до aggregate; последующий failed запуск не принимается за успешный замер.

На диагностическом `654f6ce` последовательный Linux job также исчерпал
10 минут: сценарии редактора успели пройти, но финальное завершение уже
было отменено бюджетом. Лимит сохранён. Независимые 23 client delivery-теста
продукта теперь выполняются параллельно Rust-проверкам и на host, как прежде
на Android; это убирает около 25 секунд последовательного ожидания из
наблюдавшегося Linux запуска. Общий `checkWithClients` ждёт оба результата
через `Promise.allSettled` и сохраняет все ошибки в `AggregateError`.
Routing guard проверяет оба порядка завершения, одновременные отказы и
сигнал клиента: ранний отказ не оставляет вторую сторону без ожидания.
Тесты не используют Cargo output/AVD; правила контракта/типы/unsafe и сами
Rust/клиентские команды сохранены. Это изменение драйвера проверки,
а не фоновые операции приложения.

Первый запуск `addb9c4` выявил Windows shell timeout после reload доски
(GAP-014). Host UI driver теперь при отказе выводит текущий hash, заголовки,
alerts/statuses, имена region, busy-state и последние 30 read outcomes
(HTTP/status/error/count без содержимого объектов); API ошибки и сетевые отказы
записываются при возникновении. Вывод относится только к синтетической
установке драйвера; credentials, headers и persisted command bodies не
записываются. Исходный отказ повторно выбрасывается, cleanup сохраняется.
Повтор теста, увеличение timeout и ослабление assertions не добавлены;
пять успешных локальных workspace-прогонов не доказывают устранение причины.

В attempt 2 `2fa85ed` обнаружен другой отказ после reload: read-only
`space.list` вернул `unavailable`, UI корректно показал недоступность ядра
и отключил retry. Источник ошибки ещё не доказан. Только у синтетического
debug-fixture включается `ZEDONE_CLOCK_DIAGNOSTICS=1`: Rust выводит локальную
категорию `StorageError`, а при срабатывании прежнего fail-closed clock guard —
calendar/observed milliseconds. В release этот код не компилируется;
штатный CLI/product-check выполняется без диагностического флага.
Запись stderr best-effort, без SQL/путей/ключей/command bodies; ошибка записи
не заменяет исходную командную ошибку. Авторизация, clock policy и API-ответы
не меняются, retry/поблажка для часов не добавлены.

При подготовке браузера Linux использует HTTPS-архивы archive.ubuntu.com
и security.ubuntu.com вместо Azure HTTP mirror в `/etc/apt/apt-mirrors.txt`.
В PR #54 два запуска исчерпали 10 минут при загрузке 21.1 MB шрифтов с Azure
после успешного product-check. Шаг меняет только mirrorlist одноразового runner;
существующие suites/components/Signed-By, подписи Release и хеши пакетов
сохраняются, Playwright по-прежнему устанавливается с `--with-deps chromium`.
Windows этот шаг не выполняет. Сам факт смены зеркала не гарантирует доступность
сети или время будущего запуска; проверяется новый CI head.
Исходная схема списка зеркал подтверждена
[скриптом GitHub runner-images](https://github.com/actions/runner-images/blob/c74a28e5f8943ae6a39cac7c3701dd6bd0a2ea51/images/ubuntu/scripts/build/configure-apt-sources.sh).

Для последовательного Linux и Android набор cache paths остаётся корневым
и прототипным target. Добавление третьего физического target в прежнем PR
меняло версию архива:
GitHub учитывает [пути и compression tool в cache version](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#cache-key-matching).
Поэтому одинакового restore-prefix было недостаточно для прежнего архива main.
Возврат прежнего набора путей устраняет это различие. В PR #52 head `3943831`
фактический full-match restore подтверждён на Windows/Linux/Android; оба host
job прошли с прежними лимитами (EV-064). Это не обещает hit будущим запускам.
Проверки выполняются
и без кэша, Cargo заново проверяет актуальность units. Никаких ручных правок
fingerprints, пропуска compilation/tests или PR-записи кэшей main нет.

| Кэш | Состав и ключ | Владелец |
| --- | --- | --- |
| Rust | Registry/git и зависимости выбранных `target`: Linux/Android — корневой и прототипный, Windows — отдельно по suite; учитываются OS/архитектура, Rust/окружение, Cargo manifests/lockfile; Android дополнительно разделён по NDK | Swatinem/rust-cache, SHA v2.9.3 |
| Tauri CLI | Только `$RUNNER_TEMP/zedone-tauri-cli/bin/cargo-tauri`; точный ключ OS/архитектура/Rust/tauri_cli, без широкого restore fallback | actions/cache restore/save, SHA v5.1.0 |
| Gradle | Зависимости и wrapper из Gradle User Home; ключ по environment-versions.json, Cargo.lock и файлам вложенного Gradle-проекта | Уже используемый actions/setup-java, `cache: gradle` |

Версии берутся только из [environment-versions.json](../../scripts/environment-versions.json).
Android Gradle-проекты прототипа и общего UI используют
[официальное Google Cloud зеркало Maven Central](https://docs.cloud.google.com/docs/buildpacks/java#hosted_maven_central_mirror)
`https://maven-central.storage-download.googleapis.com/maven2/` перед
прямым `mavenCentral()` в buildscript, project repositories и buildSrc.
`google()` по-прежнему обслуживает Google Android artifacts; Central остаётся
резервом для компонентов, отсутствующих на зеркале. Это общий порядок
репозиториев, без особой подмены JUnit или изменения версий/тестов.
Сетевая ошибка разрешения остаётся ошибкой сборки; дополнительных retry,
отключения TLS или проверок нет.

Плагины разрешаются отдельно от обычных зависимостей. `pluginManagement`
в корневом settings.gradle и отдельном buildSrc/settings.gradle.kts каждого
Android-проекта задаёт google → Google Cloud Central mirror → Gradle Plugin
Portal. Portal остаётся для plugin markers/Gradle-only artifacts, а библиотеки
плагинов из Central сначала ищутся на зеркале. Без отдельного buildSrc settings
кеш-промах kotlin-dsl может снова попасть в Central через redirect Portal,
даже если repositories в buildSrc/build.gradle.kts уже исправлен.
[Gradle рекомендует предоставить оба источника в pluginManagement](https://plugins.gradle.org/docs/mirroring).
Новые settings покрываются штатной политикой комментариев; Gradle cache key
учитывает их через существующий glob prototypes/src-tauri/gen/android/**/*.gradle*.

GAP-037 вызван HTTP429 при загрузке JUnit POM. Sonatype описывает
[ограничение общего трафика и shared egress CI](https://central.sonatype.org/faq/429-shared-egress/);
точный источник нагрузки исходного runner не установлен. Наличие cache hit
не гарантирует полностью автономную сборку. [Метаданные Gradle привязаны
к репозиторию](https://docs.gradle.org/current/userguide/dependency_caching.html),
поэтому переход на зеркало может потребовать повторного разрешения.
Ключ CI меняется штатно по изменённым prototype Gradle-файлам; зависимости
и wrapper остаются в прежнем кеше, глобальный Gradle config не меняется.
Холодная загрузка/сохранность артефактов и границы локальной проверки —
[EV-154](../agent/verification/EV-154-android-maven-central-mirror.md).

Для Rust cache выбран pinned toolchain через `RUSTUP_TOOLCHAIN` в окружении
этого action; глобальный default разработчика не меняется. Cargo bin не
кэшируется Rust action, workspace crates не сохраняются как готовый результат.
Кэши Gradle и Rust имеют единственного владельца каждый.

Кэши записываются только из успешных запусков `main`, PR и ручные запуски
остальных веток читают доступный кэш базы. [GitHub ограничивает область
видимости кэшей](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching):
PR-кэш не прогревал бы другие PR. Первый запуск после интеграции нового
ключа может быть холодным; пропуск кэша не пропускает проверки.

SDK и браузеры устанавливаются как прежде. Не кэшируются весь checkout,
тестовые базы, AVD, `local.properties`, Android keystore или состояние подписи.
Кэширование не добавляет новые права workflow: остаётся `contents: read`,
actions закреплены полными SHA, Git credentials в checkout не сохраняются.

## Tauri CLI и временный диск

[install-ci-tauri.sh](../../scripts/install-ci-tauri.sh) работает в существующем
`RUNNER_TEMP`: проверяет `cargo-tauri --version`, переиспользует точную версию
либо устанавливает закреплённую через `cargo +<rust> install --locked --force`
в отдельный root. Неверная версия/неработающий бинарник восстанавливаются
установкой; неверный результат установки завершает job ошибкой.
Workflow добавляет только этот `bin` в PATH следующих шагов.

Компиляция CLI использует собственный каталог `zedone-tauri-build.*`.
Оба Cargo output location направлены внутрь него. EXIT/INT/TERM удаляют
только этот каталог с сохранением кода ошибки; размер выводится перед
удалением. Не перехватываемый KILL или остановка VM могут прервать cleanup;
одноразовую VM удаляет GitHub. SDK setup удаляет скачанные архивы и прежнюю
копию Emulator после успешной установки проверенного pinned payload.

В Actions видны отдельные времена установки CLI, подготовки контрактов,
host build, каждой ABI и проверки пробника. `df` выводится до SDK/установки
CLI, итоговые `df`/`du` — и при отказе, включая размеры SDK/Cargo/Gradle/target.
Это помогает проверять причину нехватки места; добавление кэшей само по себе
не доказывает её устранение и также требует свободного диска при restore.

## Проверка и измерение

На машине с Bash, jq и ShellCheck из корня репозитория:

```bash
shellcheck scripts/install-ci-tauri.sh scripts/check-ci-tauri.sh
bash scripts/check-ci-tauri.sh
```

Тест использует заглушку Cargo: реальных загрузок, смены личного toolchain
или установки CLI нет. Проверяются cold/warm, неверный/неработающий кэш,
отказ компилятора, неверная установленная версия, удаление частичных build
и сохранение соседних файлов. Данные теста создаются и убираются в `temp/`.
Эта же команда выполняется перед тяжёлой Android-подготовкой в Actions.
Для YAML нужен actionlint; локальная проверка не заменяет GitHub restore/save.

После публикации проверить PR jobs на реальных runners. После интеграции
сохранить первый успешный `main`-запуск, затем повторить на том же SHA вручную
и сравнить холодный/прогретый случаи, проверив фактические cache-hit в логах.
Если ключ уже существовал, первый запуск не называть холодным. Записать
время до последнего необходимого результата, сумму времени jobs, restore/save,
размеры кэшей/занятый диск, повторы и сохранение всех проверок. Разный SHA или
изменившийся runner image отмечать как ограничение сравнения. Фактические
результаты и ещё не проверенный охват — в [EV-028](../agent/verification/EV-028-pr-checks.md).

## Подключение к Android WebView

Драйвер `check-android.mjs` до CDP-подключения ждёт `/json/list` с page target
и непустым WebSocket URL. Готовность `/json/version` сама по себе не подтверждает
готовность страницы. Проверка `check-android-webview-target.mjs` входит в host
и Android CI: сокет без страницы, ошибки/неполный discovery и истечение срока
не превращаются в успешное подключение. Тайм-аут ожидания остаётся 20 секунд.

При отказе подключения до cleanup выводятся ограниченные списки CDP/Playwright,
процесс APK и lifecycle logcat. Исходная ошибка сохраняется, перезапуск и
проверки SQLite/отзыва ключа не повторяются автоматически. Пример исходного
отказа и ограничения выводов — [EV-031](../agent/verification/EV-031-android-webview-target.md).

Shell-драйвер, как прототипный, использует нативный CDP touch и DOM-проверки:
актуальный Playwright требует `Element.checkVisibility`, отсутствующий в
WebView 101. Перед касанием проверяются видимость, размеры, disabled и
`elementFromPoint`, после — реальные состояния меню/темы/навигации. Имена,
radio.checked, сохранение после reload, Back, отсутствие переполнения и
пустой localStorage после сброса проверяются явно. Полифиллы и принудительный
DOM click вместо ввода не добавляются. Локальная Android UI-приёмка по-прежнему
проходит через Device; desktop proof драйвера её не заменяет (EV-064/LOG-315).

## Отмена

Android `prototype-ui` имеет собственный Rust namespace
`prototype-android-ui-ndk-<pin>` и workspace `prototypes -> target`.
Его host release/Android dependencies не собирает прежний cache owner
`product-native`. Перед restore выполняется lookup exact identity; при
miss прежний общий Android cache используется как начальный seed, при
exact hit его лишний download пропускается. Затем обычный rust-cache
восстанавливает/сохраняет новый namespace с прежним полным fingerprint.
Только успешный `prototype-ui` — writer нового namespace, в том числе
в PR scope. GitHub ограничивает доступ к PR cache этим PR: main и другие
PR его не читают. Legacy namespace по-прежнему пишет только main/product-native.
Кэш содержит registry/git/prototype target с pruning workspace crates;
app data/keys/AVD не включаются. Начальный cold и повтор с заполненным cache
измеряются отдельно вместе с bytes/eviction/всеми расходами runners.

Перед восстановлением Rust-кэша host и Android CI вызывают
`scripts/prepare-ci-rust.ps1` после установки закреплённого compiler.
Helper допускает только одноразовые GitHub-hosted runners: проверяет
release/host и наличие pin из `environment-versions.json`, выбирает pin как
default этого runner и проверяет active toolchain, затем удаляет остальные
toolchains через rustup и требует ровно pinned inventory. Это сохраняет
Rust/environment hash кэша при обновлении предустановленных compiler в образе
runner; закреплённый rust-cache учитывает все установленные toolchains.
Явный default нужен до удаления: rustup может автоматически установить
удалённый active compiler после вывода списка toolchains, возвращая устаревший
снимок inventory. Regression fixture моделирует этот side effect и проверяет
итоговое состояние независимо от возвращённого списка.
Локальный/self-hosted запуск отказывает до вызова Rust, личные toolchains
не меняются. Цели/компоненты закреплённого compiler и все проверки прежние.
Проверка отказов и Windows/Linux inventory с заглушками:
`bun prototypes/scripts/check-ci-rust.mjs`; реальные restore hits и время
требуют GitHub CI. Отмена — revert helper/call sites и новый disposable job.

Остановить текущий запуск — **Cancel workflow**, отключить — **Disable workflow**.
Удалить кэш — **Actions → Caches**, отменить настройки — обратным коммитом.
Удалённый кэш просто приводит к закреплённой холодной сборке. Личные SDK,
AVD, ключи, настройки Rust и данные ZeDone эти действия не меняют.

### Android: зеркала зависимостей эмулятора

Android CI перед apt-get применяет тот же HTTPS mirrorlist Ubuntu archive/security,
что Linux host. В PR #83 повторный prototype-ui исчерпал 10m: APT ожидал Azure
HTTP mirror при установке libpulse0, затем переходил к Ubuntu архиву.
Настройка меняет только mirrorlist одноразового runner; suites/components/
Signed-By, подписи Release и хеши пакетов сохраняются. Пакет libpulse0 и KVM
остаются обязательными. Матрица, все команды/negative cleanup, strict gate и
10m не меняются. Routing guard проверяет одинаковую настройку с host и
сохранение установки libpulse0. Реальный Linux результат/время требует нового CI;
см. [EV-083](../agent/verification/EV-083-tags-ui.md).

### Текущий лимит Android jobs

По прямому поручению разработчика от 2026-11-10 каждый Android
matrix jobs имеет timeout-minutes: 15. Strict aggregate остаётся с лимитом
1 минута. Это переопределяет прежние упоминания 10m для Android matrix;
host бюджеты, сценарные таймауты, runtime/negative cleanup и правила
принятия SUCCESS не меняются. Routing guard проверяет точное значение 15.
Основание и фактическая новая приёмка — [EV-083](../agent/verification/EV-083-tags-ui.md).

### Парные проверки запроса устройства

Product-native явно запускает два ignored probe на host и нативном Android:
прежний TLS/identity и pairing::tests::cross_platform_probe. Второй проверяет
неверный pin, приём запроса, повторное открытие SQLite, загрузку исходной сессии,
receipt, просмотр/отмену и отсутствие нового доступа. Каждый probe использует
собственный localhost port/metadata и удаляет только собственный adb reverse.
Обычный cargo test не заменяет этот парный запуск. Секреты синтетические,
параметры transport не становятся настройкой приложения.

Native SecretStoreInstrumentation дополнительно проверяет pending-pairing-v1:
сохранение, чтение после нового экземпляра, изоляцию ciphertext/AAD и удаление
без повреждения channel identity. Полный Rust→Kotlin→TLS процесс и формы
подключения остаются отдельной приёмкой; [EV-099](../agent/verification/EV-099-pending-device-request.md).

PR #83/head d1c1c44 интегрирован в 695d0b8 после всех 17 SUCCESS.
Финальные Android runtime/negative cleanup завершились при разрешённых 15m,
strict aggregate passed; прежний набор и все проверки сохранены. Это текущий
проверенный запуск, не гарантия cold/future времени; EV-083/LOG-464.


### Независимая парная приёмка APK — CI.11

PR #107/head 4e8a03a attempt 2 подтвердил нехватку общего бюджета shell:
annotation job 134296548843 сообщает превышение 15m0s. Обычный UI и полный
парный набор успели пройти, но job не завершил общий preflight/cleanup.
Частичные результаты не считаются успехом CI; [EV-116](../agent/verification/EV-116-android-ci-budget.md).

`shell` и `pairing` теперь независимы, каждый с прежними 15m. `pairing`
собирает обычный x86_64 APK и host fixture, запускает общий environment
callback, устанавливает production APK через CI-only `prepare-pairing-app-ci.mjs`,
затем собирает acceptance APK и выполняет прежний `check-pairing-app.mjs`.
Свежая установка может иметь пустой список файлов: runner сохраняет пустой
manifest и проверяет его точное восстановление; неверные строки по-прежнему
отвергаются. Bootstrap запрещён вне CI/эмулятора; отказ/сигнал установки
завершает suite ошибкой. В CI.11 обе suites сохраняли общий compiler/version/cleanup
negative control; с CI.12 он имеет одного владельца prototype-native.
Все прежние команды default dispatcher и их порядок
сохранены с добавлением production install перед acceptance build.

Матрица содержит семь suites, общий `android` требует успеха каждой;
ожидаемый PR-набор — 18 checks вместе с прежними host suites/aggregates.
Rust cache сохраняет единственного main writer. Дополнительный runner
повторяет SDK/build setup; фактическое время требует нового CI, не предполагается.
Routing guard проверяет полноту, бюджет 15m, exact ABI owners, default/native,
bootstrap, пустой/валидный/неверный manifest, отказы/сигналы и строгий aggregate.
При ненулевом exit парного host fixture диагностика читает тот же
`server-errors.log` в каталоге отчёта, который передан как stderr в `Bun.spawn`.
Общий `serverErrorLog` задаёт путь записи и чтения. В вывод попадают только
exit, `fixture_timeout` либо `unclassified` и elapsed_ms; сырой stderr остаётся
в ignored отчёте. Пустой/недоступный лог не отменяет failure, успешный exit
не читает лог. Guard выполняет исходные блоки запуска и диагностики с
path-aware файловым стендом, проверяя связь writer/reader, оба класса отказа,
нечитаемый лог и отсутствие тестового секрета в выводе; [EV-153](../agent/verification/EV-153-pairing-server-diagnostics.md).
Исходный localStorage residue attempt 1 остаётся GAP-032 с неизвестной причиной;
его строгая проверка не ослабляется и прошла в attempt 2.

### Диагностика готовности парного Android fixture

Диагностика сохраняет исходную ошибку Rust host и не повторяет ожидание
готовности. Штатная cleanup/restoration выполняется прежним путём.
Наблюдение process/marker/failed/public/namespace и `startup.stage` делит
общий бюджет2s; каждому probe отводится до500ms и остатка общего бюджета.
Готовность по-прежнему ожидается25s, полный Android job ограничен15m.

Debug-only acceptance fixture отмечает этапы storage/bootstrap/namespace/
host_start/listener_shutdown/load_identity/listener_start/publish. PID остаётся
в sandbox; в вывод попадают только фиксированный этап и `process_match`
(true/false/null) относительно наблюдаемого процесса. Это последовательные
наблюдения, не атомарный снимок. Недоступность диагностики, старый marker или
поздняя готовность не отменяют первоначальный failure. Stage-файл удаляется
вместе с fixture; обычные debug/release сборки его не создают. Успешные повторы
не доказывают исправление исходного startup failure; [EV-180](../agent/verification/EV-180-android-pairing-startup.md).


## Регрессии большого переноса

Host main (`bun run ui:check --main`) выполняет текущие IndexedDB browser
checks и File tests, явно собирает release `shell-fixture` и запускает
`check-ui-large-import.mjs` на архиве больше18 МиБ. Этот отдельный сценарий
использует release для большого графа; обычные debug Rust/UI suites сохраняются.
Runner выбирает release binary в текущем `CARGO_TARGET_DIR`, без fallback
на старую debug fixture. CI-routing regression проверяет вызовы и порядок build.

Android shell пересобирает APK/test APK, выполняет IndexedDB
migration/отказы/restart/replay и native128 МиБ stream/hash/отказы с обязательным
marker. Product Rust suites host/Android включают15511-change roundtrip,
большие SAF IO requests и TLS9 МиБ positive/negative controls. Восстановленный
cache не заменяет сборку и запуск текущих исходников. Подробности —
[EV-200](../agent/verification/EV-200-large-transfer-ci.md).

Routing action использует точные пути `./tests/...`: неявный путь Bun может
работать как фильтр и захватить локальные ignored baseline-копии. Host
runners используют абсолютные пути. Перед workspace-сценарием Android
очищает отдельный namespace store-checks после последнего restart WebView;
пустой localStorage и отсутствие завершённых intentions в IndexedDB проверяются
отдельно. При отказе диагностика выводит категории записей без ключей/значений.
Это не закрывает неизвестную причину прежнего GAP-032.

Тест отмены update fetch использует paused clock Tokio и сигнал первого poll:
shutdown не должен продвинуть виртуальное время. Реальная SQLite и очистка
in-progress проверяются; скорость её записи не становится секундным лимитом
для проверки отмены. Отрицательный контроль ожидания15s network timeout
обязан отказать; runtime продукта и его deadlines не меняются.

На PR170/88bb5ad три полных job исчерпали холодные бюджеты после добавления
release fixture и пересборки native tests. Для `shell` теперь выделено15m
на Linux и25m на Windows, для Android `product-native` —25m. Linux
`product-build` получает15m для release и полного isolated unsafe контроля.
Остальные host/Android jobs сохраняют10/20/15m, aggregates —1m, warm target —10m.
Это переопределяет прежнее общее описание budgets выше. Порядок и состав
проверок, runtime deadlines и критерии P09 не меняются; увеличение времени
не принимает прежние cancelled jobs как passed. Guards исполняют выражения
budget для каждого элемента матриц и сохраняют обязательность всех39 исходов.
При изменении budgets сверяются все три независимых guard:
`tests/ci-routing.test.mjs`, `prototypes/scripts/check-host-ci-suites.mjs` и
`prototypes/scripts/check-android-ci-suites.mjs`. Каждый исполняет YAML
expression и сверяет бюджет каждой suite.

Конкурентный storage test различает безопасный отказ занятой SQLite до
начала транзакции и stale после commit другого writer. После завершения
обеих операций допустим один явный retry того же проигравшего запроса;
финальный результат обязан быть StaleState. Реальный lock regression
проверяет оба порядка winner, неизменённые JSON bytes/ID/version при retry,
сохранность карточки/колонки и обратное восстановление. Случайный порядок
первого конкурентного запуска и требование ровно одного winner сохраняются.
