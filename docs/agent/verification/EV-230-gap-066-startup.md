# EV-230 — Ускорение холодного запуска и загрузки доски (GAP-066 / FIX.46)

```yaml
step: FIX.46
date: 2026-12-14
branch: fix/gap-066-startup
base_revision: f3c6b2a084c393f8ed148a09cc811d31fc5bef32
goal: "Ускорить холодный запуск ZeDone на Galaxy A32 с сохранением всех инвариантов SQLite/WAL, авторизации, replay, обратимости и паритета Windows/Android."
requirements: [T12, A36, A61]
dependencies_evidence: [EV-228, EV-229]
scope:
  - "crates/storage/src/schema.rs, startup.rs, schema/tests.rs (быстрый стартовый допуск текущей схемы Registry::admit_current)"
  - "crates/storage/src/lib.rs, clock.rs, updates.rs, backup_catalog.rs, daily_backup.rs, tests.rs; crates/adapters/src/backups.rs, device_control.rs (приоритетная очередь foreground/background, off-worker revision(), 2 с стартовая уступка)"
  - "crates/storage/src/spaces/summary_cache.rs, snapshot/import.rs, document.rs, spaces/tests.rs (коммутативный summary_cache v3 по hash, eager import, инкрементальный flush, перевод v2->v3)"
  - "crates/storage/src/space_index.rs, document.rs, cards.rs, tags.rs, tags/convergence.rs, cache_tests.rs (однопроходная параллельная загрузка с precompute_op_entries до blanking, без decoded.clone(), конвейер apply_changes, map_range)"
  - "crates/core/src/spaces.rs, crates/storage/src/columns.rs, cards/deletion.rs, spaces.rs, api/*, ui/src/SpacesView.vue (include_column_contents: Option<bool>)"
  - "docs/architecture/decisions/0101-fast-startup-admission-and-board-loading.md, docs/development/{product-core.md,ui-shell.md}, docs/agent/{spaces.md,plan-journal.md,work-queue.md,verification/EV-230-gap-066-startup.md}"
checks:
  - "cargo +1.99.1 fmt --all -- --check"
  - "cargo +1.99.1 clippy --workspace --all-targets --locked --offline -- -D warnings"
  - "cargo +1.99.1 test --workspace --locked --offline"
  - "bun run check:comments"
  - "bun scripts/check-product.mjs --host-tests"
  - "bun scripts/check-product.mjs --host-build"
  - "UI_NODE_VERSION=26.8.1 bun run ui:check --main"
  - "UI_NODE_VERSION=26.8.1 bun run ui:check --conflicts"
  - "bun test ./tests/ci-routing.test.mjs ./tests/release-source.test.mjs ./tests/delivery-artifacts.test.mjs ./tests/package-notices.test.mjs"
  - "Нативный ARM64 бенчмарк на Galaxy A32 (565 MiB heavy.db, 14 пространств, 122 440 изменений)"
  - "Релизный ARM64 APK app.zedone.local поверх существующей установки 1,53 ГБ на Galaxy A32 через Device (agent-device.cmd)"
reverse_and_failure: "Повреждённые/усечённые БД и сломанные внешние ключи (changes, sync_incoming, peers) отклоняются без записи; миграции сохраняют полный PRAGMA integrity_check; внешняя правка SQLite инвалидирует summary_cache; include_column_contents=false сохраняет точные column.version/state/empty и не применяется в диалогах TrashScope; все обратимые сценарии UI/desktop/touch проверены в ui:check --main."
result: "Локальные проверки Windows, контракта, UI и физического Galaxy A32 пройдены. На Galaxy A32 холодный старт app.zedone.local (1,53 ГБ) до меню 2,90–3,16 с (было 29,68 с), сквозной холодный старт до открытой доски k5 (5 000 карточек) — 9,97 с (было ~44,9 с). Коммита/PR/CI и подписанной сборки Nightly ещё не было."
evidence: [EV-230, ADR-0101]
next: "Интегрировать ветку fix/gap-066-startup в nightly после полного CI и повторить приёмку GAP-066 и P09.01 на новом подписанном Nightly-кандидате."
```

Итоги подписанной проверки и решение разработчика о снятии порога запуска
зафиксированы в [EV-231](EV-231-nightly-90.md).

## Диагностика первопричины GAP-066

Профилирование на реальном Samsung Galaxy A32 (Android 13 arm64):
- Объём данных по `dumpsys diskstats`: `app.zedone.nightly` — 3 331,5 MiB, `app.zedone.local` — 1 535,1 MiB.
- До изменений холодный запуск `app.zedone.local` через Device занял **29,675 с** до меню (из них ~26 с поток `zedone-storage` выполнялся в `R<`/`D<`, блокируя `tauri::Builder::setup()` до создания WebView) и **15,243 с** на открытие доски `P09 k5 1` (~44,9 с суммарно).
- На синтетической базе `heavy.db` (565,0 MiB, 144 651 страница, 14 пространств: 1×`k1`, 3×`k5`, 10×`s1`, 122 440 изменений, 414,8 MiB сырых байт) холодный `PRAGMA quick_check` занимал **24,046 с** (~48 с суммарно с `PRAGMA integrity_check` в `startup::initialize`), `post-setup space.list` — **48,001 с**, `daily_tick(true)` — **69,620 с**, холодный `space.read k5` — **10,750 с** (50,0 MiB JSON), кэшированный — **1,623 с**.
- Это напрямую объясняет как 155–187 с на 3,33 ГБ `app.zedone.nightly`, так и разрыв полных выборок памяти до 159,6 с в [EV-229](EV-229-nightly-89.md): процесс WebView не создавался до завершения `Storage::open`.

## Результаты на Galaxy A32 (Android 13 arm64)

### 1. Нативный ARM64 бенчмарк на 565,0 MiB `heavy.db` (14 пространств, 122 440 изменений)

| Операция | До (база `f3c6b2a`) | После (`fix/gap-066-startup`) | Ускорение |
| --- | ---: | ---: | ---: |
| `Storage::open` (холодный, `fadvise(DontNeed)`) | ~48,0 с (`quick_check` 24,05 с × 2) | **0,020–0,105 с** | **~500–2 400×** |
| `Maintenance::open` | — | **0,002 с** | — |
| `space.list` после 14 импортов (холодный кэш) | **48,001 с** | **1,447 с** (на `k1`+`k5`+2×`s1` с eager cache) | — |
| `space.list` холодный запуск (`v3` cache hit, 14 пространств) | 48,001 с (на промахе) | **0,610–2,303 с** | **~21–79×** |
| `daily_tick(true)` (неизменённые пространства) | 69,620 с | **0,007 с** | — |
| `space.read k1` (холодный) | 1,516 с (10,0 MiB JSON) | **0,595 с** (5,0 MiB JSON) | **2,5×** |
| `space.read k5` (холодный) | 10,750 с (50,0 MiB JSON) | **4,915 с** (25,0 MiB JSON) | **2,2×** |
| `space.read k5` (из кэша, compact) | 1,623 с (50,0 MiB JSON) | **0,424 с** (25,0 MiB JSON) | **3,8×** |
| `space.read k5` (из кэша, full) | 1,623 с (50,0 MiB JSON) | **0,665 с** (50,0 MiB JSON) | **2,4×** |

### 2. Релизный ARM64 APK `app.zedone.local` поверх существующих данных (1,53 ГБ, два `k5`) через Device (`agent-device.cmd`)

Установлен подписанный debug-ключом локальный release APK (`bun scripts/build-ui-android.mjs aarch64 --release` + `zipalign` + `apksigner` + `adb install -r`) поверх `app.zedone.local` без очистки данных. Установка `app.zedone.nightly` не затрагивалась.

| Сценарий (`agent-device.cmd`) | До (`f3c6b2a`) | После (`fix/gap-066-startup`) |
| --- | ---: | ---: |
| Run 1: холодный запуск → меню (включает разовую миграцию `v2 -> v3`) | 29,675 с | **10,241 с** (`open` 3,075 с) |
| Run 1: нажатие `P09 k5 1` → готовая доска (5 000 карточек) | 15,243 с | **6,942 с** |
| Run 2: холодный запуск → меню (`v3`) | 29,675 с | **3,164 с** (`open` 2,445 с) |
| Run 3: холодный запуск → меню (`v3`) | 29,675 с | **2,928 с** (`open` 2,227 с) |
| Run 4: холодный запуск → меню (`v3`) | 29,675 с | **3,010 с** (`open` 2,337 с) |
| Run 5: холодный запуск → меню + доска `P09 k5 1` (сквозной) | ~44,918 с | **2,902 с** меню + **6,494 с** доска = **9,973 с** |
| Run 6: холодный запуск → меню (`v3`) | 29,675 с | **3,094 с** |
| Открытие карточки `Карточка 00000 P09 k5 · 10` с полным текстом | — | **2,602 с** (текст и кириллица подтверждены снимком) |

- При Run 5 рендерер WebView (`com.google.android.webview:sandboxed_process0`) был запущен сразу после старта, без 159,6-секундного разрыва; `dumpsys meminfo app.zedone.local` после открытия доски `k5`: `Native Heap` 231,8 МБ, `TOTAL PSS` 405,5 МБ (`Swap PSS` 0,7 МБ).
- Временный каталог `/data/local/tmp/zedone-gap066/` на Galaxy A32 и локальный `docs/reports/gap066/` удалены после замеров.

## Автоматизированные проверки на Windows

- `cargo +1.99.1 fmt --all -- --check`: **PASS**
- `cargo +1.99.1 clippy --workspace --all-targets --locked --offline -- -D warnings`: **PASS** (0 предупреждений)
- `cargo +1.99.1 test --workspace --locked --offline`: **PASS** (674 теста: 490 `zedone-storage`, 34 `zedone-core`, 8 `contract`, 36 `zedone-adapters`, 93 `commands`, 6 `installation_setup`, 3 `installation_cleanup`, 4 `maintenance`; добавлены 7 новых регрессий по всем пяти частям изменений, включая standalone `cargo test -p zedone-storage`)
- `bun run check:comments`: **PASS** (0 комментариев в исходниках)
- `bun scripts/check-product.mjs --host-tests`: **PASS** (OpenAPI/TypeScript/Ajv совпадают с Rust, 11 отрицательных типовых проверок, `search_thousand_card_probe` 146 мс)
- `bun scripts/check-product.mjs --host-build` (2м 56с): **PASS** (`--release --all-features`, отклонение комментариев и `unsafe_code` по всем 12 целям workspace)
- `UI_NODE_VERSION=26.8.1 bun run ui:check --main` (7м 30с): **PASS** (`check-indexeddb-intentions`, 4 набора `bun test`, `vue-tsc`, `ui:build`, `ui/src-tauri` `fmt`/`clippy`/`test`, `check-desktop-lifecycle`, `check-ui-browser --main` desktop/touch, `check-ui-large-import` 18,9 МБ с корзиной/возвратом, `check-ui-maintenance`, `check-ui-installation-cleanup`)
- `UI_NODE_VERSION=26.8.1 bun run ui:check --conflicts` (1м 41с): **PASS** (все сценарии конфликтов/позиций/удаления контейнеров и `check-ui-pairing`)
- `bun test ./tests/ci-routing.test.mjs ./tests/release-source.test.mjs ./tests/delivery-artifacts.test.mjs ./tests/package-notices.test.mjs`: **PASS** (23 теста)

## Ограничения

- Проверка на Galaxy A32 выполнена на локально подписанном release APK `app.zedone.local` (1,53 ГБ) и нативном 565 MiB стенде. Подписанный Nightly-кандидат (`app.zedone.nightly`, 3,33 ГБ), полный CI и итоговая приёмка `GAP-066`/P09.01 остаются следующим шагом после интеграции ветки.
- Автоматический запуск `ui:check --main` выполнялся с системным Node 26.8.1 (`UI_NODE_VERSION=26.8.1`) при эталоне репозитория Node 24.22.1.
