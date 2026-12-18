# Разработка продуктового Rust-ядра

Оптимизации производительности и памяти (FIX.40/FIX.42/FIX.46, [EV-222](../agent/verification/EV-222-p09-blockers-runtime-memory.md), [EV-230](../agent/verification/EV-230-gap-066-startup.md), [ADR-0101](../architecture/decisions/0101-fast-startup-admission-and-board-loading.md)):
- Стартовый допуск текущей схемы без миграции и `commit_witness` выполняется через `Registry::admit_current` (заголовок/границы файла, точный DDL, `access_clock`, `PRAGMA quick_check`/`foreign_key_check` на малых управляющих таблицах, O(число пространств/пар) skip-scan проверка внешних ключей и граничные пробы `changes`/`sync_incoming`/`command_results`); миграции и `commit_witness` сохраняют полный `PRAGMA integrity_check` + `PRAGMA foreign_key_check`.
- Поток `zedone-storage` обслуживает приоритетную очередь (`foreground` > `background`), `daily_backup::revision()` перенесён в `spawn_blocking` на read-only WAL, а автоматические циклы копий и обмена уступают 2 с при старте.
- Крупные пространства (>4 МиБ без orphan changes) кэшируются в slim-режиме `DocumentCache` и загружаются за один последовательный проход `changes` с параллельным декодированием и предвычислением `precompute_op_entries` до обнуления `"description"`, двухфазной индексацией `SpaceIndex` без `decoded.clone()`, конвейерным `Automerge::apply_changes` и однопроходными `map_range`-снимками карточек/тегов. При записи `edit`/`apply_changes` транслируют зависимости и возвращают подлинные байты Automerge; `ReadContext::document()` при прямом вызове материализует полный граф.
- `SpaceIndex` использует аддитивный 256-битный дайджест `RootOps` и ленивые `vector_clocks`; `space.list` использует коммутативный `summary_cache` `v3` только по `SELECT hash FROM changes` с предзаполнением при крупных импортах, инкрементальным обновлением в `flush_document` и переводом `v2 -> v3` на месте. `space.read` поддерживает необязательный `include_column_contents` (по умолчанию `true`) для исключения дублирования карточек в `columns[*].contents` при сохранении точных `version`/`state`/`empty`.
- `OrderStore` читает ранги колонок/карточек по индексу без сборки всех `CardSnapshot`; `CardStore::apply_lifecycles` выполняет массовые `space`/`column` переходы одной Automerge-транзакцией; `card.search` использует `space_summary`, `ColumnSummary` и быстрый без-аллокационный Unicode-матчер с доказанной эквивалентностью `NFD→casefold→NFC`.
- `space.recovery.restore`/`restore_missing` планируют изменения на компактных графах с общим причинным префиксом `common` (одно построение базового графа, сверка общих записей SQLite по `memcmp`, in-place компактизация без `decoded.clone()`, предварительная валидация текущего графа для страховочной копии), пакетными коммитами, быстрой проверкой неизменённой `"history"` (`history_maps_equal`) и компактным отпечатком запроса в `command_results` (`[2, op, space, expected, sha256(archive)]` с обратной совместимостью `[1, ...]`). `Service::dispatch_json_owned` освобождает сырое тело до транзакции; `space.export` переиспользует кэшированный `(graph, index)` при отсутствии pending-правок; потоковые `HexReader`/`HexWriter`/`TeeHexReader`, `verify_raw_change_hash`, `verify_header_and_digest` и in-place обёртка `ToJson::encode_archive` исключают повторные проходы по 102 МБ и двойную проверку страховочной копии.

P07.03: общий `space.recovery.*` восстанавливает существующее пространство
новыми причинными операциями в прежнем графе, сохраняя ID объектов,
авторство, пары истории, права, peers и receipts. Версии возвращаемой истории
получают новые технические IDs. `inspect.version` включает все changes,
pending-редактирование, паузу и ссылку на страховочную копию. Restore/replay
проверяют свежие права и исходное условие; старое намерение не оживает.
Новый страховочный файл, граф, закрытие серии, постоянная пауза обоих
направлений, receipt и внутренний witness связываются одним BEGIN IMMEDIATE.
Cleanup удаляет только прежнюю committed-копию после проверки новой;
его отказ сохраняет pending. Папка по умолчанию рядом с базой не заменяется
fallback; выбор/перенос папки и каталог относятся к P07.05. UI использует
прежний File/SAF мост и очередь намерений. Обратное восстановление требует
нового явного подтверждения, возобновление обмена — отдельного действия.
Проверки входят в штатные `check-product.mjs --host-tests`/`--android` и
`check-ui.mjs --main`; парный sync-engine проверяет независимые правки.
Договор — [ADR-0078](../architecture/decisions/0078-existing-space-recovery.md),
[EV-152](../agent/verification/EV-152-existing-space-recovery.md),
[API агента](../agent/space-recovery.md).

Основа P07.03.1: `Storage::prepare_restore_backup` создаёт проверенный кандидат полного
снимка одного пространства в указанной существующей папке. Прежний полный
export capture и SQLite worker сохраняют pending-историю без изменения исходника.
Writer lock удерживается до повторного ограниченного чтения и проверки файла;
`verify` сверяет длину/SHA-256/метаданные с захваченными значениями, `discard`
удаляет только собственный каталог. Успешный drop сохраняет файл, ошибка чистит
незавершённый кандидат best effort. Папка задаётся доверенной инфраструктурой,
без fallback. Самостоятельный кандидат нельзя использовать как разрешение
восстановления: операция выше выполняет новый захват под той же блокировкой,
сохраняя старые копии до успеха.
Проверки: `cargo test -p zedone-storage restore_backup` и штатные
`bun scripts/check-product.mjs --host-tests`/`--android`; процессный crash probe
запускается родительским тестом и отдельно помечен ignored. Договор и границы —
[ADR-0077](../architecture/decisions/0077-pre-restore-backup-candidate.md),
[EV-151](../agent/verification/EV-151-pre-restore-backup-candidate.md).

P07.02.4: `ui/src/SpaceTransfer.vue` использует прежнюю очередь намерений
`shell` и общий CommandClient. Результат export хранится только в памяти
интерфейса до сохранения; потерянный ответ проверяется исходным намерением.
Windows File/Blob не дают серверу файловых путей. Android `files.rs` передаёт
MAX_ARCHIVE_BYTES из ядра в SnapshotFilesPlugin; выбранный SAF content URI
не покидает Kotlin. ACTION_OPEN_DOCUMENT читает до limit+1 вне UI-потока,
ACTION_CREATE_DOCUMENT создаёт новый документ без замены прежнего. Широкие
storage permissions и постоянные URI grants не нужны. При ошибке записи мост
пытается удалить только вновь созданный документ; гарантии атомарности
произвольного провайдера или power-loss нет. Основание —
[Android SAF](https://developer.android.com/training/data-storage/shared/documents-files).
UI fileLimit и предел импортного намерения берутся из archiveByteLimit,
генерируемого из границы pattern схемы ImportSpace; авторитетный бюджет 128 МиБ и
валидация содержимого остаются в Rust. Hex кодируется небольшими блоками,
декодируется без массива строк на каждый байт. Android File/SAF передаёт
bytes порциями до 64 КиБ с проверкой offset и закрытием потоков; полный
архив не сериализуется Kotlin/JSONObject. Договор — [ADR-0097](../architecture/decisions/0097-snapshot-file-streams.md).
Это не потоковая передача продуктовых команд:
полный архив, JSON, receipts и граф по-прежнему требуют памяти.
Большие read/write резервных копий через SAF используют ограниченные потоки
`open_read`/`stream_read`/`open_write`/`stream_write`/`close_stream` по 512 КиБ
в Base64 с единственным `fd.sync()` при закрытии записи, однопроходным нативным
подсчётом `(size, sha256)` через `measure` и закрытием дескрипторов при ошибке
или `onDestroy` (legacy `read_chunk`/`append` по 64 КиБ сохранены для
совместимости, причём `read_chunk` использует `FileChannel.position`). Тяжёлый
файловый перенос и очистка `backups.location.change`/`backups.location.cleanup`
вынесены за пределы однопоточного воркера `zedone-storage` (preflight +
`spawn_blocking` + короткий атомарный коммит SQLite с повторной проверкой
состава исходной папки и сериализацией фоновых захватов `daily_tick`), чтобы
переднеплановые команды не блокировались во время переноса. Общий лимит чтения
применяется в Rust, поэтому Java не отклоняет маленький файл лишь из-за
разрешённых 128 МиБ и не получает полный byte-array JSON. Проверки —
[EV-198](../agent/verification/EV-198-saf-backup-streams.md),
[EV-233](../agent/verification/EV-233-fix-47-saf-backup-transfer.md).
OpenAPI сохраняет bounded pattern архива. Генератор проверяет точную форму
этого pattern и выводит эквивалентный Ajv keyword только в рабочей копии схемы:
длина, чётность и поиск недопустимого hex. Регулярное выражение с повторением
пар давало ложный отказ Bun уже на 2 МиБ и переполнение стека V8 на больших
строках. Сгенерированная проверка не использует такое повторение; граница
и archiveByteLimit берутся из авторитетного Rust/OpenAPI.
FIX.22 переводит все UI pending namespaces в IndexedDB, сохраняя старые
ID/subject/operation/body из localStorage и ожидая commit до отправки.
BUG-023 воспроизводился в Chrome на8 МиБ; квота localStorage не расширялась.
Сбой переноса/записи не разрешает fallback без сохранённого намерения.
Миграция, общий Web Lock, reset_epoch и ограничения —
[UI-намерения](ui-intentions.md), [ADR-0096](../architecture/decisions/0096-indexeddb-intentions.md),
[EV-195](../agent/verification/EV-195-indexeddb-intentions.md).
При visibilitychange перепроверка доступа временно скрывает перенос через
v-show: компонент, выбранный файл, подготовленный архив и ожидающий SAF-вызов
сохраняются. Удаление компонента в этот момент теряет ответ выбора и busy-сигнал.

Проверки файлов: `bun test ./tests/snapshot-files.test.ts` и
`bun scripts/check-ui-space-transfer.mjs` (после сборки shell-fixture; отдельно
задавать UI_BROWSER_PATHS при необходимости). Сценарий включён в обычный
`bun scripts/check-ui.mjs --main`; проверяет desktop/touch, повреждение,
бюджет, lost-reply/reload/replay обеих команд, два импорта и обратные действия.
Локальный Android UI проверяется через Device, не через browser/CDP;
сборка APK — прежний `scripts/build-ui-android.mjs`. Приёмка и ограничения —
[EV-150](../agent/verification/EV-150-space-transfer-files.md).

P07.02.3: `core::snapshots::{ExportSpace, ImportSpace, SnapshotStore}` задаёт
общую авторизацию/replay. `storage::snapshot::commands` реализует порт в
WriteContext, используя общий `capture_export` на той же Connection и прежний
`import_snapshot`. Публикация графа, access_spaces и command_results атомарна.
Использовать через Service::dispatch/timed_transact; доверенные методы storage
не являются альтернативным внешним API. Экспорт сначала flush_document внутри той же транзакции, затем читает
SQL-журнал: при внутренней композиции не теряются pending-правки контекста.
Сам публичный экспорт не создаёт правок исходника или сессий.

Публичные бюджеты берутся из core::snapshots; request_limit задаёт общий
адаптерный предел JSON для Service/CLI/network: 256 МиБ + 64 КиБ для архивных
импортов/восстановления; такие же ответы у export/read_backup/daily/catalog read.
HTTP ограничивает чтение тела по конкретной операции, Service повторяет проверку
до JSON decode. Sync сохраняет 3 МиБ, обычные запросы 64 КиБ. Общий TS-клиент
сохраняет большие import-намерения перед отправкой, прежние ID/bytes и retry
не меняются. Архив — lowercase hex, не серверный путь. Лимиты и права —
[ADR-0076](../architecture/decisions/0076-authorized-space-transfer.md).

На TLS-сервере 15 секунд отводятся на соединение и получение полного тела
запроса. Затем все продуктовые команды получают до 60 секунд на выполнение
и отправку ответа. Rust-клиент и общий TypeScript-клиент используют тот же
бюджет ответа для любой команды; прямые чтения UI также берут его из
генерируемого контракта. Источник — `core::wire::COMMAND_RESPONSE_TIMEOUT_MS`,
экспортируемый через `x-command-response-timeout-ms` OpenAPI. Частичное тело
не продлевает срок соединения. Истечение ожидания не отменяет принятое
задание. Изменяющая команда повторяется с прежним ID и параметрами; чтение
повторно проверяет доступ и актуальное состояние. Договор и ограничения —
[ADR-0100](../architecture/decisions/0100-command-response-deadline.md).

Проверки `snapshot::commands::tests` входят в обычный workspace/native Android:
границы commit/unknown+replay, SQL-отказ прав/receipt с caught-error poisoning,
истечение во время захвата/публикации и экспортный бюджет. Адаптерные
`commands::snapshots` проверяют HTTP/IPC/local CLI, настоящий TLS/network,
архив больше 64 KiB, restart, два независимых импорта, корзину/возврат,
строгий JSON/mismatch, Read/смену ключа/сужение прав/отзыв. Клиентский тест
проверяет сохранение большого намерения, потерю ответа и runtime validation.
Результаты и ограничения — [EV-149](../agent/verification/EV-149-authorized-space-transfer.md).

`space.list` с `include_contents: false` хранит производные метаданные
пространств в SQLite (`summary_cache` v3). При чтении в той же транзакции
сверяется коммутативный отпечаток хешей `changes` без чтения `bytes`; крупные
импорты предзаполняют кэш, а `flush_document` обновляет существующие записи
инкрементально. Валидные записи `v2` прежних установок переводятся в `v3` на
месте без пересборки графа; на промахе метаданные строятся заново. Доступ и
фильтр корзины проверяются общим API. Клиент и TLS сохраняют срок ответа до
60 секунд. [EV-212](../agent/verification/EV-212-large-space-list.md),
[EV-230](../agent/verification/EV-230-gap-066-startup.md),
[ADR-0101](../architecture/decisions/0101-fast-startup-admission-and-board-loading.md).

P07.02.2 реализует доверенный `WriteContext::import_snapshot`: строгая схема
всех исторических операций, новые согласованные ID/actors, сохранение порядка
позиций/групп и пересчёт причинного графа до атомарной записи в обычной транзакции.
Тексты и исторические авторы не заменяются ID-подстановкой. `Schema::collect`
(а также `Schema::validate_change` для recovery) и `Schema::rewrite` отвечают за
проверку/сбор ссылок и неизменяемое параллельное преобразование; итоговый граф
проверяется через `validate_imported` поверх `Automerge::map_range` с откатом к
`SpaceIndex` при наличии retired-тегов. Новое поле модели нужно явно поддержать
в `snapshot/import/model.rs`, иначе архив безопасно отклоняется. Числа проверяются
по типу без допуска float/counter/timestamp через приведение `as_u64`.
Для крупных импортов (`execute_import_command` / `execute_import_predecoded`)
CPU-подготовка выполняется вне потока `zedone-storage` после read-only WAL
preflight (с повторной атомарной проверкой доступа, часов и replay при фиксации),
записи `changes` вставляются в порядке отсортированных хешей с временным снятием
и гарантированным восстановлением триггера `_zedone_dg_ci` и отложенным фоновым
`PRAGMA wal_checkpoint(PASSIVE)` (при сохранении `PRAGMA synchronous = FULL`), а
HTTP/TLS-транспорт для `space.import` потоково извлекает и декодирует поле
`"archive"` с вычислением SHA-256 hex без буферизации 210 МиБ в `serde_json`
(`adapters::http::import_stream`, `max_buf_size = 256 KiB`).
Шесть тестов `cards::tests::history::import` входят в штатные Windows/native
Android прогоны: два независимых импорта, полный граф/история/конфликты/aliases/
purge boundary, продолжение через прежние операции/перезапуск, отсутствие
доступа, семь классов недопустимого входа, бюджеты преобразования, реальные
SQL-отказы и границы commit/unknown outcome. Публичный replay добавлен в .3 ниже.
Договор — [ADR-0075](../architecture/decisions/0075-independent-space-import.md),
доказательства — [EV-148](../agent/verification/EV-148-independent-space-import.md).

P07.02.1 добавляет внутренний `Storage::export_snapshot` поверх контейнера v1:
согласованный продуктовый граф плюс последняя сохранённая pending-пара текста
в истории архивной копии, без изменений исходника и локальной сессии.
Четыре проверки `cards::tests::history::export` включены в обычные Windows/native
Android product tests; они проверяют продолжение сессии/restart, теги/корзину/
конфликты/orphans и отказы модели/бюджетов. В .3 тот же захват вызывается
в транзакции авторизации; файловый UI остаётся .4.
Доказательства и ограничения —
[EV-147](../agent/verification/EV-147-product-export-snapshot.md).

P06.09.1 проверяет конфликт удаления одиночной карточки через две продуктовые
SQLite-реплики. Тесты `cards::tests::deletion_conflicts` проверяют независимые
поля и решения, доставку, права и откат. Браузерный набор `--conflicts` открывает
тот же сценарий через общий HTTP и проверяет форму на desktop и touch.
Смешанная матрица выполняет оба порядка решений и проверяет совпадение
группы удаления после выбора места и назначения. Отдельная проверка
запрещает переместить участника группы удалённой колонки.
`bun scripts/check-pairing-app.mjs --card-deletion` проверяет оба решения
через изолированную пару Windows ↔ Android APK, обычное восстановление и
атомарный отказ очистки. Для Device UI используется тот же селектор с
`P06_EXCHANGE_UI=1` и подготовленным `AGENT_DEVICE_COMMAND`.
Причинная проекция и общий контракт описаны в
[ADR-0073](../architecture/decisions/0073-card-deletion-conflicts.md).

`bun scripts/check-pairing-app.mjs --card-restore` проверяет восстановление
карточки на Android в другую колонку после удаления исходной на Windows.
Повторные обмены и восстановление исходной колонки сохраняют одну карточку
в выбранной колонке. Нативный тест в `cards::tests::trash_groups` также
проверяет повторное открытие SQLite и отказ при устаревшей версии назначения.
[EV-136](../agent/verification/EV-136-card-restore-exchange.md).

`bun scripts/check-pairing-app.mjs --container-deletion` проверяет общий API
решений колонки, пространства и конфликта окончательной очистки вместе с
одиночным удалением и восстановлением. Нативные тесты в `trash_groups` и
`cleanup` покрывают обе ветви решения и независимые повторные доставки.
Общий браузерный набор `--conflicts` проверяет формы desktop/touch.
[EV-137](../agent/verification/EV-137-container-deletion-and-purge.md).

Полная проверка продукта (`bun scripts/check-product.mjs`, `--host-tests`
или native Android runtime) включает отдельный обязательный search probe
по 1000 карточкам с прежним <30s. Он ignored в обычном cargo test, чтобы
измерение не конкурировало с другими тестами процесса. Driver требует
ровно один успешный exact probe; изменение не сокращает workload или
проверки результата. Подробности — [проверки CI](ci-checks.md#отдельный-search-probe-ci18).

Полный P06.03: [ADR-0064](../architecture/decisions/0064-space-exchange.md),
[EV-109](../agent/verification/EV-109-space-exchange.md). `core::sync`
проверяет управление/текущие paired grants; `storage::sync_engine` владеет
страницами Automerge, durable frontier и атомарным staging первой доставки.
`DeviceHost` использует существующую OS-сессию; `Controller::with_automatic`
запускает цикл при работе процесса, независимо от браузерной вкладки.
Android строит тот же механизм через Devices и Keystore; UI вызывает те же
Service/DeviceControl, что CLI. Исходная граница .1 ниже историческая:
настройки теперь могут предшествовать существованию документа, без выдачи прав
и частичного пространства. Новый `sync_incoming` — только staging этой пары.

Штатные `check-product.mjs`/`--android` включают новые store/TLS tests;
`ui:check` — выбор/импорт/read-only/паузу/reload и автоматическую доставку с
закрытой страницей. `check-pairing-app.mjs` дополнительно проверяет настоящее
содержимое Windows↔APK через TLS/API/CLI. Локальный `P06_EXCHANGE_UI=1`
останавливает этот тест в отдельной UI-фикстуре для Device/agent-device;
продолжение — собственный ignored marker `ui-continue` со значением passed.
Это не ослабляет проверки, локальную реставрацию APK/app files или CI-порядок;
в CI интерактивная точка выключена. Runtime-результаты фиксируются отдельно.

P06.03.1 добавляет доверенный `storage::sync_control`:
`ReadContext::space_sync_control/sync_selection` и
`WriteContext::set_space_sync_paused/set_sync_selected`. Пауза относится ко
всему пространству, выбор — к паре пространство/pairing request ID.
Оба изменяющих примитива требуют прочитанную `StateVersion`, защищают от ABA
и участвуют в общем rollback/commit. Их вызывают только доверенные callbacks;
это ещё не API пользователя/агента и не разрешение сетевого обмена.
[ADR-0063](../architecture/decisions/0063-local-sync-control.md) задаёт
границы следующей интеграции: актуальные права, подтверждённое подключение,
проверки обоих направлений и паузы перед commit. Новых внешних операций нет.
Проверки .1 включены в штатные storage tests Windows/native Android;
результаты — [EV-108](../agent/verification/EV-108-sync-control-storage.md).

Все сборки, включая прямой Cargo, выполняют
[проверку исходников без комментариев](source-comments.md).
Сначала нужны корневой `bun install --frozen-lockfile` и PowerShell `pwsh`.

P06.02.1: [ADR-0062](../architecture/decisions/0062-pairing-qr-representation.md).
`core::qr` использует явно разрешённый qrcodegen 1.8.0 из проверенного P01;
`adapters::pairing::qr` задаёт единственный QR envelope и строгий разбор
через существующий Offer. DeviceHost добавляет offer.qr/session.decode_qr
к прежним HTTP/IPC/CLI с ManageDevices. Сессии/права/SQLite/Service/OpenAPI
не меняются. Авторитетный статус приглашения читает прежний offer.read,
не локальная QR-копия. Ни разбор, ни генерация не выполняют session.prepare/submit.

Проверки формата/отказов/сохранности и QR→прежний TLS/pending/confirm/read-only
входят в прежний adapters library target Windows/native Android. `ui:check`
дополнительно выполняет независимое чтение матрицы jsQR 1.4.0 (только devDependency)
для IPv4/IPv6 и масштабов 2/4/8, затем заполняет существующую ручную форму
полученными полями и проверяет прежние подтверждение/отклонение/отмену/отвязку.
Это не оптическое чтение камерой. CI-порядок/бюджеты прежние; фактические
проверки и границы — [EV-106](../agent/verification/EV-106-pairing-qr-contract.md).

P06.02.2: `QrCode.vue` отображает ту же матрицу SVG с quiet zone 4 и целыми
масштабами 2/4/8. `DevicesPanel` перечитывает приглашение перед показом,
скрывает QR по сроку, обновлению и уходу со страницы. `QrScanner.vue` использует
закреплённые Rust/JS Tauri Barcode Scanner 2.5.3: QR-only, задняя камера,
windowed-режим и только scan/cancel/check-permissions/request-permissions.
Камера в manifest необязательна. `qr-scanner.ts` сериализует разрешение/остановку,
игнорирует поздние ответы; 20 секунд без чтения возвращают ручной ввод без
ложной ошибки приглашения. Ошибка или 5-секундный timeout отмены блокирует
новое сканирование до перезапуска, сохраняя ручной путь. Состояние принадлежит
одному driver и сохраняется при пересоздании формы; незавершённое разрешение
или остановка прежней формы не допускают параллельного сканирования. Back/фон закрывают
сканер; форма не отправляется автоматически и не сохраняет QR в localStorage.

Android product и prototype переиспользуют один существующий BUG-001 patch:
`prototypes/src-tauri/gen/android/tauri-lifecycle.gradle.kts` и
`prototypes/src-tauri/android-patches`. Gradle проверяет upstream SHA-256 и
генерирует замену в build-каталоге; Cargo registry не меняется. При обновлении
Tauri нужен пересмотр патча и его удаление после upstream-исправления. Это
общий build-ресурс, а не runtime-зависимость продуктового Rust от prototype crate.
Нативный `PluginLifecycleProbe` проверяет актуальные Activity/WebView для всех
плагинов, включая scanner; он включён в штатную Keystore instrumentation.

`ui:check` выполняет 13 тестов scanner state-machine, независимое чтение
снимков SVG и синтетический источник scanner → настоящий host API/форма.
`check-pairing-app.mjs` перед каждым запросом получает QR Windows host и
разбирает его в APK, затем проверяет прежний TLS/API/CLI процесс и cleanup.
Эти проверки не заменяют оптику. Device подтвердил разрешения/отмену/Back/фон,
неготовность GMS и ручной путь. На Galaxy A32/Android 13 arm64 с GMS текущий
APK выполнил четыре точных оптических чтения Windows SVG без auto-submit;
подтверждение read-only/Keystore restart/unlink/reject/cancel/сохранность passed,
GAP-030 resolved. Холодная загрузка модели не воспроизведена; USB reverse
не заменяет настоящий Tailscale. Результаты —
[EV-107](../agent/verification/EV-107-pairing-qr-ui.md).

P06.01.2.2: [ADR-0055](../architecture/decisions/0055-protected-device-channel.md),
[EV-098](../agent/verification/EV-098-protected-device-channel.md).
`adapters::channel` предоставляет TLS 1.3/ring, фиксированное имя zedone.invalid,
обязательный заранее доверенный SHA-256 pin и обычные проверки webpki/подписи.
`create_identity` явно создаёт и сохраняет идентичность, `load_identity` только
читает; отсутствие и ошибка чтения различаются. `secrets::SecretStore` не имеет
незащищённого fallback: Windows — Credential Manager/Local, Android — закрытый
Rust host plugin и AES-256-GCM/Android Keystore/noBackupFilesDir/AtomicFile.
Создание не заменяет имеющуюся запись, удаление явно; блокировки сериализуют
операции одного namespace. Namespace установки и каталог блокировки принадлежат
host, не JSON/пространству; будущая композиция должна сохранять namespace вне
экспорта пространства и использовать один каталог блокировок на установку.
Канал не запускает listener и не выдаёт прав. Нет новых JSON-команд или схемы.
Прежний pre-provisioned local-session.json остаётся стендом оболочки; перенос
локальной сессии и прочих секретов относится к дальнейшей host-композиции.

Обычные channel tests входят в прежний library target. Игнорируемый
`channel::tests::cross_platform_probe` явно вызывается в `--android-native`
после стандартных targets: host и native Android, adb reverse только для
тестового TCP, wrong pin → отказ, сохранённая host identity → двусторонний TLS.
Windows host использует настоящий Credential Manager, Linux — синтетический
store; Android Keystore отдельно проверяется instrumentation. Debug APK обеих
ABI собирают native test APK без новой зависимости JUnit. `check-host-secrets-android`
запускает изолированный случайный namespace/проверяет очистку и удаляет только
свой test APK; CI shell вызывает его до прежней UI-матрицы. Локально сначала
Device; UI этим скриптом не управляется. Таймауты прежних UI/CI не меняются.

Новые закреплённые зависимости: rustls 0.23.46, tokio-rustls 0.26.6, rcgen
0.14.10, zeroize 1.8.1; Windows — keyring-core 1.0.1 и
windows-native-keyring-store 1.1.0. Core/storage не получают платформенных
зависимостей или исключений unsafe. Секрет не реализует Debug/Serialize;
память ключа принадлежит zeroizing buffer, копии внутри TLS/OS bridge принадлежат
соответствующим библиотекам и процессу приложения.

P06.01.2.1: [ADR-0054](../architecture/decisions/0054-persistent-pairing-invitations.md),
[EV-095](../agent/verification/EV-095-pairing-invitations.md). `core::invitations`
фиксирует ManageDevices для create/inspect/cancel/list; Service использует
прежний timed worker/guard/replay. `storage::invitations` хранит локальную
таблицу pairing_invitations вне графа/снимков пространства; начальная v1
и синтетический эталон обновлены. Базы прежнего layout отклоняются без записи.
Общий `newInvitation()` готовит ID/код, намерение содержит только verifier.
Код не является Bearer, создание не выдаёт прав. Хранилище host secrets,
канал и неподтверждённые запросы не реализованы и не открыты.
Новые тесты входят в прежние targets commands/storage и штатную матрицу
Windows/Linux/native Android; таймауты/бюджеты/CI-задания не менялись.

P06.01.1: [ADR-0053](../architecture/decisions/0053-access-registration.md),
[EV-093](../agent/verification/EV-093-access-issuance.md). Core фиксирует
ManageAccess и обработчики access.issue/replace/list; storage использует
прежние таблицы/worker/guard/сроки/tombstones/защиту последнего администратора.
KeyVerifier — только 32-байтное регистрационное значение, не ключ доступа.
Общий клиент готовит ключ у получателя; секрет не сохраняется в намерении.
issue требует нового subject; replace — свежего expected и нового verifier.
list выдаёт до 50 снимков с исключительным subject cursor, включая revoked.
Повтор list — исходная страница, обновление требует нового ID.

`crates/adapters/tests/commands/access_issuance.rs` входит в прежний commands
target Windows/Linux/native Android: HTTP/IPC/CLI, отзыв/смена/regrant/restart,
конкурентные смены, stale/ключи/последний администратор и пагинация.
Закрытые storage tests проверяют точную границу срока и отказ записи receipt.
Схема v1, формат снимков пространств, зависимости и UI прежние. Процесс
приглашения/подтверждения и защищённый канал остаются P06.01.2, формы — .3.

P03.06 сводит общий контракт: [матрица EV-084](../agent/verification/EV-084-adapter-acceptance.md).
`crates/adapters/tests/commands/acceptance.rs` использует закрытую fixture
`offline::Board` внутри прежнего target `commands`. Проверяются 11 изменений
карточки × 13 старых намерений × HTTP/IPC/CLI, исходные отказы после обратного
действия/restart, 15 изменений контейнеров, контроль чтения/фиксации истории
и конкурирующие записи. Новые тесты автоматически входят в обычный product-check
Windows/Linux/нативного Android; отдельного runner или публичного fault API нет.

P04.10 сводит автономные прикладные сценарии: [матрица EV-076](../agent/verification/EV-076-offline-acceptance.md).
`crates/adapters/tests/commands/offline.rs` входит в прежний target `commands`
и штатные Windows/Linux/Android product-check без отдельного runner.
Первые выполнения чередуют Axum router, IPC и настоящий CLI; после restart
повторяются исходные запросы и сравниваются свежие снимки/история. Сбой worker
не подтверждает успех; исправлять expected внутри старого ID запрещено.
SQL/checkpoint/process-stop проверки остаются в storage, где доступны закрытые
fault seams: ради приёмки тестовые возможности не открываются в публичном API.
Синтетические базы и ключи принадлежат TempDir/Android sandbox; рабочие данные
установки не используются. UI/обмен проверяются отдельно в P05/P06.

P04.09.2–.4: [ADR-0051](../architecture/decisions/0051-trash-and-history-cleanup.md),
[EV-075](../agent/verification/EV-075-trash-history-complete.md). SpaceSnapshot.contents
показывает колонки/карточки/теги; space.trash/restore сохраняют прежние группы.
card.restore поддерживает пару column/expected_column для отдельного
восстановления. core::cleanup определяет область trash.inspect/purge и
history.inspect/clear в той же авторизованной writer-транзакции, где проверяет
expected и пишет receipt. Storage выполняет причинные root deletes и удаляет
только известные ключи пользовательской истории; изменения графа, peers,
receipts, права и внешние копии сохраняются. Очищенное пространство получает
lifecycle=purged, не читается и не перечисляется. Старые ID не переиспользуются.

История может стать пустой; следующий sequence вычисляется из технической
проекции, включая очищенные записи. Пакетный card_histories декодирует проекцию
один раз для области, без повторного разбора всего графа на каждую карточку.
Pending series не завершается ручной очисткой. История спорной карточки либо
карточки под спорным контейнером сохраняется целиком и помечается retained.
Размер истории — логические UTF-8 байты пары текстов; очистка не гарантирует
уменьшения файла базы. DDL/реестр v1 и зависимости не менялись. UI/обмен — P05/P06.


P04.09.1 расширяет прежние `column.trash/restore` на группу карточек:
[ADR-0050](../architecture/decisions/0050-column-trash-groups.md),
[EV-074](../agent/verification/EV-074-column-trash-groups.md).
`ColumnSnapshot.contents` — снимки текущих членов из одного графа и одной
транзакции, включая прежнюю корзину и конфликты; None блокирует неподдерживаемый
состав. Column.version дополнительно включает причинные версии членов с
назначенными тегами; данные истории/receipts/peer progress по-прежнему исключены.
Для списка карточки/теги декодируются один раз, без отдельного индекса/кэша.
Политика группы находится в core::columns, запись использует CardStore и
прежние lifecycle/завершение text session; атомарность обеспечивает общий
WriteContext/replay. Новых таблиц, зависимостей или изменений схемы v1 нет.
Проверки включают SQL-отказ внутри группы и receipt, transaction checkpoints,
unknown commit/replay, гонку двух workers, HTTP/IPC/CLI и native Windows/Android.
UI остаётся ограничен пустыми колонками до P05.08.

P04.07 добавляет `core::search`/`card.search` через общий Service. Поиск читает
снимки `CardStore` в авторизованной транзакции, не создавая отдельного индекса.
Unicode-ключ общий с тегами, но края обрезаются только у запроса; исходные
заголовки и описания не меняются. `sort_spaces` общая для списка и поиска,
порядок доски использует `Rank::key`. Повтор результата проверяет текущие права
на каждое сохранённое пространство. Контракт/клиент/validator генерируются
штатными `--write-openapi` и `--write-types`. Проверки — обычный product-check
Windows/Android; есть проба 1000 карточек, не заменяющая бюджеты P09.
Решение: [ADR-0048](../architecture/decisions/0048-card-search.md),
матрица: [EV-072](../agent/verification/EV-072-search.md).

До реализации **всего плана** используется одна изменяемая стартовая схема v1;
поддержка прошлых версий отложена по решению разработчика от 2026-11-07,
[ADR-0047](../architecture/decisions/0047-initial-schema-until-plan-complete.md).
`crates/storage/src/schema/v1.sql` содержит полный текущий DDL, а запись реестра —
seed часов и общий validator прав/часов. При изменении этой схемы обновлять
текущие тесты и эталон, не добавляя промежуточных продуктовых переходов.
`crates/storage/tests/fixtures/schema-v1.sqlite` — синтетический эталон текущей
стартовой схемы, SHA-256 `626f0bbe1761a5b4d7c0f94ff4b85cf726f833049238c878f3b669e9437525aa`.
P06.03.1 добавляет пустые `sync_spaces`/`sync_selections`, сохраняя все прежние
строки. Выбор и явная пауза хранятся локально отдельно от Automerge progress;
отключение не удаляет графы, историю или `peers.state`.
В P04.08 добавлена пустая card_editing, в P06.01.2.1 — pairing_invitations;
исходные документы/actor/receipts сохранены. P06.01.2.3 добавляет pairing_requests
и сохраняемый счётчик неудачных попыток приглашения; эталон обновлён без изменения
прежних документов/actor/receipts. Прежние базы разработки не переиспользуются.
В DEV.01 он обновлён из прежнего эталона добавлением текущих таблиц прав/часов
и начальной строки часов; исходные документы/actor/receipts сохранены.
Тесты работают с копиями. SQL хранится с LF: SQLite сохраняет текст DDL,
он должен совпадать с эталоном на обеих платформах.

Базы предыдущих сборок автоматически не мигрируют и не пересоздаются.
Для новой схемы явно выбирать отдельный пустой каталог; существующие базы
и копии не удалять. Проверки версии/layout/целостности/семантики сохраняются.

Архитектура — [границы ядра](../architecture/core-boundaries.md).
Теги и `card.set_tag` — [ADR-0046](../architecture/decisions/0046-tag-lifecycle.md)
и [API агента](../agent/tags.md). TagStore расширяет CardStore; bool-регистры
назначений и техническое удаление сохраняются в том же Automerge-графе.
Unicode-сравнение выполняют закреплённые ICU4X casemap/normalizer 2.4.0 с
compiled_data; JS/SQLite/локаль ОС не сравнивают имена независимо.
Теги входят в единственную стартовую схему v1; текущие графы и receipts
сохраняются при повторном открытии. Новые тесты tags проверяют
уникальность/обратные действия, версии/ABA/replay, атомарность/SQL/конкуренцию,
сохранность конфликтов, Windows/нативный Android и общий HTTP/CLI/IPC.
Жизненный цикл карточки — [ADR-0044](../architecture/decisions/0044-card-lifecycle.md)
и [API агента](../agent/cards.md). CardStore расширяет ColumnStore; карточка
хранится одним корневым объектом, а не копируется в колонку. Текст/история/receipt
сохраняются атомарно; история не участвует в причинной версии карточки.
Column.empty/version учитывают текущие и удалённые связи карточек, включая корзину.
Тесты cards проверяют полный жизненный цикл, поля/stale/ABA, историю,
конфликты, права, SQL/commit, restart, конкуренцию и общие HTTP/IPC/CLI.
Нативная матрица выполняется одинаково на Windows/Android командами ниже.
Жизненный цикл пустых колонок — [ADR-0043](../architecture/decisions/0043-column-lifecycle.md),
контракт и доставка — [инструкция агента](../agent/columns.md).
`core::columns::ColumnStore` расширяет SpaceStore; WriteContext хранит
колонки в том же графе, без отдельной SQL-таблицы текущих полей.
Тесты `columns` проверяют обратимость/причинную проекцию, конфликты, права,
SQL/commit/конкуренцию, а adapter tests — HTTP/IPC/реальный CLI и restart.
Группировка операций для проекций списка выполняется за один проход;
корневая history исключена, прежний алгоритм space.version сохранён.
Продукт находится в корневом Cargo workspace; `prototypes/` проверяется отдельно.
Версии Rust/Bun берутся из `scripts/environment-versions.json`, зависимости —
из корневого Cargo.lock. Новых инструментов относительно подготовленной среды нет.

Из корня репозитория:

```powershell
$productVersions = Get-Content -Raw scripts/environment-versions.json | ConvertFrom-Json
cargo "+$($productVersions.rust)" fetch --locked
bun install --frozen-lockfile --ignore-scripts
bun scripts/check-product.mjs
```

Команда выполняет fmt, Clippy всех targets/features с запретом предупреждений,
тесты, release-сборку всех targets/features, проверку границы зависимостей и
наследования `forbid(unsafe_code)`, негативную компиляцию каждого Rust-target
в отдельной временной копии и побайтовую сверку OpenAPI. Собственные исходники
не изменяются; временная копия удаляется даже при отказе. Запрет относится к
собственному продукту, не распространяется на исходники зависимостей.

Проверяется также `zedone-storage`: начальная схема/отказы неподдерживаемой базе,
согласованная запись графа/истории/actor/peer/результата, заполнение SQLite,
ошибки SQL/commit, параллельные writers, паника и отмена ожидающего future.
Пять отдельных дочерних процессов завершаются без деструкторов в контрольных
точках до/после commit; родитель повторно открывает изолированную базу и проверяет
полное прежнее или полное новое состояние и продолжение записи тем же actor.
Это проверка остановки процесса, не физического отключения питания.

Хранилище — доверенная инфраструктура. Публичные команды используют только
`zedone-adapters::Service`, не произвольный callback storage. Его callbacks
исполняются на выделенном worker: внутри запрещены ожидание этого же worker,
сетевой I/O и публикация внешних эффектов до commit. `Storage::write` сам
сериализует результат и сохраняет его вместе с изменениями. Перехваченная ошибка
мутации всё равно запрещает commit. После принятия задания отмена ожидания не
отменяет запись; нужно проверять прежний результат, не создавать новое намерение.
Коллизия ключа низкоуровневого `write` не является политикой повтора: команда
проходит общий `core::replay::execute` внутри `Storage::transact`.
Модель и границы начальной схемы — [ADR-0028](../architecture/decisions/0028-atomic-storage.md).

`Storage::shutdown` завершает работу всех clones: при получении Stop worker
закрывает приём в очередь, выполняет уже принятые задания, закрывает SQLite
и только затем подтверждает остановку всем принятым запросам shutdown.
После подтверждения новые задания получают `Unavailable` до принятия;
потеря ответа уже принятого задания по-прежнему означает `OutcomeUnknown`.
Регрессия проверяет очередь за Stop, несколько shutdown и оставшийся clone
без задержек по таймеру; EV-064/LOG-314.

В `core::access` находится единый `with_authorized`: он разрешает учётные данные
через доверенный `AccessTransaction` на каждом обращении и проверяет все
`RequiredAccess` до вызова синхронного обработчика. Требования определяет core,
не клиент. Проверки нельзя выносить перед ожиданием worker или заменять
признаком локального интерфейса; чтение прежнего результата также требует прав.
Транзакция должна исключать параллельное изменение прав до конца операции.
`Clock` получает доверенное время; при недостоверном времени требуется отказ.

`WriteContext` реализует оба транзакционных порта: `AccessTransaction` и
`ReplayTransaction`. Аутентификация, разрешения и отзыв хранятся в той же SQLite.
`access::{PendingAccess, AccessKey}` генерируют субъект/ключ; подготовка не
предоставляет доступ. `bootstrap_access` предназначен только доверенной точке
сборки для начальной подтверждённой выдачи. `issue_access`, `replace_access`,
`revoke_access`, `inspect_access` сами требуют ManageAccess через общий guard.
Изменения фиксируются только вместе с успешным commit `Storage::transact`.
Ключ сохраняется вызывающим кодом до выяснения результата; его нельзя
сериализовать в receipts, выводить в логи или менять при неизвестном исходе.
Доверенные часы и ограниченные адаптеры реализованы P03.05.3/.4;
тестовый Clock не переносится в приложение. Права не входят в граф/экспорт пространства.
Подробности — [ADR-0037](../architecture/decisions/0037-persistent-access.md),
[инструкция агента](../agent/access.md).
Product-check запускает общие тесты матрицы чтения/изменения/администрирования,
точных ID, всех целей, субъекта, срока/отзыва и отказов источников.

## Актуальность и повторы

Договор — [ADR-0030](../architecture/decisions/0030-command-replay-and-freshness.md).
`ReplayTransaction` совмещает текущую авторизацию и долговечные результаты.
Обработчик core определяет требования, валидирует вход и вызывает `execute`
на worker внутри транзакции. Для невыполненной команды он получает согласованную
проекцию, сравнивает `StateVersion` через `require_current` и только затем меняет
данные. Успех callback не является успехом клиенту до commit `Storage::transact`.
`WriteContext::record` не заменяет запись и запрещает commit после ошибки,
даже перехваченной. Выполненный ID с другим исходным запросом даёт mismatch.
Прежний тестовый session/команда не включаются в продукт. Дополнительные
access-тесты используют настоящий источник прав на `WriteContext` и тот же executor.

`state_version` хеширует область и проекцию SHA-256. Обязательны проверяемые
значения/варианты/состав и причинные идентичности их изменений: один хеш значений
пропускает изменение с возвратом, а heads всего пространства отклоняют несвязанные
правки. Продуктовые проекции создаются вместе с P04, без второго источника полей.
Порядок коллекций в проекции стабилен; формат области версионирован и связан с ID.
Ошибка сериализации авторитетной проекции — `unavailable`, не ошибка запроса.

Повтор сохраняет ID/операцию/цели/параметры/исходные условия. Его результат —
подтверждение прежнего выполнения, а не свежий объект для замены клиентского view.
Записи результатов не истекают; автоматическая ротация запрещена. Безопасность
при откате/утрате базы или очистке требует отдельной защиты до сценариев P07.
Число попыток/паузы/таймауты клиентов остаются P03.05/P05.

Product-check включает `replay_tests`: ограниченную синтетическую команду
выполнения/снятия выполнения, смысловую актуальность и изменение с возвратом,
параллельные доставки через два worker, права до receipt lookup, отмену ответа,
сериализацию/SQL/паники и пять дополнительных дочерних crash/reopen на платформу.
Тест вложенной проекции не принимает удаление контейнеров P04.

После намеренного изменения Rust-контракта:

```powershell
bun scripts/check-product.mjs --write-openapi
bun scripts/check-product.mjs
```

`api/openapi.json` не редактируется вручную. Ошибка компиляции или проверки
не перезаписывает артефакт; явная генерация восстанавливает удалённый файл.
Он содержит ошибки, общий конверт запроса/ответа и `StateVersion`; `paths` пуст.
Это не сервер и не агентский интерфейс. Подключение HTTP/CLI/IPC — P03.05.4,
после персистентных прав и доверенного времени P03.05.2/.3.

После изменения Rust/OpenAPI сгенерировать TypeScript:

```powershell
bun scripts/check-product.mjs --write-types
bun scripts/check-product.mjs
```

Root `package.json`/`bun.lock` закрепляют openapi-typescript и TypeScript отдельно
от прототипов. `api/schema.d.ts` генерируется из того же вывода Rust, а не из
вручную исправленного JSON. Обычный прогон и `--android` проверяют дрейф обоих
артефактов и компилируют `tests/contract-types.ts`. `--check-types` и
`--check-openapi` выполняют эти проверки без полного Rust-прогона. Генерация
OpenAPI выполняется отдельно; затем `--write-types` обновляет только TS.
Отсутствующий/устаревший артефакт даёт отказ, обычная проверка его не исправляет.
Сначала формируется полный новый вывод; ошибки генератора не перезаписывают файл.

`wire::decode_request<C>` принимает только точное имя конкретной команды,
ненулевой 16-байтовый ID и строгие параметры. JSON не содержит учётных данных,
субъекта или разрешений. Ответ `CommandResponse` строится после commit;
`replayed` относится к прежнему результату, а не к актуальности объекта.
Типизация TS не заменяет runtime-валидацию Rust: диапазон байтов/ненулевой ID
и 32-байтовая длина версии не выражены полностью в производных TS-типах.
Полный договор — [ADR-0031](../architecture/decisions/0031-shared-command-wire-contract.md).

## Формат снимка пространства

`zedone_storage::snapshot::{SpaceSnapshot, SnapshotLimits}` и
`Storage::snapshot(space, created_at_unix_ms, limits)` — внутренняя инфраструктура
P07.01. Она захватывает полный журнал одного пространства на worker, включая
ещё не применённые изменения. `encode(limits)`/`decode(&bytes, limits)`
проверяют версию, метаданные, SHA-256, записи и их совместимость. Исходный файл
не изменяется. Значения бюджетов задаёт доверенный вызывающий код; это ограничения
входа, а не гарантия пика памяти. Перед будущим файловым чтением нужен свой
предел количества байтов. Договор и границы —
[ADR-0032](../architecture/decisions/0032-space-snapshot-format.md).

Нельзя подключать метод как публичную операцию: аутентификация/права и захват
должны быть объединены одной транзакцией после ожидания worker. Метаданные
архива не являются доверенным источником прав или времени. Декодер не импортирует
и не восстанавливает данные; тестовый граф не является продуктовой моделью P04.
Исходник и прежние эталоны при будущем преобразовании сохраняются.

Семь `snapshot::tests` включены в обычный product-check и нативные Android-тесты:
полный scoped журнал/конфликты/история/orphans, обратная правка/restart,
конкурентная запись другим worker, повреждения всех байтов и все обрезки,
поддельные длины/метаданные/записи/checksum, бюджеты, ошибочная база и
побайтовое чтение эталона v1. Эталон включён через `include_bytes!`, поэтому
одни байты проверяются на обеих платформах; он не генерируется заново в тесте.
Новых инструментов, зависимостей и настроек CI нет.

## Подготовка предмиграционного комплекта

`Storage::prepare_migration_backup` и `migration_backup::BackupLimits` создают
проверенный отдельный кандидат в указанной существующей папке. Полная база
копируется SQLite Backup API, архивы пространств читаются из этой копии;
`BEGIN IMMEDIATE` исключает другие writers до окончания проверки. Файлы повторно
открываются, проверяются SHA-256/размеры, полный integrity/FK, схема, журналы
и соответствие всех архивов SQLite. `PreparedBackup::verify` повторяет проверку,
`discard` явно удаляет только свой кандидат; drop/потеря ответа сохраняют его.

Договор и ограничения — [ADR-0033](../architecture/decisions/0033-pre-migration-backup-candidate.md).
11 новых тестов включены в host/Android product-check. Feature `backup` включён
у закреплённого rusqlite; закреплённый tempfile теперь runtime-зависимость.
Схема/версии/lock не меняются. Синхронные verify/discard выполняются вне
async-потока UI. Пик памяти/время и продуктовые бюджеты ещё не приняты.

P07.07.2 добавляет доверенные `with_migration_backup`, `recover_migration_backup`
и `discard_migration_candidate`. Первый метод сам захватывает новый комплект
и выполняет callback внутри той же writer-транзакции. Callback не управляет
транзакцией и не публикует внешние эффекты. Обязательный validator проверяет
ожидаемую целевую версию/схему и инварианты до/после commit. Служебный результат
в прежнем `command_results` фиксируется вместе с операцией; его зарезервированный
ключ длиннее wire CommandId, он не относится к пользовательским receipts.
Индекс в папке — только проекция. Подробности и файловый протокол —
[ADR-0034](../architecture/decisions/0034-migration-backup-publication.md).

После ошибки commit/публикации возвращается OutcomeUnknown; повтор обработчика
не допускается, сначала сверка с проверкой ожидаемого целевого результата.
`cleanup_pending` — успех с необходимостью повторить очистку. Полностью
подготовленные orphan сохраняются и удаляются явно. Папка предназначена одной
установке, приватна и блокируется стабильным `migration.lock` на всё время
захвата, фиксации, публикации и удаления. Нельзя использовать другие папки как
автоматический fallback. Отсутствующий/повреждённый committed-комплект
останавливает сверку; автоматического восстановления нет.
Guard явно освобождает `migration.lock` при завершении операции. Обычный close
может оставить блокировку у дубликата/унаследованного дескриптора; это не должно
блокировать следующую операцию после завершения владельца. Запрет конкурирующей
публикации до выхода из guard сохраняется.

15 дополнительных тестов проверяют ошибки, два worker, потерю ответа, живой
дубликат после освобождения guard и семь
дочерних crash/restart до/после commit, публикации и очистки. Файлы sync_all на
обеих платформах, каталоги fsync на Unix; Windows-барьер долговечности каталога
std/tempfile не дают. Остановка процесса не доказывает power-loss. Цепочка миграций, source/target-адаптеры и startup gating реализованы
в P07.08 (см. ниже); служебный режим — P07.09. Обычные пользовательские входы этим
срезом не открываются. Схема 1 и синтетическая транзакция в тестах не заменяют
приёмку продуктовых миграций.

## Запуск и миграции

Владелец приложения создаёт один `zedone_storage::startup::Startup` на запуск
установки и вызывает `automatic(Some(MigrationOptions { folder,
created_at_unix_ms, limits }))`. Все настройки доверенные; папка уже существует.
Новая/текущая база без свидетельства допускается и без options. `Storage::open`
сохраняется как сокращение этого пути без options; если требуется миграция
или сверка commit, оно возвращает ошибку, а не выдаёт непроверенный worker.

Полученный Storage передаётся обычным обработчикам core/обмену лишь после
успешного запуска. При ошибке причина находится в `StartupState::Failed`;
повторный automatic возвращает `RetryRequired`. После устранения причины
владелец явно вызывает `retry` с актуальными настройками/временем/бюджетами.
Новый запуск создаёт новый Startup. Отмена ожидания сохраняет Running и
receiver результата; retry в Running ждёт ту же попытку. После Ready повтор
через этот контроллер не создаёт второй worker.

До завершения всего плана изменения вносятся в текущую стартовую v1.
Реестр содержит одну продуктовую запись; цепочка синтетических v1/v2/v3
в `startup/tests.rs` проверяет механизм миграций, а не совместимость прошлых
сборок. После завершения плана отдельной работой определяются поддерживаемые
версии, их неизменяемые layout/seed/validators, переходы и архивные адаптеры.
Общий механизм проверяет версии, DDL, целостность и семантический validator;
доменные преобразования из SQL не выводятся. Номер формата контейнера снимка
пространства независим от номера схемы SQLite и этим изменением не меняется.

Вся цепочка и служебное свидетельство фиксируются одной транзакцией; проверенный
комплект захватывается с source-adapter под непрерывным writer lock.
Postcommit-сверка завершает публикацию без повторного перехода. До успешного
результата Storage недоступен. Отказы hot-journal/повреждения сохраняют исходник;
аварийное восстановление остаётся P07.09 с ADR-0030. Детали/границы —
[ADR-0036](../architecture/decisions/0036-atomic-migration-startup.md),
[EV-053](../agent/verification/EV-053-atomic-migration-chain.md) и
[EV-054](../agent/verification/EV-054-startup-attempts.md).

## Сохранение проблемной базы

После завершённого `StartupState::Failed` доверенный владелец установки может
вызвать `startup.preserve_problem_state(folder, max_total_bytes).await`.
Папка уже существует и приватна; база и sidecar не должны иметь других писателей.
Метод копирует сырые файлы без SQLite и возвращает `problem_state::ProblemState`.
Это внутренний порт, не полномочие аварийного восстановления и не исправный снимок.

`path()` указывает сохранённый комплект, `verify()` сверяет его байты,
`ProblemState::open(path, max_total_bytes)` проверяет комплект после перезапуска,
`discard()` явно удаляет только неизменённый комплект без посторонних файлов.
Drop не удаляет успешный результат. Ошибка сохраняет Failed; обычный retry
остаётся явным и блокируется до получения результата начатого копирования.
При отмене ожидания повторить сохранение с той же папкой и бюджетом.

Проверки источника не заменяют блокировку установки. Подключение к служебному
UI/API и enforcement исключительного владения до замены базы остаются P07.09.2–.4.
Договор и ограничения долговечности — [ADR-0083](../architecture/decisions/0083-problem-state-preservation.md),
доказательства — [EV-163](../agent/verification/EV-163-problem-state-preservation.md).

## Android

С подготовленными `ANDROID_HOME`, закреплённым `NDK_HOME` и явно выбранным
тестовым AOSP API33/x86_64-эмулятором:

```powershell
$env:ANDROID_SERIAL = 'emulator-5554'
bun scripts/check-product.mjs --android
```

Команда проверяет свойства эмулятора и NDK, собирает release всех targets/features
для x86_64 и arm64, проверяет отказ unsafe каждого target для обеих ABI,
запускает те же Rust-тесты нативными x86_64-процессами и сравнивает OpenAPI
нативного генератора с host. Созданный каталог `/data/local/tmp/zedone-product-*`
удаляется в finally. Физические устройства не принимаются этим драйвером;
arm64-сборка не является нативной проверкой arm64.

В CI.13 `--host-tests` и `--host-build` делят полный host check на обязательные
tests/contracts и release all-targets/unsafe/comment guards. Android
`--android-runtime` исполняет полный host contract/TS, native x86_64 тесты,
оба paired probes и release CLI/exporter; `--android-x86_64` отдельно проверяет
release all-targets/unsafe/comment guards без AVD. Полный локальный запуск
без аргументов, `--android` и `--android-native` совместимы. Матрица и лимиты —
[CI checks](ci-checks.md), [EV-119](../agent/verification/EV-119-ci-critical-path.md).

`--android-native` выполняет полный host contract/TS check и native x86_64
набор. `--android-arm64` — только release/unsafe/comment guards arm64,
без эмулятора и повторной проверки host-контракта/TypeScript. Обе команды
требуют закреплённый NDK и `ANDROID_HOME`; `ANDROID_SERIAL` нужен только
для runtime. Полная `--android` сохраняет оба ABI и host/device contract parity.

Для bundled SQLite драйвер задаёт NDK clang/llvm-ar и API33 одновременно
для Rust linker и C-компилятора. Нативные тесты используют `TMPDIR` внутри
собственного удаляемого каталога; дочерние crash-тесты наследуют его.

Драйвер использует существующий явно выбранный эмулятор, не запускает и не
останавливает его. Жизненным циклом собственного read-only AVD владеет вызывающий
локальный прогон или существующий Android CI. APK/WebView в этом срезе нет.

Product-check включён в существующие Windows/Linux jobs и Android emulator
workflow. Изменения Cargo/crates/api/драйвера запускают соответствующие checks;
обе Cargo-рабочие области кэшируются независимо. До публикации PR факт успешного
CI не заявляется. Логи и данные конкретной машины — только в `docs/reports/`
соответствующего шага (`p03-01/`, `p03-02/`, `p03-03/`, `p03-04/`).

## Пространства P04.01.2

Шесть space-команд реализованы в `core::spaces`; Service фиксирует конкретные
decoder/handler, HTTP/CLI/IPC используют один вход. SpaceStore реализован
на WriteContext и прежнем scoped Automerge/SQLite. Создание добавляет header
format/name/lifecycle, точный access_spaces RW аутентифицированному субъекту
и receipt в одной транзакции; administration/ключ/срок/другие права прежние.
Операции используют стартовую схему v1; формат контейнера архива независим от неё.

Причинная версия вычисляется из декодированных операций закреплённого Automerge,
включая удалённые объекты, исключая зарезервированную history и её потомков.
Стабильная карта причинных ID/операций не заменяется часами/heads или отдельным
счётчиком. Расширение модели требует соответствующей матрицы stale/ABA/конфликтов.
Список посещает текущие разрешённые документы по одному, освобождает прочитанные
графы и проверяет все цели сохранённого результата одним guard перед возвратом.

Product-check выводит из конкретных OpenAPI paths Operation/Parameters/Response,
операции и standalone validators с operation-specific wrapper. После изменения
Rust DTO/paths: `--write-openapi`, затем `--write-types`; --check-types сверяет всё.
Клиентские prepare/store/HTTP/IPC используют этот набор и проверяют ответ
ожидаемой команды. Не дублировать список операций и DTO в клиенте вручную.

`conflict` — машинный отказ обычной правки спорного состояния, не автоматический
выбор варианта. UI, содержимое и полное удаление контейнеров — P04/P05/P06.
Правила — [ADR-0041](../architecture/decisions/0041-space-lifecycle.md),
доказательства — [EV-063](../agent/verification/EV-063-space-lifecycle.md),
пользовательские команды — [инструкция агента](../agent/spaces.md).

## Общий вход P03.05

Стартовая схема v1 разрешает `GrantScope::AdministrationAndSpaces`
(администрирование плюс непустая карта точных пространств). Отдельные
исторические validators прав удалены; при повторном открытии права/ключи/receipts
сохраняются без автоматической выдачи новых прав.
Guard проверяет данные и администрирование независимо. Снятие прав/замена
ключа проходят существующие доверенные методы с защитой последнего admin.

`RequiredAccess::ActiveGrant` проверяет действующее разрешение для будущего
создания без отдельного права. Адаптеру нельзя принимать его от клиента вместо
реальных требований команды. Создание объекта и добавление точного RW создателю
должны коммититься с одним receipt в P04.01.2; доверенный callback не заменяет
публичную команду. Новый kind `administration_and_spaces` выведен из Rust для
access.inspect/access.revoke; после изменения запускать `--write-openapi`,
затем `--write-types`. Прикладных paths P04 срез .1 не регистрирует;
продолжение .2 описано выше.
Решение — [ADR-0040](../architecture/decisions/0040-space-creation-access.md),
матрица — [EV-062](../agent/verification/EV-062-combined-access.md).

`zedone-adapters::Service::new` получает Storage после успешного startup.
`http::router` работает без browser origins; `router_with_origin` разрешает
только явно заданный origin host. Даже этому origin нужен предъявленный ключ.
Host передаёт router в Axum listener, сам управляет bind/shutdown и защищённым
каналом. Адаптер не начинает слушать сеть автоматически и не выдаёт права.
Для Tauri Android включить feature `tauri`, передать Service в `manage` и
подключить `ipc::tauri_handler()`. Bridge использует производный IpcInvocation,
JSON сохраняется строкой; `Result<String, ()>` нужен async Tauri State,
результат команды находится внутри JSON-конверта, а не Rust Result.
Полноценная оболочка/APK/lifecycle остаются P05/P06.

CLI binary `zedone` читает исходный JSON со stdin и одобренный ключ из
отдельного key-file. Он выбирает существующую установку; неподдерживаемая
база отклоняется без изменения. Формат — [инструкция агента](../agent/access.md).

Service декодирует конкретный Rust-тип и вызывает фиксированный core handler.
Первые команды — `access.inspect`/`access.revoke`; обе административные.
Отзыв сверяет expected с семантической версией прав/ключей. Выдача/замена
остаются доверенными инфраструктурными действиями до подтверждённого
пользовательского протокола P06; сетевого bootstrap нет.

`Storage::timed_transact` удерживает writer lock, применяет доверенные часы и
внешнюю транзакцию для двух отметок одной строки access_clock: calendar_ms
проверяет реальный календарный откат, effective_ms ограничивает срок доступа.
Ошибка/паника откатывает savepoint команды; обе отметки сохраняются.
После flush проверяется наиболее ранний срок,
затем commit; успех наружу только после него. Таблица часов входит в стартовый
DDL v1, seed двух нулей задаётся реестром. Повторное открытие не сбрасывает
отметки. Effective время — max(raw, persisted effective, monotonic projection).
Другой worker может повысить effective floor: текущий worker перечитывает его
под writer lock и при необходимости поднимает монотонную опору. Растущий либо
равный календарь ниже effective floor разрешён; raw ниже calendar_ms даёт
unavailable. Замерший календарь не продлевает действующий срок.
FIX.01 меняет стартовый layout на месте по ADR-0047: прежние базы разработки
отклоняются без записи/миграции/сброса, синтетический эталон обновлён.
[ADR-0038](../architecture/decisions/0038-trusted-access-time.md) описывает
границу commit, откат, restart и ограничения доверия к ОС.

`client/commands.ts` использует Rust/OpenAPI-типы и openapi-fetch, создаёт ID
через Web Crypto, сохраняет JSON до отправки и ограничивает число повторов.
Передача ключа через callback host отделена от pending store. Store служит
только доставке намерения, не хранению данных или авторизации.
[ADR-0039](../architecture/decisions/0039-command-adapters-and-delivery.md)
закрепляет framing, origin, таймауты и явное продолжение.
Product-check выполняет также клиентские failure/restart/timeout-тесты.
На Windows/Linux эти независимые delivery-тесты запускаются параллельно
нативным проверкам через `checkWithClients`; он дожидается обеих сторон
и сохраняет обе ошибки при одновременном отказе. Android-срезы не повторяют
host Bun delivery tests: это не тесты Android JS-движка. Набор клиентских
команд, все Rust/unsafe проверки и сверка контракта настоящего Android
остаются обязательными; standalone Android workflow выполняет host contract/TS
в product-native. Распределение закреплено guards CI.12/EV-118.

Для диагностики CI доступен opt-in `ZEDONE_CLOCK_DIAGNOSTICS=1` только в
debug-сборке: stderr получает категорию storage-отказа и при откате календаря
raw/calendar/effective milliseconds. Нет SQL, paths, credentials или request data;
ошибки stderr игнорируются без изменения результата команды. Host UI driver
задаёт флаг только отдельному синтетическому fixture-процессу. Release и
штатный CLI без флага не печатают эту диагностику. Правило ADR-0038
после FIX.01 отклоняет raw ниже календарной отметки, а не ниже effective floor.
Clock tests покрывают расхождение на 1ms без отката, реальный откат,
замерший календарь/expiry/restart, две connections с независимыми опорами и
сохранение обеих отметок при ошибке/панике. EV-081 фиксирует результаты.
`card.set_completed` (P04.04) использует тот же Service и общий обработчик
мутаций карточки: ReadWrite, проверка всей card.version, активных родителей,
конфликтов и корзины, затем запись только регистра completed. Явный bool
позволяет и установить, и снять отметку. Noop не меняет card.version;
receipt всё равно фиксируется атомарно. SQL-схема и формат card.v1 прежние.
Поведение и границы проверок — [EV-068](../agent/verification/EV-068-card-completion.md).
Android-проверка переносит native CLI вместе с test binaries в собственный
удаляемый sandbox; child test проверяет настоящий процесс CLI на Android.

Pending-намерение также хранит ID исходного субъекта отдельно от JSON-команды.
Одобренный credential provider host возвращает пару субъект/ключ. Смена ключа
того же субъекта допускает повтор, а смена субъекта останавливает доставку с
identity_changed: прежний запрос не отправляется от другого участника. Этот ID
не выдаёт полномочий и не заменяет независимую аутентификацию Rust по ключу.

Проверка ответа в клиенте также выводится из Rust/OpenAPI: закреплённый
Ajv 8.20.0 генерирует standalone ESM `api/validate-response.js` и его d.ts при
`--write-types`. Product-check сверяет оба артефакта побайтово. Некорректный
конверт или вложенный результат не удаляет pending и не подтверждает успех.
Ajv — только dev-зависимость; в клиент не включаются библиотека или runtime eval.
Источник: [Ajv standalone](https://ajv.js.org/standalone.html).

Сгенерированные `api/validate-response.js` и `api/validate-response.d.ts`, как
OpenAPI и schema.d.ts, имеют явное `text eol=lf` в .gitattributes. Это сохраняет
строгую побайтовую проверку при Windows checkout с core.autocrlf=true; не
нормализовать сравнение и не перегенерировать артефакты для сокрытия drift в CI.


P04.05 добавляет `card.move`/`column.move` через `core::ordering` и общий Service.
Клиент передаёт ID соседа `before` или null; ранг выделяет ядро. `Rank` сохраняет
legacy u64 и поддерживает расширяемый путь из u32/ID, чтобы не менять соседей.
В графе `placement` хранит целую пару колонка/ранг, в снимке `placements`
сохраняет пары конфликтующих вариантов. Без этого поля читается legacy-модель;
старые receipts декодируются без переписывания. Новые и старые поля не являются
двумя источниками истины: при наличии placement авторитетен только он.
Перемещения входят в стартовую v1; повторное открытие сохраняет графы/receipts.
Общая история принадлежности учитывает также
исторические placement обеих колонок. Клиентские типы/валидация по-прежнему
генерируются из Rust. При правках ранга проверять плотные вставки, одинаковые
промежутки разных ID, предел legacy u64, ABA, noops, SQL/commit, совместимость
receipts и повторное открытие стартовой схемы. Решение — [ADR-0045](../architecture/decisions/0045-relative-placement.md),
матрица — [EV-069](../agent/verification/EV-069-move-order.md).


P04.08: [ADR-0049](../architecture/decisions/0049-card-editing-history.md) описывает
core::card_history и четыре команды через прежний Service. card_editing —
локальный транзакционный журнал пары незавершённой серии; видимые версии
остаются только в Automerge history. Пауза 30 секунд считается по доверенному
TransactionClock, граница материализуется свежей card.history/следующей записью.
Фоновый процесс и транспортный таймер не вводятся. Чтение/noop/replay не
продлевают срок. История по-прежнему имеет независимую причинную проекцию.

При новом запуске host до публикации Service обязательно вызвать
Storage::recover_editing_sessions. Общий open_shell делает это на Windows/Android;
при ошибке сервис недоступен. Одноразовый CLI не вызывает recovery: его открытие
базы не является перезапуском приложения. Для нового клиента/вкладки до истории
и ввода нужна новая card.begin_editing; неизвестные старые намерения разрешают
точным повтором. Editor wiring/события вкладки остаются P05.

Recovery обрабатывает графы по одному пространству и сбрасывает их изменения
внутри одной внешней SQLite-транзакции; flush_document не является commit.
Последняя пара берётся из durable journal, не из потенциально более нового
текущего текста. Сбой recovery, включая выход процесса, не дублирует версии.
Тесты cards::tests::history содержат управляемое время, границы участников,
возврат пары версий, SQL/commit/recovery/crash-child; adapters::history проверяет
HTTP/IPC/реальный CLI, клиент сохраняет исходные session/пару/version при повторе.
Общий shell test проверяет подключение recovery к новому host; матрица и
ограничения — [EV-073](../agent/verification/EV-073-card-history.md).


P06.01.2.4 добавляет decision/subject FK в pairing_requests и общий semantic
validator связи исходного verifier с access principal. Права выдаются прежним
AccessStore внутри confirm; rollback охватывает grant/решение/receipt.
Snapshot.version включает текущий grant и активность исходного ключа, поэтому
обычные access.revoke/replace не оставляют действующей старую связь. Обновлён
только пустой pairing_requests синтетического эталона; прежние данные сохранены.

Тесты: storage pairing::tests (решения/replay/restart/SQL/commit/гонки/коллизии),
adapters pairing::tests (реальный TLS, отсутствие самоподтверждения, read-only,
отвязка и новая выдача), commands::pairing (единые HTTP/IPC/CLI и права).
Общий check-product проверяет тот же состав на Windows/native Android и обе
release ABI. Host API session.credential() заимствует ключ OS pending slot;
удалять slot после confirm нельзя. UI/полный Kotlin bridge/внешний listener
и обмен не входят; [EV-100](../agent/verification/EV-100-pairing-confirmation.md).

P06.01.2.5.1: `adapters::pairing::SessionLifecycle` сериализует полный
read/TLS/write цикл одного host namespace. При свежем confirmed он переносит
ZDPN v1 из PendingPairing в ConnectedPairing через create/readback/remove;
оба OS-store используют тот же фиксированный новый слот. Точные копии после
сбоя восстанавливаются, конфликтующие/повреждённые сохраняются с отказом.
Только свежий терминальный inspect разрешает очистку. `connected()` — локальная
готовность; авторизация остаётся в Service/access_*. Никаких новых endpoints,
прав, SQLite DDL, контрактов или зависимостей. Lifecycle tests в adapters и
Keystore instrumentation проверяют отказ/повтор/reopen/изоляцию слотов.
Ограничения — [EV-101](../agent/verification/EV-101-protected-session-lifecycle.md),
решение — [ADR-0058](../architecture/decisions/0058-protected-session-lifecycle.md).

P06.01.2.5 связывает этот компонент в DeviceHost/SecureListener. TLS-only
router объединяет прежний общий Service, pairing и фиксированные session.*
операции управления host. Лимиты соединений/задач/handshake/HTTP ограничены;
нет нового bootstrap, plaintext fallback и remote-data proxy под admin-ключом.
Клиентская запись ZDPN v2 сохраняет SocketAddr вместе с pin/ключами, v1 читается.
CLI поддерживает явный --listen и pinned --endpoint; Android composition
использует тот же DeviceHost и настоящий закрытый PluginHandle Keystore bridge.

Неверная попытка открытого приглашения получает атомарный отрицательный receipt
со счётчиком: исходный retry не расходует лимит заново и не становится принятым
после очистки. Unknown invitation не выделяет receipt и возвращает unavailable;
locked/expired/cancelled/used не выделяют бесконечные отрицательные записи.
Storage tests проверяют rollback, reopen и максимум пять таких receipts.

`build-ui-android.mjs x86_64 --pairing-acceptance` включает отдельный debug-стенд.
Release с feature pairing-acceptance отвергается; обычный APK не содержит стенда.
`check-pairing-app.mjs` проверяет настоящий APK/Keystore/Rust/TLS/CLI и процессный
restart. Локально нужен ANDROID_SERIAL открытого Device и его точная
AGENT_DEVICE_COMMAND; lifecycle не выполняется через adb. CI сохраняет свой
штатный driver и добавляет проверку после прежнего shell/UI, не меняя budgets.
В Windows host используется Credential Manager, в Linux CI — явно Memory fixture.
Исходный APK/файлы восстанавливаются по SHA-256, тестовые OS-ключи/правила очищаются.
Охват и ограничения — [EV-102](../agent/verification/EV-102-two-device-pairing.md)
и [ADR-0059](../architecture/decisions/0059-device-host-and-paired-acceptance.md).

## Разрешение названий контейнеров — P06.05.1

`space.resolve_name` и `column.resolve_name` используют прежние регистры
Automerge, строгий version, общий Service/ACL/replay и атомарную запись.
Формат документа, SQLite schema и транспорт не меняются; отдельного списка
вариантов в клиенте нет. [ADR-0066](../architecture/decisions/0066-container-name-resolution.md),
[EV-111](../agent/verification/EV-111-container-name-conflicts.md).
Новый fixture `shell-fixture --serve-conflicts` (либо `--prepare-conflicts`)
создаёт синтетические независимые переименования на двух репликах.
`check-ui-name-conflicts.mjs` входит в полный `ui:check`: desktop/touch,
варианты/отмена/работа с содержимым/устаревшее решение/сохранность после reload.
Для локального APK-checkpoint `check-pairing-app.mjs` поддерживает
`P06_EXCHANGE_UI=1 P06_NAME_CONFLICTS_UI=1`; Lifecycle только через Device,
обычный finally восстанавливает исходный APK и все app files по SHA-256.


## Разрешение текста карточки — P06.05.2

`card.resolve_text` — общий вход Rust/HTTP/IPC/CLI, принимающий итоговые
`title`, `description`, актуальный `card.version` и прежний envelope.
Требуются read/write пространства и существующий текстовый конфликт.
Прежний `CardStore.edit_card` атомарно завершает pending-серию и записывает
текстовую пару/историю вместе с receipt. Обычные изменения conflicted-карточки
не разрешаются; разрешение текста не меняет прочие поля/lifecycle и не
восстанавливает объекты. Формат/SQLite schema 1/protocol 1 прежние.

Сохранение разных независимых решений, поздние изменения, права, restart,
атомарный rollback и общий dispatch проверяются `cards::tests::text_conflicts`
и `commands/text_conflicts.rs`. Общий UI показывает исходный текст вариантов
без интерпретации HTML, выбирает пару явно и сохраняет отправленное намерение
прежним клиентом. `check-ui-text-conflicts.mjs` входит в полный browser runner;
`checkTextExchange` — в настоящий Windows/Android APK runner.
[ADR-0067](../architecture/decisions/0067-card-text-resolution.md),
[EV-112](../agent/verification/EV-112-card-text-conflicts.md).

## Совместная приёмка конфликтов полей — P06.05

`shell-fixture --serve-field-conflicts` (либо `--prepare-field-conflicts`)
создаёт на двух репликах одновременно независимые названия пространства,
колонки и тексты вложенной карточки. `check-ui-field-conflicts.mjs` входит
в полный browser runner: desktop/light и touch/dark, решение карточки до
контейнеров и после них, отмена, границы блокировок, история/ID и reload.

`check-field-conflicts-exchange.mjs` входит в настоящий paired APK runner.
Три порядка разрешения проверяют Windows/Android TLS/CLI, независимые решения
всех трёх объектов, повторную доставку, работу с исправным содержимым,
сохранение назначенного тега и обратные переименования/восстановление текста.
Для ручного APK-checkpoint используются `P06_EXCHANGE_UI=1` и
`P06_FIELD_CONFLICTS_UI=1`; `ANDROID_SERIAL` и `AGENT_DEVICE_COMMAND` берутся
из открытого Device. После проверки checkpoint runner восстанавливает
исходный APK/каждый app file по SHA-256 и очищает собственные OS keys/rules.
Приёмочный стенд не добавляет переключателей в production APK.
Охват приёмки — [EV-113](../agent/verification/EV-113-field-conflicts-acceptance.md).


## Конфликт места карточки — P06.06.1

`card.inspect_placements` и `card.resolve_placement` проходят через общий
Service/ACL/replay. Ядро вычисляет подпись сохранённого места ближайшим
однозначным соседом и принимает только целую сохранённую пару колонки/ранга.
Старые move и блокировки обычных действий сохраняются. Новых таблиц, схем,
протокола или клиентского авторитетного порядка нет.

`shell-fixture --serve-placement-conflicts`/`--prepare-placement-conflicts`
создаёт конфликт между колонками; `--serve-same-column-conflicts` — две
позиции одной колонки. `check-ui-placement-conflicts.mjs` входит в полный
browser runner. `check-placement-exchange.mjs` подключён к обычному paired
APK runner и проверяет оба вида конфликтов, независимые решения, одинаковых
соседей, сохранность и обратные действия. Для ручного Device-checkpoint
используются `P06_EXCHANGE_UI=1` и `P06_PLACEMENT_UI=1`; lifecycle выполняется
через выданный Device командный путь. Production APK не включает стенд.

[ADR-0068](../architecture/decisions/0068-card-placement-resolution.md),
[EV-114](../agent/verification/EV-114-card-placement-conflicts.md). Позиции
колонок описаны ниже; итоговая совместная приёмка P06.06 остаётся отдельной.

## Конфликт позиции колонки — P06.06.2

`column.inspect_positions`/`column.resolve_position` используют тот же
Service/ACL/replay, прежний register `position` и Rank/ID-порядок. Ядро
возвращает подпись позиции соседом, запись принимает сохранённый ранг.
Delete/put в одной транзакции сохраняют новое причинное решение при выборе
наблюдаемого победителя. Карточки не перемещаются и не перезаписываются.

`shell-fixture --serve-column-position-conflicts` и
`--prepare-column-position-conflicts` создают две позиции колонки с карточкой.
`check-ui-column-positions.mjs` включён в полный desktop/touch browser runner;
`check-column-position-exchange.mjs` — в штатный paired APK runner.
Для локального Device-checkpoint: `P06_EXCHANGE_UI=1` и
`P06_COLUMN_POSITION_UI=1`, lifecycle через выданную Device команду.
Обычный production APK не включает приёмочный стенд.

[ADR-0069](../architecture/decisions/0069-column-position-resolution.md),
[EV-115](../agent/verification/EV-115-column-position-conflicts.md).

P06.06.2 также снимает ограничение позиции целевой колонки у `card.restore`
и в списке UI восстановления: спорное место колонки не меняет место карточки
внутри неё. Прежние проверки lifecycle, имени, версии, прав и собственного
состояния карточки сохраняются. Цикл trash/restore проверяется общими
HTTP/IPC/CLI и настоящим APK; карточка возвращается с прежним ID и историей.


## Совместная приёмка мест — P06.06

`--serve-position-conflicts`/`--prepare-position-conflicts` создают конфликт
позиции колонки одновременно с конфликтом места карточки между колонками;
`--serve-same-position-conflicts` — разные места карточки внутри одной колонки.
Другие карточки доступны. Старые fixture-режимы сохраняют прежние данные.

`check-ui-position-conflicts.mjs` входит в полный browser runner: desktop/light
и touch/dark, оба порядка решений, отдельные группы/блокировки, отмена,
сохранность истории, обратные перемещения и reload.
`check-position-conflicts-exchange.mjs` входит в штатный paired APK runner:
оба порядка, независимые одинаковые/разные решения двух устройств, одинаковые
соседи карточек и колонок, stale при правке содержимого, сохранность и обратимость.

Для локального Device-checkpoint используются `P06_EXCHANGE_UI=1` и
`P06_POSITION_CONFLICTS_UI=1`; управление только текущей `device_open` командой.
Production APK не получает тестовых переключателей. Результаты и ограничения:
[EV-117](../agent/verification/EV-117-position-conflicts-acceptance.md).


Парный runner без аргументов выполняет две последовательные изолированные
сессии: `--standard` сохраняет все прежние сценарии полей/мест/подключения,
`--positions` проверяет совместные места. Обе сохраняют обычный полный lifecycle,
права/restart/recovery/revoke/отказы и SHA-256 restoration/OS cleanup. Неуспех или
signal дочерней сессии запрещает общий успех. Позиционный Device-checkpoint
выполняется только в `--positions`; прежние UI-checkpoints — в `--standard`.
Наличие локального `P06_EXCHANGE_UI` сохраняет прежние 600s fixture, значение
`0` отключает только ручной checkpoint. В CI по-прежнему 240s каждой fixture,
общий pairing job остаётся 15m. Разделение не увеличивает эти лимиты.
Для отдельных локальных запусков передавайте `--standard`/`--positions` явно.

## Поиск после обмена — P06.11

`cargo test -p zedone-storage search_exchange -- --nocapture` выполняет
12 матриц двух реплик: оба вида перемещения карточки и шесть порядков решения
имени пространства, места карточки и позиции колонки. Поиск проверяется до
решений, после каждого частичного решения, после решения текста и перезапуска.
Проверяются Unicode-варианты, пустой запрос, сохранение истории
и один результат на карточку. Полный модуль `search`
дополнительно проверяет области, права, replay и отказ записи receipt.

`check-ui-search-conflicts.mjs` входит в прежний `check-ui-browser.mjs --conflicts`:
desktop/touch, поля/имена и оба вида перемещения, отображение общего результата,
отмена просмотра, очистка запроса, частичные решения и reload. Используются
прежние стенды двух реплик без новых переключателей приложения.

Парные `--fields` и `--positions-cross`/`--positions-same` дополнительно
сопоставляют результаты `card.search` на Windows и в настоящем Android APK
до и после решений. Сохраняются прежние лимиты, проверки восстановления APK
и данных, одинаковый API и отсутствие отдельного поискового индекса.
Результаты и границы — [EV-139](../agent/verification/EV-139-search-after-exchange.md).


Восстановление отсутствующего ID после переустановки, его транзакционные и
парные проверки описаны в [отдельной инструкции](reinstallation-recovery.md).
Оно использует общий API и прежний planner; обычное восстановление существующего
пространства сохраняет обязательный страховочный снимок.

Служебный режим и аварийная замена всей базы имеют отдельные полномочия,
внешний журнал и общий API. Проверки описаны в
[инструкции восстановления базы](emergency-recovery.md).


## Первоначальная выдача локального доступа

Команда `installation.setup` проходит через контроллер `Maintenance` и общую блокировку операций. Журнал хранится внутри атомарно заменяемого файла состояния владельца установки. До транзакции журнал содержит исходное намерение и ключ. В конечных состояниях остаётся привязка к операции без ключа. Отсутствие поля журнала в прежних установках блокирует первоначальную выдачу.

SQLite хранит авторитетные прикладные права и подтверждение транзакции. При повторе контроллер проверяет их по исходному намерению. Публикация локальной сессии выполняется под транзакционной проверкой действующего ключа. Состояние прав описано в [ADR-0095](../architecture/decisions/0095-initial-local-access.md).

Просмотр `installation.setup/inspect` в форме — ограниченный по времени несохраняемый запрос через тот же owner transport и Rust-derived response validator. Он не создаёт намерений в localStorage и отменяется при размонтировании формы. Только initialize/cancel и исходный повтор используют durable intention store; отказ сохранения запрещает отправку изменяющей команды.

FIX.26: Rust network client допускает большие ответы пространства, колонок,
карточек, тегов, корзины и истории в том же JSON budget, что и архивы.
Это устраняет отдельные 8 МиБ для согласованного профиля и сохраняет
паритет UI/агента; metadata и sync budgets прежние. Проверки —
[EV-199](../agent/verification/EV-199-large-data-responses.md).
