# EV-171: разрешённые compare-запросы source gate

Дата: 2026-11-29. Шаг: FIX.10. Состояние: done в main/nightly/trusted default, BUG-012 resolved; полный процесс — EV-170.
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

## Публикация — LOG-963

[PR #139](https://github.com/Zeyafix/zedone/pull/139), head
`cad272d7b91c83ef4095e15d15b7bc767e814042`, base accepted nightly5866398.
Commit9 файлов/336 additions/12 deletions; staged diff/приватность/noreply
и состав проверены. Объём выше300 из-за неделимых causal controls и связанных
acceptance/bootstrap записей этого дефекта, без независимого scope.
Remote/local head совпали, behind0/ready/mergeable, полный feedback пуст;
readback title/body/credit совпал, UI не меняется. Исходный CI snapshot
5 passed/29 pending, failures нет, полного outcome ещё нет.

PR138 получил комментарий с proven cause и ссылкой139 без edited/rerun;
исходные failures сохранены. BUG-012 in_progress; после CI accepted
nightly4/default и merge fix обеспечат real positive до main5. Settings
пока прежние; итоговые records локальные без нового commit/push, active_work null.

## CI, интеграция и реальный proof — LOG-964/965

PR139/exactcad272d:36 SUCCESS/1 expected environment skip/attempt1, all four
gates SUCCESS. Full original archives сохранены. После принятого CI nightly4
защищён и выбран default; fresh139 показал four required SUCCESS, merge
4e20dce721cc27cc42bd0088de0f9876c9875c61 имеет tree checkedcad272d.

Real source PR138 на4e20dce: `PR #138: accepted nightly source` от Actions,
run46193663308 completed/success/attempt1. Полные original status/run/job/log
archives с SHA-256, input checkout4e20dce и policy log сверены. BUG-012 resolved,
FIX.10 done в nightly/default, initial failure сохранён; без ручного success.
Main5 protection включена после proof, полный settings reversal/reapply
подтверждён без изменения refs. Main promotion и release/hotfix/return ещё
ожидаются в EV-170, это не приёмка всего P08.00/T11.

## Продвижение принятого fix в main — LOG-968

PR138/main5c71504 включает accepted4e20dce с тем же checked tree.
Последний source46193842322 accepted-nightly и applicable PR CI passed;
отдельный cancelled push Android повторён адресно, attempt2 все20 SUCCESS,
оригинал attempt1 сохранён. Native main5 не ослаблялся. FIX.10/BUG-012
остаются done/resolved; возврат истории и остальные .2.2 flows — EV-170.
