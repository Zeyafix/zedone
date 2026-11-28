# EV-169: доверенный источник PR в main

Дата: 2026-11-29. Шаг: P08.00.2.1. Состояние: done, PR135/09ae36a; real activation/binding — EV-170.
Ветка: `ci/p08-00-branch-protection`, база: `d3b1660` (`main`).

## Карточка шага

Цель: перед включением защиты определить источник PR main через доверенные
metadata/ancestry проверки и exact-head status, не исполняя PR head с write token.

- Требования: P08.00/LOG-900, T11/T16, ADR-0085.
- Зависимость: P08.00.1 done, PR134/d3b1660, tree checked6f19920/CI37/attempt1.
- Исходные изменения: три checkpoints результатов .1 сохранены побайтово
  через переход на main; связь и происхождение — LOG-951/EV-168.
- Scope: один metadata workflow, source policy/transport, отрицательные и
  реальные Git graph fixtures, включение controls в существующие routes,
  ADR/agent/development docs и протокол журнала. Product/API/UI не меняются.
- Проверки: разрешённые nightly/release/hotfix, feature/fork/неверная ancestry,
  refs/metadata moving, API/status failures, fixed-host/redirect/timeout,
  trusted checkout/permissions/no-head-execution, прежние gates и suite guards.
- Обратимость: source gate включается/отключается проверенным CI изменением;
  P08.00.2.2 сначала сохраняет прежние settings и вводит обязательный context
  только после интеграции и реальной проверки статуса. Не удалять код gate,
  пока его context обязателен. Возврат настроек не переписывает историю.
- Граница PR: неделимая доверенная проверка источника с failure controls
  и инструкциями, выше ориентира300 строк; activation/реальные PR/.2.2 отдельно.
- Пять правил: общий human/agent API и авторитетные данные сохраняются;
  docs описывают одинаковую проверку слияния; прежние platform matrices
  сохраняются, rollback/отказы проверяются в соответствующем scope.
- Далее: локальная проверка/публикация/CI/интеграция .2.1 до .2.2.

## Ограничения приёмки

Локальные API fixtures не подтверждают реальные permissions/status binding,
работу trusted workflow из default и branch protection. Это проверяется
после интеграции в .2.2 до активации. P08.00/P08/T11 не принимаются этим срезом.
Nightly/default/settings ещё не меняются, пробный релиз не публикуется.
P07/T10 partial, GAP-028/053/FIX.09, POST.01/02 прежние.

Исходный локальный control run:10 passed/1 failed из-за отсутствующей ветви
`nightly...main` в API test fixture; реальный Git graph test прошёл. Фикстура
дополнена, без ослабления policy; следующий run11 passed/446 expect.

## Финальная локальная проверка — LOG-953

- `bun test tests/ci-routing.test.mjs tests/release-source.test.mjs`:11 passed,
 461 expect,0 failed. Реальный Git graph покрывает proper/disguised release
 и hotfix, сохранение нового main, повторный hotfix до возврата в nightly,
 отрицательные repository/ref/ancestry/live metadata/API/status случаи.
- Транспорт проверяет фиксированный GitHub host, запрет redirects/path escape,
 bounded requests, JSON status body и отсутствие секретов в сообщениях отказа.
 Workflow invariant подтверждает trusted default checkout, минимальные
 contents/pull-requests read и statuses write, отсутствие head/cache/dispatch.
- `bun prototypes/scripts/check-host-ci-suites.mjs` и
 `bun prototypes/scripts/check-android-ci-suites.mjs`:passed, включая прежние
 cache/Rust/main UI slice controls. Все платформенные workflows прежние.
- `bun run check:comments`:passed,504 source files.
 `actionlint -shellcheck= -pyflakes=` и `git diff --check`:passed.
- Аудит сохраняет полные прежние platform workflows/бюджеты/cache policy,
 все98 определения/состояния критериев,96 остальных полных строк и78 problem
 rows; исходное содержимое EV-168 сохранено как prefix нового merge checkpoint.

Реальные status permissions/binding/metadata runs и настройки ещё не проверены;
PR этого workflow до интеграции не доказывает выполнение trusted workflow.
Пять правил соблюдены в описанном infrastructure scope, нового runtime/Device
нет. Далее публикация/CI/интеграция .2.1; .2.2 planned, settings прежние.

## Публикация — LOG-954

[PR #135](https://github.com/Zeyafix/zedone/pull/135),
head99b2b529317874de1c45b65ca9b5f261cc06b059 от main/d3b1660.
Commit12 файлов/667 additions/18 deletions, staged diff/приватность/noreply
проверены; readback title/body/credit/head совпал, behind0/ready/mergeable,
полный feedback пуст без truncation. PR автоматически связан; UI Changes
не требуется. Remote/local head одинаковы. Исходный CI snapshot2 SUCCESS/
13 pending; полный новый CI ещё не принят. Read-only encoded-ref/merge-base
GitHub response shapes подтверждены без claims о GITHUB_TOKEN/status binding.

.2.1 verified, далее CI/feedback/интеграция перед .2.2; настройки/default/
nightly и продуктовые данные прежние. После публикации новые итоговые
checkpoint локальные без commit/push; active_work null, merge135 нет.

## CI и интеграция — LOG-955

PR135/exact99b2b529317874de1c45b65ca9b5f261cc06b059: все37 expected
checks SUCCESS/attempt1, без recovery. Host46187085770 —14 jobs, Android
46187085699 —20, environment46187085756 —3. Полные оригинальные JSON/log
archives сохранены с SHA-256; три routes подтвердили11/461 и required=true,
четыре gates — полные successful matrices. Fresh feedback пуст без truncation,
ready/mergeable/behind0; причины GAP-028/053 не устанавливаются успехом CI.

Штатный merge с expectedHeadSha —09ae36ad417a2dabd6c6562c18b66c459baa7811,
parents d3b1660/99b2b52, tree9d81f9e8941f5a1cd4049fdd80d3c9c7a9703262
равен checked head. Main=origin/main, три checkpoints сохранены побайтово,
прежняя feature-ветка сохранена. .2.1 done; real source workflow/token/binding/
защита/default/flows — EV-170/.2.2. Все критерии/проблемы прежние.
