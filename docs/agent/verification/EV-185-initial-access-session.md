# EV-185: доставка исходной локальной сессии

Дата: 2026-12-04. Шаг P08.07.2.2.1; ADR-0095, T11/A08, GAP-060.
Статус: verified локально на source9fe6e6a; FIX.17 принят, идёт обновление базы PR161 и новый полный CI. Приёмки порта пока нет.

LOG-1124: в feature подготовлен обычный merge nightlyea5d5e3;
все4 source files порта и guide совпадают с9fe6e6a blobs, CI source —
с принятой базой. Три doc conflicts разрешены с сохранением полного result
tail/истории и5 checkpoint bytes; Android guards/comments569/diff passed.
Merge commit/push и новый полный CI39 ещё впереди; Rust/Device/package
не повторялись, старый9fe6e6a не перезапускается. Приёмки порта пока нет.

LOG-1123: CI prerequisite FIX.17 принят PR162/nightlyea5d5e3 после
actual39 SUCCESS/required4/пустого feedback, GAP-048 resolved в scope
общего job бюджета. PR161 должен получить эту базу обычным merge и пройти
новый полный CI; исходный session source сохраняется без изменений.
Прежние локальные Windows450/native Android453 — доказательства source9fe6e6a,
не новый прогон объединённой ревизии. Интеграция порта пока не принята.

LOG-1121: отдельный CI repair опубликован в
[PR162](https://github.com/Zeyafix/zedone/pull/162)/head581920e → nightly.
Его actual CI39/required4 ещё выполняется; source session-порта в него не
входит. PR161/head9fe6e6a остаётся blocked, watch161 off, новых retry нет.
После интеграции fix — merge базы в161 и новый полный CI.

LOG-1119: единственный recovery tags144967875779 снова cancelled по15m,
три suites/restorations/OS-key/rule cleanup passed; outer probe cleanup не
подтверждён до отмены. Full CI34 SUCCESS/1 expected skip/2 failure outcomes,
pending0; PR161 не принят, новых same-head reruns нет. Оба полных archives/
metadata/jobs/annotations/CRC/SHA сохранены. FIX.17/EV-186 начат отдельной
веткой от nightlyc09cba6 без source session-порта; после его интеграции нужен
merge базы в PR161 и новый полный CI. Локальная верификация ниже относится
к исходному source9fe6e6a, не к CI repair ветке.

LOG-1118: fresh PR161/head9fe6e6a readback34 SUCCESS/1 expected skip/
1 pending/0 failed, required Linux/Windows/environment3 SUCCESS. Pending tags
recovery и итоговый Android gate ещё не приняты. Host/environment attempt1
completed/success, полные metadata/jobs/ZIP/CRC/SHA сохранены, native Windows
gate RESULT=success подтверждён. Feedback пуст/behind0/mergeable; ждём CI.

LOG-1117: fresh PR161/head9fe6e6a readback32 SUCCESS/1 expected skip/
2 pending/0 failed. Required Linux aggregate и environment Windows SUCCESS,
native Linux gate ROUTING/RESULT=success подтверждён. Pending tags recovery
и Windows product-build; итоговые Android/Windows gates ещё не приняты.
Feedback пуст/behind0/mergeable, новых повторов нет; ждём полный CI.

LOG-1116: fresh PR161/head9fe6e6a readback28 SUCCESS/1 expected skip/
5 pending/0 failed. Required environment Windows SUCCESS; tags recovery
и4 host suites ещё pending, итоговые platform gates не приняты. Feedback
пуст/behind0/mergeable, source прежний; новых повторов нет. Ждём полный CI.

LOG-1115: initial Android47308755284 attempt1 cancelled по tags15m0s
на финализации. Все3 tag child suites/три SHA-restorations/OS-key/rule/outer
probe cleanup прошли; job cancelled, strict android gate корректно failed.
Остальные18 Android jobs SUCCESS. Полные metadata/jobs/annotations/ZIP430/
CRC/SHA сохранены до повтора. Один адресный native tags recovery принят на
том же9fe6e6a, accepted1/limit1; штатный зависимый gate ожидается. Source/
assertions/15m прежние; GAP-048 open, причина длительности не устранена.
Host CI ещё pending, full CI/merge не принят; следующего same-head повтора
нет. Ждём полный CI/feedback перед интеграцией и .2.2.2. Ниже история.

LOG-1114: fresh PR161/head9fe6e6a readback13 SUCCESS/1 expected skip/
20 pending/0 failed. Required environment Windows SUCCESS; полный CI/
остальные gates ещё не приняты. Feedback пуст/behind0/mergeable, source
прежний; новых повторов нет. Ждём полный CI перед merge и .2.2.2.

LOG-1113: [PR161](https://github.com/Zeyafix/zedone/pull/161),
head9fe6e6a9b81db7f0270e9af34baa2d7a9bce9854 → nightly.9 файлов,
749 additions/13 deletions; staged equality/privacy/audit/noreply/diff passed.
Readback title/body/head/base совпал, behind0/mergeable, полный feedback пуст.
Первый CI readback4 success/30 pending/failed0, полный CI/required4 ещё
не принят. После успеха интегрировать .2.2.1, затем .2.2.2; feature сохранить.
Ниже локальные доказательства и исходная карточка.

```yaml
step: P08.07.2.2.1
base_revision: c09cba653d2d70f384802e4511b325124b042900
goal: "Сохранить и восстановить тот же прикладной ключ и доставить штатную сессию без перезаписи существующей"
requirements: [ADR-0095, T11, A08, GAP-060]
dependencies_evidence: ["P08.07.2.1/PR160/head7d305e6/nightlyc09cba6/EV-184"]
scope: ["storage access PendingAccess restore", "emergency LocalSession internal file port", "failure/restart/concurrency tests", "development guide", "EV-184/185", "queue/journal"]
checks: ["targeted session tests", "full Windows storage suite", "full native Android storage suite through Device", "storage clippy/fmt/comments", "criterion/issue/history/privacy/diff audit"]
reverse_and_failure: "Повтор той же сессии без дубля/нового ключа; отказ чужому/повреждённому файлу; обычные отзыв/замена/очистка установки остаются обратными сценариями, порт не создаёт прав"
result: "Windows450/native Android453, clippy/fmt/comments/audit passed; без нового CI/интеграции; journal/controller/API впереди"
evidence: [EV-183, EV-184]
next: "После локальной проверки интегрировать .2.2.1; затем durable журнал .2.2.2"
```

P08.07.2.2 разделён до реализации: доставка штатной локальной сессии,
durable журнал исходного намерения и контроллер с общими блокировками.
Этот первый срез не выдаёт прав, не решает, когда commit доказан, не открывает
setup/HTTP/CLI/IPC и не делает файл сессии источником прав.

Доверенный будущий контроллер обязан авторизовать владельца, проверить
expected/identity/epoch/generation и состояние базы, сохранить pending до
DB commit и проверить действующий исходный ключ перед публикацией. Эти
обязательства остаются .2.2.2/.2.2.3. Путь берётся из доверенной локальной
установки; произвольный пользовательский/общий каталог не разрешается этим
внутренним портом. Секреты не входят в ответы/receipts/логи.

План проверок: строгий roundtrip того же subject/ключа/verifier; отсутствие
повреждения/перезаписи при чужом, неизвестном или повреждённом файле;
гонка двух разных доставок и идентичный повтор; сбои до/после публикации
и после durable sync; reopening и исходный replay/отзыв в SQLite. Формат
`local-session.json` сохраняется. Физический ARM64 и пустые EXE/APK не входят
в этот внутренний срез; GAP-060/T11/P08.06.3 не закрываются.

## Реализация и проверки

- Существующий `LocalSession` сохраняет/восстанавливает тот же subject,
  256-битный ключ и verifier без генерации; строгая проверка формата и4096-byte
  чтение. Имя штатной сессии фиксировано; относительные/parent traversal и
  symbolic root/file paths отклоняются. Schema/dependencies/wire прежние.
- Временный файл синхронизируется до публикации без перезаписи, затем
  синхронизируются файл и каталог. Идентичный повтор сохраняет исходные байты;
  чужой/повреждённый файл остаётся прежним. После публикации потерянный ответ
  или fault даёт OutcomeUnknown, следующий вызов использует тот же ключ.
- Windows: `cargo +1.99.1 test -p zedone-storage --locked --offline` —
  450 passed/0 failed/5 expected ignored, doc-tests0. Все7 новых tests passed:
  roundtrip/verifier/формат; чужие subject/ключи; invalid/unknown/oversize;
  root/values; гонки разных и одинаковых сессий; три fault boundaries;
  реальный SQLite replay после reopen/отзыва. Пороги/исходные guards прежние.
- Native Android x86_64/API33 на Device: сборка и полный storage suite —
  453 passed/0 failed/5 expected ignored, все8 новых tests passed. Дополнительный
  Unix test проверил symbolic root/file paths; общий roundtrip также проверил
  отсутствие group/other permissions нового секретного файла. Собственный
  уникальный tmp удалён/отсутствие проверено, продуктовый каталог и APK не
  использовались; Device возвращён в исходное Off.
- `cargo +1.99.1 clippy -p zedone-storage --all-targets --locked --offline -- -D warnings`,
  `cargo +1.99.1 fmt --all -- --check`, `bun run check:comments` (569 source
  files), полный diff и audit98/92/истории/состава/ссылок — passed.

Ошибок новых автоматических проверок не было. Проверки fault boundaries
моделируют прерывание до/после публикации и после durable sync; это не полный
controller process-exit/kill run. Такие проверки, durable pending/отмена,
owner/epoch/generation/lifecycle guards и свежая проверка исходного ключа
перед публикацией относятся к следующим `.2`/`.3`. Порт не вызывается из
публичного маршрута и сам не выдаёт прав. Игнорируемые probes/полные EXE/APK/
физический ARM64 не выдаются за выполненные проверки этого среза.

Логи, build output и SHA-256 исходников хранятся в ignored
`docs/reports/p08-07-session`. Код/проверки/документация больше300 строк:
одна операция доставки требует неделимых проверок неизвестного исхода,
сохранности чужой сессии, гонки и исходного ключа; связанные checkpoints
интеграции предыдущего среза входят в тот же scope по происхождению.

Пять правил AGENTS в scope: обычные отзыв/замена/подтверждённая очистка
остаются обратными сценариями; человек/агент получат один будущий controller,
новый обход/endpoint отсутствует; agent/development документация актуальна;
один Rust-порт проверен Windows/native Android, физический ARM64 отдельно;
SQLite остаётся источником прав, файл — только доставка исходного ключа.
GAP-060/T11/P08.06.3/GAP-048/GAP-061/BUG-021 прежние.
