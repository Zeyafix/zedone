# EV-227: оптимизация тестов, кэшей и матрицы CI (CI.20)

Дата: 2026-12-12. Ветка: `ci/optimize-tests-and-ci` (база `nightly` `771343c`). Статус: локально проверено; фактическое wall-time `< 10` минут в GitHub Actions требует удалённого прогона CI после публикации ветки.

```yaml
step: CI.20
base_revision: 771343c24803a3a92051b7748825ee2501882d00
goal: "Убрать повторяющиеся и неактуальные проверки без потери качества и сократить wall-time CI до < 10 минут"
requirements: [CI, T03, T09, T16]
dependencies_evidence: ["GitHub Actions baseline runs 49007351992 / 49007351982 (18–29m wall-time, 39 outcomes, 31 worker jobs)"]
scope: ["GitHub Actions workflows and host action", "product/UI/Android/pairing/comment check scripts", "Rust dev dependency opt-level and parallelized tests", "CI guards and routing tests", "development and agent documentation"]
checks: ["bun run check:comments (594 files)", "check-host-ci-suites / check-android-ci-suites / check-android-webview-target / check-ci-rust", "9 Bun test suites (86/86 pass)", "check-android-shell-preparation.sh / check-ci-tauri.sh / ShellCheck / actionlint", "package-notices.mjs (521 components)", "cargo test -p zedone-storage", "check-product.mjs --host-tests and --host-build", "ui:check --main, ui:check --conflicts, check-ui-installation-cleanup.mjs"]
reverse_and_failure: "Обычный git revert ветки возвращает прежнюю матрицу и скрипты; strict aggregates, запрет unsafe_code, zero-comment policy, права/TLS/SHA-restoration/cleanup и все обратные действия продукта не ослаблены"
result: "Все локальные проверки и тесты прошли; реальное wall-time в GitHub Actions и прогрев кэшей zedone-rust-v2 ожидают удалённого CI после push/PR"
evidence: [EV-186, EV-224, EV-225]
next: "Опубликовать ветку или открыть PR по решению разработчика и измерить фактическое wall-time полного CI на GitHub Actions; затем продолжить P09.01"
```

## Причины исходного времени CI (18–29 минут)

По замерам прогонов `49007351992` и `49007351982` на базе `nightly`:

1. 31 одновременный worker job (39 итоговых outcomes) превышал лимит 20 runners и создавал 6–10 минут простоя в очереди; Linux дополнительно был ограничен `max-parallel: 2`.
2. 6 устаревших P01/P02 prototype CI jobs (~35 runner-минут) дублировали уже закрытые продуктом проверки после завершения P01–P08.
3. 12 раздельных Android `pairing-*` jobs (~132 runner-минуты) повторяли подготовку SDK/AVD/сборку при общем времени всех уникальных обменов ~231 с + 48 с (`--agent`).
4. На Windows `playwright install --with-deps` тратил 183–189 с на системную проверку Media Foundation даже при 100% попадании в кэш браузера.
5. Release-сборки с `--all-targets` компилировали тестовые бинарники с `-O3`; `product-x86_64` дублировал `x86_64` release из `product-native`.
6. Кэш Rust на Android имел единственного писателя (`product-native`), из-за чего `shell`, `shell-arm64`, `product-arm64` и все `pairing-*` пересобирали зависимости с нуля; `shell` на host не обновлял `target/release`; `Gradle cache-dependency-path` указывал на `prototypes/` вместо `ui/src-tauri/`.
7. `scripts/comment-policy.json` отслеживал весь `ui/src-tauri/gen/android/app/src`, поэтому сгенерированные `jniLibs/` и `assets/` инвалидировали `crates/core/build.rs` и вызывали повторную 42–60 с компиляцию Rust внутри Gradle.
8. `automerge` и `miniz_oxide` компилировались в debug с `opt-level = 0`, тест `snapshot/tests.rs` делал 42 577 неиспользуемых вызовов `doc.get_change_by_hash()`, циклы `commands/acceptance.rs`, браузерные `lifecycle`/`conflicts`/`installation-cleanup`, `checkUnsafe()`, `.ps1`-проверка комментариев и 30 кейсов `check-ci-rust.mjs` выполнялись последовательно.

## Внесённые изменения

- **Матрица и workflow** (`.github/workflows/prototype-foundation.yml`, `.github/workflows/android-environment.yml`, `.github/actions/prepare-host-check/action.yml`):
  - Сокращено число outcomes с 39 до 23 и активных worker jobs с 31 до 16 (4 Linux без `max-parallel: 2`, 4 Windows, 7 Android, 1 Windows environment) при сохранении четырёх обязательных gates (`check (ubuntu-24.04)`, `check (windows-2025)`, `android`, `environment (windows-2025)`), strict aggregates, SHA-pinning и `contents: read`.
  - Сняты устаревшие P01/P02 prototype CI jobs; активные guards (`check-host-ci-suites.mjs`, `check-android-ci-suites.mjs`, `check-android-webview-target.mjs`) перенесены в `scripts/check-product.mjs --host-tests` (и полный режим).
  - Android сжат с 20 до 7 suites: `product-native` (владелец Android infra/compiler-failure controls, SDK cache writer, всех 4 ABI probes и `--android-prepare`), `product-arm64` (`--android-abi`: `aarch64` release + `checkUnsafe` для обоих ABI без `setup-java` и без `product-x86_64`), `shell`, `shell-arm64`, и 3 парных suite (`pairing-standard`, `pairing-tags` с `--ci-tags`, `pairing-positions-agent`).
  - Введены однописательские кэши `zedone-rust-v2` (host + 4 Android-пространства: `android-product-native`, `android-product-arm64`, `android-shell-x86_64` с писателем `pairing-standard`, `android-shell-arm64`), исправлен Gradle `cache-dependency-path` на `ui/src-tauri/`, Tauri CLI ограничен `shell`/`pairing-*`, `setup-node` пропущен в `product`/`product-build`, Windows Playwright использует `install --only-shell chromium` без `--with-deps`.
- **Сборка, Android-подготовка и policy** (`scripts/comment-policy.json`, `scripts/source-comments.mjs`, `scripts/check-product.mjs`, `scripts/check-ui.mjs`, `scripts/build-ui-android.mjs`, `scripts/check-android-environment.sh`, `scripts/prepare-android-shell-ci.sh`, `scripts/prepare-pairing-app-ci.mjs`, `prototypes/scripts/check-android-ci.mjs`):
  - Сужена область `ui/src-tauri/gen/android/app/src` до четырёх отслеживаемых подпутей (все 594 исходных файла по-прежнему проверяются); `.ps1` проверяются одним батчем `pwsh` с `XDG_*`-изоляцией; `--cargo` выдаёт узкий `cargo:rerun-if-changed`.
  - Release-сборки переведены на `--lib --bins`; `checkUnsafe()` батчит bin/test цели в один параллельный `cargo check --workspace --bins --tests --all-features --keep-going` с проверкой `target.name` и канонического пути всех 12 целей.
  - `check-ui.mjs` в `--conflicts` собирает только `--example shell-fixture`, в `--main` собирает `zedone` через `ui/src-tauri/Cargo.toml`; `build-ui-android.mjs` пропускает `AndroidTest` для `--pairing-acceptance`/`--no-android-test`.
  - Эмулятор переведён на `-cores 4` с выборочными `ZEDONE_ANDROID_PROBE_TARGETS` (все 4 ABI сохранены в `product-native`); в `product-native` и парных suites сборка перекрывается с загрузкой эмулятора.
- **Ускорение и параллелизация тестов** (`Cargo.toml`, `ui/src-tauri/Cargo.toml`, `packaging/legal/components.json`, `crates/storage/src/snapshot/tests.rs`, `crates/adapters/tests/commands/acceptance.rs`, `scripts/check-ui-browser.mjs`, `scripts/check-ui-installation-cleanup.mjs`, `scripts/check-pairing-app.mjs`, `prototypes/scripts/check-ci-rust.mjs`, `prototypes/scripts/check-ci-tool-caches.mjs`, `prototypes/scripts/check-ui-main-slices.mjs`, `prototypes/scripts/check-host-ci-suites.mjs`, `prototypes/scripts/check-android-ci-suites.mjs`, `scripts/check-android-shell-preparation.sh`, `tests/ci-routing.test.mjs`):
  - `[profile.dev.package.automerge]` и `[profile.dev.package.miniz_oxide]` установлены в `opt-level = 2` (workspace в полном debug); обновлены SHA-256 двух манифестов в `packaging/legal/components.json` (0 изменений зависимостей, 521 компонент).
  - Убраны 42 577 неиспользуемых вызовов `doc.get_change_by_hash()` в `snapshot/tests.rs` при сохранении всех 42 577 изменений и assertions; 2 цикла `commands/acceptance.rs` разбиты на 26 параллельных `#[tokio::test]`; `--main` разбит на 5 параллельных browser-срезов (все 29 сценариев сохранены); `--conflicts` (12 кейсов, concurrency 3) и `check-ui-installation-cleanup.mjs` (6 кейсов, общий браузер на executable, concurrency 3) распараллелены с накоплением ошибок в `AggregateError`; `check-ci-rust.mjs` батчит 30 PowerShell-кейсов в один `pwsh`.

## Локальная проверка

- `bun run check:comments`: pass (**0.93 с** против 6.82 с, 594 исходных файла).
- `bun prototypes/scripts/check-ci-rust.mjs`: pass (**0.47 с** против 17–27 с).
- `bun prototypes/scripts/check-host-ci-suites.mjs` (включая `check-ui-main-slices.mjs`, все 29 сценариев): pass (**0.12 с**).
- `bun prototypes/scripts/check-android-ci-suites.mjs` (включая `check-ci-tool-caches.mjs` и `check-ci-rust.mjs`): pass (**9.45 с**).
- `bun prototypes/scripts/check-android-webview-target.mjs`: pass.
- `bun scripts/package-notices.mjs`: pass (521 сторонний компонент).
- 9 наборов `bun test` (`source-comments`, `ci-routing`, `release-source`, `delivery-artifacts`, `package-notices`, `android-package`, `pairing-readiness-diagnostics`, `qr-scanner`, `snapshot-files`): **86/86 pass** (0 fail).
- `bash scripts/check-android-shell-preparation.sh` и `bash scripts/check-ci-tauri.sh`: pass.
- ShellCheck по всем 8 изменённым/проверяемым `.sh` и `actionlint` по изменённым workflow (раздельный запуск без встроенного shellcheck-подпроцесса из-за известного зависания на Windows): pass.
- `cargo +1.99.1 test -p zedone-storage --lib --all-features --locked --offline`: pass (**~18.8 с**, из них `product_archive_roundtrips_legacy_space_trash_and_restore_history` **~7.5 с** против 35.7 с локально).
- `bun scripts/check-product.mjs --host-tests`: pass (**228.26 с** с холодной сборкой `automerge` под clippy/test; 92 интеграционных теста `commands` за 22.9 с, 33 клиентских теста за 16.6 с, `search_probe` за 356 мс).
- `bun scripts/check-product.mjs --host-build`: pass (**111.04 с**: release `--lib --bins` за 62 с, батчевый `checkUnsafe` всех 12 целей + comment probe за 49 с).
- `bun run ui:check --main` (с закреплённым Node `24.22.1`): pass (**460.99 с** с холодной сборкой `ui/src-tauri` и `shell-fixture --release`; фаза UI/браузера ~169 с, сборка `zedone` 9.26 с).
- `bun run ui:check --conflicts`: pass (**68.66 с**).
- `bun scripts/check-ui-installation-cleanup.mjs`: pass (**18.29 с**).

## Ограничения, сохранность состояния и проверка требований AGENTS.md

- Первый (холодный) прогон PR #187 на `7f98bd6` (без кэшей `zedone-rust-v2` и с
  пересборкой SDK-кэша после изменения `android-environment.yml`) дал 18/23
  успешных проверок: полностью прошли `check (ubuntu-24.04)` (~8м),
  `environment (windows-2025)` (~3м), `android (product-native)`,
  `android (product-arm64)`, `android (shell)`, `android (shell-arm64)`,
  `android (pairing-standard)` (11м 18с), `windows-checks (shell)` (14м 02с,
  из них 6м 08с — холодная `--release`-сборка `shell-fixture`),
  `windows-checks (product-build)` и `windows-checks (shell-conflicts)`.
  Выявлены две причины сбоя и одна крупная точка экономии:
  1. `windows-checks (product)` упал на одном тесте из 478
     (`sync_control::tests::two_workers_cannot_overwrite_the_same_read_intention`:
     `Unavailable` вместо `StaleState` из-за `busy_timeout(1s)` под дисковой
     нагрузкой Windows CI); `busy_timeout` в `startup.rs`/`schema.rs` согласован
     с `daily_backup.rs` (`5s`).
  2. `android (pairing-positions-agent)` прошёл все тесты и cleanup за 11м 54с,
     но был отменён на post-cleanup по 12-минутному таймауту; `pairing-tags`
     также исчерпал 12m на холодной сборке. Защитный потолок возвращён к 15m
     для Android и Windows `product`/`shell`.
  3. `scripts/check-ui-large-import.mjs` переведён на уже собранный
     `debug/examples/shell-fixture` (локально **31.97 с** при `opt-level = 2`
     у `automerge`/`miniz_oxide`), убирая 6м 08с Windows / 3м 13с Linux
     повторной `--release`-сборки в `shell`.
- Прогнозное wall-time в GitHub Actions на прогретых кэшах `zedone-rust-v2` — ~5–7.5 минут; фактическое время `< 10` минут подтверждается удалённым прогоном CI (на первом прогоне на `nightly` прогреются новые кэши).
- Незакоммиченные документы предыдущей ветки `test/p09-01-nightly-88` (`EV-226`) сохранены в локальном `stash@{0}` и не затрагивались; статусы `P09.01`, `BUG-039..042`, `GAP`, `DEC` в `docs/agent/plan-journal.md` не изменены.
- **Обратимость**: изменения CI/скриптов обратимы обычным `git revert`; все обратные действия в продукте (восстановление/корзина/удаление/отзыв/отвязка) сохранены в тестах.
- **Человек и агент**: API продукта и CLI/скрипты проверок остаются едиными для человека и агента; все старые локальные флаги (`--tags`, `--fields`, `--standard`, `ui:check`, `check-product.mjs`) сохранили обратную совместимость.
- **Документация**: обновлены `docs/development/ci-checks.md`, `docs/development/android-environment-ci.md`, `docs/development/prototypes.md`, `docs/agent/plan-journal.md` и настоящий `EV-227`.
- **Паритет ПК и Android**: все продуктовые, UI, конфликтные, позиционные, теговые, агентные и парные сценарии сохранены на Windows, Linux и Android (`x86_64` и `arm64`).
- **Единый источник истины**: матрицы, режимы и их точное объединение проверяются едиными guard-скриптами (`check-host-ci-suites.mjs`, `check-android-ci-suites.mjs`, `check-ui-main-slices.mjs`, `tests/ci-routing.test.mjs`) без дублирования прикладных реестров.
