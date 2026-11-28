# EV-168: подготовка CI main/nightly

Дата: 2026-11-28. Шаг: P08.00.1. Состояние: verified локально; CI/интеграция ожидаются.
Ветка: `feat/p08-00-release-workflow`, база: `5a69354` (`main`).

## Карточка шага

Цель: три workflows принимают обе постоянные ветки; итоговые gates завершаются
для документации и отклоняют неполные/ошибочные выбранные проверки.
P08.00.2 не запускается до интеграции подготовленной конфигурации .1.

- Требования: план P08.00/LOG-900, T11/T16; критерии сохраняют прежние состояния.
- Зависимость: P06.13 done, PR121/c1c2d09/EV-146, доступна в базе.
- Исходные изменения: три agent checkpoint FIX.09/EV-167 сохранены побайтово
  в ignored reports до switch. Они не являются новым исправлением GAP-053.
- Scope: три workflows, общий router/composite action/gate, их тесты,
  три прежних infrastructure guards, agent/development инструкции и журнал.
- Проверки: Git fixtures событий/диапазонов/переименований/удаления/305 файлов,
  реальные выходы gate для 75 сочетаний состояний, YAML/invariants, cache refs,
  прежние host/Android/cache guards, actionlint, comments, diff и аудит реестров.
- Обратимость/отказ: ошибочный route либо неожиданное состояние не проходит;
  Git history miss запускает все проверки. Возврат CI — обычный revert PR.
  Настройки GitHub/ветки выпуска/установка/пользовательские данные не меняются.
- Платформы/API: состав Windows/Linux/Android suites и общий API сохраняются;
  локальные fixtures не выдаются за новый Android runtime/Device или CI.
- Граница: единый вопрос проверки полного CI при новых branch events;
  размер выше ориентира 300 строк из-за неделимой пары route/gate с контролями
  ошибок, сохранения существующих guards и инструкций возврата. Независимые
  упаковка/публикация/активация .2 не включены.

## Реализация

Три workflows: push `main`/`nightly`, PR в обе ветки, ручной запуск;
`edited` покрывает изменение base PR и также срабатывает при правке описания.
Event paths удалены, concurrency/read-only permissions/pinned actions сохранены.
Общий composite использует закреплённый Bun и выполняет routing tests.

Router использует полный checkout и Git diff точных commit SHA без API limit:
PR — merge base, push — before/after. `--no-renames -z` сохраняет удаление
исходника при переносе в Markdown и не ломает имена с пробелом/переносом.
Новая ветка, ручной запуск или недоступный diff требуют полного набора.
Неизвестное/неполное событие отклоняется. Host/Android пропускают только
Markdown документацию в известных местах; Windows environment имеет свой
явный набор входов. Неизвестный кодовый путь требует host/Android.

Gates: `check (ubuntu-24.04)`, `check (windows-2025)`, `android`,
`environment (windows-2025)`. Каждый всегда ждёт routing и свою матрицу.
Принимается только route success + required true/result success либо
required false/result skipped. Failure/cancelled/пустой результат/неожиданный
skip/ошибка route не проходят. Проверки выбранной матрицы не сокращаются.

Сохраняются 5 Linux/6 Windows/18 Android suites и прежние бюджеты/все команды.
Отдельная Windows environment suite теперь имеет собственный gate.
Все затронутые области: 29 продуктовых suites + 3 старых gates + environment
suite/gate + 3 routing = 37 jobs. Docs-only: три routing + четыре gates,
тяжёлые матрицы ожидаемо skipped. Это ожидаемая схема, не новые CI outcomes.

Host Rust, общий Android Rust и Tauri CLI узнают оба integration refs;
Gradle read-only вне них. Прежние suite owners/ключи/пути, prototype-ui
PR-scoped writer и SDK/browser rules сохранены. Guards проверяют обе ветки,
feature/PR refs и отсутствие одиночных main-привязок. Реальные GitHub scopes,
default-branch fallback и возможный cold cache описаны в development docs.

## Проверки и ограничения

- `bun test tests/ci-routing.test.mjs`: 6 passed, 309 expect, 0 failed.
  Git fixture включает расхождение base/head, удалённый `code.ts` при rename
  в `docs/`, 305 дополнительных Markdown файлов. Настоящий bash gate проверен
  для 75 комбинаций routing/required/result. Настоящий CLI пишет GITHUB_OUTPUT
  для code/docs-only push. Маршрутизация и cache refs покрыты.
- `bun prototypes/scripts/check-host-ci-suites.mjs`: passed, включая прежнюю
  полноту full/slices, обе OS matrices, cache owners/fallback, failures/signals,
  Rust preparation и main UI slices; связанные cache controls passed.
- `bun prototypes/scripts/check-android-ci-suites.mjs`: passed, включая точные
  ABI owners/runtime/negative cleanup, dispatcher failures/signals, бюджеты,
  strict aggregate и связанные cache/Rust controls.
- `bun prototypes/scripts/check-ci-tool-caches.mjs`: passed, включая pinned
  tools/SDK/archive/hash/revision/missing/corrupt/compiler failures и cold/hit.
- `actionlint -shellcheck= -pyflakes=`: passed (установленный 1.7.12).
  Встроенные shellcheck/pyflakes этим вызовом не выполнялись; новый gate
  проверен настоящим bash, остальные shell/Python тела не изменены.
- `bun run check:comments`: passed, 502 source files.
- Аудит относительно базы: прежние тела/стратегии/бюджеты всех suites,
  permissions/concurrency и cache keys/paths/owners сохранены; все98 определения
  и состояния критериев, остальные96 полных строк и78 полных problem rows
  сохранены. Только T11/T16 получили ссылку на ограниченное EV без новой приёмки.
  Исходный EV-167 побайтово прежний; `git diff --check` passed.

Новый product build/Device не нужен для изменения CI control flow и не заявлен.
Реальные push/PR обеих веток, docs-only job outcomes, cache restore/save и
полная Windows/Linux/Android матрица ещё требуют CI после публикации .1.
P08.00.2, защита/источники PR/main/default/nightly и обратная настройка остаются
отдельным зависимым шагом. Пробного релиза, commit/push/PR/merge нет.
P07/T10 partial, GAP-053/FIX.09, POST.01/02 и остальные проблемы прежние.
Active_work null; далее публикация/CI/интеграция .1 перед началом .2.
