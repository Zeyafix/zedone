# EV-178: полная прикладная очистка установки

## Карточка и результат

- step: весь P08.05 (.1–.5); внутренний манифест отдельно проверен в EV-177.
- base_revision: nightly d1ce04840729dc279c91499555ba0698df6ef940; ветка feat/p08-05-installation-cleanup.
- authorization: разработчик поручил «Продолжай работать полностью над P08.05», затем продолжение после перезапуска. Зависимые части выполнялись последовательно в той же ветке; позднее поручены PR и, при успехе CI/ревью, merge/delete (LOG-1013). Выпуск не поручен.
- goal: единый авторизованный путь подготовки, подтверждения, отмены и продолжения очистки рабочих данных/управляемых копий на Windows и Android, включая Windows-деинсталлятор.
- requirements: T11, A63, ADR-0021, DEC-003/DEC-008; зависимости EV-174/175/161/086/177.
- result: done 2026-12-01, PR150/head5c0ef16 → nightlya9391a2 с checked treeb9c5f240; финальные36 SUCCESS/1 expected skip, required4 SUCCESS, полный feedback пуст. A63 passed, BUG-013–016 resolved; T11 partial. EV-178/LOG-1032.
- next: P08.06 planned, зависимости выполнены; перед началом прочитать карточку/требования и проверить ревизию. Шаг не начат, выпуск не поручен.

## Реализация и границы

`installation.cleanup` — общий Rust-контракт человека и агента через HTTP,
CLI и IPC. Нужны отдельные полномочия локального владельца установки;
продуктовый администратор, права пространства и выданный служебный доступ
восстановления их не заменяют. Два независимых выбора исходно выключены.
Подготовка останавливает сохранение, обмен и workers до сохранения состава.
Отмена до исполнения сохраняет файлы и возвращает обычную работу.

Принадлежность рабочих файлов и daily/recovery/migration копий берётся из
авторитетных ссылок и пространства имён установки. После удаления базы
сохранённые управляемые копии можно очистить отдельно. Общая папка не
присваивает экспорты, неизвестные файлы или чужие копии текущей установке.

Постоянные план, cursor, исходные команды и receipts позволяют проверить
потерянный ответ и продолжить действие после сбоя. Исполнитель повторно
проверяет состав, переносит файл в связанное имя карантина, проверяет его
байты и удаляет только этот член. Native-пути отклоняют symlinks/reparse
points; SAF привязан к разрешённой папке. Каталоги удаляются только пустыми,
рекурсивного удаления нет. Новое содержимое исходного пути не расширяет план.

Перед рабочими файлами удаляются четыре scoped слота Windows Credential
Manager/Android Keystore. Сбой хранилища не разрешает файловое удаление.
Команды синхронизируемого удаления другим устройствам не создаются.
Минимальные owner/control/receipts сохраняются отдельно, без текстов
пространств: старый запрос не удаляет данные новой пустой базы.

После известного результата UI сбрасывает локальные настройки/намерения.
Новую пустую базу создаёт только явное действие «Открыть пространства после
очистки»; клиентские проекции обновляются сразу. Не обещается немедленное
стирание отключённого профиля браузера или криптографическое стирание носителя.

Окончательное удаление после отдельного предупреждения и подтверждения —
принятое исключение из обратимости по ADR-0021. Последняя копия принудительно
не сохраняется. После начала удаления доступны проверка/продолжение
исходного плана, отмена уже удалённого не обещается.

## Полная локальная матрица

| Проверка | Результат и доказательство в ignored reports/p08-05/continue-full |
| --- | --- |
| Windows Rust/product | `check-product.mjs --host-tests`: 577 passed, 9 штатно ignored; отдельный 1000-card probe passed (12 172 ms); fmt/clippy, 28 client tests/308 assertions, OpenAPI/TS/validators и 11 negative type shapes passed. `final-host-tests.log` |
| Native Android x86_64 | 575 passed, 9 штатно ignored; отдельный 1000-card probe passed (19 498 ms); host↔Android TLS1.3 и pending request/restart/replay/cancel, одинаковый Rust/OpenAPI контракт passed. `resume-android-runtime2.log` |
| Native Android build policy | Полный release all-targets/all-features и 11 unsafe rejection probes прошли до намеренного перезапуска runtime linkage; финальный runtime заново собрал/выполнил все текущие тесты. Прерванный запуск не объявляется полным успехом. `resume-android-native2.log`, `native-linkage-restart.json` |
| Windows shell/UI | 23 shell tests; полный `check-ui.mjs --main` со штатными типами, fmt/clippy, browser/main lifecycle, maintenance/schema99 и шестью cleanup desktop-touch сценариями passed. `resume-ui-main2.log`, `resume-shell-tests.log` |
| Chrome/Opera | 12 cleanup сценариев: оба браузера × desktop/touch × три непустых выбора; off/off, cancel, warning, lost reply/reload/exact original replay, изоляция, reopen без старого служебного экрана passed. `final-chrome-opera-cleanup.log` |
| Android APK | Финальный x86_64 debug + AndroidTest и ARM64 release APK собраны, manifest identity/launch categories проверены. ARM64 APK unsigned, не выпуск. `android-reopen-fix-build.log`, `final-android-arm64-release.log` |
| CI routing локально | 6 tests/309 assertions passed; это локальные guards, новый GitHub CI не запускался. `resume-ci-guards.log` |
| Политика исходников | Comments552 и `git diff --check` passed. Rust1.99.1/Bun1.4.4; vue-tsc под установленным Node26.8.1 с явным UI_NODE_VERSION override, CI baseline24.22.1 не менялся. `final-comments2.log`, `final-diff-check-warnings.log` |

Storage/adapter/shell проверки покрывают все сочетания выбора, границы
owner-only, подмену/исчезновение/ссылки/неизвестные файлы, свежие права,
secret-store failure, crash после rename (exit75) и unlink (exit76),
restart/exact replay, отмену, отсутствие побочных эффектов на другом
устройстве. Общий SAF-тест выполняет полный prepare/apply и проверяет
завершение с удалением только пустых каталогов и сохранением чужого члена.

### Настоящий Android через Device

Использован Device Android13/API33 x86_64, управление только возвращённой
`agent-device` командой. Исходный продукт не использовался как fixture.
В изолированной установке проверены исходный off/off, отмена с неизменными
десятью файлами копий/экспорта/другого устройства, native copies-only и
сохранение карточки «Карточка до очистки ё🙂» после restart. Четыре своих
Keystore слота и четыре чужих контрольных слота до рабочей очистки сохранены.

Через настоящий picker выбрана внешняя папка. SAF-примитивы проверили
rename, отказ неверному digest/занятому имени, checked delete и сохранение
нового файла. Полный Rust→SAF сценарий после исправления BUG-014 продолжил
исходный apply и завершился: два подтверждённых файла удалены, четыре
оставшихся файла (чужая копия, unknown member и ручной экспорт) совпали по
SHA-256. Working-only удалил базу/sidecars/session/namespace и четыре своих
Keystore слота; чужие слоты и шесть защищённых файлов сохранены.

Финальный APK заново прошёл working-only и явный reopen: сразу «Доступ не
настроен», без старой служебной панели и без ручного refresh.
Снимок `android-final-reopen.png`, `android-final-reopen-snapshot.txt`;
instrumentation `android-working-secrets.log`, `android-copies-preserve-secrets.log`,
`android-final-saf-release.log` и hash inventories сохранены.

Собственные fixtures и секреты очищены, SAF-разрешение отозвано; retained
синтетические байты архивированы перед удалением. Исходный APK восстановлен
без запуска, его SHA-256 и все product/session файлы совпали с исходными.
Хеш исходного диагностического APK остаётся в локальном отчёте.
`device-restored.json`; Device Off. Прежние чужие fixtures не удалялись.

### Чистая Windows и финальный пакет

Изолированная Hyper-V VM, чистый checkpoint, 8CPU/16GB,
видимая консоль, обычный интерактивный пользователь, без SDK/VC140. Финальный
пакет nightly0.1.0.8 собран Inno6.7.4/x64/static CRT из актуального кода,
SHA-256 `7a7aa13a56b2d71559169e6790fe3c97b053910babda4225d2ba0a524d8f3672`.

Настоящие мастера прошли три места отмены (выбор, review, штатное последнее
подтверждение), off/off, working-only, удаление сохранённых копий после
удаления базы, copies-only при живой базе, оба выбора и silent без очистки.
Подмена файла после review запретила очистку и сохранила программу.
Экспорты, чужие члены общей папки, другая установка/модель устройства и
stable sentinel сохранены. Повторная установка того же пакета по пути
обновления сохранила все байты данных и копий.
Завершение обычным деинсталлятором прошло; синтетические остатки архивированы,
тестовые каналы отсутствуют, VM Off.

`vm-final-export-20261201-154002/p0805/result.json`: success true;
286 экспортированных файлов повторно проверены по SHA-256,
`vm-final-export-verified.json`. Предыдущая матрица пакета0.1.0.6 и её
293 файла сохранены как промежуточные доказательства.

Дополнительно выполнен настоящий переход 0.1.0.7 → 0.1.0.8. Маркеры версий
до/после проверены; все 15 исходных файлов продукта и копий совпали по
SHA-256. Единственное добавление — пустой `zedone.instance.lock` штатного
механизма остановки приложения; маркер версии обновлён ожидаемо. Другой
канал сохранён. Затем программа удалена штатно, остатки fixture архивированы,
тестовых каналов нет, VM Off. `vm-upgrade-export-20261201-155110` содержит
66 файлов с повторно проверенными SHA-256; `vm-upgrade-export-verified.json`.
Исходные отказы вспомогательной проверки количества файлов и вложенного
массива ConvertFrom-Json в Windows PowerShell5 сохранены. Итоговая проверка
строго сравнивает каждый исходный файл и допускает только этот пустой lock.

## Отказы, исправления и происхождение

- BUG-013: настоящий Android-процесс видел системный symlink /data/user/0→/data/data, который не показывал run-as ls. Instrumentation Os.lstat/readlink установила причину. Канонизируется только доверенный базовый каталог ОС до продуктового подкаталога; запрет ссылок внутри данных/копий сохранён. Полная Device/native матрица passed.
- BUG-014: SAF-файлы уже удалились, но финальная проверка каталога трактовала saf-token/child как корневой токен; план оставался applying. Используется scope для разделения корня и относительного пути. Полная storage-регрессия Windows/native Android и продолжение того же действия на Device passed.
- BUG-015: после создания пустой базы старая панель восстановления сохраняла служебное состояние. После подтверждённого retry перезагружаются клиентские проекции. Усиленный UI-тест и финальный Device без ручного refresh passed.
- Устаревший UI-тест ожидал радио темы первым Tab. Сохранена проверка фокуса заголовка после Back; теперь проверяются достижимость новой очистки и последующий выход к теме без ловушки. Бюджеты и тайм-ауты не ослаблены.
- Ошибки вспомогательных runners (Set-VM/ранний PowerShell Direct, язык/Esc, installer metadata, final policy path, ArrayBuffer и широкий glob чужих fixtures) сохранены вместе с исправленными прогонами. Они не обходили продуктовые подтверждения. Незавершённые runtime/build после просьбы остановиться не объявлялись passed.

Исходные dirty tracked/untracked файлы сохранены побайтово в `start` и
`resume-start`; EV-176 остался побайтово прежним. Все98 определений критериев,
97 прочих состояний и80 прежних строк проблем сохранены. Только A63
not_run→partial; T11 partial дополнен evidence. Пять пунктов AGENTS.md
соблюдены: отмена/принятое исключение обратимости, общий API человека и
агента, docs user/agent/development/architecture, прикладной паритет и
единые авторитетные данные. Ожидающие CI/интеграция не считаются успехом.

Без commit/push/PR/нового CI/merge/release/tag. P08 in_progress, последний
done P08.04; P07/FIX.09/POST/P09 и выпуск не расширены.

## Публикация — LOG-1013

Разработчик поручил PR в nightly и, при успешных CI/ревью, merge и удаление
ветки. Исходная граница без публикации выше историческая. Полный diff и
метаданные проверяются по repository-privacy; зависимые записи EV-176/177
включаются по содержимому и происхождению. Before/After базового и финального
UI сняты на одном fixture с одинаковыми light/1440×1080/framing, просмотрены;
медиа вне репозитория, GitHub attachments. Новый CI и merge ещё не приняты.

PR [#150](https://github.com/Zeyafix/zedone/pull/150) опубликован в nightly:
head19617b102a4d398872e4b5192096f195abcd553e, 63 файла, 8198 additions/835 deletions.
Title/body/credit/base/head readback совпал; ready/mergeable/behind0,
полный feedback пуст, truncated=false/nextCursor=null. Before/After после
привязки к PR дали200/image-png и SHA-256 совпал с просмотренными исходниками.
Начальный readback:5 passed/29 pending, failed0; полный CI ещё не принят.
LOG-1014; ожидание до условного merge/delete по поручению разработчика.
Итоговые записи локальные без нового commit/push, A63/T11 partial и
BUG-013/014/015 in_progress сохранены до CI/интеграции.

LOG-1015: Android `pairing-tags` job142631788943 в run46644398736 attempt1
отменён: GitHub annotation «The job has exceeded the maximum execution time
of 15m0s». Все три tag suites, штатное восстановление APK/данных и cleanup
записаны passed до отмены при завершении; сам job не считается успешным.
Полный исходный лог, annotations и metadata сохранены. На том же head19617b1
через штатный ci_rerun запрошен повтор pairing-tags, без
изменения кода/проверок/бюджетов. Readback27 passed/7 pending и отменённый
job, feedback пуст без pagination, mergeable/behind0. Общий CI и интеграция
ожидаются; A63/T11 partial и проблемы прежние. Новый commit/push не делался.

LOG-1016: required wake относится только к environment(windows-2025).
Readback на прежнем head19617b1:27 passed/7 pending/failed0; pairing-tags,
три Linux и три Windows job ещё выполняются, итоговые gates не завершены.
Фактический ci_rerun с фильтром pairing-tags запустил Android workflow
attempt2 целиком: новые job IDs у всех матриц; это уточняет прежнее ожидание
точечного повторения. Attempt1 с timeout сохранён, attempt2 ещё не принят.
Feedback пуст без pagination, mergeable/behind0. Merge/delete ещё не сделаны.

LOG-1017/1018: Linux shell CI на19617b1 прошёл main UI/maintenance и четыре
cleanup-комбинации, но working-only/touch начал переход через меню до
перезагрузки после reopen и получил click timeout. BUG-016 исправляет
синхронизацию теста: реальный load ожидается одновременно с click, до
последующей навигации. Продуктовые исходники неизменны; все прежние
assertions/30s budget сохранены, sleeps/retry/force нет. Chrome/Opera12 и
comments552/diff check passed; отдельный test commit/push и новый exact-head
CI впереди. Старые failures/annotations/полный log сохранены.

LOG-1019: отдельный commit5c0ef16a90da79dcfe49eb50818de8b95b0f6f99
`test(ui): finish reopening before navigating to spaces` отправлен в PR150.
Только UI-test синхронизация и связанные records; продуктовые fingerprints
прежние. Все12 Chrome/Opera сценариев passed, comments552/diff/noreply
проверены. Readback exact head5c0ef16, ready/mergeable/behind0, feedback пуст
без pagination, новый CI0 passed/2 pending/failed0. Прежний19617b1 и его
attempts больше не основание интеграции: нужен полный CI нового head.
Наблюдение PR остаётся активным; merge/delete ещё не выполнялись.

LOG-1020: первый required wake нового head5c0ef16 относится только к
environment(windows-2025). Readback5 passed/29 pending/failed0; остальные
матрицы и итоговые gates ещё не завершены. Полный feedback пуст без
pagination, ready/mergeable/behind0. CI/интеграция не принимаются до полного
завершения; наблюдение уже активно, повторно не создавалось. Записи локальные,
без нового commit/push/merge/delete/release.

LOG-1021: второй required wake на5c0ef16 дал27 passed/8 pending/failed0.
Оба Windows required SUCCESS; pairing-tags на новом head SUCCESS.
Три Linux и пять Android job ещё выполняются, итоговые gates не завершены.
Feedback пуст без pagination, ready/mergeable/behind0; merge/delete ещё нет.
Состояния приёмки прежние, наблюдение активно, records локальные.

LOG-1022: на прежнем5c0ef16 CI снова не завершён: Linux shell и shell-conflicts
cancelled по10m job limit, Android pairing-fields failed с apt exit100 до
запуска тестов. Полные логи всех трёх заданий показывают ошибки соединения с
Ubuntu mirrors/security и длительную установку зависимостей. Shell целиком
исчерпал лимит в prepare-host-check; shell-conflicts потратил389s на setup и
220s на прошедшие сценарии до отмены. Это не успех UI и не доказательство
нового продуктового отказа. Исходные logs/annotations/metadata/SHA сохранены.
Штатный повтор Android подтверждён; Linux retry GitHub отклонил, поскольку
его workflow ещё выполняется. Повторить после завершения по следующему wake;
не менять код/assertions/бюджеты. Feedback пуст без pagination, merge/delete
нет, A63/T11 partial и проблемы прежние. Records локальные, head не менялся.

LOG-1023: новые сообщения Android prototype-native/fields-column/positions-same
также относятся к apt exit100 при загрузке Ubuntu-зависимостей в prepare
emulator/KVM; Android-сценарии не запущены. Полные logs/job metadata/annotations
и SHA-256 сохранены для каждого задания. Новые job IDs attempt2 имеют исходные
timestamps этих отказов: по одному новому ID нельзя считать job исполненным
заново; это уточняет прежнее описание повторения всего workflow. Успехом
считается только полный успешный результат проверяемого head, не факт rerun.
Readback28 passed/2 pending/пять failed; полный feedback пуст без pagination.
Host и Android workflows ещё in_progress; повторить оставшиеся failed после
их завершения. Не запускать повтор поверх выполняющейся попытки. Код/бюджеты
и head5c0ef16 прежние; merge/delete нет, A63/T11 partial сохраняются.

LOG-1024: работа продолжена в новом треде, прежнее наблюдение передано.
PR150 на5c0ef16 ready/mergeable/behind0, feedback пуст без pagination;
readback29 passed/1 pending/шесть failed. Linux required gate отражает
RESULT=cancelled прежних jobs. Host46649063359 attempt1 completed/cancelled;
штатный ci_rerun подтвердил повтор, metadata attempt2 in_progress на том же
head. Полные metadata/jobs/log ZIP первой попытки и лог gate сохранены с
SHA-256 в ignored continue-full/pr150-resume-*. Android46649063480 attempt2
ещё выполняется: повтор оставшихся failed после завершения. Новый код,
assertions и бюджеты не менялись; A63/T11 partial и BUG-013–016 in_progress
прежние. CI/merge/delete ещё не приняты, записи локальные без commit/push.

LOG-1025: required Android gate142667890353 завершился с RESULT=failure
из-за прежних трёх APT failures; pairing-fields теперь SUCCESS. Android
attempt2 completed/failure; штатный ci_rerun всех оставшихся failures
подтвердил четыре Android targets, metadata attempt3 in_progress на5c0ef16.
Host attempt2 ещё выполняется; shell-conflicts с новым ID имеет прежние
12:53–13:04 timestamps и cancellation, не новый прогон. Его retry GitHub
отклонил до завершения workflow. Повторить после завершения host attempt2.
Полные Android attempt2 metadata/jobs/log ZIP, gate и Linux conflicts logs
сохранены с SHA-256 в continue-full/pr150-wake9-*. Readback30 passed/1 pending/
пять failed, feedback пуст без pagination; ready/mergeable/behind0. Код и
бюджеты прежние, A63/T11 partial и проблемы прежние. Наблюдение продолжается,
merge/delete ещё нет; records локальные без commit/push.

LOG-1026: уведомление о двух required относится только к Windows.
Exact head5c0ef16:30 passed/4 pending/один перенесённый Linux shell-conflicts
cancelled; Linux shell и три Android repeats выполняются. Host attempt2 и
Android attempt3 in_progress; retry shell-conflicts только после завершения
host. Feedback пуст без pagination, ready/mergeable/behind0. Полный CI ещё
не принят, merge/delete нет; приёмка/проблемы прежние, records локальные.

LOG-1027: Linux shell142666941665 SUCCESS, все шесть cleanup desktop/touch
сценариев passed, включая прежний working-only/touch/reopen. Required Linux
gate142671411914 failed с RESULT=cancelled из-за перенесённой отмены
shell-conflicts; host attempt2 completed/cancelled. Штатный повтор
shell-conflicts принят, host attempt3 in_progress на том же5c0ef16.
Три Android targets attempt3 ещё выполняются. Readback31 passed/3 pending/
два failed до повтора; feedback пуст без pagination, ready/mergeable/behind0.
Полные host attempt2 metadata/jobs/log ZIP, gate и успешный shell log/job
сохранены с SHA-256 в continue-full/pr150-wake11-*. Приёмка и проблемы
прежние до полного CI/интеграции, код/бюджеты/head прежние. Merge/delete нет,
records локальные без commit/push; наблюдение продолжается.

LOG-1028: очередной required wake относится к двум Windows checks.
Exact head5c0ef16:31 passed/4 pending/failed0, Linux shell-conflicts и три
Android targets ещё выполняются; Linux/Android gates не завершены. Feedback
пуст без pagination, ready/mergeable/behind0. Полный CI/merge ещё не приняты,
дополнительных rerun нет; приёмка/проблемы прежние, records локальные.

LOG-1029: прежний полный CI на5c0ef16 завершён:36 SUCCESS/1 expected legacy
skip, required4 SUCCESS, pending/failed0; host46649063359 attempt3,
Android46649063480 attempt3/environment46649063521 attempt1 SUCCESS.
Полные metadata/jobs/log ZIP/SHA и readback сохранены в continue-full/integration.
Testing в PR body обновлён этими результатами, что запустило новые workflows
по pull_request edited:46657418319/46657418548/46657418528 attempt1 на том же
head. Агент не учёл edited-триггер до правки описания; metadata до merge
повторно не менять. Штатный merge с expectedHeadSha отклонён защитой GitHub:
«4 of 4 required status checks have not succeeded: 3 expected»; отказ не
обходился, ветки прежние, merge/delete нет. Новый synthetic ref73203f8 имеет
те же parentsd1ce048/5c0ef16 и treeb9c5f240, что прежний5bb8835. Предыдущий
успех не заменяет новую активную матрицу. Обе dirty записи и исходная очередь
побайтово сохранены до merge. Приёмка/проблемы прежние до нового полного CI
и интеграции, records локальные без commit/push; наблюдение продолжается.

LOG-1030: edited host46657418319 attempt1 завершился failure; prototype-ui
142677614075 не установил fonts-freefont-ttf из Ubuntu mirror/security:
Connection failed/apt exit100, до UI-тестов. Linux gate142692644241 отразил
RESULT=failure. Остальные host targets и весь Android46657418548/environment
46657418528 attempt1 SUCCESS. Readback35 passed/0 pending/два failed, feedback
пуст без pagination, ready/mergeable/behind0. Штатный ci_rerun(prototype-ui)
принят на прежнем5c0ef16. Полные metadata/jobs/log ZIP всех edited attempt1,
оба failure job/log и SHA-256 сохранены в integration/wake14-*; код/бюджеты/
assertions/PR metadata прежние. Полный новый CI/интеграция ожидаются, A63/T11
partial и проблемы прежние; merge/delete нет, records локальные.

LOG-1031: уведомление required4 не завершает текущий повтор. На5c0ef16
readback36 passed/1 pending/failed0; prototype-ui142693951550 ещё выполняется,
а отображаемый Linux gate SUCCESS относится к прежнему46649063359. Нужен
финальный результат host46657418319 attempt2. Feedback пуст без pagination,
ready/mergeable/behind0; metadata не менялись, merge/delete нет, приёмка прежняя.

## Интеграция — LOG-1032

PR150 merged в nightlya9391a26a29c584d922f658e649fd2a233ae9826 из checked
head5c0ef16a90da79dcfe49eb50818de8b95b0f6f99. Финальные37 checks завершены:
36 SUCCESS/1 expected legacy skip, required4 SUCCESS, pending/failed0;
полный feedback пуст без pagination. Host46657418319 attempt2/Android
46657418548 attempt1/environment46657418528 attempt1 SUCCESS. Полные
metadata/jobs/log ZIP/SHA и прежние failures/retries сохранены в ignored
continue-full/integration. Metadata PR до финального merge больше не менялись.

Merge parentsd1ce048/5c0ef16 и treeb9c5f240 равен checked head. Nightly и
origin/nightly совпадают, main883e0ea прежний. Feature удалена local/remote/
tracking; обе dirty записи и очередь побайтово сохранены при equal-tree switch.
A63 passed/P08.05 и .1–.5 done, BUG-013–016 resolved. Все98 definitions/97
прочих criterion states и80 исходных problem rows сохранены. T11 partial/P08
in_progress до P08.06; следующий шаг planned, не начат. Пять правил AGENTS.md
подтверждены локальной матрицей и финальным exact-head CI, исключение
необратимости ADR-0021 сохранено. Итоговые records локальные без нового
commit/push; post-merge CI не объявляется прошедшим, release/tag нет.
