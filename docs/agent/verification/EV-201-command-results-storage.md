# EV-201: DEC-009 (#173) — политика хранения `command_results` и прозрачное сжатие мутаций

```yaml
step: DEC-009 / #173
date: 2026-12-07
base_revision: 957653f99aab935673a2aa2b957f96318c0aedd4
branch: fix/dec-009-command-results-growth
goal: "Ограничить рост SQLite от command_results без нарушения безопасного повтора мутаций ADR-0008/ADR-0030."
requirements: [DEC-009, ADR-0008, ADR-0030, ADR-0098]
dependencies_evidence: ["EV-193 / LOG-1209", "ADR-0098"]
scope: ["crates/core/src/replay.rs", "read-only handlers в crates/core/src/", "crates/storage/Cargo.toml", "crates/storage/src/document.rs", "crates/storage/src/lib.rs", "crates/storage/src/clock.rs", "tests", "ADR-0098", "EV-201"]
checks: ["bun scripts/check-product.mjs --host-tests", "cargo test --release -p zedone-storage --lib replay_tests::dec_009_k1_command_results_growth_artifact -- --ignored --exact --nocapture", "native Android checks"]
reverse_and_failure: "Повтор мутаций возвращает исходный результат (replayed=true) без повторного действия и перезаписи позднейших правок; command_mismatch, stale_state, отзыв прав и повреждённый/усечённый/с лишними байтами сжатый receipt дают отказ без повторного выполнения. Несжатые legacy-записи читаются обратно совместимо."
result: "verified locally on Windows; native Android and CI integration pending"
evidence: [ADR-0098, EV-193]
next: "Выполнить native Android проверку и сочетать с FIX.28 (#172/#171) на новом production кандидате."
```

## Изменения

- [ADR-0098](../../architecture/decisions/0098-command-results-storage-policy.md) закрепляет утверждённую разработчиком политику:
  - Все 22 оставшиеся read-only операции (`access.list`, `access.inspect`, `card.read`, `card.history`, `card.list`, `trash.inspect`, `history.inspect`, `column.read`, `column.list`, `column.inspect_positions`, `invitation.inspect`, `invitation.list`, `pairing.inspect`, `pairing.list`, `card.inspect_placements`, `card.search`, `space.export`, `space.read`, `space.list`, `tag.read`, `tag.list`, `card.inspect_tags`) переведены на `zedone_core::replay::execute_read` / `execute_read_as`: свежая проверка прав и доверенных часов сохранена, записи в `command_results` не создаются, возвращается свежее авторитетное состояние с `replayed: false`.
  - Все изменяющие команды сохраняют полную защиту `replay::execute` / `execute_as` без TTL/удаления.
  - В `crates/storage/src/document.rs` и `crates/storage/src/lib.rs` добавлено прозрачное zlib-сжатие (`flate2 1.1.10`, `rust_backend`, префикс `\0ZEDZLIB`, порог 128 байтов, ограничение распаковки `2 * MAX_ARCHIVE_BYTES + 131_072`, проверка `decoder.total_in() == payload.len()`).
  - В `crates/storage/src/clock.rs` `UPDATE access_clock` выполняется только при продвижении доверенных часов.

## Воспроизводимый артефакт (`#173`)

Команда воспроизведения:

```powershell
cargo +1.99.1 test --release -p zedone-storage --lib --locked --offline replay_tests::dec_009_k1_command_results_growth_artifact -- --ignored --exact --nocapture
```

Результат сравнения (`k1`: 1 000 карточек / 3 000 версий / `space.export` 40,49 МБ hex / 30 циклов по 7 UI-чтений):

| Метрика | До (`957653f`, EV-193) | После (`ADR-0098`) | Изменение |
| --- | ---: | ---: | ---: |
| Размер SQLite | 4 916 502 528 байт (4,92 ГБ) | 32 190 464 байт (30,7 МиБ) | −99,35% (152,7×) |
| `command_results` строк | 6 173 | 3 111 | только мутации |
| `command_results.request` | 15 682 321 байт | 1 251 295 байт (1,19 МиБ) | −92,0% (12,5×) |
| `command_results.result` | 4 853 343 048 байт (4,85 ГБ) | 1 596 604 байт (1,52 МиБ) | −99,97% (3 040×) |
| Добавлено чтениями (`space.export` + 210 чтений) | 4 836 957 518 байт (4,84 ГБ) | 0 байт (0 строк) | −100% |
| Сырые `changes` | 20 242 085 байт (3 231 строк) | 20 221 185 байт (3 111 строк) | сопоставимо |
| Коэффициент `command_results / changes` | 240,54× | 0,141× | < 1,0× |
| Повтор мутации после restart (`replayed=true`) | — | пройден | подтверждено |
| Отказ `command_mismatch` на мутации | — | пройден | подтверждено |

## Прочие проверки

- `bun scripts/check-product.mjs --host-tests`: **passed** (30/30 comment-policy, все клиентские тесты, `rustfmt`, `clippy -D warnings`, 461 `zedone-storage` + 63 `commands` + 35 `zedone-adapters` + 32 `zedone-core` + 8 `contract` + 6 `installation_cleanup` + 4 `maintenance` + 3 `installation_setup`, 1000-card search probe, OpenAPI/TypeScript/Ajv/type-errors).
- `compressed_command_results_roundtrip_legacy_compat_and_corruption_refusal`: **passed** (малые/сжатые/magic-prefixed payload, чтение legacy JSON, отказ хвостовым байтам и усечённому/повреждённому zlib без повторного исполнения).
- `read_commands_never_persist_command_results_and_mutation_receipts_stay_safe`: **passed**.
- Ограничение: нативные Android-проверки и полный production CI ещё не пройдены в этом локальном срезе.
