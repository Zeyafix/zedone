# ADR-0098: политика хранения command_results для чтений и мутаций

Дата: 2026-12-07. Статус: принято разработчиком в рамках DEC-009 ([issue #173](https://github.com/Zeyafix/zedone/issues/173)); дополняет [ADR-0030](0030-command-replay-and-freshness.md) и сохраняет договор [ADR-0008](0008-safe-card-creation-retries.md).

## Причина

На производственной серии `k1` (`nightly 0.1.0.76`, [EV-193](../../agent/verification/EV-193-performance.md)) база SQLite выросла до **4 916 502 528 байтов** (4,92 ГБ), из которых **4 853 343 048 байтов** (98,7%) пришлось на `command_results.result` (6 173 записей) при **20 242 085 байтах** (3 231 запись) исходных изменений Automerge в `changes`.

Разбор сохранённых записей `command_results` по операциям показал:

- **99,66% (4 836 957 518 байтов, 2 937 записей)** составляют ответы операций только для чтения (`space.list`, `space.read`, `card.search`, `card.list`, `column.list`, `space.export`, `card.history`, `card.read`, `tag.list`).
- **0,34% (16 383 599 байтов `result` + 15 322 023 байтов `request`, 3 231 запись)** составляют все изменяющие команды.

Кроме роста файла БД (~240× к объёму сырых данных), запись ответов чтений в `command_results` вынуждала каждое обновление доски UI записывать на диск десятки мегабайт JSON.

При этом [ADR-0008](0008-safe-card-creation-retries.md) требует защиты от повторного исполнения именно для изменяющих команд (чтобы потеря ответа не приводила к дубликатам, повторным версиям истории или отмене позднейших правок). Более поздние модули (`sync.inspect`, `sync.catalog`, `space.backups.inspect`, `space.backups.read`, `backups.folders`, `backups.location.inspect`, `backups.catalog`, `backups.catalog.read`, `space.recovery.inspect`, `space.recovery.read_backup`, `space.recovery.inspect_missing`, `updates.execute(Inspect)`) уже выполняли чтения без записи в `command_results`.

## Решение

### 1. Операции чтения не сохраняют receipts в `command_results`

В `zedone_core::replay` вводятся `execute_read` и `execute_read_as` для всех операций только для чтения:

- Проверяется ненулевой 16-байтный идентификатор команды и непустое имя операции.
- Выполняется полная проверка актуальных учётных данных, прав доступа, отзыва, срока действия и доверенных часов (`with_authorized`, [ADR-0038](0038-trusted-access-time.md)).
- Записи в `command_results` не читаются и не создаются; ответ всегда отражает текущее авторитетное состояние с `replayed: false`.

На `execute_read` / `execute_read_as` переведены все оставшиеся операции чтения:
`access.list`, `access.inspect`, `card.read`, `card.history`, `card.list`, `trash.inspect`, `history.inspect`, `column.read`, `column.list`, `column.inspect_positions`, `invitation.inspect`, `invitation.list`, `pairing.inspect`, `pairing.list`, `card.inspect_placements`, `card.search`, `space.export`, `space.read`, `space.list`, `tag.read`, `tag.list`, `card.inspect_tags`.

`card.history` и `history.inspect` перед чтением сохраняют детерминированное и идемпотентное завершение просроченной (>30 с) серии автосохранения (`settle_card_history`), но не создают запись в `command_results`.

Обновление `access_clock` в `Storage::timed_transact` выполняется при продвижении доверенных часов, сохраняя защиту от отката часов для всех чтений и записей.

### 2. Все изменяющие команды сохраняют полную защиту повтора `ADR-0008` / `ADR-0030`

Все изменяющие команды продолжают выполняться через `replay::execute` / `replay::execute_as`:

- Повтор идентичной команды `(subject, id, request)` возвращает исходный результат с `replayed: true` без повторного действия и без перезаписи позднейших правок/восстановлений.
- Повтор того же `id` с иной операцией или параметрами возвращает `command_mismatch`.
- Устаревшие ещё не выполненные команды отклоняются с `stale_state`.
- Отозванные и истёкшие права отклоняются даже для уже записанного ключа.
- Автоматическое удаление или TTL-вытеснение receipts мутаций по-прежнему запрещено.

### 3. Прозрачное zlib-сжатие записей `command_results` в SQLite

Схема БД v1 (`command_results(key, request, result)`) не меняется. В `zedone_storage` (`WriteContext::record`, `Storage::write_checked`, `ReadContext::recorded`) вводится прозрачное кодирование полей `request` и `result`:

- Используется `flate2` (чистый Rust `rust_backend` / `miniz_oxide`, уже закреплённый в `Cargo.lock`, без `unsafe` и без новых внешних зависимостей), уровень `Compression::fast()`.
- Сжатый payload предваряется 8-байтным префиксом `\0ZEDZLIB` (валидный JSON никогда не начинается с байта `0x00`; сырой payload, гипотетически начинающийся с `\0ZEDZLIB`, всегда оборачивается для однозначности).
- Сжатие применяется для значений длиной от 128 байтов, только если сжатый вид с заголовком короче исходного.
- Чтение полностью обратно совместимо с уже существующими несжатыми записями JSON.
- Распаковка строго ограничена верхним пределом `2 * MAX_ARCHIVE_BYTES + 131_072` байтов (`Read::take(limit + 1)`); повреждённый поток, лишние хвостовые байты или превышение лимита отклоняются как `StorageError::InvalidDatabase` (`ErrorCode::Unavailable`) без повторного исполнения команды.
- Внутренние служебные потребители `command_results` с прямым SQL (`backup_catalog`, `daily_backup`, `emergency`, `migration_backup`, `recovery`, `updates`) сохраняют свой формат и ключи без изменений; `initial_access` использует `WriteContext::record` / `ReadContext::recorded` симметрично.

## Целевая граница роста и границы ответственности

- Рост `command_results` от операций чтения: **0 записей / 0 байтов** независимо от числа обновлений доски, поисков, просмотров истории и экспортов.
- Для полного профиля `k1` (подготовка 1 000 карточек / 2 000 правок / 100 удалений, полная проверка 1 000 историй, `space.export` и 30 циклов UI чтения/изменения) суммарный объём `command_results` (`request + result`) должен оставаться **строго ниже объёма сырых изменений `changes`** (целевой коэффициент амплификации `< 1.0×` против `~240×` до изменения).
- Решение закрывает часть `DEC-009` по росту `command_results`, но не подменяет проверку бюджетов ОЗУ `A61` ([ADR-0019](0019-memory-budgets.md)) и итоговых задержек `BUG-027` / `BUG-028`.
- Сохранён единый API человека и агента (HTTP/CLI/IPC), паритет Windows и Android, обратимость операций и SQLite как единый источник истины.
