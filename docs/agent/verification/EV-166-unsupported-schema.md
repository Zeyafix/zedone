# EV-166 — P07.11: отказ неподдерживаемой схеме

## Рабочая карточка

- База: main/ea7df1d; ветка fix/p07-11-unsupported-schema. Три исходных
  локальных документа итогов P07.10 сохранены побайтово в ignored reports.
- Цель: при UnsupportedSchema предложить подходящую новую версию и проверить
  безопасный отказ/явный возврат через действующие UI/HTTP/CLI/IPC.
- Требования: спецификация §1/1.1, полные T10/A46, GAP-057;
  зависимости P07.09/PR130/dee4048/EV-164 и P07.10/PR131/ea7df1d/EV-165.
- Охват: текст MaintenancePanel, сохранение причины в storage::emergency,
  синтетический maintenance-fixture,
  адресные API/browser проверки, user/agent/development документы и журнал.
  API, схемы, миграции, права, зависимости и процесс выпуска прежние.
- Проверки: адресные maintenance/storage tests Windows/native Android,
  `check-ui.mjs --main`, Chrome/Opera desktop/touch, новый APK/Device.
- Отказ/обратное действие: новая схема не открывается и не переписывается;
  повтор до устранения причины сохраняет отказ, после устранения — отдельный
  явный retry возвращает обычный доступ. Тестовая замена синтетического входа
  исходным поддержанным файлом не является продуктовым downgrade/миграцией.
- Результат: done в PR132/e8dad9d, LOG-935. A46 passed/GAP-057 resolved;
  T10/P07 partial. Ниже сохранены последовательные checkpoints проверки
  и интеграции, текущий итог — LOG-935.
- Далее: готов P08.00.1, не начат; историческая совместимость POST.02 прежняя.
- Размер больше ориентира 300 строк: один путь отказа/перезапуска/возврата
  требует согласованной UI/API/CLI/платформенной матрицы; связанные исходные
  checkpoints P07.10 сохраняются вместе с результатом, без удаления истории.

## Уточнения при проверке

- Первый адресный тест ошибочно включал SHM и отсутствие нового пустого WAL
  в durable-гарантию. SQLite создала пустой WAL/SHM при read-only preflight;
  исходная база осталась побайтово прежней. Ожидание уточнено по ADR-0035:
  отсутствие WAL frames/rollback journal после первого отказа и неизменные
  база/WAL/journal при последующих попытках; SHM — транзитные данные.
  Исходный failure сохранён в ignored reports. Product preflight не менялся.
- Проверка повторного открытия обнаружила сохранённый blocked gate:
  Storage возвращает RetryRequired до нового preflight. activate_failed
  перезаписывал им исходную UnsupportedSchema, скрывая рекомендацию после
  restart. Теперь общий storage сохраняет прежнюю причину только при уже
  закрытом gate и общем RetryRequired; новая реальная ошибка заменяет её,
  новый явный retry не наследует старую причину при новом отказе.
  Добавлены portable storage/HTTP/реальный CLI/IPC проверки перезапуска.
- Полный host-run дошёл до нового успешного retry и выявил оставшуюся старую
  причину при `normal_ready: true`. Успешный Retry с готовым Service теперь
  очищает её; исходный failure сохранён. Закрытый gate до успеха прежний.
- Первый UI main прошёл общие сценарии и остановился в новом maintenance
  случае: после ответа unavailable исходная команда остаётся незавершённой,
  поэтому новый retry недоступен. Сценарий исправлен на явный повтор прежнего
  намерения после устранения причины; ID/параметры не заменяются. Продуктовая
  очередь намерений и её запреты не менялись; исходный timeout сохранён.

## APK/Device

- Финальный `build-ui-android.mjs x86_64 --pairing-acceptance`: exit 0,
  APK/AndroidTest и manifest проверены; установлен только APK приложения.
- Device: рекомендация видна целиком; обычные пространства/обмен закрыты.
  Retry до устранения причины оставляет UnsupportedSchema, исходную сессию,
  базу, пустой WAL и полные копии неизменными. После relaunch причина и
  исходное сохранённое намерение остаются доступны.
- В стенде заменён только синтетический вход его исходным поддержанным файлом;
  gate сам не открылся. Явный «Повторить исходную команду» открыл пространство,
  очистил reason; следующий relaunch и открытие карточки подтвердили данные.
  Подстановка тестового файла не считается продуктовым downgrade/миграцией.
- Собственные четыре secret slots очищены, исходный APK восстановлен с тем же
  SHA-256. Полный inventory приватных файлов: 204 исходных/204 возвращённых,
  changed0/added0. SAF-права/общие папки не создавались, test-package не ставился.
- Два CLI-отказа INVALID_ARGS (PowerShell @ref/selector с пробелом) исправлены
  корректной передачей аргументов/обычной прокруткой Device. Эти команды не
  выполнили ввода; итоговый путь пройден через тот же Device/agent-device.

## Финальные Windows и browser проверки

- `bun scripts/check-product.mjs --host-tests`: exit 0, 544 Rust tests с
  отдельной поисковой пробой, 28 client tests/308 assertions. Fmt/clippy
  `-D warnings`, comment policy/tests, Rust/OpenAPI/TS и 11 отрицательных
  типовых проверок passed. Оба новых portable теста включены и прошли.
- Исходный `UI_NODE_VERSION=26.8.1 bun scripts/check-ui.mjs --main` прошёл
  shell fmt/clippy/tests, scanner/files, vue-tsc, Vite и весь browser main
  (board/lifecycle). Его итоговый exit 1 относится к описанному выше неверному
  ожиданию нового maintenance-сценария, а не считается успешным полным gate.
  Node override — локальное отличие от baseline 24.22.1, CI не менялся.
- После исправления ожидания `maintenance-fixture` заново собран в том же
  корневом target с окончательным storage-кодом. Финальный
  `check-ui-maintenance.mjs` через UI_BROWSER_PATHS Chrome/Opera: exit 0,
  все восемь сочетаний browser × desktop/touch × damaged/unsupported passed.
  Старый аварийный сценарий сохранил cancel/delete/restore/lost reply/rollback/
  retry/access/revoke/manual mode; новый проверил reason/подсказку/отказ обычным
  командам/неизменные файлы/failed retry/reload/повтор исходного намерения/возврат.
- Лишняя адресная сборка в manifest-local target отменена до browser-run;
  финальная использует штатный корневой target. Это не результат проверки
  другого бинарного файла. Исходные логи/снимки/fingerprints сохранены ignored.

## Финальный Android и вердикт

- `bun scripts/check-product.mjs --android-native`: exit 0, 543 native Rust
  tests с отдельной поисковой пробой, включая оба новых теста. x86_64 release
  всех targets/features, 9 unsafe guards, negative/recovery comment-policy,
  парные TLS/identity и pending request/restart/cancel/no-access probes,
  точное равенство host/Android контрактов passed. Native temp удалён.
- Исходный APK/204 private entries восстановлены побайтово, Device выключен.
  Новая arm64-сборка/физический arm64 runtime, hardware power-loss, host release
  и новый CI этим срезом не заявляются. Изменений Android cfg/ABI/схем нет.
- Все шесть source fingerprints совпали после проверок; исходный EV-165
  побайтово прежний. Все 98 определений/состояний критериев и 77 остальных
  строк проблем сохранены. GAP-057 in_progress до ревью/CI/интеграции;
  P07.11 verified локально, A46/T10/P07 partial. POST.02 не изменён.
- Пять правил: явный возврат/исходный retry; общий maintenance API UI/HTTP/CLI/
  IPC; актуальные user/agent/development документы; одинаковый сценарий на
  Windows/native Android/APK; одна сохранённая причина и авторитетный gate.
  Отдельной UI-политики допуска и обхода прав нет.

## Подготовка публикации — LOG-931

Продолжение поручения после verified включает ревью и подготовку интеграции.
Полный diff просмотрен, новых замечаний нет; финальные источники/логи/состояния
подтверждены заново. Публикуется единый P07.11 со связанной исходной записью
интеграции P07.10/EV-165. Настоящая Before/After пара base/final готовится
вне репозитория; новый CI и интеграция ещё не приняты.

Реальная статическая пара снята и осмотрена: base ea7df1d из отдельного
экспортированного дерева и final собраны штатно, один синтетический вход,
1280×680/light/одинаковое кадрирование. Оба настоящих API вернули
UnsupportedSchema и normal_ready false. Ровно два PNG и body находятся вне
репозитория; приватные пути/ключи в кадр не попали. Новый product test-run
этой съёмкой не подменяется, все6 source fingerprints прежние.

## Публикация — LOG-932

[PR #132](https://github.com/Zeyafix/zedone/pull/132), checked/published head
`eebcf170b4adf9740f59c4fc070d399b0359eae2`,13 файлов/541 additions/22 deletions.
Staged diff/noreply/приватность проверены; связанные исходные итоги P07.10
сохранены. PR создан штатно и связан, ровно2 настоящих PNG загружены через
gh --attach и сверены по SHA-256 с осмотренными оригиналами вне Git.
Title/порядок секций/полный body/финальный credit совпали после readback.

PR ready/mergeable/behind0, head точный, полный feedback пуст без truncation.
29 suites pending и3 ожидаемых strict aggregates; для интеграции нужны все32
SUCCESS, свежая сверка head/base/feedback. Нового успешного CI/merge нет.
A46/T10/P07 partial, GAP-057 in_progress и POST.02 прежние. Этот checkpoint
локальный без нового commit/push; исходники и локальная приёмка не менялись.

## Исходный Android CI отказ — LOG-933

PR132/eebcf17: android(shell)/job141013167234 failed в существующем search
сценарии после all/marker, check-ui-search.mjs:58; результаты не появились
за10000ms, экран предлагает нажать Find. Session configured, alerts/pageErrors
пусты; предыдущие card/editor/domain/moves/tags passed, probe cleanup completed.
Полные исходные log/metadata сохранены ignored; ci_logs tail был truncated.

Search scenario и Android drivers не менялись относительно ea7df1d. Это новое
наблюдение прежнего симптома GAP-053, а не доказательство общей причины или
новой регрессии P07.11; GAP остаётся open. Пока Android workflow in_progress,
один targeted same-head recovery отложен до terminal, accepted0/limit1.
Source/assertions/10s/бюджеты прежние, успех повтора не закроет причину.
Новый CI не принят; исходный отказ отражён в PR Testing, merge запрещён.

## Единственный CI recovery принят — LOG-934

После завершения исходного workflow fresh readback дал30 SUCCESS и2 failures
(shell/strict android aggregate), pending0, точный eebcf17 и пустой полный
feedback. Aggregate корректно failed на RESULT=failure, отдельной ошибки нет.

GitHub принял один targeted android(shell) recovery на прежнем head: rerun=true,
accepted1/limit1. Source/assertions/10s/бюджеты прежние, дальнейших same-head
повторов нет. Ожидаются shell/aggregate и все32 SUCCESS; исходный failure
сохранён, первопричина GAP-053 остаётся open. Нового commit/push/merge нет.

## Интеграция — LOG-935

[PR #132](https://github.com/Zeyafix/zedone/pull/132) merged в
`e8dad9d7c774270c9dd1bb6a4d1074a67e57771c`, checked head
`eebcf170b4adf9740f59c4fc070d399b0359eae2`. Fresh head/base/behind0/ready/
mergeability и полный пустой feedback подтверждены перед merge. Все32
expected outcomes SUCCESS:5 Linux+6 Windows+18 Android suites и3 aggregates.

После одного targeted shell recovery request фактически повторились все18
Android suites и итоговый gate, все19 outcomes attempt2 SUCCESS;13 host
outcomes — attempt1. Search и все последующие shell cases/cleanup passed.
Исходный failure и оба полных лога сохранены с SHA; его причина не устранена
этим успехом, GAP-053 остаётся open. Source/assertions/10s/бюджеты прежние.

Merge с expectedHeadSha имеет parents ea7df1d/eebcf17 и tree
`1f287610a4be97ad09f49ce3a44cdbb98d20f49c`, равный checked head. Main обновлён
до origin/main; feature-ветка удалена local/remote/tracking с проверкой head.
Оба исходных dirty checkpoints сохранены побайтово через switch. Нового
post-merge CI этим не заявляется, media/credit в PR сохранены.

P07.11 **done**, A46 **passed**, GAP-057 **resolved** по полному текущему
Windows/native Android/UI/HTTP/реальному CLI/IPC/APK/Device охвату и CI32.
Все98 определения/97 остальных состояний критериев и76 остальных строк
проблем сохранены; GAP-053 open. T10/P07 partial, историческая совместимость
POST.02 прежняя. Пять правил AGENTS.md подтверждены в принятом охвате.

Все6 source fingerprints и исходный EV-165 прежние. Исходный APK/204 private
entries восстановлены ранее, Device выключен. Итоговые записи приёмки локальны
без нового commit/push; active_work null. Готов P08.00.1, реализация не начата.
