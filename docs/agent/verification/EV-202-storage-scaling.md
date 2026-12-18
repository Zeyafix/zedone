# EV-202: BUG-028 — устранение квадратичной деградации одиночных операций хранилища (#172)

## Рабочая карточка

```yaml
step: FIX.28
issue: "#172"
base_revision: 957653f99aab935673a2aa2b957f96318c0aedd4
branch: fix/bug-028-storage-scaling
goal: "Устранить квадратичную деградацию одиночных операций записи и чтения истории при росте пространства, чтобы полная подготовка и проверка профилей k1, k5-single и k5-multi через общий API укладывались в бюджет 600 с."
requirements: [T12, A36, A61]
scope:
  - "Ограниченный по памяти LRU-кэш документов в потоке zedone-storage (DocumentCache) с инвалидацией через PRAGMA data_version и TEMP-триггеры (_zedone_doc_gen)"
  - "Инкрементальный индекс пространства (SpaceIndex) для детерминированных хешей версий, членства карточек в колонках, максимального номера истории, O(1)-вычисления порядка добавления и точных векторных часов"
  - "Легковесные методы space_state и column_state в zedone-core и zedone-storage для проверок статуса без полной пересборки снимков"
  - "Единый проход сборки тегов, карточек и колонок в spaces::snapshot_indexed без дублирующих обходов"
checks:
  - "bun run check:comments"
  - "bun scripts/check-product.mjs --host-tests"
  - "cargo +1.99.1 test -p zedone-storage --lib --locked --offline cache_tests -- --nocapture"
  - "cargo +1.99.1 test --release -p zedone-storage --lib --locked --offline profile_tests::bug_028_k1_baseline_comparison -- --ignored --exact --nocapture"
  - "cargo +1.99.1 test --release -p zedone-storage --lib --locked --offline profile_tests::bug_028_end_to_end_scaling_budget -- --ignored --exact --nocapture"
reverse_and_failure: "Все операции обратимы (создание/удаление в корзину/восстановление/очистка); откат транзакций на контрольных точках AfterWork/AfterChanges/BeforeCommit, StaleState и паника не оставляют грязного состояния в кэше; внешняя запись SQLite и прямой SQL-изменение changes немедленно инвалидируют кэш."
result: "passed (host verification; cross-platform Android verification executes in combined build)"
evidence: [EV-193, EV-201, ADR-0019, ADR-0020]
```

## Причины дефекта на базовой ревизии `957653f`

Профилирование релизной сборки на базовой ревизии `957653f` выявило четыре независимые причины квадратичного роста времени одиночных команд API:

1. Полная повторная загрузка `ReadContext::document` из SQLite (чтение всех `changes`, `Change::from_bytes`, проверка SHA-256 и `Automerge::apply_changes`) на каждой транзакции (`176.1 мс` на 1 000 карточек / 3 124 изменения).
2. Избыточные полные пересборки `space_snapshot` (`686.7 мс`) и `column_snapshot` (`339.8 мс`) ради проверки `state == Active`, а также повторная сборка всех `CardSnapshot` для вычисления `ordering::append` в `create_card` и двойная сборка карточек в `spaces::snapshot`.
3. Многократное декодирование всех операций Automerge в деревья `serde_json::Value` (`domain_projections` `96.9 мс`, `history_projections` `102.4 мс`) с повторной канонизацией для вычисления `StateVersion`.
4. Повторные полные обходы графа изменений (`get_changes_meta` + BFS) и `graph.keys(ROOT)` внутри циклов по карточкам для проверок `has_independent_edit`, `activated_across_purge`, `has_container_group` и флагов восстановления.

## Реализованные изменения

- `crates/storage/src/document.rs`, `crates/storage/src/lib.rs`, `crates/storage/src/clock.rs`: добавлен ограниченный `DocumentCache` (`MAX_CACHED_SPACES = 16`, `MAX_CACHED_BYTES = 128 MiB`) в потоке `zedone-storage`. Изменяемое пространство переносится из кэша в локальный буфер транзакции без клонирования и возвращается в кэш только после успешного `tx.commit()`. Инвалидация при внешних или прямых SQL-изменениях гарантируется совместной проверкой `PRAGMA data_version` и временной таблицы `temp._zedone_doc_gen` с `TEMP TRIGGER` на `documents` и `changes` (невидимой для `sqlite_schema` и участвующей в `SAVEPOINT`).
- `crates/storage/src/space_index.rs`: добавлен инкрементальный `SpaceIndex`, синхронизируемый только по новым изменениям (`graph.get_changes(&self.applied_heads)`). Поддерживает ленивые криптографические дайджесты корней/неизвестных корней/тегов/пространства, индекс принадлежности карточек колонкам, максимальный `sequence` истории, ссылки тегов, флаги наличия `purge_boundary`/`restored_conflict`/`retired_by_restore`, O(1)-состояние добавления в колонку и точные векторные часы с откатом к BFS при нелинейных последовательностях актора.
- `crates/core/src/spaces.rs`, `crates/core/src/columns.rs` и вызывающие модули `crates/core/src/`: добавлены методы по умолчанию `space_state` и `column_state`; проверки родительских статусов переведены с полной сборки снимков на легковесную проверку состояния.
- `crates/storage/src/spaces.rs`, `crates/storage/src/cards.rs`, `crates/storage/src/cards/deletion.rs`, `crates/storage/src/card_history.rs`, `crates/storage/src/columns.rs`, `crates/storage/src/tags.rs`, `crates/storage/src/tags/convergence.rs`, `crates/storage/src/tags/convergence/lifecycle.rs`, `crates/storage/src/tags/name_groups.rs`, `crates/storage/src/recovery_flags.rs`: переведены на `SpaceIndex` и однопроходную сборку снимков.

## Воспроизводимые результаты (релизная сборка, `--release`)

### Сравнение `k1` до и после (`profile_tests::bug_028_k1_baseline_comparison`)

| Операция при `N = 999` карточек (`k1`) | База `957653f` | После (`fix/bug-028-storage-scaling`) | Ускорение |
|---|---:|---:|---:|
| `card.create` | `3885.0 мс` | `4.25 мс` | `~914×` |
| `card.edit` | `3950.5 мс` | `2.37 мс` | `~1669×` |
| `card.trash` | `3360.6 мс` | `2.29 мс` | `~1468×` |
| `card.history` (2 версии) | `1801.3 мс` | `1.74 мс` | `~1034×` |
| `card.history` (11 версий) | `1564.7 мс` | `3.70 мс` | `~423×` |
| `ReadContext::space` (тёплый кэш) | `176.1 мс` | `0.0053 мс` | `~33225×` |
| `spaces::snapshot` (1×) | `686.7 мс` | `66.1 мс` | `~10.4×` |
| `columns::snapshots` (1×) | `339.8 мс` | `66.4 мс` | `~5.1×` |
| `cards::snapshots` (1×) | `203.3 мс` | `64.6 мс` | `~3.1×` |
| Конкурентный 5-read batch (холодный, до `#173`) | `5598.6 мс` | `883.0 мс` | `~6.3×` |
| Конкурентный 5-read batch (тёплый, до `#173`) | `5259.5 мс` | `718.7 мс` | `~7.3×` |

Рост времени `card.create` от `N = 50` до `N = 999`: на базе `108.5 мс → 3885.0 мс`, после исправления `2.42 мс → 4.25 мс`.

### Полный сквозной прогон бюджета 600 с (`profile_tests::bug_028_end_to_end_scaling_budget`)

Каждый профиль выполняется настоящими одиночными командами API (`space.create`, `column.create`, `card.create`, `card.edit`, `card.trash`, `card.restore`) с последующей проверкой идемпотентного повтора (`replay`), `command_mismatch`, `stale_state`, обратимости корзины, полного холодного перезапуска, конкурентного 5-read обновления и сверкой всех карточек и всех версий истории.

| Профиль | Пространства × карточки | Проверено версий | Подготовка | Полная проверка | Итого (бюджет 600 с) | Холодный 5-read batch |
|---|---:|---:|---:|---:|---:|---:|
| `k1` | `1 × 1000` | `3000` | `9.71 с` | `3.30 с` | `13.03 с` | `890.2 мс` |
| `k5-single` | `1 × 5000` | `7000` | `23.72 с` | `17.46 с` | `41.20 с` | `4581.1 мс` |
| `k5-multi` | `5 × 1000` | `7000` | `20.08 с` | `11.11 с` | `31.21 с` | `1730.0 мс` |

## Проверочные прогоны

- `bun run check:comments`: пройден (`592` файла без комментариев).
- `bun scripts/check-product.mjs --host-tests`: пройден полностью (`30/30` тестов комментариев, `28/28` клиентских тестов, `rustfmt`, `clippy --all-targets --all-features -- -D warnings`, `464` unit-теста `zedone-storage` + все тесты `zedone-core` и `zedone-adapters`, проба поиска по 1 000 карточек, OpenAPI/TypeScript/Ajv проверки).
- `cargo +1.99.1 test -p zedone-storage --lib --locked --offline cache_tests -- --nocapture`: `5/5` пройдены (инвалидация по внешней записи SQLite, инвалидация по прямому SQL, безопасность откатов/паник, совпадение тёплого кэша и холодного перезапуска при многоакторных конфликтах и тегах, точность порядка добавления после переносов и очистки).
