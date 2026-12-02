# Ветки разработки и выпуска

Текущие настройки введены 2026-11-29 в P08.00.2.2: default `nightly`, четыре
обязательных platform gates для nightly, пять для main с `release-source`.
Правила применяются к владельцу; approvals0, discussions resolved,
force/delete запрещены, доступен merge commit. Возврат настроек и повторная
активация проверены без изменения refs. Ordinary/nightly promotion/hotfix/
обратные слияния и закреплённый release/* источник проверены: P08.00 принят,
результаты — EV-170/план-журнал. Упаковка и каналы проверяются отдельно.
`main` становится источником стабильных выпусков после P09 и отдельного выпуска.

P08.00 вводится последовательно. P08.00.1 готовит конфигурацию CI;
P08.00.2.1 после её интеграции готовит source gate; P08.00.2.2 переключает
настройки GitHub. До активации
ветка по умолчанию остаётся `main`, действующие PR сохраняют свою базу.
Наличие CI для `nightly` само по себе не создаёт ветку или выпуск.

## Подготовленный CI

Три workflows принимают push в `main`/`nightly`, PR в обе ветки и ручной
запуск. PR с изменённой базой обрабатывается событием `edited`. Push временной
ветки не создаёт второй автоматический набор проверок.

События не имеют `paths`-фильтров: [GitHub оставляет обязательные checks
ожидающими при пропуске всего workflow](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#onpushpull_requestpull_request_targetpathspaths-ignore).
Общий [маршрутизатор](../../scripts/ci-routing.mjs) читает полный Git diff
по точным SHA: PR — от merge base, push — между before/after. Checkout
проверок по-прежнему использует пробное слияние PR, а не непроверенный head.
Удалённые пути включаются; переименования учитываются как удаление/добавление.
Нет ограничения API на первые 300 файлов. Недоступная история, создание
ветки и ручной запуск требуют всех проверок; некорректное событие даёт отказ.

Host и Android пропускают тяжёлые матрицы только при изменении Markdown
в `docs/`, `.agents/` или корне. Неизвестный путь требует обе матрицы.
Windows environment нужен для `.github/**`, своего проверочного скрипта,
версий инструментов и проверки маршрутизации. Все routing jobs выполняют
общие положительные/отрицательные проверки конфигурации.

Обязательные итоговые platform checks:

- `check (ubuntu-24.04)` — все пять Linux suites;
- `check (windows-2025)` — все шесть Windows suites;
- `android` — все восемнадцать Android suites;
- `environment (windows-2025)` — отдельная проверка среды Windows.

Общий [gate](../../scripts/ci-gate.sh) принимает только успешную маршрутизацию
и полную успешную выбранную матрицу либо её ожидаемый пропуск. Ошибка,
отмена, пустой результат или неожиданный skip отклоняются. Бюджеты suites,
fail-fast=false, Linux max-parallel=2 и команды продукта сохранены.
Имена routing jobs различаются между workflows; права остаются contents:read,
checkout не сохраняет credentials, прежние запуски того же PR/ref отменяются.

Rust host, общий Android Rust и Tauri CLI разрешают запись из `main` и
`nightly`; прежние владельцы namespaces сохранены. Gradle имеет write-доступ
на этих двух refs, остальные refs read-only. Собственный prototype-ui cache
и проверенные SDK/browser caches сохраняют прежние правила записи и проверки.
Ключи/пути не меняются; [области кэшей задаёт GitHub](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache):
PR merge ref, своя/базовая ветка и fallback ветки по умолчанию. После смены
default возможны холодные misses и чтение доступного кэша `nightly`;
кэш не заменяет проверки и не является источником продуктовых данных.

Локально: `bun test tests/ci-routing.test.mjs`, guards host/Android/cache
в `prototypes/scripts/`, `bun run check:comments`, `actionlint`.
Реальные branch events, restore/save и полные runner matrices подтверждаются
отдельно в CI; локальные проверки их не заменяют.

## Введение процесса в P08.00.2

Сначала интегрируется .2.1: [ADR-0085](../architecture/decisions/0085-release-source-status.md)
определяет trusted `release-source` status для head PR в main. Допускаются
тот же repository ID, текущие refs и история main; release-кандидат уже
содержится в nightly, hotfix не переносит невыпущенную историю nightly.
Feature/fork и переименование неподходящей истории отклоняются.
Workflow читает GitHub metadata из доверенного default code и не исполняет
PR head. Права записи ограничены commit statuses; реальная проверка token/
status binding выполняется в .2.2 до включения обязательного context.

Для bootstrap сначала защитить принятый nightly четырьмя platform gates и
выбрать его default; main с обязательным `release-source` включается после
реального положительного/отрицательного metadata результата. Если сам gate
ошибочен, исправление проходит обычным PR nightly и полным затронутым CI.
Trusted workflow затем использует принятый default code. Не подделывать
success и не исполнять исправление из непроверенного PR head ради самопроверки.
Снимок прежнего default/protection сохраняется до первого изменения.

Перед merge проверить свежий status от GitHub Actions именно для текущего
`PR #N` и head/base, а не успех другого PR с тем же SHA. Нативные statuses
связаны с SHA; live metadata и описание статуса сохраняют связь с PR.
Защита main требует четыре platform gates и `release-source`;
для nightly — четыре platform gates. Начальный main не становится стабильным
выпуском до приёмки P09 и отдельной публикации.

В .2.2 после интеграции .2.1 сохранить точные default branch/protection/rulesets,
открытые PR и исходные SHA в ignored `docs/reports/`. Проверить принятую
базу и создать `nightly`, затем переключить default. Обычные feature/fix/docs
PR направляются в `nightly`; старые PR не переназначаются без проверки базы.

Обе ветки требуют PR, соответствующие однозначные итоговые checks, разрешённые
обсуждения, запрет удаления/force push и применения обхода владельцем.
Второй человек для approval не требуется. Для `main` отдельно проверить
допустимые источники: `nightly`, закреплённая `release/*`, `hotfix/*`;
обычный feature PR должен получить отказ. Одного имени ветки недостаточно:
проверяется принадлежность исходному репозиторию и происхождение SHA. Исправление
release-кандидата интегрируется в nightly до main; hotfix возвращается в nightly
после main, сохраняя последовательность истории.

Слияния постоянных веток — merge commit. Без squash/rebase/force push.
Release берёт закреплённый проверенный SHA; изменения кандидата требуют
повторных затронутых проверок. После релиза `main` вливается в `nightly`.
Hotfix начинается от `main` и возвращается в обе ветки. Проверки обычного,
релизного, hotfix PR и возврата выполняются без публикации пробного релиза.
История и открытая работа должны сохраниться.

Возврат: остановить новые слияния, сохранить текущие настройки и незавершённую
работу; восстановить прежний default/protection/rulesets из снимка, сверить
readback. Сначала убрать обязательность `release-source`, если его прежнего
workflow не было, и только затем возвращать CI обычным проверенным revert PR.
Если уже есть
новые commits `nightly`, сохранить ветку и переносить изменения merge commit;
удаление ветки с работой и переписывание истории не являются откатом.
Подробные результаты активации и возврата фиксируются в отдельном EV .2.

P08.00 не публикует сборки. Упаковка/изоляция каналов — P08.02/.03,
проверка обновлений — .04, артефакты — .06, релизная приёмка — P09.

Подготовка P08.06 описана в [комплектах EXE/APK](package-artifacts.md) и
[ADR-0093](../architecture/decisions/0093-delivery-artifacts-and-notices.md).
Ручной `Package artifacts` сохраняет source SHA/tree, канал/версию/тег и SHA-256
файлов в комплектах Actions. Публикация Release и продвижение main остаются
отдельными действиями; фактические результаты проверок — EV-179.
