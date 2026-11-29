# EV-170: введение процесса nightly/main

Дата: 2026-11-29. Шаг: P08.00.2.2. Состояние: done; P08.00 принят в инфраструктурном scope.
Начальная база: `09ae36a` (`main`), дерево checked `99b2b52`.

## Карточка шага

Цель: ввести защищённые nightly/main с проверенным обычным, release/hotfix
и обратным потоком, сохранив работу и возможность возврата настроек.

- Требования: P08.00/LOG-900, ADR-0085, T11/T16.
- Зависимости: .1 done PR134/d3b1660; .2.1 done PR135/09ae36a после CI37.
- Исходные три локальных checkpoint сохранены побайтово через переход на main;
  другие worktrees/ветки не изменяются. Открытых сторонних PR в начале нет.
- Scope: repository default/protection/merge settings, собственные control PRs,
  docs и evidence; продуктовый API/UI/данные и публикация релиза не меняются.
- Минимальная проверка: metadata gate выдаёт exact-head success/failure
  ожидаемой причины; docs-only routes/gates завершаются; обе permanent ветки
  получают applicable push CI; обычный PR → nightly, принятый кандидат → main,
  hotfix от main и возврат main → nightly проходят merge commit без squash/rebase.
- Отказы: main отклоняет обычный feature/fork/disguised источник; запреты owner
  direct update/force/delete проверяются на собственной временной ветке с той же
  native protection, без опасной пробы удаления/force permanent веток.
- Возврат: сохранить исходные settings/protections/refs/PRs в ignored reports,
  проверить restore/readback и повторную активацию без переписывания истории.
  Сначала убрать обязательность удаляемого source context, затем CI revert.
  Новые commits/nightly с работой не удалять; возвращать изменения через merge.
- Пять правил: один shared API/источник продуктовых данных сохраняется, developer
  и agent инструкции одинаковы; обратные настройки/отказы и Windows/Android CI
  проверяются в применимом scope. Device/runtime не подменять metadata fixtures.

## Исходный снимок и первый контроль

Сохранены default branch/merge flags, main ref, отсутствие nightly, отсутствие
main protection/rulesets и открытых PR, identity приложения GitHub Actions.
Это исходное состояние репозитория, не результат приёмки нового процесса.

Создан `nightly` от принятого `09ae36ad417a2dabd6c6562c18b66c459baa7811`;
readback SHA совпал. Default остаётся main, защита ещё не включена.
Push CI новой ветки ожидается отдельно от PR135 CI.

Первый обычный docs PR намеренно направляется в main как отрицательный
контроль: `release-source` должен дать failure с причиной неподдерживаемого
источника. Такой PR не сливается. Затем новые данные проверки идут обычным
PR в nightly. Само наличие failure не доказывает ожидаемый отказ: проверить
точный head, creator, описание `PR #N`, доверенный workflow и исходный log.

P08.00/P08/T11 не приняты до завершения сценариев. Полный runtime/UI/поставка
и первый стабильный выпуск остаются последующим P08/P09. GAP-028/053/FIX.09
и POST.01/02 не закрываются успешными инфраструктурными проверками.

## Native protection и контрольные PR — LOG-957

На собственной временной ветке применён будущий профиль nightly: strict четыре
checks с identity GitHub Actions, enforce_admins=true, PR/review count0,
conversation resolution, запрет force/delete. Readback совпал. Тот же владелец
получил native отказы при direct fast-forward, force update и delete; после
каждой попытки SHA сохранился. Затем снята только собственная тестовая защита,
ветка удалена; повторный GET подтвердил отсутствие. Permanent refs/settings
не менялись. Полные response/metadata сохранены в ignored reports.

[PR #136](https://github.com/Zeyafix/zedone/pull/136), head60b66e8:
отрицательный draft-контроль ordinary docs → main. Точное тело/base/head
прочитаны обратно, feedback пуст. Metadata/host/Android/environment workflows
начали исходный CI; ожидаемый source failure и docs-only outcomes пока не
подтверждены. Такой PR не сливается.

Обычный docs PR готовится в nightly из `docs/p08-00-nightly-control` на
принятой базе09ae36a. Он содержит полноценный docs checkpoint и не зависит
от интеграции отрицательного PR136. Эти независимые CI-контроли можно вести
параллельно; защиту/default включать только после требуемых реальных доказательств.

## Trusted runtime и ordinary PR — LOG-958

Negative PR136/exact60b66e8: `release-source` записан creator
github-actions[bot] с последовательностью pending→failure и точным
`PR #136: use nightly, release/* or hotfix/*`. Original source workflow
46189485427/job141116781356 completed/failure/attempt1 — ожидаемый отказ.
Полные run/job/status/log archive сохранены с SHA-256. Checkout input и
log подтвердили trusted09ae36a; policy log — unsupported source. Реальные
PR reads и status write работают, PR head не исполнялся.

Последний docs-only main snapshot:3 routes/host2+Android gate passed,
4 matrix jobs skipped, environment gate pending; полный outcome ещё ожидается.
Draft136 не сливается. Обычный [PR #137](https://github.com/Zeyafix/zedone/pull/137)
в nightly, head685d02e47352858f517c9af25de6b1aec6917c38, опубликован и
связан штатно. Body/title/credit/base/head readback совпал, полный feedback
пуст; исходный CI pending. Это самостоятельный полный docs checkpoint на
accepted09ae36a, не зависимый стек от integration отрицательного136.

Default/permanent protection прежние. Actual source success, docs-only
complete gates, ordinary merge, protection/default/reversal и release/hotfix
с возвратом ещё не приняты. Следующий шаг — результаты и интеграция137.

## Полный negative main контроль — LOG-959

PR136 закрыт без merge после exact source refusal и завершения docs-only
main CI:7 executed jobs SUCCESS,4 matrices skipped, все4 итоговых gates
SUCCESS,0 pending. Три platform workflows completed/success/attempt1,
source workflow отдельно дал ожидаемый failure. Полные original metadata/
logs сохранены с SHA-256; результат опубликован комментарием. Native source
job/status failures намеренные; причины продуктовых GAP этим не меняются.
Обычный PR137/nightly/685d02e ещё ожидает CI, следующие этапы прежние.

## Ordinary merge и дефект positive — LOG-960/961

PR137 принят в nightly5866398 с деревом checked685d02e после7 SUCCESS/
4 matrix skips, all four gates SUCCESS/attempt1. Original metadata/logs
сохранены, три checkpoint побайтово прежние через switch. Positive PR138
из настоящего nightly получил неожиданный source failure, original
46190743870/attempt1/status/logs сохранены. Production transport отвергает
`..` и тем самым валидный compare `...`: BUG-012/FIX.10/EV-171.

Activation приостановлена до исправления/положительного proof. Исправление
идёт обычным PR nightly; после CI accepted nightly станет trusted default
для real metadata check, main protection требует positive success. Это не
ручное изменение статусов и не обход required checks: native protection
ещё не вводилась. Первые push CI main/nightly09ae имеют pending/success/
automatic cancelled outcomes по concurrency, не объявлены полным acceptance.

## Действующие настройки и возврат — LOG-964/965/966

CI13936 SUCCESS/1 expected skip/attempt1 и required four gates приняли fix
в nightly4e20dce с checked tree. Nightly4 owner protection/default/merge-only
readback совпал; canonical real positive138/source46193663308 на4e20dce
completed/success/attempt1 подтвердил исправление BUG-012 в trusted default.
После этого main5 profile с release-source введён и readback сверён.

Полный baseline settings restore/readback подтвердил прежний default main,
merge flags и отсутствие protection. SHA обеих веток сохранились; новая
nightly с принятой работой оставлена. Nightly4/default/merge-only/main5
повторно применены и проверены; PR138 на время контроля был draft, затем ready.
Native five required contexts отражены на actual PR. Main09ae36a ещё
не обновлён accepted candidate4e20dce: новый CI после metadata operations
не завершён. Старый host46193664001 cancelled, product failures0; gates
корректно failed на RESULT=cancelled, originals сохранены. Новые CI runs
ожидаются без ручного recovery. Release/hotfix/return flows ещё не приняты.

## Native merge и отменённый push — LOG-967

Latest PR13839 checks passed: platform36 SUCCESS/1 expected skip и source
job/status success. Original runs46193841880/46193841778/46193841855/
46193842322 completed/success/attempt1, exact head4e20dce; полный feedback
пуст. Archives/statuses/logs сохранены с SHA-256. Native merge, однако,
отклонён из-за android: raw head checks содержат ещё push46193660124,
completed/cancelled/attempt1. Его strict aggregate failed на RESULT=cancelled,
product job failures0; full original metadata/logs сохранены. Test-merge
7f55315 checks не содержит, refs main09ae36a/nightly4e20dce неизменны.

T3 ci_rerun вернул checks=[]: этот failing push отсутствует в latest PR
summary. Конкретный run адресно повторён штатным GitHub CLI; attempt2
ожидается. Native protection и contexts не менялись. Успех PR matrix не
заменяет все required suites на head; после результата снова проверить
нативную готовность. Main promotion/hotfix/release/return ещё впереди.

## Принятый promotion и возврат — LOG-968

Повторный push Android46193660124/attempt2:20 SUCCESS, original cancelled
attempt1 и новый полный archive раздельны, оба с SHA-256. Свежий PR138
39 passed/0 pending/failed/incomplete, required5 SUCCESS, feedback пуст;
source138 exact4e20dce accepted-nightly от Actions, workflow46193842322
completed/success. Штатный merge без обхода защиты принят в main
5c715047a0cb0029fcbec1f4bf55a3932a649b7d, parents09ae36a/4e20dce;
tree8d53c5aee4aa8d3e61f28da7c8916d06e2ab21b6 равен checked candidate.

[PR #140](https://github.com/Zeyafix/zedone/pull/140) main5c71504 → nightly4e20dce
возвращает accepted merge ancestry, diff0. Body/base/head/credit/empty diff
readback совпал, feedback пуст; PR/main-push CI pending. Main/nightly refs
с работой сохранены, squash/rebase/force не применялись, watch138 снят.
Локальный equal-tree switch/CAS сохранил все7 docs checkpoint побайтово.

Следующие проверки: возврат140, docs hotfix от accepted main и возврат
в nightly, pinned release/* provenance. Actual release promotion выполнен
через138/nightly, но release/* source будет проверен отдельно без tag/релиза.
P08.00/T11 ещё не приняты; шаг не расширяется до упаковки или Device UI.

## Hotfix актуальных инструкций — LOG-969

[PR #141](https://github.com/Zeyafix/zedone/pull/141), exact
1a3f984c58dc7867a9cd53a61c505bf2c0438f1d, branch hotfix/p08-00-active-branch-docs
от main5c71504.7 docs/316 additions/15 deletions: действующие settings,
source proof/FIX.10 resolution, native cancelled-push отказ/recovery и
acceptance LOG-963–968. Check/diff/privacy/noreply и audit98 criteria/78
prior problems passed. Source/workflows/caches/product data неизменны.

Readback title/body/credit/head/base и local/remote SHA совпали, feedback
пуст, ready/behind0/mergeable. Исходный CI0 passed/4 pending, failures нет;
real hotfix source ещё pending. После принятия140 проверить свежие141
source/gates и интегрировать hotfix, затем возврат в nightly. Release/* pin
проверяется отдельно; P08.00/T11 не объявляются done.

## Реальный hotfix source и отдельный push — LOG-970

PR140 own runs46235918225/46235918309/46235918237 completed/success/attempt1:
7 executed SUCCESS/4 expected matrix skips, required4 SUCCESS. PR141 platform
46236153055/46236153108/46236153048: те же docs-only outcomes/attempt1;
source46236153181 completed/success/attempt1, exact head1a3f984, creator
Actions, `PR #141: accepted hotfix source`. Trusted checkout4e20dce и
accepted-hotfix log проверены; original full archives/statuses с SHA-256
сохранены, feedback пуст. Hotfix provenance/runtime принят, merge ещё нет.

Отдельный main-push5c71504 host46235864345/Android46235864361 ещё queued/
in_progress, environment46235864348 success; failures0 на snapshot.
Latest required PR4/5 SUCCESS не заменяют завершение full applicable push.
140/141 пока не сливаются, protection/default прежние, P08.00 in_progress.

## Итоговая приёмка — LOG-971/972

| Поток | Реальное доказательство | Результат |
| --- | --- | --- |
| Ordinary → main, отказ | PR136/60b66e8, точная unsupported-source причина от Actions; docs-only gates прошли | Закрыт без merge |
| Ordinary → nightly | PR137/685d02e,7 SUCCESS/4 skips | Merge5866398 |
| Nightly promotion → main | PR138/4e20dce, exact accepted-nightly source и applicable CI | Merge5c71504, checked tree |
| Main → nightly | PR140/5c71504, own docs-only и отдельный full main-push CI passed | Mergefb872be, checked tree |
| Hotfix от main | PR141/1a3f984, exact accepted-hotfix source,13 checks passed | Merge883e0ea, checked tree |
| Возврат hotfix | PR142/883e0ea,11 checks passed, main/nightly docs-only pushes passed | Mergea94d586, checked tree |
| Pinned release/* source | Draft143/a94d586, exact accepted-release source,13 checks passed/attempt1 | Контроль закрыт без merge, diff0 |

Parents и trees140/141/142 проверены по exact Git objects. Main883e0ea и
nightlya94d586 имеют одинаковое деревоcf6ec4988aa28f4fcfb5ca5fc072a622b14433a7.
Protected merge commit сохраняет оба направления истории; squash/rebase/
force/reset не использовались. Dirty docs checkpoint сохранены побайтово
через CAS/equal-tree переключения, чужие worktrees не менялись.

Full main5c71504 push36 SUCCESS/1 expected skip/attempt1; full nightly4e20dce
push36 SUCCESS/1 expected skip с host/environment attempt1 и Android attempt2.
Cancelled Android attempt1 сохранён, его строгий отказ не объявлен успехом;
адресный recovery20 SUCCESS записан отдельно. Все docs-only PR/push проверки
140/141/142 и обеих return refs:7 SUCCESS/4 skips, все4 gates SUCCESS/attempt1.
Original run/job/status/full log archives с SHA-256 остаются в ignored reports.

Source14346237911799 completed/success/attempt1, creator Actions, exact
`PR #143: accepted release source`; trusted checkouta94d586 и log проверены.
Control закрыт без merge после обратного чтения результатов. Обычный source
реально отклонён136; fork/disguised/stale/API-error отказы подтверждены
локальными causal/production-transport controls, не выдаются за live fork PR.

Final settings readback: default nightly, strict required nightly4/main5 с
проверенным Actions app15368, owner enforcement, PR/reviews0, resolved
discussions, merge-only, force/delete banned; прежние rulesets неизменны.
Native owner direct/force/delete отказы и cleanup проверены на собственной
ветке с тем же профилем. Полный baseline restore/readback/reapply выполнен
без изменения refs; новая nightly с принятой работой сохранена.

Пять правил в scope: обратные settings и merge возвраты verified; человек/
агент используют один GitHub/source процесс; agent/development/CI docs
актуальны; полные прежние Windows/Linux/Android matrices прошли; refs и
shared workflows авторитетны, продуктовый API/хранилище не менялись. Новых
UI/Device доказательств нет. T11 not_run, весь P08 не завершён;98 criterion
states и78 прежних problems сохранены, BUG-012 resolved. P07/FIX.09/GAP-028/
053/POST.01/02 прежние. Ни релиза, ни тега, ни installer/channel публикации нет.

P08.00/.2/.2.2 done. Следующий P08.01 planned и не начат. Итоговые records
проходят отдельный ordinary docs PR nightly; его CI/integration пока pending.

## Интеграция итоговых records — LOG-973

[PR #144](https://github.com/Zeyafix/zedone/pull/144), exactaf56f76,7 docs/
238 additions/22 deletions. Readback title/body/credit/base/head совпал,
feedback пуст;11 checks passed/required4 SUCCESS/attempt1,7 executed
SUCCESS/4 expected skips. Original workflows46238471929/46238471956/
46238471953 completed/success, full archives с SHA-256 сохранены.

Protected merge nightly8635ac0b83bf94b7996985be92a74e2cd05e8cdc имеет parentsa94d586/af56f76
и checked tree0cf8ec81f9f880ee504dfc8100596844db4d5f08; main883e0ea сохранён
и является ancestor nightly. Watch144 снят, local nightly CAS/switch из
чистого checkout verified; другие worktrees прежние. P08.00 done, P08.01
planned/не начат. Последняя запись после merge локальная, без нового commit.
