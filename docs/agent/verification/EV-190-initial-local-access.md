# EV-190 — Первоначальный доступ на новой установке

Текущий результат — **P08.07 done / GAP-060 resolved**, PR [#166](https://github.com/Zeyafix/zedone/pull/166), checked head `7a89340`, integrated `2e970aa` с тем же tree. Full CI39/required4 и приёмка описаны в LOG-1167 ниже. Предыдущие pending/open записи — исторические checkpoints.

Ветка `feat/p08-07-initial-local-access` от `44c0325`. Проверяемый контракт — [ADR-0095](../../architecture/decisions/0095-initial-local-access.md). Предыдущие проверки отдельных портов сохранены в EV-184 и EV-185.

| Сценарий | Наблюдение |
| --- | --- |
| Остановка процесса на каждой границе доставки | Windows: тест завершил дочерний процесс после сохранения намерения, после SQLite commit и после публикации сессии. После открытия базы чужой ID получил отказ, исходный ID завершил доставку того же субъекта. |
| Отмена | До записи прав отмена удаляет временный ключ. Повтор отмены подтверждается. После записи прав отмена отклоняется. Удаление опубликованной сессии не создаёт новую выдачу. |
| Агент и человек | Тест адаптера вызвал настоящий CLI, одновременно отправил два подтверждённых намерения с одним expected и получил одного администратора. Исходная сессия создала пространство, колонку и карточку. После перезапуска карточка прочитана через обычный API. |
| Windows, поставляемый EXE | Собран установщик nightly 0.1.0.70. Его payload запущен с отдельным пустым LOCALAPPDATA. В Chrome подтверждено создание администратора. В Opera созданы пространство, колонка и карточка. После штатного перезапуска агент прочитал карточку через HTTP, переместил её в корзину и восстановил. Установка поверх пользовательского канала не выполнялась. |
| Android, первая сборка | Тестовый подписанный nightly APK установился, но завершился при старте с NoSuchMethodError в getPluginManager. В отдельной рабочей копии пропал генерируемый Tauri proguard-tauri.pro при повторном использовании Cargo target. Следующая сборка использует правило из закреплённого пакета Tauri. |

SQLite хранит прикладные полномочия. Журнал владельца связывает доставку исходной сессии с командой, владельцем и состоянием базы. Секрет в pending заменяется несекретной записью при завершении или отмене. Публичная команда и её производные контракты общие для обеих платформ.

## Продолжение проверки

Область поручения — весь P08.07 в одной отдельной ветке. Журнал, контроллер,
локальные транспорты и форма образуют один пользовательский путь; ранее
принятые storage/session-порты EV-184/185 остаются зависимостями. Открытие
endpoint не предшествует реализации владельческой авторизации и доставки.

- Windows: `cargo +1.99.1 test -p zedone-storage emergency::setup --locked --offline`
  — 6 passed. Реальные process-exit на трёх границах и fault/reopen на тех же
  границах; исходный subject/ID/expected; отказ делегированному writable ключу
  до inspect/replay; 8 повреждений owner/epoch/subject/verifier/session/journal;
  запрет публикации после revoke/replace, защита последнего администратора.
- Windows: `cargo +1.99.1 test -p zedone-adapters --test installation_setup --locked --offline`
  — 2 passed. Настоящий CLI inspect; конкурентные initialize через общий
  controller; обычные space/column/card API и reopen; HTTP отказ чужому Origin,
  дублированным Authorization/Origin, прямому Service, нестрогому/большому JSON,
  неверному expected, отсутствию подтверждения и остановленному controller.
- `bun scripts/check-product.mjs --check-types`, Vue typecheck и
  `cargo +1.99.1 clippy --workspace --all-targets --all-features --locked --offline -- -D warnings`
  прошли. Rust/OpenAPI/TS/validator остаются производными одного контракта.
- Первый полный `check-ui.mjs --main` выявил регрессию при malformed read-only
  ответе: сохранённое изменение HTTP transport проверяло ответ слишком рано,
  поэтому корзина/очистка истории показывали другую категорию ошибки. Исходный
  failed лог сохранён отдельно. Transport теперь честно возвращает `unknown`;
  существующие вызывающие слои проверяют Rust-derived schema перед использованием.
  Повторный полный прогон после исправления фиксируется ниже отдельно.
- Исправлена форма после потерянного ответа initialize: успешный inspect
  `initialized` повторно проверяет прикладную сессию. В штатный browser lifecycle
  добавлены clean-start/явное подтверждение/reload и потеря всех ответов с
  восстановлением через inspect; неизменность повторного конверта и отсутствие
  секрета в намерениях проверяются. Оба новых сценария прошли уже в первом прогоне.
- Снимки до/после сняты с настоящего base `44c0325` и feature host с пустыми
  каталогами, одной светлой темой и viewport 1366×768. Медиа хранятся вне Git.

Устаревший APK с NoSuchMethodError не считается passed. Исправленная stable
сборка 0.1.0.70 в предыдущем треде прошла Device: явная выдача первого
администратора, пространство/колонка/карточка, перезапуск, корзина/восстановление.
Это локальная тестовая подпись, не постоянная подпись выпуска. Новые финальные
артефакты и повторная Device-проверка фиксируются после их завершения.

Пять правил: cancel до commit и обычные access.issue/replace/revoke после него;
одна команда владельца HTTP/CLI/Android IPC; документация user/agent/development
и ADR обновлены; Windows/native Android проверяются отдельно; SQLite хранит
полномочия, journal только доставку. Process-exit не доказывает аппаратный
power-loss. Физический ARM64 runtime, полный T11/P08/P09 и публикация выпуска
не входят в выполненные локальные проверки. GAP-059/BUG-021 не закрываются.
GAP-060 остаётся open до итоговой приёмки/CI/интеграции P08.07.

## Завершённые дополнительные проверки

- `cargo +1.99.1 test --workspace --all-features --locked --offline` на Windows:
  **604 passed**, 0 failed; исходный лог до продолжения сохранён отдельно.
- `bun test tests/commands.test.ts`: **28 passed, 308 assertions**.
  Vue typecheck и check-types повторно passed после изменения Transport на unknown.
- `bun scripts/check-product.mjs --android-runtime`: **602 passed** с отдельной
  изолированной поисковой пробой; 0 failed. Пройдены настоящие loopback/TLS и
  pairing Windows↔Android пробы, Android/host контракты равны; временные файлы
  runner удалены. Новые setup negatives входят в фактически исполняемый бинарник.
  Этот режим не запускает новый unsafe fault-injection audit.
- Финальный локально подписанный release nightly APK **0.1.0.72/x86_64** собран
  штатным package script; manifest/версия/канал/v2+v3 signature/notices/16-KiB
  alignment/SHA-256 проверены. Старый broken nightly перед удалением сохранён,
  его сертификат совпал с исходным test receipt. Существующий stable не удалялся.
- Android 13/API33 через текущий Device: чистая установка без seed; кнопка
  initialize disabled до checkbox, явная выдача; пространство `P08.07 final`,
  колонка `To do`, карточка `First task`. После relaunch доступ и карточка
  сохранены; card trash→restore с явными подтверждениями вернул её в колонку.
  Новая выдача повторно не предлагалась. Проверялся actual packaged IPC путь.
  При одном press Device потребовал complete snapshot; свежий snapshot решил
  проблему. У нижней границы экрана первое касание restore открыло карточку;
  после прокрутки кнопки в видимую область подтверждён именно restore. Это
  ограничение управления/видимости, не доказательство причины GAP-059.

До полного повторного browser результата шаг не считается локально завершённым.
Новые CI/PR/интеграция пока не приняты; локальные проверки пакета не являются
новым Actions package run или опубликованным выпуском.

## Очистка ранее настроенной установки

Дополнительный интеграционный тест сначала воспроизвёл отказ на a5a7a9a:
после подтверждённого удаления рабочих данных и явного retry новой пустой
базы setup оставался `blocked`, ожидался `available`. Исходный red лог сохранён.
Причина — завершённая выдача старой базы оставалась в журнале доставки.

Сброс journal в available выполняется только после завершения удаления всех
выбранных рабочих файлов в существующем авторизованном cleanup transition.
Во время очистки и до явного retry настройка blocked; новый DB marker ещё
не создан. Отмена и copies-only apply сохраняют initialized и исходную сессию.
Новый initialize требует свежих expected/ID/подтверждения; старый ID/ключ не
возвращаются. ADR-0095 и инструкции пользователя/агента уточнены.

- Windows: installation_setup **3 passed**, installation_cleanup **6 passed**;
  финальный повтор installation_setup **3 passed**, Clippy passed.
- Native Android: фактически собраны и исполнены все **3 installation_setup**
  теста с исправлением, в том числе cancel, copies-only, полный cleanup,
  explicit retry, новый subject/key и отказ старому ключу. Remote runner очищен.
- `bun scripts/check-ui.mjs --main` завершился **exit 0**: 25 shell Rust tests,
  lifecycle/board/touch, clean setup/lost reply, desktop lifecycle, maintenance
  и все6 cleanup combinations passed. Этот полный browser прогон проверял
  source a5a7a9a; последующая одноcтрочная правка cleanup отдельно проверена
  Windows/native интеграционными тестами. Финальный объединённый CI ещё нужен.

Финальный APK с последней правкой отслеживается отдельно от уже проверенного
0.1.0.72. Прежние failed результаты не заменяются повторными зелёными логами.

## Финальный локальный результат

Nightly APK **0.1.0.73/x86_64** со сбросом журнала после очистки собран,
подписан тем же локальным тестовым сертификатом и установлен как обновление
0.1.0.72. Device подтвердил сохранение настроенного доступа и пространства с
содержимым после обновления. Затем через UI выбран только working_data,
подтверждены состав/потеря данных и удаление; выполнено «Открыть пространства
после очистки». После relaunch снова показаны unchecked confirmation и
исходно disabled initialize. Новое явное подтверждение создало администратора
новой пустой базы, открыло обычный список пространств. Stable сохранён.
Тестовый nightly 0.1.0.73 оставлен на эмуляторе с новой пустой настроенной базой.

Весь P08.07 локально **verified** в заявленном охвате. Базовые полные прогоны
Windows604/native602 и browser25/lifecycle/board/touch относятся к a5a7a9a;
последующая однострочная правка cleanup проверена Windows setup3/cleanup6,
Clippy, native setup3 и финальным Device/packaged73. Старые failed логи,
итоговые логи и checksum manifest сохранены в ignored reports. Новый полный
комбинированный CI и интеграция впереди. Поэтому GAP-060 остаётся open,
T11 partial, A08 и остальные98 definitions/states неизменны; full P08/P09,
main/tag/Release и physical ARM64 не объявлены принятыми.

PR [#166](https://github.com/Zeyafix/zedone/pull/166), head `026fa8602a466582a6ee57c887eb427231ab42b4`, опубликован в nightly. Initial routes3 pending/failed0, feedback пуст. Actual combined CI и интеграция ещё не приняты; source/body frozen до нового evidence. Hosted before/after readback совпал побайтно. LOG-1158.

## Первый CI166: незавершённый просмотр не должен сохраняться

Head026fa86, Android workflow47530133296/job145705322708 отказал в workspace:
`check-ui-android-scenarios.mjs:151`, `localStorage.length` **1 вместо 0**.
Build/host-secrets/unconfigured-shell до этого прошли. Полный native job log,
metadata/jobs и контрольные суммы сохранены. Имя/содержимое ключа original CI
не записал, точный timing не восстановлен. Это не Markdown/IME failure GAP-059.
Снимок PR:27 SUCCESS/1 expected skip/7 pending/1 shell failure, feedback пуст;
Android/host workflows ещё in_progress, полный CI/required4 не принят.
Environment workflow completed SUCCESS/полный ZIP15/CRC/SHA сохранён.

Воспроизведён механизм нового UI: setup inspect проходил через prepare/store,
поэтому неизвестный ответ оставлял бессмысленное сохранённое чтение. Со старым
UI bundle и прерванным запросом после ухода в settings — **1 вместо 0**;
отказ unavailable отдельно оставлял несколько записей при новых монтированиях.
Original logs сохранены отдельно. Это причинное воспроизведение механизма;
имя единственной original CI записи не объявляется установленным.

Исправление ограничено формой: inspect идёт через тот же авторизованный
HTTP/IPC transport без intention store, с 10-секундной границей и общей
проверкой ответа; при unmount чтение отменяется, поздний view не применяется.
Store создаётся лениво только для изменяющих команд. Initialize/cancel/retry,
server ACL, SQLite/journal, API и budgets/assertions native runner прежние.

На обновлённом host прошли **6** сценариев: interrupted inspect/unmount,
обычная выдача/reload, потеря initialize reply + inspect recovery, unavailable
inspect, malformed inspect и quota denial. Все проверки пустоты storage для
чтений сохранены; при quota изменяющая команда не отправляется, после
восстановления storage исходный общий путь работает. Vue typecheck, UI build,
check-types/11 invalid shapes и comments578 passed. Нового полного Rust/
browser matrix не повторяли: Rust/общий client source не менялись; original
полные проверки выше остаются привязаны к прежним source.

Packaged test-signed nightly **0.1.0.74/x86_64**: штатные package signature,
manifest/notices/alignment проверки passed. Собственная пустая test73
установка заменена чистой74, stable сохранён. Через Device: unchecked/disabled
до согласия, уход в settings/возврат, явная выдача, relaunch и доступ confirmed
passed. Device не измеряет localStorage напрямую; exact native CI assertion
обязан пройти в новом полном CI, который ещё не принят.

Пять правил/98 критериев/94 issues прежние; документация developer/EV/queue/
журнал обновлена. Отказ исходного CI не перезапускался и не подменялся.
GAP-060 остаётся open, P08.07 verified локально, CI/интеграция pending.

LOG-1160: fix `9bafacbb7f274eb59ccfaa25e6446acf0ef1313e` опубликован в PR166, exact head/body readback прошёл. Новый CI4 passed/32 pending/failed0, полный actual CI/интеграция pending. Original026 terminal39:36 SUCCESS/1 expected skip/2 shell+aggregate failures, full Android/host/env ZIP476/121/15/CRC/SHA сохранены. Watch прежний, ручных retries нет.

LOG-1161: fresh9baf CI7 passed (6 SUCCESS/1 expected skip)/29 pending/failed0. Required environment Windows SUCCESS; workflow47532317544/attempt1/full ZIP15/CRC/SHA сохранён. Native shell и3 будущих platform aggregates ещё pending, полный новый CI39/required4/интеграция не приняты. Source/body/retries/watch прежние, feedback пуст.


LOG-1162: actual9baf Android47532317550/attempt1/jobs22 **SUCCESS**.
Shell145712136368 прошёл неизменённый workspace `localStorage.length===0`
и все последующие editor/reverse/history/Markdown UI edit/agent reverse
сценарии. Strict Android gate: success/true/success. Полные metadata/jobs/
ZIP478/CRC/SHA9291575a сохранены; original026 failed ZIP476 остаётся отдельно.
Имя original ключа этим не восстанавливается. Новый PR snapshot29 passed
(28 SUCCESS/expected skip)/8 host pending/failed0; required Android/environment
passed, два будущих host aggregates/full CI39/required4/интеграция pending.
GAP-060 open; source/body/retries/watch прежние, feedback пуст.

## LOG-1163: Windows retry fixture

Полный CI `9bafacb` завершился39 outcomes:36 SUCCESS/1 expected skip/2 failures.
Required Android/environment/Linux прошли. Windows shell145712154659 после
failed-inspect упал в malformed-inspect на retry click30s: button detached.
Итоговый Windows gate закономерно failed. Host47532317530/attempt1/jobs14,
полный ZIP121/CRC/SHA8c295571 и metadata/jobs/full failing log сохранены
privately; Android ZIP478/environment ZIP15 прежние, original026 отдельно.

Old fixture снимал synthetic fault до input. При visibility resume форма
может смонтироваться вновь, успешно inspect и убрать кнопку retry. Controlled
visibility refresh после старого release воспроизвёл тот же30s click timeout.
Original точное событие/тайминг не записаны; это причинный counterfactual,
а не утверждение об измеренном lifecycle событии Windows runner.

Исправлен только `scripts/check-ui-setup.mjs`: unavailable/malformed fault
сохраняется до trusted retry click, проверяется refresh во время ошибки,
storage0 и отсутствие initialization до действия. Обычный Playwright click,
30s budget и все прежние assertions сохранены. Diagnostic получает живую
страницу до cleanup. Все6 случаев прошли в Chromium156.0.8078.4,
Chrome158.0.8127.107 и Opera Chromium158.0.8127.89 (18). Comments578 и diff
прошли; отрицательный и успешные логи/counterfactual source/hashes сохранены
в ignored reports. Product Rust/UI/API/общие clients/Android input helpers
относительно9baf прежние, поэтому full Rust/Device/APK не повторялись.
Android22 на9baf подтверждает неизменённый product source, а новый полный
CI с исправленным test fixture ещё pending. GAP-060 open/P08.07 verified;
пять правил и все прежние ограничения приёмки сохраняются.

LOG-1164: test-only correction опубликована commit
`7a893409d3ef57a46858a6747c969cd55a1c2f75`, PR166 → nightly. Local/origin equal,
exact head/body/media readback passed; behind0/mergeable/feedback пуст.
Новый CI0 passed/3 workflows pending/failed0: Android47535166440,
host47535166389, environment47535166425. Full new CI39/required4/интеграция
pending/GAP-060 open. Existing watch прежний, ручных retries/body churn нет;
production неизменён относительно9baf, исходные failures/архивы сохраняются.

LOG-1165: fresh7a89340 CI7 passed (6 SUCCESS/1 expected skip)/29 pending/failed0.
Первый required environment gate SUCCESS; native ROUTING/REQUIRED/RESULT =
success/false/skipped, реальная environment suite по route не требовалась.
Workflow47535166425/attempt1/jobs3/full ZIP15/CRC/SHAb48982a1 сохранён.
Windows retry shell145720966351 и Android shell145720955909 ещё pending;
full CI39/required4/интеграция не приняты. Source/body/retries/watch прежние,
полный feedback пуст, GAP-060 open; остальные приёмочные ограничения прежние.

LOG-1166: actual7a89340 Android47535166440/attempt1/jobs22 **SUCCESS**.
Shell145720955909 прошёл неизменённый `localStorage.length===0`, domain/card/
editor/history/reverse и exact Markdown source/reload/UI edit/agent reverse.
Strict gate145724615575: success/true/success. Полные metadata/jobs/shell/gate
logs/ZIP478/CRC/SHAfab9e892 сохранены; original026/9baf отдельно.
Fresh PR snapshot28 passed (27 SUCCESS/1 expected skip)/9 host pending/failed0;
required Android/environment SUCCESS. Windows retry shell145720966351,
остальная host матрица/два будущих aggregates/full CI39/required4/интеграция
pending. Feedback пуст/source/body/retries/watch прежние/GAP-060 open.
Это новый actual CI, не новый Device/физический ARM64 run; прежние limits
EV-190/пять правил/GAP-059/BUG-021 сохраняются.

## LOG-1167: итоговая приёмка

- Fresh native PR166/head7a893409d3ef57a46858a6747c969cd55a1c2f75 до merge: все39 outcomes terminal (38 SUCCESS/1 expected environment skip), required4 SUCCESS, behind0/mergeable/autoMerge=false и полный feedback пуст без pagination/threads. Host47535166389/attempt1/jobs14 SUCCESS; Android47535166440/attempt1/jobs22 SUCCESS; environment47535166425/attempt1/jobs3: два SUCCESS/штатный skip. Environment gate подтверждает route success/required=false/result=skipped, а не новую полную environment suite.
- Полные host metadata/jobs/ZIP28 entries/CRC/SHA24c77c966ecc929938a0124fca2786d91636502aac48097f218d5f019b377937 сохранены; архив содержит все14 полных combined job logs. Android ZIP478/SHAfab9e892bb69ef77ec28a83ebd8d8d2f8aca8c2cdc6a7e0a0b779d440b2db95d и environment ZIP15/SHAb48982a1692653fdadb6ab820adc4e9a180688adbaea6a2e505ba6d10d541a6d перепроверены. Windows/Linux shell подтвердили clean setup/lost initialize/failed inspect/malformed inspect/storage refusal и все6 cleanup combinations; прежний native storage0/exact Markdown/edit/agent reverse прошёл на текущем head. Original026/9baf failed runs сохранены отдельно, ручных rerun/ослабления assertions нет.
- Три dirty latest checkpoints LOG-1166 и binary patch сохранены побайтно до приёмки. Native merge с expectedHead7a89340 принят: nightly2e970aad88eac2778bb8232acb1f024d2996b7cc, parents44c0325e9e6bafdddfb17e33cd89950f5814015a+7a89340, treeef11f0929568ae0353199a5d0300448243fbb022 равен checked head. Local/origin feature7a89340 сохранены, watch166 выключен здесь и в прежнем треде. Closed body не редактировался, лишние edited workflows не запускаются. Root worktree/его dirty checkpoints не затронуты.
- Весь P08.07 и ещё verified .2/.2.2/.2.2.2/.2.2.3/.2.3/.3 переведены в done; ранее done .1/.2.1/.2.2.1 сохранены. GAP-060 resolved по полной EV-190 локальной Windows/Android/поставляемой матрице плюс current full CI/интеграция. Все98 определения/состояния критериев и94 ID проблем сохранены; единственное изменение состояния проблемы — GAP-060. T11 partial/A08 passed прежние, GAP-059 in_progress/BUG-021 not_reproduced остаются открыты, точные исходные CI circumstances не восстанавливаются новым green run.
- Пять правил: cancellation до commit и refusal после commit, original replay, revoke/cleanup/retry и card trash/restore проверены; человек/агент используют одну installation.setup и обычный прикладной API; user/agent/developer/ADR docs входят в merged scope, EV/queue/journal актуализированы; Windows/Linux/current native Android CI и source-specific EXE/APK Device evidence различены; SQLite остаётся authoritative для прав/данных, owner journal отвечает только за доставку исходной сессии. Новых локальных Device/package runs в этой приёмке нет; physical ARM64/full P08/P09 не приняты.
- Active_work null, last_completed_step P08.07. GAP-060 больше не блокирует P08.06.3: строка planned для новой карточки сверки EV-179/181/182/190 и оставшегося scope на accepted2e970aa. P08.06/T11 ещё in_progress/partial, новых actual Package artifacts/релизов/main/tag нет. Поручение на P08.07 завершено; следующий source/run не начат. Итоговые приёмочные checkpoints локальны без нового commit/push.
