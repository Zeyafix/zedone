# EV-237 — FIX.38: первопричина и исправление Linux-отказа `tls_incomplete_command_body_keeps_connection_deadline` (GAP-064)

```yaml
step: FIX.38
gap: GAP-064
date: 2026-12-18
branch: fix/gap-064-tls-deadline-test
base_revision: "067a623c56e987f48179d8c63081fbb47428c703 (nightly после интеграции PR #193 / P09.02; продуктовое дерево идентично 2b552b7d)"
goal: "Установить точную причину одиночного Linux-отказа snapshots::tls_incomplete_command_body_keeps_connection_deadline (EV-217 / CI 4342539), разделить виртуальные часы, планирование сервера и доставку закрытия сокета ограниченным экспериментом и исправить тест без ослабления сроков 15/60 с и без изменения продуктового кода."
requirements: [T16]
dependencies_evidence:
  - "EV-217: исходный Linux CI-отказ на 4342539 (Prototype foundation 48298006264, ci-original-failed.log:217-218), 30 повторов и реальный 15,009 с контроль на Windows"
  - "EV-236 + PR #193 (544b3a7c -> nightly 067a623c, 4/4 обязательных gate SUCCESS): P09.02 переведён в done"
scope:
  - "crates/adapters/tests/commands/snapshots.rs"
  - "docs/agent/verification/EV-237-fix-38-tls-deadline-test.md, docs/agent/plan-journal.md, docs/agent/work-queue.md"
checks:
  - "Ограниченный разделительный эксперимент (docs/reports/fix-38/experiment-windows.log): планирование advance(16s) vs sleep(16s), воспроизведение отказа RED при задержке доставки TCP FIN 2 мс, GREEN при 2/50 мс, отрицательные контроли (< 15 с и незакрывающийся сервер) и положительный контроль по реальным часам (~15,007 с)"
  - "bun run check:comments (595 файлов) и bun run scripts/package-notices.mjs (521 компонент)"
  - "30/30 повторов snapshots::tls_incomplete_command_body_keeps_connection_deadline на Windows"
  - "bun scripts/check-product.mjs --host-tests (Windows: 678 тестов Rust + 1 изолированная проба поиска + 30 тестов комментариев + 33 теста клиента + fmt/clippy/контракты)"
  - "bun scripts/check-product.mjs --android-runtime на эмуляторе Android 13 x86_64 через Device (675 нативных тестов Rust + 1 проба поиска + парные TLS/pairing-пробы Windows <-> Android + сверка OpenAPI) и 20/20 нативных повторов целевого теста"
reverse_and_failure: "Подтверждены: отрицательный контроль сохранения соединения до 15 с (started + 14 с -> !server_dropped и 209,4 мс реального ожидания без закрытия в эксперименте); отрицательный контроль при незакрывающемся сервере (ошибка Elapsed спустя 1 012,6 мс реального времени — проверка не ослаблена); временный файл эксперимента удалён, продуктовый код/API/сроки 15 и 60 с не изменялись, эмулятор выключен через Device."
result: "verified локально в ветке fix/gap-064-tls-deadline-test (без commit, push, PR и удалённого Linux CI). GAP-064 переведён в in_progress до фактического Linux CI и интеграции PR в nightly."
evidence:
  - "Локальные протоколы эксперимента, Windows host-tests и нативного Android runtime сохранены в игнорируемом каталоге docs/reports/fix-38/."
next: "По поручению разработчика опубликовать PR fix/gap-064-tls-deadline-test в nightly, подтвердить фактический Linux CI (Prototype foundation / linux-checks (product) и все обязательные gates) и интегрировать FIX.38 для закрытия GAP-064 (resolved), затем выполнить итоговую сверку P09.03."
```

## Сверка интеграции P09.02

Проверена интеграция [PR №193](https://github.com/Zeyafix/zedone/pull/193)
(`test/p09-02-nightly-92`, head `544b3a7c46c7970dbcd7c312aca3f223e7431a01`) в `nightly`
коммитом `067a623c56e987f48179d8c63081fbb47428c703` (`2026-12-17T11:18:37Z`): все четыре
обязательных gate CI (`check (ubuntu-24.04)`, `check (windows-2025)`,
`environment (windows-2025)`, `android`) завершились `SUCCESS`, а `git diff 2b552b7d..067a623c`
затронул только 3 документа приёмки (`plan-journal.md`, `EV-236`, `work-queue.md`), сохранив
продуктовое дерево побайтово идентичным `2b552b7d` (подписанный Nightly `0.1.0.92`). Шаг
`P09.02` переведён в `done`.

## Установленная причина Linux-отказа GAP-064

Сопоставление сохранённого лога отказа `docs/reports/p09-01/delivery-4342539/ci-original-failed.log`
(строки 217–218), кода теста `crates/adapters/tests/commands/snapshots.rs:120-162`, серверного
обработчика `crates/adapters/src/network.rs:232-258` и реализации `tokio 1.54.1`
(`src/time/clock.rs:270-281`, `src/runtime/time/mod.rs:259-279`,
`src/runtime/scheduler/current_thread/mod.rs:825-865`) выявило две взаимосвязанные ошибки
использования виртуальных часов в тесте (при полностью корректной работе продуктового
`serve_connection` с `CONNECTION_TIMEOUT = 15` с):

1. **Приостановка часов и автопродвижение во время реального ожидания сокета (решающая причина):**
   В прежнем тесте `tokio::time::resume()` вызывался *после*
   `tokio::time::timeout(Duration::from_secs(1), tls.read_to_end(&mut response)).await`.
   На однопоточном runtime `#[tokio::test]` при активном `tokio::time::pause()` функция
   `TimeDriver::park_thread_timeout()` вызывает `park_timeout(Duration::ZERO)` (неблокирующий
   `epoll_wait(..., 0)` / IOCP poll с нулевым ожиданием) и, если событие EOF/FIN на клиентском
   сокете ещё не доставлено ядром к этому моменту (например, при отложенной обработке
   loopback `NET_RX_SOFTIRQ` в `ksoftirqd` под параллельной нагрузкой Linux CI), мгновенно
   автопродвигает виртуальные часы на `+1 000` мс за `< 1` мс реального времени и возвращает
   `Err(Elapsed)` с паникой `"Incomplete body outlived the connection deadline"`.
   Это напрямую объясняет временные метки исходного отказа в `ci-original-failed.log`:
   предыдущий тест завершился в `12:15:50.101Z`, а `tls_incomplete_command_body_keeps_connection_deadline`
   упал в `12:15:50.171Z` (через ~`70` мс суммарного времени на весь тест — без 1 с реального
   ожидания).
2. **Порядок планирования после `tokio::time::advance(16s).await` (усугубляющий фактор):**
   `tokio::time::advance()` увеличивает виртуальное время и вызывает `yield_now().await`,
   после чего `current_thread::block_on` первым опрашивает корневую задачу теста и лишь затем
   вынимает пробуждённую задачу `serve_connection` из `core.tasks`. В результате первый опрос
   `tls.read_to_end()` *всегда* заставал серверный сокет ещё не закрытым и гарантированно
   регистрировал 1-секундный таймер в состоянии паузы часов.

## Разделительный эксперимент (RED -> GREEN и контроли)

На временном диагностическом наборе (удалён после замеров; полный протокол сохранён в
`docs/reports/fix-38/experiment-windows.log`, продуктовый код не изменялся) раздельно
проверены все три фактора:

| Сценарий эксперимента | Наблюдаемый результат | Вывод |
| --- | --- | --- |
| `EXP1` (`advance(16s)` vs `sleep(16s)`) | После `advance(16s)`: `dropped_immediately_after = false`; после `sleep(16s)`: `dropped_immediately_after = true` | `advance()` возвращает управление тесту до срабатывания и закрытия сокета в `serve_connection`; `sleep()`/auto-advance гарантирует завершение `serve_connection` до пробуждения теста |
| `EXP2` RED: прежняя схема `pause -> advance(16s) -> timeout(1s, read) -> resume` при задержке доставки FIN `2` мс | `dropped_before_read = false`, `dropped_after_read = true`, `closed_ok = false` (`Err(Elapsed)`), **`wall_ms = 0,122` мс**, `tokio_ms = 1 001,000` мс | Детерминированно воспроизведён точный отказ Linux CI при исправном сервере |
| `EXP2` RED: `sleep(16s)`, но `resume()` оставлен после `timeout(1s, read)` (задержка FIN `2` мс) | `dropped_before_read = true`, `closed_ok = false` (`Err(Elapsed)`), **`wall_ms = 0,043` мс**, `tokio_ms = 1 001,000` мс | Даже после закрытия сокета сервером пауза часов убивает реальный 1 с таймаут ожидания FIN за доли миллисекунды |
| `EXP2` GREEN: `pause -> sleep(16s) -> resume -> timeout(1s, read)` при задержке FIN `2` мс и `50` мс | `dropped_before_read = true`, `closed_ok = true` (`UnexpectedEof`, `response_len = 0`), `wall_ms = 2,494` мс и `50,100` мс | После `resume()` ожидание `timeout(1s)` использует реальные часы ОС и надёжно дожидается доставки FIN |
| `EXP3A` (отрицательный + положительный контроль границы 15 с) | На `13` с: `dropped_at_13s = false`, реальное ожидание `209,392` мс без закрытия (`Err(Elapsed)`); после `+3` с (`> 15` с): `dropped_at_16s = true`, `closed_after_15s = true`, `response_len = 0` | Соединение не обрывается раньше 15 с и закрывается сразу после 15 с |
| `EXP3B` (отрицательный контроль: сервер не закрывает соединение) | `closed = Err(Elapsed)`, **`wall_ms = 1 012,642` мс** | Исправленный тест реально выжидает 1 с и ловит нарушение срока |
| `EXP3C` (положительный контроль по реальным часам без `pause()`) | `closed_ok = true` (`UnexpectedEof`), **`wall_s = 15,007` с**, `response_len = 0` | Продуктовый `CONNECTION_TIMEOUT = 15` с работает точно без виртуальных часов |

## Внесённое исправление

В [snapshots.rs](../../../crates/adapters/tests/commands/snapshots.rs#L119-L176)
(`tls_incomplete_command_body_keeps_connection_deadline`) без изменения продуктового кода,
контрактов и пределов `15` с / `60` с:
- добавлен флаг освобождения запроса `DropFlag` в middleware теста;
- фиксируются монотонные `started` (до подключения, `<= t_accept`) и `paused_at` (после
  `headers_received` и `tokio::time::pause()`, `>= t_accept`);
- с помощью `tokio::time::sleep_until(started + 14s)` проверяется, что сервер не закрыл
  соединение до 15-секундного срока (`!server_dropped`);
- с помощью `tokio::time::sleep_until(paused_at + 16s)` автопродвижение сначала доводит до
  завершения таймер `serve_connection` (`deadline <= paused_at + 15s`) и освобождение сокета
  (`server_dropped == true`), и только затем пробуждает задачу теста;
- `tokio::time::resume()` вызывается *до* `tokio::time::timeout(Duration::from_secs(1), tls.read_to_end(&mut response)).await`,
  поэтому чтение EOF использует реальные часы ОС (до 1 с) и не подвержено 0-миллисекундному
  автопродвижению.

## Результаты локальных проверок

| Проверка | Платформа | Результат |
| --- | --- | --- |
| `bun run check:comments` | Windows | PASS (`595` исходных файлов, `0` комментариев) |
| `bun run scripts/package-notices.mjs` | Windows | PASS (`521` сторонний компонент) |
| `cargo +1.99.1 test -p zedone-adapters --test commands ... tls_incomplete_command_body_keeps_connection_deadline` × 30 | Windows | PASS (`30/30`, `0,03–0,04` с каждый) |
| `bun scripts/check-product.mjs --host-tests` | Windows | PASS (`4м 39с`: `30` тестов комментариев, CI routing/guards, `33` теста клиента, `cargo fmt --check`, `clippy -D warnings`, `678` тестов Rust + `1` изолированная проба поиска `135` мс, OpenAPI/TS/Ajv контракты и `11` type-error проверок) |
| `bun scripts/check-product.mjs --android-runtime` (эмулятор Android 13 `x86_64`, Device) | Android (`x86_64`, ядро Linux) | PASS (`6м 17с`: `675` нативных тестов Rust включая `tls_incomplete_command_body_keeps_connection_deadline` + `1` проба поиска `139` мс + парные TLS 1.3 и pending-pairing пробы Windows ↔ Android + равенство `export-contract` с хостом) |
| 20 последовательных запусков `commands --exact snapshots::tls_incomplete_command_body_keeps_connection_deadline` | Android 13 `x86_64` (Device) | PASS (`20/20`, временный каталог на устройстве очищен, эмулятор выключен через Device) |

## Ограничения

- Изменение проверено локально на Windows и нативном Android 13 `x86_64` (без `commit`, `push`,
  PR и удалённого Linux CI).
- Окончательное закрытие `GAP-064` (`resolved`) и перевод `FIX.38` в `done` выполняются после
  публикации PR в `nightly` и подтверждения фактического Linux CI (`Prototype foundation` /
  `linux-checks (product)` и всех обязательных gates).
