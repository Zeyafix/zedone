# EV-186: отдельные Android jobs теговых сценариев

Дата: 2026-12-04. FIX.17; GAP-048/T16. Статус: done; PR162/head581920e принят nightlyea5d5e3, actual CI39/required4 прошёл.

LOG-1123: PR162/head581920e интегрирован nightlyea5d5e3 с equal tree
2ba42cf8 после39 SUCCESS/required4 и пустого feedback. Все3 workflows
attempt1 completed/success; metadata/jobs/полные ZIP/CRC/SHA сохранены.
Три tags jobs завершили сценарии/SHA-restoration/OS-key/rule/outer cleanup
в прежних15m, Android gate RESULT=success. FIX.17 done/GAP-048 resolved
в scope перегрузки общего job; исходные отмены сохранены, гарантия любого
будущего timing не заявляется. Feature сохранена, watch off. Далее merge
принятой базы в PR161 и его новый полный CI; source порта прежний.

LOG-1122: fresh PR162/head581920e readback8 SUCCESS/28 pending/0 failed.
Required environment Windows SUCCESS; все3 split tags jobs присутствуют,
но ещё pending. Feedback пуст/behind0/mergeable. Full actual CI39/required4/
интеграция не приняты, source прежний; новых повторов нет. Ниже история.

LOG-1121: [PR162](https://github.com/Zeyafix/zedone/pull/162),
head581920eca1c6639a4eb4c77da3fcad3cc0785a87 → nightly;14 files,
540 additions/35 deletions. Staged equality/privacy/audit/noreply/diff passed.
Readback title/body/head/base совпал, behind0/mergeable, полный feedback пуст.
Initial CI3 success/32 pending/failed0; новый actual39/required4 ещё не принят.
После CI/feedback интегрировать fix, затем merge базы в PR161 и новый полный
CI перед интеграцией порта. Watch161 off, новый watch162; feature сохранить.

```yaml
step: FIX.17
base_revision: c09cba653d2d70f384802e4511b325124b042900
goal: "Дать каждому существующему изолированному tags-набору собственный прежний CI-бюджет, сохранив весь охват"
requirements: [T16, GAP-048]
dependencies_evidence: ["PR161/head9fe6e6a/Android47308755284/attempts1+2", "existing --tags-convergence/--tags-names/--tags-deletion selectors"]
scope: ["Android matrix/dispatcher/preparation", "routing/failure/coverage guards", "CI/development docs", "EV-185/186", "queue/journal and carried integration checkpoints"]
checks: ["red old combined matrix vs new selector union", "bun prototypes/scripts/check-android-ci-suites.mjs", "shell preparation stubs and failure/signal controls", "ci-routing/gate/release guards", "Bash syntax/ShellCheck/actionlint/comments", "new full PR CI39/required4 and actual three Android jobs"]
reverse_and_failure: "Revert restores combined CI job; failed/signal/missing scenario still fails mandatory Android gate; original scenario timeouts and complete fixture restoration remain"
result: "Старая объединённая матрица red; новые3 selectors/guards/negative controls/routing/linters/audit passed локально. Actual CI39/required4 и интеграция не приняты"
evidence: [EV-185]
next: "Локальные guards и отдельный PR nightly; после интеграции merge nightly в PR161 и новый полный CI"
```

PR161/head9fe6e6a не принят: initial Android47308755284 attempt1 и его
единственный адресный recovery attempt2 отменены по annotation15m0s.
В обоих прошли все3 child suites и3 SHA-restorations/OS-key/rule cleanup.
В attempt1 подтверждён outer Android probe cleanup; attempt2 отменён до
его подтверждения. Итоговые Android gates корректно отвергли cancelled.
Остальные34 проверки SUCCESS и1 expected skip; все7 новых Windows и8 новых
native session tests ранее passed локально на source PR161, не на этой ветке.

Проверяемая причина границы: один job последовательно выполняет подготовку
production/acceptance APK и три уже изолированных полных fixtures. Оба набора
дошли до полного результата tags, но исчерпали общий15m при завершении.
Новая матрица заменит один `pairing-tags` тремя обязательными jobs для уже
существующих selectors. Исходный `--tags` и default остаются совместимыми;
код сценариев, права/TLS/restart/reverse, SHA-restoration/OS cleanup и
240s/25s/15m не меняются. Новые jobs повторяют подготовку, поэтому снижение
общих runner-минут не обещается. Полный применимый CI станет39 outcomes.

Правка идёт отдельной веткой `fix/gap-048-tags-budget` от `nightlyc09cba6`;
runtime-порт PR161 в неё не входит. Датированные EV-185/очередь/история PR161
перенесены побайтно как связанные доказательства текущего отказа и остаются
явно результатами отдельного source9fe6e6a, не реализацией nightly. Исходная
feature и local safety stash сохранены, служебные refs не публикуются.
Ветка PR161 получит исправление обычным merge после интеграции FIX.17;
стек зависимых PR и очередной same-head retry не создаются.

## Локальная проверка FIX.17

- Causal red→green: новый guard требует три точных обязательных tags jobs;
  исходная объединённая матрица отклонена (`actual: [pairing-tags]`). После
  разделения Android guard passed: точный union/default/старый alias,
  неизменные3 selectors, подготовка/bootstrap/acceptance build, отказ каждого
  дочернего шага/сигнала, полная матрица/15m и strict aggregate.
- `bun prototypes/scripts/check-android-ci-suites.mjs` и
  `bun prototypes/scripts/check-host-ci-suites.mjs` passed, включая прежние
  cache/Rust/ABI-owner/full-slice/fixture cleanup controls. Bash shell-preparation
  stubs для новых/старых selectors и invalid/CI/child failures passed;
  `bash -n` обоих изменённых `.sh` passed.
- `bun test ./tests/ci-routing.test.mjs`:6 passed/309 expects, включая
  actual gate failure/cancel/missing/unexpected skip и Git graph coverage.
  `bun test ./tests/release-source.test.mjs`:7 passed/181 expects. Тестовые
  файлы запускались отдельно с прежними лимитами; GAP-061 не объявляется
  устранённым таким локальным результатом.
- ShellCheck0.11.0 обоих изменённых shell-скриптов passed. Actionlint1.7.12
  изменённого Android YAML passed с отключёнными внешними helpers;
  ShellCheck выполнялся отдельно. Локальный actionlint с внешними helpers
  зависал; его собственные процессы остановлены после проверки идентичности,
  успех такого совмещённого запуска не заявляется. Начальные относительные
  Windows executable paths исправлены на абсолютные; unscoped test discovery
  остановлен до тестов, явный `./tests/...` выполнил весь нужный файл.
- `bun run check:comments`:567 files passed. Полный diff/audit98 criterion
  definitions/states/92 issue IDs/истории/состава14 files/58 links passed;
  GAP-048 только open→in_progress. Полные application tag runner/scenario
  files, gate, environment cleanup и APK builder имеют прежние Git blobs;
  Rust/UI/client/API source не менялись и source PR161 не включён.

Локальные native Device/новые EXE/APK/product suites не запускались: это
изменение CI orchestration, сценарии и runtime неизменны. Реальные3 Android
jobs, новая полная матрица39/required4, их время и интеграция обязательны
до закрытия FIX.17/GAP-048 и обновления PR161. Подготовка повторяется чаще;
порогов/лимитов/assertions/очистки ради green не меняли.

Обратимость — обычный revert CI-разбиения; прикладные reverse/права/API
человека/агента не меняются. Windows host CI остаётся прежним, native Android
сохранит все исходные сценарии, но новый actual CI ещё не принят. Agent и
development документация актуализированы; source matrix/dispatcher/default
и их exact-union guards проверены без второго реестра прикладных данных.
Связанные датированные checkpoints/EV-185 описывают source PR161 отдельно.
Объём больше300 строк объясняется одним CI-вопросом и полной связанной
историей отказов/приёмки/интеграции; постороннего product-кода нет.
Логи, версии инструментов, source hashes и local stash manifest — только
в ignored `docs/reports/fix17`. GAP-060/T11/P08.06.3/GAP-061/BUG-021 прежние.
