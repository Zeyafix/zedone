# EV-180 — Расследование Android pairing startup BUG-021

LOG-1093: FIX.16 принят PR157/nightly7cb2ad2 после двух полных CI37/required4
и пустого feedback; GAP-059 resolved только в scope helper, [EV-181](EV-181-android-text-input.md).
Точный исходный WebView timing неизвестен; BUG-021 not_reproduced/открыт,
P08.06.3/full P08/P09 отдельно. Ветка сохранена, active_work null.
Ниже исторические checkpoints.

Продолжение GAP-059/FIX.16 и P08.06 — [EV-181](EV-181-android-text-input.md),
LOG-1086–1087: helper verified локально, новый native CI/интеграция pending.
BUG-021 остаётся not_reproduced/открыт; причинное расследование при повторе.

Текущая точка LOG-1084: PR156/head d57c254 интегрирован nightly9eb1f7a
с равным tree9c91357f после полного CI37/required4 и пустого feedback.
Feature refs сохранены локально/origin, BUG-021 not_reproduced/открыт;
причинное расследование продолжится при повторе. GAP-059/FIX.16 и полный
P08/P09 отдельно; post-merge CI не принят. Active_work null.
Ниже исторические checkpoints.

Текущая точка LOG-1081: разработчик поручил PR и merge при успешном полном
CI/feedback, сохранив ветку. BUG-021 временно not_reproduced, открыт;
причинное расследование продолжится при повторе. Исправление не заявляется.
Прежние ограничения приёмки сохраняются. Ниже исторические checkpoints.

Текущая точка LOG-1080: причина BUG-021 не воспроизведена и не исправлена.
Ветка fix/bug-021-android-startup, диагностический source d1746e7 опубликован.
32 новых startup и две полные native tag-матрицы passed, исходные APK/данные
восстановлены. Baseline Linux Android20 passed; diagnostic source recovery
завершился18 success/2 failure: tags/3 restorations passed, shell упал на
Markdown fill (новый GAP-059), aggregate отказал. Полный CI не принят.
Product runtime прежний, active_work null, FIX.15 остаётся in_progress.

## Рабочая карточка

- Шаг: FIX.15 / P08.06.3, BUG-021; поручение разработчика от 2026-12-03.
- База: nightly1a6f7c6, отдельная fix/bug-021-android-startup. Два исходных
  изменённых документа журнала/EV-179 сохранены в ignored reports.
- Цель: установить воспроизводимую причину отсутствия public.json при initial
  Android Rust-host readiness и проверить исправление.
- Scope: startup fixture/его runner и необходимая регрессия; продуктовый код
  только при доказанной причине. Лимиты25s/15m, selectors, assertions и полная
  очистка/восстановление сохраняются.
- Требования: T09/T11/T16; приёмка прежних98 критериев не расширяется.
- Проверки: исходный CI log, причинный red→green, применимые локальные
  автоматические проверки и native Device, SHA-256 восстановления APK/данных.
- Обратимость: изолированные fixtures удаляются, OS keys/transport очищаются,
  исходные APK/данные восстанавливаются; общий API человека/агента сохраняется.
- Результат: диагностический срез проверен, причина BUG-021 и причинное
  исправление не доказаны. Все ограничения приёмки сохранены.
- Далее: при первом инструментированном startup failure сопоставить
  stage/process/marker, воспроизвести механизм и проверить причинное
  исправление. GAP-059/FIX.16 — отдельная задача native Markdown input.

## Локализация — LOG-1077

Исходный CI PR153 attempt2/job144058739720 не имеет process/stage/logcat
снимка. Convergence и names прошли, deletion остановился до tag assertions.
Локальный первоначальный runner в текущем окружении отказал раньше startup
на30s streaming install большой debug APK. Оригинальная установка сохранилась;
этот иной отказ не считается воспроизведением BUG-021.

Временно добавлены фиксированные startup stages только в debug acceptance
fixture. Двенадцать новых изолированных native fixtures через Device прошли
startup, OS-key cleanup и удаление. Исходная APK и все58 app files восстановлены
по SHA-256. Это локализация, не полная tag-матрица и не исправление причины.
Проверенные Tauri mobile/plugin manager и Wry main pipe исходники побайтно
совпали с закреплёнными registry archives; локальная подмена этих файлов
не объясняет различие с CI.

На неизменённой nightly1a6f7c6 запущен исходный Android workflow47108464318
с интегрированной FIX.14. Результат ещё ожидается. Отдельная локальная
диагностическая сборка без debug symbols уменьшает только объём APK для
native установки;25s readiness/15m CI и assertions не меняются. Продуктового
исправления, нового commit/push/PR нет; BUG-021 остаётся in_progress.

## Диагностический срез — LOG-1078

Полная локальная последовательность convergence/names/deletion прошла
с прежними assertions/readiness/cleanup. Все три восстановления APK/app files
подтверждены runner SHA-256. Использована временная debug acceptance сборка
с фиксированными stage markers и отключёнными debug symbols; последний
вариант классификатора с проверкой процесса этим прогоном ещё не проверялся.
Основной Device выключен; его исходные APK/данные сохранены.

Для следующего Linux failure добавлен debug-only startup.stage: фиксированный
этап и process identity остаются в sandbox, в отчёт допускается только
разрешённое имя этапа и совпадение с наблюдаемым процессом. Это отличает старый
marker после restart от текущего этапа, не публикуя PID/paths/секреты. Новый
probe делит прежний общий2s/per-probe500ms budget, исходная ошибка сохраняется.
Release feature guard,25s readiness,15m workflow, selector union, прикладные
assertions и lifecycle/cleanup не меняются. Product runtime/API прежние.

Последний диагностический вариант:9 unit tests/54 expectations, исходные
CI routing/cache/Rust guards, source comment policy и Rust fmt passed;
x86_64 acceptance APK собрана. Создан отдельный свежий AOSP API33 Device
с2 cores/2GiB/software GPU для приближения к CI; исходный AVD не менялся.
На свежем Device полная tag-матрица ещё выполняется. Исходный Linux workflow
на nightly также pending. Дальше — отдельный source commit/ветка CI для
наблюдения failure, без объявления root cause или продуктового исправления.

## Полная локализация и первый source CI — LOG-1079

- Две полные последовательности convergence/names/deletion на Windows host
  и native Android через Device прошли: основной AOSP4 cores и свежий AOSP2
  cores/2GiB/software GPU. Вторая использовала d1746e7 diagnostic runtime.
  Все шесть APK/app-file SHA restorations и OS-key/transport cleanup passed.
- Дополнительно12 обычных новых startup и20 с25s опросом сразу после начала
  Device launch прошли. Две задержки около12s раннего опроса произошли до
  появления процесса; после его появления backend был готов примерно за2s.
  Это не воспроизведение исходного initial readiness failure.
- Native read-only synthetic failure control проверил актуальный classifier:
  stage=publish/process_match=true, исходный error сохранён,189ms. Это
  проверка диагностики на живом fixture, не причинное воспроизведение BUG-021.
- Основной Device выключен после восстановления исходных APK/58 files;
  fresh Device восстановил исходную APK/пустой manifest. Собственная свежая
  установка удалена, Device штатно выключен и только созданный для задачи
  AVD удалён после проверки путей. Исходный AVD сохранён, pending IME restore0.
- Baseline Android47108464318/nightly1a6f7c6 attempt1:20 jobs SUCCESS, три
  tag suites/три SHA restorations/cleanup passed, classified startup failure0.
  Полные logs ZIP/metadata/hash сохранены в ignored reports.
- Diagnostic commit d1746e7831b49a12b8b9dc6bb3bcc14694dd80f2 отправлен в
  отдельную ветку без PR/merge. Android47110694122 attempt1:17 success,
  shell failure, tags cancelled и aggregate failure. Tags успел пройти
  deletion/recovery, но15m остановил последнюю часть/cleanup; только два
  финальных acceptance результата и два SHA restoration в логах. Это
  неполный job, не startup failure и не пройденная матрица.
- Shell дошёл до search после успешных startup/API/domain сценариев;
  check-ui-search.mjs:61/78 остановился по прежним10000ms, state=idle,
  configured, pageErrors пусты. Полная Search event trace сохранена отдельно
  для GAP-053/FIX.09; связь с BUG-021 не доказана, поиск в этом scope не меняется.
- Один failed-jobs recovery47110694122 attempt2 того же d1746e7 запрошен
  после сохранения исходных logs/metadata/hash.17 успешных jobs не повторяются.
  Результат pending; assertions,25s/15m, полная матрица и cleanup прежние.

Обратимость подтверждена cleanup/restoration/удалением своего AVD; общий API
и авторитетные продуктовые данные не менялись. Windows↔Android native scope
проверен, user UI/physical ARM64 runtime не заявляются. Agent/development docs
обновлены;98 criterion definitions/states прежние. BUG-021/FIX.15 остаются
in_progress до причинного воспроизведения и исправления.

## Результат recovery и передача — LOG-1080

Android47110694122 attempt2/d1746e7 completed/failure: latest20 outcomes
18 SUCCESS/2 FAILURE. Реально повторились tags/shell/aggregate;17 прежних
успешных jobs сохранили started_at/completed_at. GitHub выдал новым копиям
metadata другие job IDs, поэтому неизменность исполнения подтверждалась
timestamps, а не равенством ID. Полные attempt2 metadata/ZIP/CRC/SHA-256
сохранены отдельно от attempt1.

Tags SUCCESS: convergence/names/deletion, три финальных acceptance/три
APK/app-file SHA restorations и cleanup passed. Classified startup failure0;
BUG-021 этим не воспроизведён. Ни успешная серия, ни stage instrumentation
не доказывают причину исходного e5ca72e failure.

Shell прошёл search и дошёл до Markdown: fill helper check-ui-android-scenarios
:59/check-ui-markdown:101 не дождался значения поля за10000ms. State=markdown,
configured/complete/busy=false/pageErrors0. Зафиксирован GAP-059 и отдельный
плановый FIX.16; причина ввода не доказана, продуктовый Markdown дефект и
связь с BUG-021 не заявляются. GAP-053 остаётся открытым после успешного
повтора поиска. Общий Android aggregate корректно отказал, full CI не принят.

Новых повторов этого source нет. Причинного red→green для BUG-021 нет;
FIX.15/P08.06.3/P08/P09 остаются открыты. Пять правил в локальном diagnostic
scope проверены выше;98 definitions/states сохранены, T11/T16 дополнены
ограниченными evidence. Ветка содержит диагностику и отчёты, без PR/merge/
main/tag/Release. Все устройства Off, temporary AVD удалён; active_work null.

## Поручение PR — LOG-1081

BUG-021 переведён в not_reproduced по прямому поручению разработчика;
это открытая проблема с неизвестной причиной. PR поставляет диагностику
и результаты исследования. При успешном полном новом CI и отсутствии
неразрешённых замечаний разрешён merge commit в nightly. Ветка остаётся
локально и на origin; при повторе startup failure расследование возобновляется.
Прежние failure attempts/GAP-059 и ограничения98 критериев сохраняются.

## PR156 — LOG-1082

[PR156](https://github.com/Zeyafix/zedone/pull/156), headd57c254d433f4010943ea44e4884c8f23a7758c8,
base nightly, behind0/mergeable. Readback title/body/head/base совпал,
полный начальный feedback пуст. Новый full CI pending; merge разрешён только
после успеха/feedback, feature refs сохраняются. BUG-021 not_reproduced/открыт.
Эта запись локальная после публикации и не меняет проверяемый head.

## Интеграция PR156 — LOG-1084

Checked headd57c254d433f4010943ea44e4884c8f23a7758c8 → nightly
9eb1f7a94554c378a4c1dc3c8e0a8a82cacbe819, tree9c91357f равен.
CI37:36 SUCCESS/1 expected legacy skip, required4 SUCCESS, pending/failed0;
полный feedback пуст без pagination. Native merge проверил expected head,
body с финальными результатами прочитан обратно. Feature refs оба d57c254
сохранены, local nightly обновлён CAS с сохранением dirty records.

BUG-021 not_reproduced/открыт, root cause не доказан; возобновить при повторе.
Новый Android shell прошёл, GAP-059 не объявляется исправленным.
FIX.15 остаётся открытым в причинном scope; диагностический срез интегрирован.
98 definitions/states/P08/P09/Release прежние, active_work null.
Итоговые checkpoint records локальные; новые post-merge результаты отдельно.
