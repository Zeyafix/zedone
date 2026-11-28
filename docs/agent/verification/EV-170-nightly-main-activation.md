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
