# ADR-0101 — Быстрый стартовый допуск базы и ускорение загрузки доски

Дата: 2026-12-14. FIX.46 / GAP-066. Уточняет [ADR-0035](0035-schema-migrations-and-startup.md) и [ADR-0036](0036-migration-safety-and-recovery.md) в части производительности стартовых проверок больших баз.

## Причина

На физическом Galaxy A32 (Android 13 arm64) при профилировании [EV-229](../../agent/verification/EV-229-nightly-89.md) холодный запуск `app.zedone.nightly` (каталог данных 3,33 ГБ) до меню пространств занимал 139,7–178,3 с (до доски — 154,7–186,9 с) с разрывом полных выборок памяти до 159,6 с. На локальной `app.zedone.local` (1,53 ГБ, два `k5`) холодный запуск до меню занимал 29,68 с, а открытие доски `k5` — 15,24 с.

Профилирование на реальном Galaxy A32 (565 MiB `heavy.db`, 14 пространств, 122 440 изменений) и на `app.zedone.local` выявило пять независимых узких мест:

1. **Двойное полное сканирование SQLite на каждом обычном открытии.** `Storage::open` (выполняемый на Android синхронно в `tauri::Builder::setup()` до создания WebView) запускал `PRAGMA quick_check` + `PRAGMA foreign_key_check` в `preflight_with` и затем `PRAGMA integrity_check` + `PRAGMA foreign_key_check` в `startup::initialize`. На зашифрованном flash FBE при базе больше свободного page cache оба прохода перечитывали всю базу (~24 с на проход для 565 MiB и ~140–160 с на 3,33 ГБ), блокируя создание WebView. В [ADR-0036](0036-migration-safety-and-recovery.md) производительность стартовых проверок больших баз была явно отложена.
2. **Конкуренция фоновых задач на старте.** Поток `zedone-storage` имел единую FIFO-очередь, а фоновые `daily_backup`, `device_control` и `updates` стартовали сразу, конкурируя с первыми пользовательскими `space.list`/`space.read`. Дополнительно `daily_backup::daily_tick` вычислял `revision()` на потоке `zedone-storage`.
3. **Промахи `summary_cache` после импорта/правок и чтение `length(bytes)`.** Ни `space.import`, ни `flush_document` не обновляли кэш метаданных `space.list`, из-за чего первый `space.list` после 14 импортов пересобирал графы за 48,0 с. Кроме того, `document_fingerprint` `v2` запрашивал `length(bytes)` из `changes`.
4. **Многопроходная однопоточная загрузка `k5`.** `load_space_with_threshold` выполнял три прохода (подсчёт байтов, чтение префиксов заголовков, 34 573 точечных `SELECT` по хешу) и однопоточные `Change::from_bytes`, `decode`, `decoded.clone()`, `op_digest` SHA-256 и `Automerge::apply_changes` (~9,1 с), а `cards::snapshots_with_tags` делал ~13 отдельных B-tree-поисков Automerge на каждую из 5 000 карточек.
5. **Дублирование 25 МиБ `column.contents` в `space.read`.** При открытии доски `k5` ответ `space.read` весил 50,0 МиБ JSON (по 25 МиБ в `contents.cards` и повторно в `contents.columns[*].contents`), после чего `SpacesView.vue` немедленно обнулял `column.contents`.

## Решение

### 1. Быстрый стартовый допуск текущей схемы (`Registry::admit_current`)

При обычном открытии базы текущей версии схемы (`known.version == current.version`) без незавершённого `migration_backup::publication::has_commit_witness`:
- Выполняются строгая проверка `application_id`/`user_version`, точного DDL `sqlite_schema`, `access_clock`, а также проверка границ файла и заголовка SQLite (100-байтовый заголовок `db_size_in_pages` при пустом/отсутствующем `-wal`, `page_count`, `page_size`, `freelist_count`).
- Для всех малых управляющих таблиц выполняются `PRAGMA quick_check(table)` и `PRAGMA foreign_key_check(table)`.
- Для больших таблиц (`changes`, `sync_incoming`, `command_results`) вместо полного сканирования всех страниц выполняются:
  - точная O(число уникальных ключей) skip-scan проверка внешних ключей (`changes.space -> documents.space`, `sync_incoming.(space, pairing) -> sync_selections.(space, pairing)`) по первичному индексу;
  - граничные пробы `ORDER BY ... LIMIT 1` и `ORDER BY ... DESC LIMIT 1`.
- Во время миграций схемы (`known.version != current.version`) и при наличии `commit_witness` сохраняется прежняя полная проверка `PRAGMA integrity_check` + `PRAGMA foreign_key_check` до и после перехода.
- Схема `v1.sql`, `PRAGMA journal_mode = WAL`, `PRAGMA synchronous = FULL`, `PRAGMA foreign_keys = ON`, защита от модификации повреждённой/чужой базы до допуска и криптографическая проверка `change.hash() == stored_hash` при каждом чтении пространства не меняются.

### 2. Двухуровневая очередь `zedone-storage` и фоновая уступка

- Воркер `zedone-storage` разделяет очередь на `foreground` и `background`: пока есть любая пользовательская/API-команда, фоновые задачи (`daily_backup`, `updates`, `cleanup_backup_location`, отложенный `wal_checkpoint`) уступают ей. `shutdown()` гарантированно дренирует обе очереди.
- Вычисление `daily_backup::revision()` и проверка `policy.begin()` вынесены с потока `zedone-storage` в `spawn_blocking` на отдельном read-only WAL-соединении.
- Автоматические циклы резервных копий и обмена (`adapters::backups`, `adapters::device_control`) уступают 2 с при старте приложения (при явном `trigger` или `shutdown` срабатывают немедленно).

### 3. Коммутативный `summary_cache` v3

- Отпечаток `summary_cache` переведён на коммутативный мультимножественный дайджест `v3` только по `SELECT hash FROM changes WHERE space = ?1` без `length(bytes)`, с хранением `{ summary, sum, count }`.
- Крупные импорты (`>= 256` изменений или `>= 1` МиБ) записывают `summary_cache` в `persist_prepared_import` из уже выполняемого фонового потока валидации (`validate_compact_entries`) без повторного построения графа и без добавления служебных строк для малых тестовых пространств.
- `flush_document` инкрементально обновляет уже существующую запись `summary_cache` (или создаёт её для пространств `>= 1` МиБ) за O(число вставленных изменений).
- При чтении валидная запись формата `v2` из прежних установок проверяется по `v2`-отпечатку и переводится в `v3` на месте без пересборки Automerge-документа; любое внешнее изменение SQLite в `changes` детерминированно инвалидирует кэш.

### 4. Однопроходная параллельная загрузка пространства и `map_range`

- `load_space_with_threshold` и `load_compacted_space` читают `changes WHERE space = ?1` за один последовательный проход, перекрывая чтение SQLite с параллельным декодированием пакетов (до 8 потоков).
- Предвычисление дайджестов операций `precompute_op_entries` выполняется на рабочих потоках **до** обнуления описаний, сохраняя побитовую идентичность `StateVersion` на подлинных текстах. Описания локально созданных объектов истории и уже перезаписанные `pred` освобождаются сразу в потоке сканирования.
- `SpaceIndex` поддерживает двухфазный приём (`ingest_decoded_precomputed_begin`/`finish`), позволяя передать `decoded` в `Change::from(decoded)` без `.clone()`, и не выделяет лишних строк для повторяющихся корневых имён. Применение пакетов в `Automerge::apply_changes` выполняется в конвейерном потоке параллельно с индексацией. При наличии orphan changes сохраняется откат к полной загрузке.
- `cards::snapshots_with_tags` и `tags::assignments_from_map` переведены на однопроходное чтение `Automerge::map_range` с откатом к `get_all` только при `item.conflict == true`.

### 5. Необязательный параметр `include_column_contents` в `space.read`

- В `core::spaces::ReadSpace` добавлено необязательное поле `include_column_contents: Option<bool>` (по умолчанию `true` — полная обратная совместимость).
- При `include_column_contents: false` хранилище не клонирует и не сериализует `contents.columns[*].contents`, но вычисляет по ссылкам на `cards` те же самые `column.version`, `state`, `empty`, `deletion_groups`, `positions`, а все карточки возвращаются один раз в `contents.cards`.
- Контракт `api/openapi.json`, `api/schema.d.ts` и `api/validate-response.js` перегенерированы из Rust; человек (UI) и AI-агент используют один и тот же параметр.
- `SpacesView.vue` передаёт `include_column_contents: false` при открытии доски, `trash.purge`/`trash.resolve_purge` и `card.restore`, сохраняя полный `space.read` для диалогов `TrashScope` корзины/восстановления контейнера.

## Последствия и ограничения

- На реальном Galaxy A32:
  - На 565 MiB `heavy.db` (14 пространств): `Storage::open` сократился с ~48 с до **0,020–0,105 с**, холодный `space.list` после `v3` — **0,51–2,30 с** (было 48,0 с), `space.read k1` — **0,595 с** (5,0 МиБ), `space.read k5` — **4,915 с** (25,0 МиБ, из кэша **0,424 с**).
  - На `app.zedone.local` (1,53 ГБ, два `k5`) через Device: холодный запуск до меню сократился с **29,68 с** до **2,90–3,16 с** (первый запуск после обновления с миграцией `v2 -> v3` — 10,24 с), открытие доски `k5` — с **15,24 с** до **6,49–6,94 с**, сквозной холодный запуск до доски `k5` — **9,97 с**.
- Быстрый стартовый допуск намеренно не сканирует overflow-страницы `changes` на открытии: повреждённые байты отдельного изменения обнаруживаются при чтении/экспорте/проверке этого пространства (`change.hash() != stored_hash`) и при полной проверке миграций (`PRAGMA integrity_check`).
- Проверка на подписанной сборке Nightly 0.1.0.90 для Windows и Galaxy A32 завершена. Разработчик снял порог времени запуска. Итоги закрытия `GAP-066` приведены в [EV-231](../../agent/verification/EV-231-nightly-90.md). Результаты локальных проверок зафиксированы в [EV-230](../../agent/verification/EV-230-gap-066-startup.md).
