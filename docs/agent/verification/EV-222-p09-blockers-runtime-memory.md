# EV-222 — Устранение блокеров BUG-038/039/040 и снижение времени и ОЗУ на полном k5

```yaml
steps: [FIX.40, FIX.41, FIX.42]
date: 2026-12-10
branch: fix/bug-038-browser-memory
base: 715c5b7
status: verified_local_windows_emulator_and_galaxy_a32
bugs: [BUG-038, BUG-039, BUG-040]
gaps: [GAP-065]
criteria: [T12, A25, A36, A61]
```

## Причины блокеров и внесённые исправления

### BUG-040 / GAP-065 / FIX.40 — блокировки и медленные операции ядра
- **Причина:** `daily_backup::daily_tick` на каждом срабатывании загружал `load_large_space_summary` (полный граф Automerge) до проверки `revision()` / `policy.begin()`, блокируя единственный поток `zedone-storage` на 5–38 с и 370+ МБ даже для неизменённых пространств; реальные ежедневные копии также выполнялись синхронно на потоке хранилища с двойной загрузкой Automerge. Кроме того, `card.move`/`card.restore`/`column.move` строили все 5 000 `CardSnapshot`, `space.trash`/`restore` и `column.trash`/`restore` делали по одной Automerge-транзакции на карточку, `card.search` прогонял ICU `NFD→casefold→NFC` с переаллокацией на каждой из ~190 000 строк и отдавал полный `SpaceSnapshot` (52.4 МБ) в ответе/receipt, а `space.list` пересчитывал SHA-256 по всем 101 МБ байтов изменений.
- **Исправление:**
  - `daily_tick` проверяет `revision()` и `policy.begin()` в коротком `self.read()` до загрузки графа; при реальной копии захват (`PreparedExport`) и проверка выполняются в `tokio::task::spawn_blocking` по отдельному read-only WAL-соединению SQLite, не блокируя `zedone-storage`. Добавлена регрессия `daily_tick_skips_unchanged_previous_day_space_without_loading_its_document`.
  - В `OrderStore` добавлены индексные выборки рангов без сборки всех `CardSnapshot`; в `CardStore` добавлен пакетный `apply_lifecycles` (одна Automerge-транзакция и один SQL-запрос `card_editing`); `card.search` использует `space_summary` + `ColumnSummary` + сканирование сырых полей с быстрым без-аллокационным Unicode-путём (`contains_comparison_key`, эквивалентность `NFD→casefold→NFC` доказана тестом); `document_fingerprint` для `space.list` хеширует `(hash, length(bytes))`.

### BUG-039 / FIX.42 — время и ОЗУ `space.recovery.restore` и архивных операций
- **Причина:** в `recovery/graph.rs` внутри цикла по 5 000 карточкам перестраивался `SpaceIndex::from_graph`, `assign()` безусловно клонировал полный 250 МБ граф, `history` переписывалась 15 000 отдельными коммитами (удваивая архив сверх лимита 128 МБ на откате), `replay.rs` строил 404 МБ `canonical_json` и сжимал 202 МБ receipt, `adapters` удерживал 202 МБ HTTP-тело во время транзакции и повторно парсил его в `serde_json::Value`, а экспорт/чтение копий делали 101.9 млн мелких аллокаций `format!("{b:02x}")` и двойную сериализацию 204 МБ JSON.
- **Исправление:**
  - Планирование `space.recovery.restore` / `restore_missing` переведено на компактные графы (~20 МБ вместо ~250 МБ), пакетные `BatchOp`-коммиты, дифф `"history"` (совпадающие записи не переписываются, архив растёт на ~122–137 байт вместо +85 МБ), вынос `graph_index`/`current_tags` из цикла и обратное расширение только реальных дельта-изменений.
  - В `replay.rs` сохранён компактный ~140-байтовый отпечаток запроса (`[2, op, space, expected, sha256(archive)]` с обратной совместимостью `[1, ...]`), `Service::dispatch_json_owned` освобождает сырое тело до `timed_transact`.
  - Введены потоковые `HexReader` (`Read + Seek`), `HexWriter`, `TeeHexReader` (`read_verified_hex`), `export_to_writer` и zero-copy обёртка `ToJson::encode_archive` для `space.export`, `space.import`, `space.recovery.read_backup`, `space.backups.read`, `backups.catalog.read`.
  - Введён slim-кэш `DocumentCache` (>4 МБ без orphan changes): в памяти Automerge хранит пустые описания, актуальные описания карточек лежат в `SpaceIndex::live_descriptions`, `card.history` дочитывает только изменения конкретной карточки из SQLite; `RootOps` заменён на 256-битный аддитивный хеш, `vector_clocks` строятся лениво, а проход 1 чтения графа сканирует 512-байтовые префиксы заголовков.

### BUG-038 / FIX.41 — ОЗУ браузера/WebView и регрессия Android `checkTrash` из PR #185
- **Причина регрессии PR #185:** глобальный `content-visibility: auto; contain-intrinsic-block-size: auto 20em` на `.card-note` вызывал асинхронный сдвиг высоты 2-карточной колонки в `checkTrash` на Android WebView после `scrollIntoView`, из-за чего касание «В корзину» попадало по «Переместить колонку». Кроме того, на доске `k5` каждое открытие/закрытие карточки перерендеривало 4 500 карточек (18 000 слушателей + 18 000 кнопок `:disabled`), `reka-ui` выставлял `body { pointer-events: none }`, а `SpacesView` держал глубокие Vue-прокси и дублировал `column.contents`.
- **Исправление:**
  - `content-visibility: auto` ограничен классом `.large-cards .card-note` (>25 карточек, где `.movable-cards.large-cards` зафиксирована `contain: strict; height: min(55vh, 540px)` и `pointer-events: auto`) и `.large-hits > li` (>25 результатов поиска). Малые колонки не сдвигаются.
  - В `CardsList.vue` введены `<fieldset :disabled="blocked" :aria-busy="blocked || undefined">`, `v-memo`, делегированный `@click` (18 108 → 126 слушателей), `shallowRef`, условный `<TagNames v-if="card.tags.length">`; в `SpacesView.vue`/`BoardView.vue`/`SearchPanel.vue` — `shallowRef`, `markRaw`, мемоизация `placementConflictCards` и очистка дублированного `column.contents`.

## Замеры «до / после» на полном k5 (5 000 карточек / 15 000 версий / 101.9 МБ)

### Windows release (`zedone-desktop.exe`, локальный контроль)
| Метрика | До (Nightly 0.1.0.86 / fix41) | После | Изменение |
| --- | --- | --- | --- |
| Резидентное ОЗУ хоста (WS / Private) | 390.9 / 373.9 МБ | **94.6 / 77.7 МБ** | **4.1× / 4.8× меньше** |
| Пик ОЗУ хоста при всех 102 МБ операциях (export/restore/read_backup/undo/verifyBulk) | >1 500–2 052 МБ | **525.2 МБ** (restore: **513.5 МБ**) | **~3–4× меньше** |
| 30 циклов `read/move×2/complete×2/search` | 94 605.9 мс (спайки 5.3–7.3 с) | **4 333.8 мс** (спайки отсутствуют) | **21.8× быстрее** |
| `card.read` (медиана / max) | 42.8 / 62.6 мс | **2.06 / 6.17 мс** | **20.8× быстрее** |
| `card.move` (медиана / max) | 411.8 / 7 291.6 мс | **12.9 / 17.7 мс** | **31.9× быстрее** |
| `card.set_completed` (медиана) | 44.6 мс (max 5 338.4 мс) | **2.8 мс** | **15.9× быстрее** |
| `card.search` (медиана / ответ) | 1 633.0 мс / 52.4 МБ | **86.5 мс / 3.5 КБ** | **18.9× быстрее** |
| `card.history` (11 версий) | 300+ мс | **3.4 мс** | **>80× быстрее** |
| Холодный / тёплый `space.read` | ~13 000 / 1 200+ мс | **2 542 / 392 мс** | **~5× / 3× быстрее** |
| `space.export` (101.9 МБ) | 8 789 мс / 703.9 МБ | **3 755 мс / 298.9 МБ** | **2.3× быстрее и меньше ОЗУ** |
| `space.recovery.read_backup` (101.9 МБ) | 5 454 мс / 485.6 МБ | **904 мс / 301.0 МБ** | **6.0× быстрее** |
| `space.recovery.restore` + undo (101.9 МБ) | >20 мин (таймаут 60 с) | **12.22 с / 13.44 с** (+122 Б) | **>100× быстрее** |
| Chrome (спокойная доска / пик WS / `Nodes` / 30 открытий CPU) | 4 622 МБ (0.1.0.86) / 1 635 МБ (PR #185) / 68 156 узлов / 20.79 с CPU | **758.2 МБ пик WS / 3 892 узлов / 1.84 с CPU** (v1 `far`: 1 474.7 МБ / 7.67 с) | **6.1× ниже пик (0.1.0.86), 17.5× меньше DOM, 11.3× меньше CPU** |
| Opera `far` (спокойная доска / пик WS) | 1 900.1 МБ (PR #185) | **1 019.6 МБ / 1 749.4 МБ** | **0 превышений (713/713 полных)** |

### Android 13 x86_64 Device-эмулятор (`zedone_api33_aosp_x86_64`, локальный release APK, `smaps_rollup`)
| Метрика | До (EV-221, Nightly 0.1.0.86) | После (локальный release APK) | Изменение |
| --- | --- | --- | --- |
| Пик resident PSS (TLS `k5`: import + 30 циклов + trash/restore + export/restore/undo + verifyBulk) | 2 666.5 МБ (превышен лимит 2 000 МБ) | **726.4 МБ** (app 686.5 + renderer 69.9; 154/154 полных) | **3.67× меньше** |
| Пик resident PSS с открытой 5 000-карточной доской в Android WebView + одновременный 102 МБ `space.recovery.restore` и undo | 2 666.5 МБ (app 2 052.2 + renderer 517.7 + swap 565.0) | **983.5 МБ** (app 839.9 + renderer 242.9; 164/164 полных) | **2.71× меньше (>1 ГБ запаса)** |
| `space.recovery.restore` / undo (102.3 МБ, TLS) | таймаут 60 009 мс (>20 мин, undo не достигнут) | **14.86 с / 14.47 с** (с открытой доской: **16.37 с / 15.92 с**) | **>80× быстрее** |
| `space.import` / `space.export` (102 МБ, TLS) | 19.99 с / 15.92 с | **9.64 с / 5.22 с** | **2.1× / 3.0× быстрее** |
| 30 циклов `read/move×2/complete×2/search` | таймауты / сотни секунд | **6.08 с** (`move` 19.3 мс, `search` 96.7 мс) | **без спайков** |
| Открытие полной доски `k5` (4 500 активных карточек) в WebView | — | **7.69 с** (подтверждено `device_screenshot`) | — |

### Физический Samsung Galaxy A32 (`SM-A325F`, `RF8R41PH53X`, Android 13, `arm64-v8a`, локальный release APK `app.zedone.local`, `dumpsys meminfo`: `TOTAL PSS - TOTAL SWAP PSS`)

На первом локальном `arm64`-прогоне (`a4dd83f`) на реальном телефоне выявились два узких места, не заметных на десктопном x86_64-эмуляторе:
1. 101.7 МБ `space.recovery.restore` / `undo` укладывались в 60 с на границе (**58.76 с / 58.49 с**) из-за 3 сборок Automerge-графа, `decoded.clone()`, `parse_change` × 15 000 при экспорте и двойной `verify_reference`.
2. При первом открытии карточки на доске с 4 500 карточками и 200-строчными `.card-excerpt` в DOM WebView-рендерер заморозился на **50.2 с** и вырос с 99.3 до **1 087.0 МиБ** (`Unknown`/PartitionAlloc), после чего Android LMK закрыл процесс.

После доработок v2 (общий причинный префикс `common` + `memcmp` + prevalidated streaming export + `verify_raw_change_hash`/`verify_header_and_digest`, оконный рендер `CardsList.vue` `> 60` карточек и буквальное превью `.card-excerpt` до 6 строк / 360 символов) повторный прогон на том же Galaxy A32 (`app.zedone.local`, APK SHA-256 `f2d6381dbc3a77b5a7f3b54a7d6d54f8959d6c2d892c31c0cc2e1cb285367e80`, `app.zedone.nightly` не изменялся) показал:

| Метрика на физическом Galaxy A32 (`k5`, 5 000 карточек / 15 000 версий) | До (Nightly 0.1.0.86, EV-215/218/219/221) | v1 (`a4dd83f`) | После (v2, локальный release `arm64`) | Изменение |
| --- | --- | --- | --- | --- |
| 30 повторных открытий карточки (`device-repeated-opens`, вкл. `agent-device`) | медиана **26 578 мс**, p95 28 634, max **43 009 мс** | Open #1 **50 233 мс**, LMK crash на Open #2 | **min 2 424 / медиана 2 633 / p95 2 774 / max 2 803 мс** (30/30) | **10.1× / 15.3× быстрее** |
| Пик WebView renderer PSS во время 30 открытий | **1 205.7 МБ** (EV-218) | **1 087.0 МиБ** | **142.69 МиБ (149.6 МБ)** | **8.1× меньше** |
| Пик общего resident PSS во время 30 открытий | **1 470.5–1 949.1 МБ** | **1 200.5 МиБ** + 512 МиБ swap | **423.23 МиБ (443.8 МБ)** (158/158 полных, 0 > 2 ГБ, swap 23.5 МиБ) | **4.4× меньше** |
| 30 циклов `read/move×2/complete×2/search` (TLS, с открытой доской) | таймаут 60 с на цикле 1 (`set_completed`) и цикле 12 (`move`) | **28.70 с** (без доски) | **39.28 с** с открытой доской (`read` 17.2 мс, `move` 70.2 мс, `search` 573 мс) | **без спайков и таймаутов** |
| `space.trash` / `space.restore` | **49.06 с / 25.24 с** (EV-215) | **6.16 с / 5.94 с** | **6.44 с / 6.05 с** (с открытой доской) | **7.6× / 4.2× быстрее** |
| `space.export` (102.1 МБ, TLS) | — | **21.10 с** | **12.94 с** (с открытой доской) | **1.63× быстрее** |
| `space.recovery.restore` / safety `undo` (102.1 МБ, TLS, с открытой доской) | таймаут 60 с, >20 мин (EV-221) | **58.76 с / 58.49 с** (без доски) | **39.50 с / 35.24 с** (+140 Б, запас 20.5–24.8 с до 60 с) | **>30× быстрее** |
| Пик resident PSS при **открытой** доске `k5` + одновременный 102.1 МБ `restore` и `undo` | 2 666.5 МБ (эмулятор EV-221) / 1 949.1 МБ без restore (EV-218) | **988.6 МиБ** (без доски) | **1 300.0 МиБ (1 363.2 МБ)** (165/165 полных, 0 > 2 ГБ, renderer 132.4 МиБ) | **>636 МБ ниже бюджета 2 000 МБ** |
| Полная сверка `verifyBulk` (5 000 карточек / 15 000 версий) | — | 16.4 / 17.1 с | **15.64 / 16.82 с**, 5 000 / 15 000 сверены | — |

После прогона на Galaxy A32 временный доступ отозван с проверкой `access_denied`, приём подключений выключен через Device UI (`listener: disabled`), USB forward удалён, `app.zedone.nightly` не затронут.

## Проверки
- `cargo fmt --all -- --check`, `cargo fmt --manifest-path ui/src-tauri/Cargo.toml -- --check` — пройдено.
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy --manifest-path ui/src-tauri/Cargo.toml --all-targets -- -D warnings` — пройдено.
- `cargo test --workspace` (все тесты, включая `recovery`, `snapshot`, `daily_backup`, `backup_catalog`, `cache_tests`, `text`, `archive_encode_tests`) и `cargo test --manifest-path ui/src-tauri/Cargo.toml` — пройдено.
- `bun test tests/commands.test.ts` (140 pass), `bun run check:comments` (594 файла), `bun scripts/check-product.mjs --check-types` (OpenAPI, TypeScript-схема и 11 негативных проверок типов), изолированная проба `search_thousand_card_probe_uses_authoritative_graph_without_an_index` (1 000/1 000 совпадений, 580 мс), `vue-tsc --noEmit`, `bun run ui:build` — пройдено.
- `bun scripts/check-ui-browser.mjs --main` и `--conflicts` — пройдено (включая реальный drag-and-drop).
- Windows Chrome `k5` v3 с новым оконным UI (`ui/src-tauri/target/release/zedone-desktop.exe`): 579 выборок, пик working set **758.2 МБ** (`3 892` DOM-узла, `1.84 с` CPU на 30 открытий/закрытий).
- Android Device (`zedone_api33_aosp_x86_64`, debug APK и release APK): все UI-сценарии включая `checkTrash` и `k5` по TLS / WebView пройдены.
- Физический Samsung Galaxy A32 (`RF8R41PH53X`, локальный release `arm64` APK `app.zedone.local`): 30 открытий карточки `k5` + полный цикл TLS `k5` с `space.recovery.restore`/undo при открытой 5 000-карточной доске — все пройдены, 0 превышений бюджета 2 000 МБ, 0 неполных выборок.
- **Исправление падений CI PR #185 (`dde023f` → 2026-12-11):**
  - В `linux-checks (shell)` и `windows-checks (shell)` падал `checkBoardMoves` (`scripts/check-ui-moves.mjs:103`), так как `vue-draggable-plus` возвращает DOM-узел `event.item` в исходный список до события `end`, из-за чего `event.item.nextElementSibling` указывал на старого соседа из исходной колонки; кроме того, `padding-top`/`padding-bottom` на `ul.large-cards` при `box-sizing: border-box` растягивал `clientHeight` контейнера вместо удержания `min(55vh, 540px)`. В `CardsList.vue`/`BoardView.vue`/`style.css` расчёт `before` переведён на `data-window-start` + `event.newDraggableIndex` (с учётом сдвига при перетаскивании внутри окна), компенсация высоты перенесена на CSS-переменные `--window-top`/`--window-bottom` псевдоэлементов `::before`/`::after`, а в `scripts/check-ui-moves.mjs` добавлена регрессия оконного drag-and-drop (64 карточки, прокрутка до `windowStart >= 8`, перенос внутри окна, из соседней колонки в окно и обратно).
  - В `android (pairing-placements)` параллельные `build.rs` Cargo (`zedone-core` и `zedone-shell`) одновременно запускали `pwsh`, повреждая общий `~/.cache/powershell/StartupProfileData-NonInteractive` (`System.IO.FileLoadException` на `System.Collections.Specialized`). В `scripts/source-comments.mjs` каждый вызов `pwsh` изолирован по `XDG_CACHE_HOME`/`XDG_CONFIG_HOME`/`XDG_DATA_HOME` во временном каталоге проверки.
  - Повторные локальные проверки после правок: `bun run check:comments` (594 файла), `bun test ./tests/source-comments.test.mjs` (30 pass), проба отказа и восстановления `cargo +1.99.1 check -p zedone-core --locked --offline` на временном комментарии `.ps1` (`exit 101` → `exit 0`), полный `bun run ui:check --main` (с `UI_NODE_VERSION=26.8.1`, 7m49s, exit 0 — включая `vue-tsc`, `ui:build`, Cargo `fmt`/`clippy`/`test`, `check-desktop-lifecycle`, `check-ui-browser --main` с новой оконной регрессией drag-and-drop, `check-ui-large-import`, `check-ui-maintenance`, `check-ui-installation-cleanup`).

## Ограничения
- Прогоны выполнены на локальных release-сборках Windows, Android 13 x86_64 эмулятора и физического Galaxy A32 (`app.zedone.local`); после правок CI 2026-12-11 (оконный `::before`/`::after` и `data-window-start` в `CardsList.vue`/`BoardView.vue`/`style.css`, изоляция `pwsh` в `scripts/source-comments.mjs`) локальный полный `bun run ui:check --main` пройден, но повторный прогон полного CI GitHub Actions, новый подписанный Nightly-кандидат и контрольная приёмка подписанного комплекта на Windows и Galaxy A32 (`app.zedone.nightly`) остаются обязательным условием окончательного закрытия BUG-038/039/040 и приёмки P09.01/T12/A25/A36/A61.
