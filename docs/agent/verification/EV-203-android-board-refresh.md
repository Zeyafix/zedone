# EV-203: BUG-027 — открытие доски 1 000 карточек на Android в пределах 10 000 мс (#171)

## Рабочая карточка

```yaml
step: FIX.28
issue: "#171"
base_revision: 957653f99aab935673a2aa2b957f96318c0aedd4
branch: fix/bug-027-android-board-refresh
goal: "Обеспечить надёжное открытие и обновление пространства k1 (1 000 карточек) в Android UI после холодного перезапуска в пределах неизменного таймаута 10 000 мс (0 ошибок «Не удалось связаться с ядром» / unavailable)."
requirements: [T12, A36, A61]
dependencies_evidence: ["EV-193", "EV-201", "EV-202", "ADR-0039", "ADR-0098"]
scope:
  - "Потоковая передача крупных ответов zedone_command через Tauri Channel (Result<tauri::ipc::Response, ()>) на Android и совместимость ipcTransport"
  - "Устранение тройного перезапуска probe() в App.vue и повторного space.list при старте через разовую передачу снимка checkConnection() в SpacesView.vue"
  - "Одноатомарное обновление выбранной доски через space.read с канонической сортировкой contents в zedone-core (единый источник истины) и мемоизацией cardsByColumn в BoardView.vue"
  - "Устранение повторного PRAGMA quick_check / холостой write-транзакции при немагрирующем холодном старте в storage::startup и лишней пересборки снимков / двойного кодирования архива в daily_backup"
  - "Сохранение неизменного таймаута 10 000 мс в ui/src/App.vue, ui/src/workspace-api.ts и client/commands.ts"
checks:
  - "bun run check:comments"
  - "bun test tests/package-notices.test.mjs"
  - "bun scripts/check-product.mjs --host-tests"
  - "bun scripts/check-product.mjs --host-build"
  - "bun run ui:check"
  - "bun scripts/check-product.mjs --android-arm64"
  - "bun scripts/check-product.mjs --android-native"
  - "cargo +1.99.1 test -p zedone-storage --release --locked --offline bug_027_k1_post_restart_board_refresh_within_10s -- --ignored --nocapture"
  - "Релизный aarch64 APK на физическом Android 13 смартфоне: подготовка k1, холодные перезапуски, открытие доски 1 000 карточек, мутация в UI и замер памяти"
reverse_and_failure: "Таймаут 10 000 мс, валидация ответов Ajv и проверки целостности БД (preflight_with + PRAGMA integrity_check) не ослаблены. Все мутации в UI и API обратимы (создание/корзина/восстановление). При отсутствии contents в SpaceSnapshot UI сохраняет резервный путь column.list/card.list/tag.list."
result: "passed (Windows host, Android 13 x86_64 emulator, physical Android 13 aarch64 smartphone release APK)"
evidence: [EV-193, EV-201, EV-202, ADR-0039, ADR-0098]
```

## Причины дефекта на базовой ревизии `957653f`

На базовой ревизии `957653f` открытие пространства `k1` (1 000 карточек × ~4 КиБ, ~10,5 МБ JSON на `space.read`) после холодного перезапуска на Android стабильно упиралось в 10-секундный таймаут по сумме шести причин:

1. Хранилище (исправлено в `#172` / `EV-202` и `#173` / `EV-201`): без `DocumentCache`, `SpaceIndex` и отказа от записи read-only команд в `command_results` один холодный пакет 5 чтений `SpacesView` занимал ~`30,57 с` на физическом Android `aarch64` устройстве.
2. `ui/src-tauri/src/lib.rs::zedone_command` (и `crates/adapters/src/ipc.rs::zedone_command`) возвращал `Result<String, ()>`. Из-за этого Tauri 2.12.5 повторно сериализовал JSON-строку в экранированный строковый литерал (~13 МБ, начинающийся с `"` вместо `{`), обходил быстрый потоковый путь `Channel` (`http://ipc.localhost/__TAURI_CHANNEL__`) и отправлял все 13 МБ через JNI `NewStringUTF` и `WebView.evaluateJavascript(...)` в главный UI-поток Android, вызывая всплески Java-кучи, `mem-pressure-event` и `~110 МБ` Swap PSS.
3. При холодном старте `InstallationCleanup` и `MaintenancePanel` отправляли `@mode(true)` пока начальный `App.vue::probe()` находился в состоянии `"checking"`, из-за чего `maintenanceMode(true)` дважды прерывал и перезапускал `probe()`, запуская 3 конкурентных 10,5 МБ запроса `space.list` плюс 4-й в `SpacesView.vue::refresh()`.
4. `SpacesView.vue::refresh()` при открытии доски дополнительно запрашивал `space.list`, `column.list`, `card.list` и `tag.list`, передавая `31,5 МБ` JSON на `k1` (`73,5 МБ` на `k5-multi`) вместо `10,5 МБ` одного атомарного `space.read`.
5. `crates/storage/src/startup.rs` при немагрирующем холодном старте выполнял дублирующий `PRAGMA quick_check` и холостую `BEGIN IMMEDIATE` write-транзакцию сверх read-only `preflight_with` и `PRAGMA integrity_check` в `target()`.
6. `crates/storage/src/daily_backup.rs` собирал полный `SpaceSnapshot` с `contents` только для проверки поддерживаемости пространства, а `daily_backup/files.rs` кодировал архив дважды.

## Реализованные изменения

- `ui/src-tauri/src/lib.rs`, `crates/adapters/src/ipc.rs`, `client/commands.ts`, `tests/commands.test.ts`, `scripts/check-ui-*.mjs`: `zedone_command` на Android возвращает `Result<tauri::ipc::Response, ()>` с сырым JSON-объектом (`InvokeResponseBody::Json`), задействуя штатный потоковый `Channel` Tauri 2 (`http://ipc.localhost`, нативный `response.json()` в Chromium без двойного экранирования и без `evaluateJavascript` на UI-потоке); `ipcTransport` и UI-скрипты обратно совместимо принимают как распарсенный объект, так и JSON-строку.
- `ui/src/App.vue`, `ui/src/connection.ts`, `ui/src/SpacesView.vue`: `maintenanceMode(true)` не перезапускает уже выполняющийся `probe()` (`connection.value !== "checking"`); `checkConnection()` запрашивает `space.list({ include_trashed: true })` и разово передаёт свежий список пространств в `SpacesView` через `seedSpaces`, убирая дублирующий запрос на старте; при открытии выбранного пространства `SpacesView.refresh()` использует один атомарный `space.read` при наличии `board.contents` (с сохранением резервного пути `column.list`/`card.list`/`tag.list` при `contents == null`).
- `crates/core/src/{columns,cards,tags,spaces}.rs`: каноническая сортировка `columns`, `cards`, `tags` и вложенных `column.contents` вынесена в общие функции `zedone-core` и применяется в `spaces::read` и `spaces::list` (единый источник истины для UI и агентов).
- `ui/src/BoardView.vue`: группировка `cardsByColumn` мемоизирована через `computed` `Map<string, Card[]>`.
- `crates/storage/src/startup.rs`: при немагрирующем холодном открытии убраны дублирующий `PRAGMA quick_check` и холостая write-транзакция при сохранении `preflight_with`, предмиграционной `validate` и `PRAGMA integrity_check` в `target()`.
- `crates/storage/src/{spaces,daily_backup,daily_backup/files,snapshot/export}.rs`: добавлена легковесная проверка `has_supported_contents` для `daily_tick` и однократное кодирование архива `capture_export_encoded`.
- `ui/src-tauri/Cargo.lock`, `packaging/legal/components.json`: синхронизирована прямая зависимость `flate2` в `zedone-storage` (0 новых сторонних крейтов, 521 компонент, инвентарь уведомлений актуален).

## Воспроизводимые результаты (релизные сборки, объединённый срез `#173 + #172 + #171`)

### Нативные `--release` прогоны на 3 средах

| Метрика (`--release`) | Windows host | Android 13 `x86_64` эмулятор | Физический Android 13 `aarch64` (SM-A325F) |
|---|---:|---:|---:|
| `#173` (`DEC-009`) размер SQLite `k1` | `30,7 МиБ` (`0,141×`) | `30,7 МиБ` (`0,141×`) | `30,7 МиБ` (`0,141×`) |
| `#171` (`BUG-027`) холодное открытие SQLite | `51,3–52,3 мс` | `15,6–17,9 мс` | `90,7–120,4 мс` |
| `#171` (`BUG-027`) холодный `space.read` (`k1`) | `267,4 мс` | `341,5 мс` | `1 358,0 мс` |
| `#171` (`BUG-027`) холодный 5-read batch (`k1`, бюджет `10 000 мс`) | `416,0 мс` | `574,3 мс` | `2 133,5 мс` (было `30 570 мс`) |
| `#171` (`BUG-027`) тёплый 5-read batch (`k1`) | `197,5 мс` | `275,4 мс` | `1 003,8 мс` |
| `#172` (`BUG-028`) сквозной `k1` (бюджет `600 с`) | `8,43 с` | `8,04 с` | `26,13 с` (`подготовка 21,47 с`, `проверка 4,56 с`) |
| `#172` (`BUG-028`) сквозной `k5-single` (бюджет `600 с`) | `25,31 с` | `21,81 с` | `75,82 с` (`card.create #5000 = 5,8 мс`) |
| `#172` (`BUG-028`) сквозной `k5-multi` (бюджет `600 с`) | `20,13 с` | `20,41 с` | `69,55 с` |

### Живой релизный `aarch64` APK (`app.zedone.local`) на физическом Android 13 смартфоне (SM-A325F)

- **Полная подготовка и проверка `k1` по HTTPS/TLS через устройство**: подготовка `91,1 с` (линейно: `22,3 с / 45,0 с / 68,1 с / 91,1 с` на каждые 250 карточек), проверка `23,0 с`, итого **`114,1 с` << `600 с`**; живой HTTPS 5-read batch **`1,87 с`**; `card.create` `37,8 → 24,3 → 23,9 мс`.
- **Холодные перезапуски приложения с 1 000 карточками (`k1`)**: `5 из 5` подряд холодных перезапусков вышли в готовый список пространств (`Доступ подтверждён`, отображается `P09 k1 1`) за **`4,27–4,47 с`** (из них `~1,9–2,0 с` запуск Android Activity, `~2,35 с` WebView + `checkConnection()`), **0 ошибок** «Не удалось связаться с ядром» и **0 таймаутов** при неизменном лимите `10 000 мс`.
- **Открытие доски 1 000 карточек и интерактивная работа в UI**: доска `P09 k1 1` с 4 колонками и 1 000 карточек открылась чисто без баннеров ошибок (подтверждено снимками экрана), отобразила карточки (`Карточка 00000 P09 k1 · 10` и др.), создание колонки в UI на открытой доске 1 000 карточек и обновление списка прошли без ошибок.
- **Память с открытой доской 1 000 карточек**: процесс приложения `app.zedone.local` — `TOTAL PSS 216 МБ` (`Java Heap 23,6 МБ`, `Native Heap 55,3 МБ`, **`TOTAL SWAP PSS 0,67 МБ`** против `109,6 МБ` до перевода `zedone_command` на `tauri::ipc::Response`), процесс рендерера Android WebView — `RSS 372,6 МБ`; суммарно `~685 МБ` (существенно ниже лимита `2 ГБ`).

## Проверочные прогоны

- `cargo +1.99.1 fmt --all -- --check`: **passed**.
- `bun run check:comments`: **passed** (592 файла).
- `bun test tests/package-notices.test.mjs`: **passed** (3/3).
- `bun scripts/check-product.mjs --host-tests`: **passed** (включая `29/29` клиентских тестов `tests/commands.test.ts`, `clippy -D warnings`, все тесты Rust и проверку контрактов OpenAPI/TypeScript/Ajv).
- `bun scripts/check-product.mjs --host-build`: **passed** (release-сборка и проверки запрета `unsafe`).
- `bun run ui:check`: **passed** (11m31s: `vue-tsc`, `vite build`, `src-tauri`, `check-desktop-lifecycle`, все Playwright-сценарии `--main`, `large-import`, `maintenance`, `cleanup`, `--conflicts`, `pairing`).
- `bun scripts/check-product.mjs --android-arm64`: **passed** (release-сборка `aarch64-linux-android` и проверки `unsafe`/комментариев).
- `bun scripts/check-product.mjs --android-native`: **passed** (`467/467` тестов `zedone_storage`, все тесты `zedone_core` и `zedone_adapters`, поиск по 1 000 карточек `1 562 мс`, TLS 1.3 и pairing пробы, сверка контрактов).
