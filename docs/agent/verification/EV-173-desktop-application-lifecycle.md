# EV-173 — Полный P08.01: жизненный цикл приложения

Итог LOG-981: P08.01/.1–.4 `done` через PR #145/nightly00b0bfb.
Финальные CI37/required4 и feedback приняты; поставляемая приёмка
T11/A11/A27 остаётся `partial`. Ниже локальные и публикационные доказательства.

## Карточка

- Поручение: весь P08.01, LOG-976/978. Ветка `feat/p08-01-windows-lifecycle`
  от `8635ac0b83bf94b7996985be92a74e2cd05e8cdc`; локальный
  [P08.01.1/EV-172](EV-172-windows-instance-ownership.md) — зависимость.
- Требования: T11/A11/A27, раздел 3 и сценарии 11/27 спецификации;
  ADR-0017/0042/[0086](../../architecture/decisions/0086-desktop-instance-ownership.md)/
  [0087](../../architecture/decisions/0087-desktop-application-control.md).
- Цель: один Windows host со встроенным интерфейсом, ручным запуском,
  открытием браузера, общими открытием/остановкой через CLI/трей и безопасным
  завершением при сохранении агентского доступа/обмена после закрытия вкладки.
- Срезы: .1 OS ownership; .2 drain HTTP/maintenance/device/backup/storage;
  .3 общий controller, полномочия всей установки и pinned TLS CLI/повторный
  запуск; .4 native Windows tray на том же controller и итоговые проверки.
- Статус локального checkpoint LOG-978: весь P08.01 и .1–.4 `verified`.
  На тот момент commit/push/PR/новый CI/интеграция не выполнялись.
  Публикация и первый CI — ниже. A11/A27/T11 `partial`, полного принятия нет.
  Установщик, каналы, обновления, публикация и P09 — отдельные шаги.
- Исходные логи, fingerprints, сведения машины и собственные fixtures
  сохранены в ignored `docs/reports/p08-01`; публикуемые документы их не содержат.

## Результат и проверки

`zedone-desktop --data-directory PATH` запускает один host и Windows трей.
Повторный продуктовый запуск открывает браузер существующего host, CLI
`--control status|open|stop` использует общий parser/controller. Прикладной
ключ администратора/пространства не управляет всей установкой. Control
проверяет installation-owner session, TLS pin и строгие host/origin/body
ограничения; ключ не передаётся аргументом процесса или в discovery.

Остановка дренирует HTTP, служебные операции, обмен, резервные копии и
текущую storage generation; instance lock освобождается последним.
Закрытие вкладки оставляет host/API/обмен доступными. Открытие после закрытия,
restart после stop/crash, сбои browser/control/startup сохраняют данные и
правила авторизации. Диагностический `serve-shell` использует тот же host.

Проверено на финальном исходном коде:

- Shell: 17 тестов passed — 5 application, 5 process/ownership, 4 shutdown,
  3 прежних shell. Проверены startup races, alias/independent directories,
  crash/restart, неправильный lock/owner/HTTP address, stale TLS pin,
  бизнес-ключи/Origin, browser failure, принятые записи, retry generation,
  retained Shell/service ownership и partial maintenance body.
- Windows fmt root/shell, clippy all-targets, сборка обоих binaries и
  shell-fixture passed; adapters 94 tests passed. Общий host-прогон: 544 Rust
  включая отдельный search probe, 28 TS tests/308 expects, соответствие
  OpenAPI/TS и 11 отрицательных shape checks passed. Search не объявляется
  приёмкой производительности P09.
- Настоящий Windows трей через UI Automation: меню «Открыть ZeDone»,
  повторный продуктовый запуск и «Завершить ZeDone» passed. Exit 0,
  discovery удалён, собственные OS slots очищены. SHA-256 бинарника
  совпадает с финальной сборкой; результат сохранён.
- Chrome и Opera: закрытие вкладки оставляет агентский HTTP доступным,
  прикладной ключ stop отклоняется; owner CLI status/stop/restart сохраняет
  данные. Persistent profile и точный replay неподтверждённой команды
  проверены отдельно, см. ниже.
- Native Android x86_64: 543 Rust tests, контракты, host↔native TLS/pending
  request, release/all-targets и отрицательные unsafe/comment guards passed.
  Arm64 release/all-targets/guards compile passed; физическое устройство
  и исполнение arm64 не заявляются.
- Настоящий desktop host после закрытия браузера ↔ native APK: полный
  `--standard` прогон обмена, text/field/history/placement/column-position
  conflicts, recovery, rights, restart и обратных действий passed. Финальный
  адресный `P08_DESKTOP_LIFECYCLE=1 --lifecycle` также passed; это отдельный
  меньший scope, не замена полному standard прогону. Управление приложением
  выполнено через Device/agent-device; сборка/установка/native tests — CLI.
  Исходные APK и все файлы приложения восстановлены по SHA-256, свои OS
  ключи/transport mappings очищены, эмулятор возвращён в выключенное состояние.
- Source comment policy: 514 файлов passed. Whitespace/link/audit checks:
  98 определений критериев и 79 прежних problem rows сохранены; только
  T11/A11/A27 перешли `not_run` → `partial`, прочие 95 состояний прежние.
  Исходный EV-170 сохранён побайтово, его dirty checkpoint не потерян.

Основные логи: `product-host-tests.log`, `final-adapters-tests.log`,
`completed-shell-tests.log`, `completed-clippy.log`, `completed-build.log`,
`completed-browser.log`, `native-tray-final-result.json`,
`final-android-native.log`, `final-android-arm64.log`,
`paired-desktop-addressed.log`, `final-lifecycle-pair.log`,
`completed-negative-lifecycle.log`, `complete-audit.json` в ignored reports.

## Исходные отказы и исправления

Первый парный прогон остановился на неоднозначном Playwright selector до
установки APK; исправлен выбор heading по доступной роли. Следующий preflight
завершился Cargo101 до создания server directory/установки APK. Прежний helper
не сохранил stderr этой команды, поэтому её причина не объявляется доказанной.
В desktop режиме теперь сохраняются stdout/stderr/команда/exit/signal ошибки
Cargo. Оба исходных лога сохранены; последующие successful прогоны их не заменяют.

До исправления отдельный black-box runner подтвердил два дефекта нового,
ещё не принятого lifecycle: corrupt owner публиковал HTTP, partial body на
maintenance listener удерживал Stop дольше 18 секунд. Клиент затем освобождал
body, host завершался, собственные OS slots очищались. Исходные script/result
сохранены. На финальной сборке тот же сценарий дал оба признака `false`,
завершение собственных процессов и очистку ключей `true`.

Host теперь требует читаемый owner session до публикации HTTP/discovery,
а `open_shell` при ошибке maintenance дренирует созданные службы. Maintenance
listener ждёт до 15 секунд и прекращает ожидание незавершённых HTTP-тел;
принятые core/storage операции проходят общий shutdown. Добавлены реальные
startup/refusal/reacquire и partial-body regression tests. Исправления не
удаляют базу, не меняют owner ключ и не ослабляют авторизацию.

## Стабильный origin и локальная очередь

Restart со случайным портом воспроизведён как regression failure: настоящее
неподтверждённое `space.create` оставалось в browser storage прежнего origin.
Исходный Playwright failure сохранён. Добавлен авторитетный `zedone.http.json`:
первый порт выбирает ОС, следующие запуски используют его; busy/invalid
configuration даёт отказ до открытия базы без выбора нового origin.
Первая публикация атомарна и не перезаписывает существующий файл.

В Chrome/Opera persistent profiles проверены: потеря ответа после commit,
три одинаковые попытки, остановка host при открытой вкладке, тот же URL после
restart, полный перезапуск браузера, сохранённая очередь без ключа, явная
проверка результата с точными исходными байтами/ID и ровно один объект.
Оба браузера прошли сценарий. Автоматический перенос browser storage старого
прототипа со случайного origin не реализован; сохранение прежнего порта при
переходе описано в developer docs. Изоляция origins каналов остаётся P08.02.

## Пять правил и передача

- Обратимость: Open после закрытия, Stop→restart, crash→restart и повтор
  неподтверждённой команды проверены; ошибки сохраняют данные и доступ.
- Человек/агент: CLI и трей вызывают `Application::execute`, бизнес-операции
  и обмен используют прежний Rust API с теми же правами.
- Документация: user/agent/development, ADR-0086/0087, очередь и журнал
  отражают запуск, права, origin, завершение и реальные границы проверки.
- Паритет: desktop-specific tray/control не включаются в APK; общие storage/
  device изменения проверены нативно, API/обмен и обратные действия — на обеих
  платформах. Остановленный APK/выключенное устройство не считаются доступными.
- Единый источник: SQLite/Rust авторитетны для данных/прав, OS lock для host,
  `zedone.http.json` для порта. Discovery содержит адрес/pin текущего процесса,
  browser queue хранит намерения и сверяет их результат через прежний API.

Продолжение после LOG-981: P08.02 planned, по следующему поручению.
P08 остаётся `in_progress`, последний `done` — P08.01.
P08.02 не начат; P07 partial/FIX.09/GAP-028/053/POST.01/02 не закрыты.

## Публикация и исходный отказ CI — LOG-979/980

[PR #145](https://github.com/Zeyafix/zedone/pull/145) создан от6c66e55 в
nightly8635ac0. Title/body/credit/head/base/media прочитаны обратно,
первоначальный полный feedback пуст. Настоящие static Before/After сняты
с базового host из isolated checkout и финального native tray; одинаковые
данные/тема/область и нейтральное native окно позади. Снимки просмотрены,
приватных данных нет; GitHub attachments доступны HTTP200 и совпадают
по SHA-256. Медиа вне Git, собственный baseline checkout удалён.

Первый Android CI46256422644/prototype-native141325989289 упал до сборки:
VM guard извлекает setup/failure-report из pairing-runner, но не передавал
новые globals. Исходный failure воспроизведён локально; последовательный
probe подтвердил ReferenceError для `suffix`, `desktopLifecycle` и
`desktopStopError`. Context теперь явно задаёт production defaults
`''`/`false`/`undefined`. Продукт и production runner не меняются.

`bun prototypes/scripts/check-android-ci-suites.mjs` теперь passed целиком:
прежние success/error/missing-log/privacy checks, routing/strict aggregate/
ABI ownership/tool-cache/Rust guards сохранены. Comments514/diff passed,
исходные red/green/CI logs в ignored reports. Новый CI/интеграция pending;
успешный локальный guard не подменяет исходный неуспешный CI.

## Итог CI и интеграция — LOG-981

PR #145/head a913839f5502b369f152a0cfe2865f278ec1a80b: последние37 checks
завершены,36 SUCCESS/1 ожидаемый legacy skip; все4 required gates SUCCESS.
Полный feedback/review threads прочитаны без truncation, замечаний нет.
Финальные workflows46261750951/46261750991/46261751086 attempt1 SUCCESS;
полные metadata/jobs/log archives с SHA-256 в ignored reports.

Предыдущий Android46256820084 attempt1 превысил15m в pairing-tags после
successful трёх suites с восстановлением APK/files; GitHub annotation
подтверждает timeout, aggregate отказал RESULT=cancelled. Original сохранён,
same-head recovery attempt2 SUCCESS. Последние workflows запущены edited
описания PR без изменения кода; merge выполнен только после их успеха.
Исходный guard failure на6c66e55 также сохранён отдельно.

Merge nightly00b0bfb693488dabe9a8f735ac56c42bc59d5c8c, parents8635ac0/a913839,
tree32479f8acb2f8c01751d79e6fd6b7727be63d503 равен checked head. Из чистой
рабочей копии local nightly обновлён ff-only и совпадает с origin; main883e0ea
сохранён. Feature удалена local/remote/tracking, watch145 снят. Собственный
baseline checkout и тестовые процессы/вкладки очищены, другие worktrees
не изменялись. Новые post-merge push checks здесь не объявляются завершёнными.

P08.01/.1–.4 done, active_work null; P08.02 planned/не начат. T11/A11/A27
partial до поставляемой приёмки P08.06; прежние определения/остальные95
states/79 problems неизменны. Итоговые post-merge docs records локальные,
без нового commit/CI; функционал/пять правил остаются в проверенном scope.
