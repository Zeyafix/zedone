# EV-170: введение процесса nightly/main

Дата: 2026-11-29. Шаг: P08.00.2.2. Состояние: in_progress.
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
