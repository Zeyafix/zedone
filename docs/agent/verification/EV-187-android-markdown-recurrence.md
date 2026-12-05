# EV-187 — повтор Android Markdown fill после FIX.16

Дата: 2026-12-04. Шаг FIX.18; GAP-059, T08/T16/A41.
Статус: диагностический срез принят PR163/head6c43c09 в nightly44c0325 после full CI39/required4/equal tree. GAP-059 in_progress; causal FIX.18 blocked до нового реального native failure evidence. Actual original composition и безопасное исправление неизвестны.

## Новое свидетельство — LOG-1128

Единственный адресный recovery Android47341641462/attempt2 прошёл:
native Markdown exact UI/API text, обратная операция и cleanup подтверждены.
Полный PR CI39:38 SUCCESS/1 expected environment skip,4 required SUCCESS;
feedback пуст. В attempt2 GitHub переиздал все job IDs, но20 execution/step
timestamps неизменны: реально повторены только shell и зависимый gate.
Полные metadata/ZIP30+121+15 entries/CRC/SHA сохранены до интеграции.

Chrome158.0.8127.107/Node24.22.1/Windows: plain helper exact green; активная
CDP IME composition исходного диапазона0..10 перед Ctrl+A оставляет DOM
selection0..63, однако единственный insertText коммитит только композицию.
Получена точная строка replacement+source.slice(10), тот же `*важно**` хвост;
старый10000ms assertion red. Native composition events сохранены, исходный
текст в эксперименте синтетический. Это причинный эксперимент механизма
helper; наличие композиции в исходном Linux WebView не было записано и
не доказано совпадением симптома.

ArrowRight/End/Escape/ArrowLeft/Tab не решили замену; отмена композиции
пустым текстом или удаление дали итоговую exact строку ценой промежуточного
изменения исходного текста. Такие варианты не приняты как безопасный fix.
Продуктовый код/helper не менялись; автоматический повтор ввода и DOM
value assignment не добавлены. Все traces/сравнительные assertions/SHA
остались в ignored reports; нового Device/native UI прогона не было.

После этого ограниченного разбора принят независимый port PR161/head6f06de1
в nightlyc7f883f с равным checked tree08e88385, full CI/пустым feedback.
Feature сохранена, watch161 off. Это не приёмка FIX.18/закрытие GAP-059.
Следующая реализация FIX.18 — отдельной веткой от новой nightly после
сохранения checkpoints; затем возврат к journal .2.2.2.

## Рабочая карточка

- Цель: установить причину повторного неполного замещения текста после
  принятого FIX.16, проверить минимальное причинное исправление отдельно
  от доставки исходной сессии P08.07.2.2.1.
- Источник: PR161/head6f06de1b70f3583e5267c2099aaf1fd1dcf5d747,
  Android47341641462/attempt1, shell145071076113/gate145084925817.
  Принятая база nightlyea5d5e3; три helper/scenario файла имеют те же blobs
  в базе и feature. Runtime порта сессии не изменял их.
- Scope: диагностика native fill, воспроизводящий эксперимент, минимальный
  подтверждённый fix и регрессия; самостоятельная ветка от nightly при
  реализации. Продуктовый код меняется только при доказанном дефекте.
- Проверки: полный исходный CI, один адресный recovery того же head,
  причинный red→green, нужные host/native проверки, полный новый CI.
  Локальный native UI — только Device/agent-device.
- Обратимость/отказы: точная замена, очистка, обратная замена и отказ до
  записи при неготовом поле; синтетические данные и окружение очищаются.
  Assertions, общий10000ms и workflow15m не ослабляются; повторная вставка
  для исправления уже неверного значения не считается решением.
- Связь с поставкой: PR161 был отложен до разбора GAP-059. LOG-1128: после
  независимого воспроизведения механизма/полного CI порт принят отдельно;
  GAP-059/FIX.18 остаются открыты, source helper в PR161 не менялся.

## Исходный результат — LOG-1127

PR161 завершил39 checks:36 SUCCESS,1 expected environment skip,2 failure.
Android20 SUCCESS, shell и строгий aggregate failure; host14 SUCCESS,
environment2 SUCCESS/1 skip. Required Android gate отклонил реальный отказ
shell; ранние cancelled synchronize runs относятся к другому событию.
Полный feedback пуст, behind0/mergeable; merge не выполнялся.

Shell прошёл startup/keystore/lifecycle, shell, cards/editor/domain/moves,
tags/search/trash/history/cleanup/accessibility и дошёл до Markdown edit.
Вызов check-ui-markdown.mjs:101 через fill в
check-ui-android-scenarios.mjs:70 не получил точное значение; оставшиеся
9051ms общего10000ms истекли. Состояние configured/complete/idle,
card-description в фокусе, pageErrors/alerts пусты, статус «Сохранено».
Новый Markdown появился перед старым хвостом начиная с `*важно**`;
смешанная строка попала в сохранённое описание. Probe cleanup completed.
Продуктовый дефект и точный timing этого ввода пока не доказаны.

После Ctrl+A helper уже ждёт фокус, доступность и selection0..value.length
перед единственным Input.insertText, затем точное итоговое значение.
Host-регрессия FIX.16 моделирует partial selection, затем полное выделение;
она не объясняет повторный native failure после принятого guard. Прежние
red→green/успешные CI FIX.16 сохраняются как исторические доказательства
своего scope, а GAP-059 вновь in_progress. FIX.16 done не переписан;
дальнейшее расследование выделено в FIX.18.

Metadata,22 jobs, annotations, полный ZIP470 entries/CRC и SHA-256 сохранены
до повтора в ignored docs/reports/p08-07-session/pr161-6f06de1-shell-attempt1.
Fresh PR snapshot также сохранён. Native ci_rerun принял ровно один
адресный recovery android(shell) на том же6f06de1, accepted1/limit1;
результат и штатный зависимый gate ещё не получены. Успешный повтор сам по
себе не закрывает причину. Source/body/budgets/assertions не менялись.

## Ограничения и передача

Новых локальных host/native тестов, Device/установки APK, commit/push нет.
Пять правил проекта проверены в доступном scope: cleanup подтверждён;
общий API не обходился; журнал/очередь/EV актуализированы; новый Android
Markdown отказ сохранён и паритет по нему не принят; точные assertions и
единый источник данных сохранены. Завершение FIX.18/порта не заявляется.
GAP-048/FIX.17 остаются принятыми: три split tags jobs SUCCESS;
GAP-060/T11/P08.06.3/GAP-061/BUG-021/P08/P09 прежние.

Далее продолжить причинное расследование FIX.18: сохранить actual native
composition/commit состояние без текста/секретов, выбрать подтверждённый
способ завершения композиции с сохранением исходного текста, проверить
red→green/refusal/reverse/host/native CI. Перед отдельной веткой сохранить
dirty checkpoints; новых same-head retries нет. Watch161 после merge off.

## Продолжение FIX.18 — диагностический срез

База nightlyc7f883f85ee53c4fea8affd568c69d9a507ca0fd; отдельная ветка
fix/gap-059-native-input-evidence. Пять исходных dirty checkpoints и binary
patch сохранены побайтно до переключения; дерево исходной feature равно
базе, runtime сессии отдельно не переносится.

Выбран ограниченный срез: bounded metadata фокуса/selection/IME событий
вокруг одного native fill, воспроизводящая host-регрессия активной
композиции и проверки отсутствия текста/секретов в диагностике. Диагностика
не меняет ввод и не подменяет original error. Предыдущая неизвестная
композиция помечается unknown, а не выдаётся за отсутствие IME.

Продуктовый код, retry, DOM value assignment, принудительная отмена
композиции, assertions/10000ms/15m вне scope. Причинное исправление и
закрытие GAP-059 требуют actual native evidence, а не сходства симптома.
Проверки: host delayed selection/exact/clear/reverse/refusal плюс real CDP
composition red, bounded/secret-safe trace, original error и listener
cleanup. Device используется для локального native ввода, read-only
подключение разрешено только для метаданных. Новый CI пока не выполнен.

## Результат диагностического среза — LOG-1129

В nativeControls.fill подключён временный read-only observer. Он записывает
фокус/подмену элемента, длину/selection, относительное время и события
composition/beforeinput/input/select/focus; сохраняет последние40 событий,
счётчик отброшенных и не более12 снимков фаз. Текст, ID/имена/selector,
event.data, URL и ключи отсутствуют; названия фаз/inputType ограничены.
Установка/снимки фаз делят1s протокольной работы, итоговый снимок/cleanup
имеют ещё по1s. Поздний observer удаляется после установки; ошибка сбора
или печати не подменяет исходную. На успешном вводе отчёт не печатается.

Composition unknown означает отсутствие наблюдавшегося события, а не
отсутствие native IME. Проверка реально начатой до подключения композиции
подтверждает unknown. Последующие события сохраняют isTrusted отдельно:
Chromium после CDP insertText отправляет compositionend с false. Первый
локальный диагностический assertion ошибочно ожидал trusted завершение и
отказал; итоговая модель хранит фактический признак и не объявляет события
авторитетным состоянием ОС. Исходные logs сохранены privately.

Локальные проверки:

- Финальные Chrome158.0.8127.107 и Opera158.0.8127.37: delayed selection,
  exact Unicode/Markdown replacement, clear/reverse, неполное выделение
  с отказом до вставки; bounded/secret-free metadata, независимые поля,
  подмена элемента, original error, reporter failure, unavailable/hung/late
  observer и cleanup passed. Настоящая CDP IME composition0..10 дала ровно
  одну вставку после selection0..63 и replacement+source.slice(10).
  Прежний exact-value assertion корректно отказал за общий10000ms; тест
  проверяет этот ожидаемый отказ и полную metadata. Это не green fix.
- Полный закреплённый `bun run ui:check --main` exit0: TypeScript/Vite,
  Bun suites, shell Rust/fmt/clippy, desktop lifecycle, все три browser
  slices, maintenance и шесть cleanup combinations passed с итоговыми
  исходниками диагностики. Целевые две installed browser проверки выше
  не выдаются за полный UI-набор Opera. Source comments571/diff passed.
- Android13/AOSP/Device: Unicode ввод в несохранённый диалог создания
  пространства точен по read-only WebView101 проверке; metadata input/
  selectionchange и неизвестная композиция записаны без текста. Native
  fill helper через CDP локально не запускался. Очистка/обратный ввод не
  приняты: Device отклонил empty stdin, затем устаревший ref без dispatch.
  После свежего snapshot диалог отменён через Device, пространство не
  создано; observer/forward удалены, собственный Device выключен. Это
  частичная проверка метаданных, не полная Android Markdown приёмка.

Наблюдение добавляет протокольные чтения и может менять timing. Отсутствие
повтора не доказывает исправление. Продуктовые Rust/UI/API/SQLite и workflows
не менялись, повторов вставки/CI нет; assertions/10000ms/15m прежние.
Новый exact-head host/Linux/native Android CI, commit/push/PR/интеграция
не выполнялись. FIX.18/GAP-059 остаются in_progress; P08.07.2.2.2 planned.

Пять правил: обратные действия/refusal проверены host, несохранённый
Android draft отменён; общий API человека/агента не менялся; docs обновлены;
Android parity частична и явно ограничена выше; источник данных прежний.
Все98 criterion definitions/states и92 issue IDs/states сохранены, evidence
T08/T16/A41/GAP-059 дополнен; исходная история/пять checkpoints сохранены.
Далее проверить диагностический срез новым native CI и при повторе связать
фактические selection/composition/beforeinput с причиной; только затем
выбирать безопасный fix. По успешному повтору GAP не закрывать.

## Подготовка нового native CI — LOG-1130

По поручению продолжить проверен состав10 файлов и происхождение связанных
checkpoint записей. Свежая nightlyc7f883f равна базе ветки; PR этой ветки нет.
Все4 source SHA совпали с финальными локальными проверками LOG-1129,
дополнительных runtime/Device проверок не заявляется. Десять исходных файлов
сохранены отдельно до публикации, noreply/ignored tracked guards passed.
Готовится самостоятельный диагностический commit/PR в nightly; новый CI,
feedback/интеграция ещё впереди. Safe fix не выбран, GAP-059 открыт.

## Новый native CI — LOG-1131

[PR163](https://github.com/Zeyafix/zedone/pull/163),
head7173c70142a0a692495bcb891db3951f659cd2f4,
fix/gap-059-native-input-evidence → nightly. Коммит включает10 согласованных
файлов,633 additions/35 deletions; staged review/privacy/noreply/source
SHA equality/98 criterion definitions-states/92 issue IDs/история passed.
Native create связал PR; title/body/head/base прочитаны обратно и совпали,
behind0/mergeable/autoMerge=false, полный feedback пуст без pagination.
Начальные3 route checks pending, полный exact-head host/Linux/native
Android CI/required4/интеграция ещё впереди. Source прежний, новых local
runtime/Device/Package runs нет, body до результата не редактируется.
GAP-059/FIX.18 in_progress; safe fix/actual native cause неизвестны,
успешный run не закрывает GAP. Следующий шаг — полный CI/feedback; при
отказе сохранить native input trace и полный оригинал до recovery.
Пять правил/ограничения LOG-1129 прежние, publication checkpoint локален.

## Частичный CI — LOG-1132

Exact head7173c70:6 SUCCESS/1 expected environment skip/29 pending,
failed0; environment Windows required SUCCESS. Пока зарегистрированы36
outcomes, три будущих platform aggregates ещё отсутствуют. Android shell
и host suites не приняты, полный ожидаемый39/required4 pending. Feedback
пуст без pagination, behind0/mergeable/autoMerge=false. Source/body прежние,
повторов нет, наблюдение163 уже активно и не менялось; полного native CI,
интеграции или safe fix эта одна успешная required не доказывает.
GAP-059/FIX.18 in_progress, checkpoints локальны; далее полный CI/feedback.

## Native CI принят, host pending — LOG-1133

Exact head7173c70:27 SUCCESS/1 expected environment skip/9 pending,
failed0; required Android/environment SUCCESS, два host aggregates ещё
не зарегистрированы. Все22 outcomes Android47395894612/attempt1 SUCCESS,
environment47395894570/attempt1 success; metadata/jobs22/3 и полные ZIP478/
15 entries/testzip CRC/SHA сохранены отдельно от прежних PR161 доказательств.
Native shell145261302664 подтвердил Markdown exact API source/UI edit/agent
reverse/reload/completion и probe cleanup; gate145270323698 подтвердил
ROUTING/REQUIRED/RESULT=success/true/success. Это новый native helper run,
не recovery и не доказательство состояния IME исходного отказа. Native
совместимость диагностики подтверждена успешным вводом; failure trace в
этом прогоне не требовался и за причинный fix не выдаётся.
Host suites ещё pending, full CI39/required4/интеграция не приняты.
Feedback пуст без pagination, behind0/mergeable/autoMerge=false. Source/body
прежние, повторов нет, watch уже активен и не менялся. T08/T16/A41 получили
только evidence; состояния98 критериев/92 issues прежние. GAP-059/FIX.18
in_progress, safe fix неизвестен; далее полный host CI/feedback163.

## Windows cleanup отказ и пауза — LOG-1134

PR163/head7173c70: Windows shell отказал уже после успешных новых native
input regressions/Markdown/lifecycle/maintenance, на ожидании скрытия
«Проверить результат очистки» после исходного replay за30000ms. Итоговый
Windows gate корректно failed. Original metadata/jobs/annotations/full job
logs/SHA сохранены; host workflow на снимке ещё in_progress, artifacts0.
Шесть cleanup/client/fixture blobs равны nightly. Один локальный original
cleanup probe прошёл все6 combinations/exit0, причина исходного CI пока
не доказана. Recovery/source changes/timeout increases/merge не было.
По прямому указанию разработчика работа остановлена, watch163 выключен;
локальная проверка к моменту остановки уже завершилась. Source/body и
состояния критериев/GAP прежние. Продолжить разбор только после явного
возобновления, не закрывать исходную причину локальным успехом.

## Обновление принятой базы — LOG-1141

FIX.19/GAP-062 принят отдельно PR164/head0d06a9c → nightlyc242f06,
equal tree7c4d05a8, actual39/required4/empty feedback и полные3 workflows
archives/CRC/SHA сохранены. В feature163/head7173c70 выполнен обычный
merge --no-ff --no-commit этой базы. Три conflicts только docs согласованы
по происхождению: original EV-187 полностью содержится в incoming history,
полная journal/queue история сохранена, latest acceptance checkpoints
перенесены. Все4 diagnostic source blobs прежних7173c70; cleanup runner/
guide — acceptedc242f06, product/API/workflows прежние. Comments571 passed,
новых local runtime/Device runs нет; commit/push/new full CI ещё впереди.
После нового head требуется одно обновление body и обязательный full CI39/
feedback, old-head retry не выполняется. GAP-059 остаётся открытым.

## Новый head и replacement CI — LOG-1142

PR163/head0d6c11843c5280e8509edcfddc02f69d8698f51e,
parents7173c70+c242f06/tree812d3afe, ordinary push без force. Все4 diagnostics
blobs прежние7173; cleanup/guide acceptedc242. Final PR9 files/458 additions
33 deletions; source/stage/privacy/noreply/обе истории/98/93/comments571
passed. Body один раз обновлён после head/readback совпал, behind0/mergeable,
полный feedback пуст. Новых local runtime/Device прогонов нет; новый CI/
интеграция163 ещё не приняты. Edited заменил synchronize: ранние Android
47488356386/host47488356394 cancelled, env47488356408 success; полные metadata/
jobs/ZIP113/36/15/CRC/SHA сохранены. Три old aggregate failures native logs
подтвердили RESULT=cancelled, это не runtime failure replacement. Replacement
Android47488415634/host47488415576 queued, env47488415506 success/ZIP15
сохранён. Fresh summary4 SUCCESS/1 expected skip/31 pending/3 old cancellation
failures; нужны новые actual CI39/required4/feedback. Source/body прежние,
retries нет. Watch163 возобновляется после паузы,164 off. GAP-059 открыт,
actual native IME/safe fix неизвестны, успешный CI сам по себе GAP не закрывает.

## Уведомление о cancellation failures — LOG-1143

Три уведомлённых failure jobs145575773272/145575339432/145575347316
точно совпадают с сохранёнными native gate logs RESULT=cancelled для ранних
sync Android47488356386/host47488356394. Replacement Android47488415634/
host47488415576 metadata queued, environment47488415506 success; все на
0d6c118. Fresh summary6 SUCCESS/1 expected skip/29 pending/3 старых gate
failures, feedback пуст/behind0/mergeable. Runtime failure replacement не
доказан, повторов/source/body изменений нет; watch уже активен и не менялся.
Полный новый CI/интеграция pending, GAP-059 открыт; далее replacement/feedback.

## Независимый Linux instance failure — LOG-1144/1145

Terminal PR163/head0d6c118:36 SUCCESS/1 expected skip/2 failures — только
Linux shell и его aggregate. Отказ до browser UI: occupied-directory
instance test не получил endpoint после drop тестового lock; startup stderr
не сохранился. Windows/Android SUCCESS, полный feedback пуст; replacement
metadata/jobs/ZIP121/478/15 entries/CRC/SHA сохранены, original retries нет.
FIX.18 blocked на независимом GAP-063/FIX.20/EV-189; input source/body/ref
прежние, watch163 off. Explicit unlock/retained-clone regression проверена
локально Windows отдельно от diagnostics; actual Linux/full CI/интеграция
впереди, причина исходного CI не восстановлена. После приёмки FIX.20 —
ordinary merge базы в163 и новый полный CI. GAP-059 остаётся открытым.

## Принятая instance test база — LOG-1150/1151

FIX.20/GAP-063 принят отдельно PR165/head4dde2ea → nightly7011285,
equal tree14d03e89, full39 (38 SUCCESS/1 expected skip)/required4/empty
feedback; все3 workflows attempt1 SUCCESS/полные ZIP121/478/15/CRC/SHA.
Actual Windows/Linux instance5/5/все6 cleanup combinations и прежняя native
Android матрица passed. Resolved только доказанная test-release предпосылка,
исходный Linux startup stderr/точная причина неизвестны. Feature165
сохранена/watch off/закрытый body не редактируется.
В PR163/head0d6c118 подготовлен ordinary merge accepted7011285. Три doc
conflicts согласованы по полным histories/доказанному EV-187 superset и
latest acceptance checkpoints, safety stash сохранён. Four diagnostics
blobs прежние7173, instance/host/cleanup — accepted7011285; обе developer
главы сохранены автоматически. Comments571 passed, новых runtime/Device
runs нет; commit/push/new full CI39/required4/feedback ещё впереди.
GAP-059 остаётся открытым; новый успех не восстанавливает actual native
IME-состояние и не считается safe input fix. Original CI retries нет.

## Новый head с принятой instance базой — LOG-1152

PR163/head6c43c09bd9838417ece66a0752e875b299568b0b,
parents0d6c118+7011285/tree7a15fada, ordinary push без force. Four diagnostic
blobs прежние7173, instance/host/cleanup accepted7011285; final9 files/
465 additions34 deletions. Source/stage/privacy/noreply/comments571/98/94/
обе histories passed. Body один раз обновлён/readback совпал, behind0/
mergeable/feedback пуст, source/body/retries дальше прежние.
Replacement Android47494158541 pending/host47494158626/env47494158548 queued.
Early sync host47494117024/env47494116999 cancelled, полные metadata/jobs/
ZIP14/7 entries/CRC/SHA сохранены; early Android47494116994 ещё queued на
single snapshot. Full current CI39/required4/интеграция pending, новых local
runtime/Device runs нет. Watch163 возобновляется после blocked/unwatch,
165 merged/watch off/закрытый body прежний. GAP-063 принят в test scope,
original Linux причина неизвестна; GAP-059/actual native IME/safe fix открыты.

## Уведомление о четырёх cancelled gates — LOG-1153

Все4 failure URLs163/head6c43c09 принадлежат early sync Android47494116994/
host47494117024/env47494116999. Native logs Android/environment/Ubuntu/
Windows gates каждый подтвердил ROUTING/RESULT=cancelled, REQUIRED пуст
после отмены route. Это корректный отказ aggregate, не runtime failure.
Все3 workflows completed/cancelled, jobs3/5/3, полные metadata/jobs/ZIP7/14/7
entries/CRC/SHA сохранены. Replacement Android47494158541/host47494158626/
env47494158548 queued; полный actual39/required4/интеграция pending.
PR readback0 passed/3 pending/4 old cancellation failures, feedback пуст/
behind0/mergeable. Source/body/retries/watch прежние, новых runtime/Device
прогонов нет; next — actual replacement CI/feedback, GAP-059 открыт.

## Приёмка диагностического среза — LOG-1154

PR163/head6c43c09 принят:38 SUCCESS/1 expected skip/required4 SUCCESS,
полный feedback пуст. Все3 replacement workflows attempt1 SUCCESS,
jobs14/22/3, полные metadata/jobs/ZIP121/478/15 entries/CRC/SHA сохранены.
Полные Linux/Windows shell logs подтвердили диагностический guard и реальную
CDP composition regression: исходный exact assertion остаётся ожидаемо red,
одна вставка/полное выделение/active IME/suffix lengths без текста. Все6
cleanup combinations и accepted instance passed; Android exact UI edit/
agent reverse/cleanup passed. Ранние cancelled jobs сохранены отдельно.
Native merge создал nightly44c0325e9e6bafdddfb17e33cd89950f5814015a,
parents7011285+6c43c09, tree7a15fada02a6a814690cc8df44c56aa44ad393dd
равен checked head. Три dirty checkpoints/patch сохранены до merge,
feature local/origin сохранена, watch163 off. Закрытый body не меняется.
Принята диагностика, а не causal safe replacement fix. GAP-059 in_progress,
actual original native composition неизвестна; causal FIX.18 blocked до
реального повторного отказа с новым metadata. Ни green CI, ни прежний
controlled composition experiment не закрывают этот GAP.
Пять правил: обратимость/refusal/observer cleanup и общий agent reverse
проверены, API/права/SQLite authority прежние, docs актуальны, actual обеих
платформ regression passed; локальные Device limitations сохраняются.
Следующий готовый независимый шаг — planned P08.07.2.2.2 durable journal,
сначала его карточка; реализации/controller/public endpoint пока нет.
