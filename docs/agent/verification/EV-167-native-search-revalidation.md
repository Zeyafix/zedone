# EV-167: причина native search timeout — GAP-053

Дата: 2026-11-28. Шаг: FIX.09. Состояние: in_progress.
Ветка: `fix/gap-053-native-search`, база: `e8dad9d`.

## Цель и охват

Установить причину отказа Android shell search после выбора all и ввода marker,
исправить её и проверить Windows/Android. Исходные assertions, таймаут 10000ms,
общий API, права и данные сохраняются. Повтор CI сам по себе не доказывает причину.

Входы: GAP-053/LOG-818/EV-152, LOG-933–935/EV-166.
Исходные job139229219052 и job141013167234: results не пришли после submit,
status предлагает нажать «Найти», alerts/pageErrors пусты. Нет достаточной
трассы input/composition/submit/IPC для ретроспективного установления причины.

## Проверки

1. Ограниченная трасса событий ввода/касания/submit, параметров поиска без
   текста/секретов и жизненного цикла чтения; воспроизведение причины.
2. Причинная регрессия до/после; сохранение одного явного действия и прежних
   assertions/лимитов, без скрытого повторного submit.
3. Windows desktop/touch и Android APK через Device; изменение/очистка запроса,
   scope туда/обратно, IPC и сохранность исходных данных/установки.
4. Проверка diff/документации/журнала. CI/интеграция фиксируются отдельно.

## Исследование и диагностический срез

Два исходных CI-отказа подтверждены по сохранённым полным логам. Ни один
не содержит событий формы/IPC, достаточных для выбора между потерянным
касанием и поздней инвалидацией. Тот же симптом не доказывает общую причину.
Четыре полных host touch-прогона исходного поиска прошли; воспроизведения
исходного GAP-053 нет. Подстановка случайной задержки или повтор submit
не используется как исправление.

`checkSearch` теперь снимает ограниченную трассу при исходном отказе.
Сохранён весь прежний body сценария, включая assertions и timeout 10000ms;
native controls, SearchPanel, продукт, API, данные и workflows прежние.
События pointer/click/submit/input/composition и переходы closed/idle/loading/
results/error позволяют увидеть порядок. Буфер действий отличает команду
драйвера от фактической доставки. Native IPC фиксирует длину/область,
совпадение текущего DOM с параметрами и исходный callback/error.

Каждый буфер ограничен 128 записями. Нет текста запроса, карточек, ключей,
ID, callback handles, исходного IPC или произвольных исключений. Время буферов
относится к разным JS-контекстам. Наблюдатель снимается в finally; исходная
ошибка проверки остаётся причиной отказа, скрытого retry нет.

Первоначальная замена readonly `invoke`/Java-метода не перехватывала IPC:
readback показал ignored assignment. Финальная версия временно подменяет
объект моста и использует отладочную callbacks-карту закреплённой Tauri;
сохраняет оригинальные message/receiver/result/exception и восстанавливает
живые callbacks/мост. Это уточнение диагностики, не причина GAP-053.

## Проверки и пределы

- Guard диагностики: контролируемые missed target, submit, поздние composition/
  input и IPC различаются; передача исходных message/receiver/result/ошибок,
  callback/error, bound128, исключение secret markers и cleanup passed.
  Неправильная замена readonly метода отвергнута тем же guard (red); финальный
  guard прошёл. Эти искусственные отказы не считаются воспроизведением GAP-053.
- Android: новый APK базового неизменённого продукта построен штатно, выбранное
  устройство открыто Device. UI — только agent-device; CDP использован для
  установки/чтения наблюдателя без ввода, касаний или изменения формы.
  Проверены текущая область → all, marker/Unicode-поиск, очистка и повторное
  открытие. Финальная трасса пустого и STRASSE-поиска содержит для каждого
  один native card.search, matchesInput=true, исходный callback status=ok,
  loading→results. All/marker прошёл ранее; исходный отказ не воспроизведён.
- Исходные APK и все 204 private entries восстановлены побайтово: changed0,
  added0, APK SHA-256 совпал. Собственные четыре OS secret slots удалены
  штатным debug cleanup; тестовый package/SAF-права не создавались.
  Приложение закрыто agent-device, устройство выключено Device.
- Windows полный `ui:check --main` exit0: types/Vite/fmt/clippy, 3 shell tests,
  board/touch/lifecycle и maintenance/recovery passed. После уточнения
  reporter финальный guard повторно проверил исходную ошибку/единственный
  report/ошибку самого отчёта/cleanup; passed. Source-comments/diff passed. Браузер Chromium;
  установленный Node использован через документированный локальный override.
- Полные логи, red/green, native traces, fingerprints и restoration audit —
  ignored docs/reports; в общие документы локальные пути/данные не переносятся.

## Состояние и передача

GAP-053 in_progress, FIX.09 in_progress: первопричина ещё не доказана и
продуктовое исправление не заявляется. Все 98 критериев и 77 остальных
problem rows сохраняют прежние состояния. T10/P07 partial и POST.02 прежние;
P08 не начат. Новый CI, commit/push/PR/merge не выполнялись.

Следующий шаг — получить исходный Android shell failure с подготовленной
трассой в штатном CI, затем сделать причинную регрессию/исправление.
Успешный следующий CI подтверждает срез диагностики, но не закрывает GAP-053.

Пять правил: очистка/повтор и восстановление установки проверены; общий
human/agent API и авторитетные CardStore/Service прежние; agent/development
документация обновлена; Windows/Android охват диагностики описан выше.
Новый продуктовый охват миграций, физического устройства или CI не заявляется.


## Продолжение — LOG-938

Разработчик поручил продолжить; подготавливаются commit/PR и штатный CI
диагностического среза от e8dad9d. Scope включает связанные исходные итоги
PR132/EV-166, объясняющие повторное наблюдение GAP-053. Размер выше ориентира
300 строк: observer, guard, cleanup/приватность и исходные checkpoints
составляют один результат диагностики; независимого изменения продукта нет.
Публикация и новый CI пока ожидаются. GAP-053/FIX.09 остаются in_progress.


При ревью перед публикацией ограничены чтение трассы, попытка очистки и
handle disposal: по 1 секунде каждое. Сам поиск сохраняет 10000ms.
Дополнительный guard с зависшим diagnostic handle подтвердил единственный
исходный отказ, отчёт trace timeout и завершение cleanup; финальный guard
passed. Страница/мост Android и прежний сценарий поиска этим не менялись.


## Публикация — LOG-939

[PR #133](https://github.com/Zeyafix/zedone/pull/133), head
`c797af423455435bed18c518b8aee214c998994a`, от main/e8dad9d. Коммит содержит
10 файлов/659 additions/19 deletions; staged diff/приватность/noreply проверены.
PR ready/mergeable/behind0, autoMerge=false; полные comments/threads пусты,
body/title/credit прочитаны обратно. UI продукта не меняется, media не нужны.

Штатный CI начат:29 suites pending и3 будущих strict aggregates, нового
успешного CI нет. Сохранить исходный search failure с полной трассой до
решений о recovery. Успешный CI подтверждает диагностику, не причину GAP-053.
GAP-053/FIX.09 in_progress, все критерии прежние; merge не выполнялся.
Этот итоговый checkpoint локальный без нового commit/push; далее CI/feedback.


## Исходный Windows shell failure — LOG-940

PR133/c797af4, job141050633223: stableTarget9999ms в прежнем touch history
cleanup после reload перед replay. Session configured/connection confirmed,
busy=true; четыре чтения column.list/space.read/card.list/tag.list остаются
started без headers около9388ms. Оба search cases и новый diagnostic guard
passed; history-cleanup/controls/SpacesView идентичны базеe8dad9d.

Полные исходные log/job/workflow сохранены с SHA-256. Это новое наблюдение
GAP-028 с неизвестной причиной, не доказательство общего корня с GAP-053.
PR Testing отражает исходный отказ. Host workflow nonterminal; один targeted
Windows-shell recovery отложен до terminal, accepted0/limit1. Source/assertions/
10000ms/бюджеты прежние. Остальные checks ожидаются; новый успешный CI/merge
не заявляется, GAP-053/FIX.09 in_progress. Существующий watch сохраняется.


## Единственный Windows recovery принят — LOG-941

Windows gate141054634662 корректно передал исходный shell failure через
RESULT=failure; полный log сохранён. После terminal completed/failure
host workflow46168276051, точного c797af4 и пустого fresh feedback GitHub
принял один targeted windows-checks(shell) recovery, accepted1/limit1.
Другие jobs не запрашивались; фактический охват и результаты ожидаются.
Source/assertions/10000ms/бюджеты прежние, новых commit/push нет.
Дальнейших same-head повторов нет. PR Testing обновлён; GAP-028/GAP-053
сохраняют неизвестные причины. FIX.09 in_progress, нового успешного CI/
merge не заявляется. Существующий watch остаётся активным.


## Полный CI диагностического среза — LOG-942

PR133/head c797af423455435bed18c518b8aee214c998994a: все32 ожидаемых
checks SUCCESS, нет pending/failure/incomplete. Ready/mergeable/behind0;
полные comments/threads пусты. Один targeted Windows-shell request фактически
перезапустил весь host workflow:11 suites/2 gates attempt2, все13 SUCCESS.
Все18 Android suites/aggregate attempt1, все19 SUCCESS. Матрица имён/исходов/
попыток сверена с jobs без пропусков.

Полные исходные/recovery log/metadata сохранены с SHA-256. Windows/Linux
recovery подтверждают search/history-cleanup/diagnostic guard; Android shell
прошёл search/history-cleanup и последующие stages исходной попыткой.
Source/assertions/10000ms/бюджеты прежние. Нового исходного search failure
с event trace нет: GAP-053 не воспроизведён и причина не доказана. Успешный
Windows recovery также не устанавливает причину GAP-028.

Диагностический срез готов к слиянию; весь FIX.09 и GAP-053 in_progress.
Все98 состояния критериев и остальные проблемы сохранены, T10/P07 partial
и POST.02 прежние. PR Testing обновлён. Слияния/удаления ветки нет; итоговые
записи локальные без нового commit/push. Далее интеграция диагностики и
разбор следующего исходного search failure с трассой; watch снимается
перед передачей результата.


## Интеграция диагностики — LOG-943

[PR #133](https://github.com/Zeyafix/zedone/pull/133) merged в
`5a69354ca92c374bc06ce3ace198633929831925`, checked head
`c797af423455435bed18c518b8aee214c998994a`. Fresh readback перед merge:
все32 checks SUCCESS, feedback полностью пуст без truncation, ready/
mergeable/behind0. Merge с expectedHeadSha имеет parents e8dad9d/c797af4
и tree `4eec5f6cb5a8f24de08938ff86afb6ba550c7d44`, равный checked head.
Это не новый post-merge CI result.

По поручению разработчика main fast-forward обновлён до origin/main/5a69354;
feature-ветка удалена local/remote/tracking с проверкой head. Три исходных
локальных checkpoint сохранены побайтово через switch; прочие данные/
установка/worktrees прежние. PR Testing отражает исходный Windows failure,
один recovery request и фактический полный host rerun; причины не закрыты.

Диагностика интегрирована; GAP-053/полный FIX.09 in_progress, исходный сбой
не воспроизведён и причина не доказана. GAP-028 и все98 состояния критериев
прежние; T10/P07 partial, POST.02/P08 прежние. Итоговые записи локальные без
нового commit/push; active_work null. Merge/удаление выполнены, watch ранее
снят. Далее разбор следующего исходного search failure с trace.

## Продолжение исследования — LOG-944/945

```yaml
step: FIX.09
base_revision: "5a69354; исходные dirty journal/queue/EV-167 сохранены побайтово"
branch: fix/gap-053-search-reproduction
goal: "Получить воспроизведение исходного GAP-053 с интегрированной trace"
requirements: [T08, T16, A19, A34, GAP-053]
dependencies_evidence: [EV-167, LOG-943]
scope: ["agent-документация и локальное исследование без изменения продукта"]
checks:
  - "Исходные post-merge CI jobs на точном 5a69354"
  - "Прежний checkSearch/nativeControls на host touch393×754"
  - "Прежний checkSearch/nativeControls на host touch360×760, CPU throttling×4"
  - "Новые submit между последовательными snapshots, diff и аудит критериев"
reverse_and_failure: "Очистка/закрытие/повторное открытие и сохранность данных исходного сценария; временный fixture удалён"
result: "Два host прогона passed; исходный Android failure не воспроизведён, продуктового исправления нет"
evidence: ["Post-merge CI32/attempt1", "Два host traces, ровно28 доставленных submit"]
next: "Разбор следующего исходного Android search failure с trace; FIX.09 in_progress"
```

Post-merge runs46173503422/46173503429 на 5a69354 завершились успешно
исходной попыткой: все32 jobs completed/success. Main=origin/main после
fetch. Это отдельное post-merge evidence, отсутствовавшее в LOG-943;
нового отказа с trace нет. CI/recovery в этом продолжении не запускались.

Исходный checkSearch выполнен без изменения тела/assertions/10000ms
с штатными nativeControls в двух Chromium host touch-контекстах:
393×754 и360×760 с CPU throttling×4. Оба прошли Unicode/буквальность,
scope/all/marker, очистку/повторное открытие/результаты, теги/выполнение,
сохранность карточек/истории. Последовательные snapshots подтвердили ровно
один новый submit на каждое из14 явных нажатий в каждом прогоне, всего28.
Полные traces/исследовательская обвязка/metadata и hashes хранятся в ignored
reports; отдельная копия приложения/данных для временного fixture удалена.

Разбор SearchPanel/nativeControls и успешные host-прогоны не выбирают
между гипотезами потерянного касания и поздней инвалидации. Host HTTP не
воспроизводит Android IME/закрытие клавиатуры/изменение native viewport
и не является новой проверкой native IPC. Device/установка/данные не
менялись; продуктового исправления и причинной регрессии нет.

Все98 определения/состояния критериев и78 ID/состояния проблем сохранены.
GAP-053/FIX.09 in_progress; T10/P07 partial, POST.02 прежний. Пять правил
соблюдены в host-охвате: обратные действия проверены; human/agent API и
CardStore/Service прежние; agent-документация обновлена; граница нового
Windows/Android evidence явно сохранена. Нового продуктового поведения нет.

Ветка остаётся локальной без commit/push/нового PR/merge; active_work null.
Далее разбор следующего исходного Android search failure с trace. Наличие
диагностики не требует повторять успешный CI до получения отказа.
Независимый P08.00.1 готов по очереди; P08 в этом поручении не начат.
