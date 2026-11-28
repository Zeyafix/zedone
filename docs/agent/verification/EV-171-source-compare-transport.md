# EV-171: разрешённые compare-запросы source gate

Дата: 2026-11-29. Шаг: FIX.10. Состояние: verified локально, CI/интеграция/real proof впереди. BUG-012.
Ветка: `fix/p08-00-source-comparison`, база: accepted nightly/`5866398`.

## Карточка шага

Цель: допустить GitHub compare с разделителем `...`, сохранив отказ настоящим
path traversal и недоверенным источникам. P08.00.2.2 продолжится после фикса.

- Требования: P08.00/ADR-0085, T11/T16, BUG-012.
- Зависимость: source workflow PR135/09ae36a и ordinary PR137/5866398 приняты;
  positive PR138/exact5866398 выявил generic failure в trusted runtime.
- Scope: transport path validation, сквозные policy→HTTP regression tests,
  связанные записи .2.2 и developer/agent инструкция bootstrap-порядка.
- Проверки: причинный red→green для разрешённых nightly/release/hotfix через
  настоящий transport; прямой/encoded traversal, bad source, API/status errors;
  прежние source/router/host/Android guards, comments, actionlint и полный CI.
- Обратимость: ordinary fix PR в nightly; main protection не включать до
  реального положительного результата. Accepted nightly станет trusted default
  для проверки после CI; native required source context вводится после неё.
  Исходные snapshot/failed run сохраняются, статусы вручную не подделываются.
- Пять правил: общий API/данные/продуктовые workflows прежние; rollback settings
  описан в EV-170, docs обновляются; platform coverage сохраняется в CI scope.

## Исходный отказ

PR138 из фактического nightly5866398 в main09ae36a получил
`PR #138: verification failed; refresh the PR`, pending→failure от Actions.
Source run46190743870 использовал trusted checkout09ae36a и завершился
attempt1 failure. Это неожиданный отказ positive контроля, не успешный negative.

Production transport отвергает любой substring `..`, поэтому неизбежно
отклоняет `/compare/<base>...<head>`. Ранее policy и transport проверялись
раздельно; Git graph fixture не проходил через production transport.
Сквозная регрессия должна подтвердить причину до изменения валидатора.

Main/default/protection ещё прежние; глобальная защита не активирована.
Ни релиз, ни исправление продукта этим исследованием не заявляются.

## Причинная регрессия

Два новых теста запущены до исправления и оба failed: допустимый compare
не дошёл до fetcher (`Invalid GitHub API path`), а положительная policy через
настоящий transport вернула false. Исходный вывод сохранён локально.

Substring guard заменён проверкой decoded path segments `.`/`..`, backslash
и корректности URI encoding. `...` между commit SHA допускается; фиксированный
API host, token scope, redirect:error и timeout15s прежние. Сквозные tests
проверяют nightly/release/hotfix, неподходящие источники и невозможную ancestry;
прямой/encoded traversal, backslash и malformed encoding отклоняются.

Финальный `bun test tests/ci-routing.test.mjs tests/release-source.test.mjs`:
13 passed/490 expect; comments504/actionlint passed. Реальный positive workflow
на принятом default ещё впереди. Main source protection не включена.

## Итог локального среза — LOG-962

Прежние host/Android suite/cache/Rust/main UI guards passed. Source policy,
все4 workflows/permissions/caches неизменны;98 критериев/состояний и78 прежних
problem rows сохранены, добавлена BUG-012.13 tests/490 expect, comments504,
actionlint без shellcheck/pyflakes, diff/audit passed.

Bootstrap уточнён до первого settings switch: ordinary fix PR nightly,
полный CI; nightly4 защищается и становится default для trusted runtime,
затем принятие fix и real positive source перед main5 protection.
Не подделывать статус и не ослаблять provenance. Source PR138 исходный
failure сохранён; BUG-012 in_progress, settings прежние. Новый runtime/Device
не нужен для metadata client и не заявлен. Далее публикация/CI.
