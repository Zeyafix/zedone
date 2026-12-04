# EV-184: атомарное хранилище первоначального доступа

Дата: 2026-12-04. Шаг P08.07.2.1; GAP-060, T11/A08.
Статус: P08.07.2.1 done; PR160/head7d305e6 интегрирован nightlyc09cba6.

LOG-1111: полный PR CI37:36 SUCCESS/1 expected skip/required4 SUCCESS,
feedback пуст. Native merge с expected head → nightlyc09cba6, tree473da7ca
равен checked head; ветка сохранена, watch off. Все3 workflows success,
Android attempt2/остальные attempt1; полные metadata/jobs/ZIP/CRC/SHA сохранены.
Tags/три SHA-restorations/OS-key/rule/outer cleanup passed.18 Android jobs
сохранили исходные timestamps: повторились только tags+gate. Прежний вывод
LOG-1109 о полном rerun по новым IDs ошибочен; initial15m/GAP-048 сохранён.
Далее .2.2.1/EV-185 в отдельной ветке от merge; общий setup пока закрыт.

LOG-1110: Linux/Windows/environment required gates3 SUCCESS; PR readback
35 success/1 pending/0 failed. Pending Android tags recovery и итоговый
android gate ещё не приняты. Host/environment attempt1 completed/success,
jobs14 SUCCESS и2 SUCCESS/1 expected legacy skip; metadata/jobs/полные ZIP/
CRC/SHA сохранены, native Linux gate RESULT=success подтверждён. Feedback
пуст/behind0/mergeable; merge/.2.2 ожидают полного CI. Ниже история.

LOG-1109: два required gates (environment/Windows aggregate) SUCCESS;
native Windows gate подтвердил ROUTING/RESULT=success. Full PR readback
32 success/3 pending/0 failed: Linux conflicts/prototype-ui и Android tags
ещё pending, итоговые Linux/Android gates не приняты. Android attempt2,
host attempt1 in_progress. Native recovery фактически переисполняет весь
Android workflow с новыми job IDs; запрос единственный, новых повторов нет.
Feedback пуст/behind0/mergeable, source head7d305e6 прежний; merge и .2.2
ожидают полного применимого CI. Ниже история.

LOG-1108: initial Android47300915444 attempt1 cancelled по tags15m0s;
strict android aggregate failed на RESULT=cancelled. Два tag child suites
завершили restoration/cleanup, третий отменён до финального восстановления;
полный tags/Android CI не принят. Остальные18 Android jobs SUCCESS.
Полные metadata/jobs/annotations/ZIP430 entries/CRC/SHA сохранены до повтора.
Один native failed-jobs recovery tags+aggregate принят на том же7d305e6,
accepted1/limit1; source/assertions/15m/матрица прежние. GAP-048 open,
общая длительность не объяснена; BUG-021 не воспроизведён этим timeout.
Host checks ещё выполнялись, полного CI/merge нет. Ждём recovery/feedback,
затем интеграция и .2.2; следующего same-head повтора нет. Ниже история.

Текущая точка LOG-1107: [PR160](https://github.com/Zeyafix/zedone/pull/160),
head7d305e6feeb88a69307e4232630cbc77eeae2d85 → nightly. Состав11 файлов,
694 additions/15 deletions; staged equality/privacy/audit/noreply/diff passed.
Readback title/body/head/base совпал, behind0/mergeable, полный feedback пуст.
Начальные3 routing checks pending, полный CI/required4 ещё не принят.
После успеха интегрировать, затем .2.2; ветку сохранить. Ниже история.

Продолжение LOG-1106: подготовка commit/PR в nightly по поручению
разработчика. Повторно проверены полный scope11 файлов, исходная ревизия,
сохранённые Windows443/native Android445/clippy logs и audit98/92/истории.
Runtime прежний; нового CI/feedback/интеграции пока нет. Дальнейшая .2.2
начинается после интеграции этого среза, feature сохраняется.

```yaml
step: P08.07.2.1
base_revision: e8814e6ce2aa55008f0cf1edf0327c75b705656c
goal: "Атомарно сохранить первоначальный доступ и повторить доказанный результат без новой выдачи"
requirements: [ADR-0095, T11, A08, GAP-060]
dependencies_evidence: ["P08.07.1/PR159/head0c487bd/nightlye8814e6/EV-183"]
scope: ["storage initial_access", "startup metadata constants", "native unit tests", "development initial-access", "EV-183/184", "work-queue", "plan-journal"]
checks: ["cargo +1.99.1 test -p zedone-storage --locked --offline", "cargo +1.99.1 fmt --all -- --check", "cargo +1.99.1 clippy -p zedone-storage --all-targets --locked --offline -- -D warnings", "native Android storage suite via Device emulator", "source-comments/diff/98-criterion audit"]
reverse_and_failure: "Передача/отзыв обычным access API; rollback до commit, тот же replay после неизвестного commit, запрет rebootstrap/старого ключа"
result: "verified локально: Windows443/native Android445, clippy/fmt/comments/audit passed; без commit/PR/CI; UI/HTTP/IPC/setup controller отсутствуют"
evidence: [EV-183]
next: "Подготовить PR/CI/интеграцию .2.1; затем развернуть .2.2"
```

Два исходных dirty checkpoint документа перенесены побайтно с контрактной
ветки; их baseline сохранён в ignored reports. Контрактная feature сохранена.
Секреты/локальные пути/Device IDs/полные логи остаются в ignored reports.
Этот срез не доставляет локальную сессию и не открывает bootstrap сети:
owner authorization/durable pending относятся к .2.2, общие транспорты — .2.3.

Порт и обязательства доверенного вызывающего описаны в
[developer guide](../../development/initial-access.md). Owner ID сам по себе
не авторизует запрос. Размер вместе с fault/replay/отказными тестами больше
300 строк: один атомарный эффект нельзя отделить от проверок его отката,
однократности и неактивности старых ключей ради размера PR.

## Реализация

Внутренний `initial_access` использует существующие access_* и
`command_results`, без смены схемы/зависимостей. Singleton receipt связывает
owner ID, исходный command ID, subject/verifier и результат-subject.
Первоначальный Administration и marker записываются прежним внутренним
bootstrap в той же транзакции, что receipt. Сырой bootstrap не меняется.
Повтор проверяет действующий исходный ключ до возврата результата и не
выполняет выдачу; изменённый owner/ID/subject/verifier не принимает старый
результат. Все ошибки проходят checked и запрещают commit даже после catch.

Сведения о пользователях, документах/графе/истории, обмене, редакторе,
приглашениях и пользовательские/неизвестные receipts закрывают настройку.
Ровно три существующих ключа служебных startup-настроек используются из
их исходных модулей, без копирования значений; их содержимое сохраняется.
Clock и права по-прежнему принадлежат существующему ядру/SQLite.

## Проверки

- Windows: семь новых тестов passed. Проверены начальная область без
  пространств/секретного receipt; исходные настройки startup; пять видов
  существующего состояния; fault каждого из четырёх inserts с перехваченным
  error; пять границ транзакции/reopen/unknown commit; конкурентная выдача;
  несовпадающие owner/ID; передача/отзыв/replace с reopen; неверные binding
  и недоступные часы.
- `cargo +1.99.1 test -p zedone-storage --locked --offline`: Windows
  443 passed/0 failed/5 expected ignored, doc-tests0 passed. Это полный
  обычный storage suite; игнорируемые отдельные probes не выдаются за новые
  прогоны.
- `cargo +1.99.1 clippy -p zedone-storage --all-targets --locked --offline -- -D warnings`,
  `cargo +1.99.1 fmt --all -- --check` и `bun run check:comments`: passed,
  политика комментариев проверила567 source files.
- Native Android build x86_64/API33 passed; полный storage suite на Device:
  445 passed/0 failed/5 expected ignored, включая все семь новых тестов.
  Штатный Rust test binary запущен CLI в своём уникальном временном каталоге,
  каталог удалён и отсутствие проверено; Device возвращён в исходное Off.
  APK не устанавливался/не запускался, продуктовый каталог не использовался.

Начальные проверки остановились на запрещённых исходных комментариях,
неподдерживаемом assert_eq для GrantScope и неверном ожидании AccessDenied
для уже действующего второго администратора: корректный отказ такого
изменённого намерения — CommandMismatch. Комментарии перенесены в docs,
тесты используют matches/верный код отказа; повторный целевой и полный
Windows прогоны passed. Производственные guards/права не ослаблялись.
Первый Device screenshot вернул «Could not communicate with device support.
Try refreshing devices»; после device_list единственный рекомендованный
повтор screenshot прошёл, нативная проверка продолжена штатно.

Полные logs/build output/audit/SHA-256 хранятся только в ignored
`docs/reports/p08-07-storage`. Нового source CI/интеграции или проверки
пустых поставляемых EXE/APK ещё нет; GAP-060/T11/P08.06.3 не закрываются.

Аудит относительно e8814e6: 98 определений/состояний критериев, 92 issue
IDs/состояния и прежняя история сохранены; изменены только evidence
T11/A08/GAP-060. Проверены состав11 файлов, три новые относительные ссылки
и полный diff, `git diff --check` passed. Runtime/source .1 CI не выдаётся
за новый CI этого storage-среза. Все тестовые определения выполнялись без
изменения лимитов/исключения неудобных сценариев; GAP-061/BUG-021 прежние.

Пять правил AGENTS в scope: перенос администрирования/отзыв/замена после
reopen, rollback/повтор без дублей; единый внутренний путь и обычные core
guards (общий публичный setup API ещё .2.3); актуальная agent/development/ADR
документация; один Rust-код и полный native suite обеих платформ, физический
ARM64 отдельно; SQLite — единый источник прав/receipt, startup keys берутся
из авторитетных модулей. Изменения локальны в отдельной ветке без commit/PR.
