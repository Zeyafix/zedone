# EV-235 — FIX.48: ожидание готовности после системного выбора папки/архива по единому commandResponseTimeoutMs (BUG-044)

```yaml
step: FIX.48
date: 2026-12-17
branch: fix/bug-044-picker-ready-timeout
base_revision: "07b475400f42ce3ecb57b8b606061bb507976de9 (сохранены EV-234, plan-journal.md и work-queue.md по Nightly 0.1.0.91)"
goal: "Устранить срыв выбора SAF-папки в BackupCatalog.vue и выбора архива в MissingRecovery.vue после возврата из системного диалога Android при проверке готовности App.vue:probe() длительностью > 10 с, не меняя API/OpenAPI, схему SQLite v1, зависимости и гарантии безопасности."
requirements: [T12, A10, A42, A58]
dependencies_evidence:
  - "EV-234: 3/3 воспроизведения BUG-044 на подписанном Nightly 0.1.0.91 на физическом Galaxy A32 (App.vue:probe() ~13–14 с против жёсткого 10 000 мс в BackupCatalog.vue:55)"
scope:
  - "ui/src/App.vue"
  - "ui/src/SpacesView.vue"
  - "ui/src/BackupCatalog.vue"
  - "ui/src/MissingRecovery.vue"
  - "scripts/check-ui-backup-catalog.mjs"
  - "docs/agent/verification/EV-234-p09-02-nightly-91.md, docs/agent/verification/EV-235-fix-48-picker-ready-timeout.md, docs/agent/plan-journal.md, docs/agent/work-queue.md"
checks:
  - "RED -> GREEN в scripts/check-ui-backup-catalog.mjs (отказ проверки готовности space.list -> быстрый alert < 3 с без показа подтверждения; задержка space.list 10,5 с > прежних 10 с -> подтверждение и перенос папки)"
  - "bun run check:comments (595 файлов)"
  - "bun run scripts/package-notices.mjs (521 компонент)"
  - "cargo fmt --check и cargo clippy --workspace --all-targets -- -D warnings"
  - "bun run ui:check --main (vue-tsc, ui:build, ui/src-tauri fmt/clippy/test, check-desktop-lifecycle, desktop+touch check-ui-browser --main включая BackupCatalog и Reinstallation, check-ui-large-import, check-ui-maintenance, check-ui-installation-cleanup)"
  - "bun run scripts/build-ui-android.mjs aarch64 --release и проверка локального release APK app.zedone.local на физическом Galaxy A32 через Device"
reverse_and_failure: "Подтверждены: быстрый отказ (< 3 с) при ошибке access_denied на visibilitychange-проверке без появления «Подтвердить смену папки» и с восстановлением через «Проверить снова»; отмена SAF-диалога («Выбор папки отменён.»); смена папки local -> SAF и обратный возврат SAF -> local на Galaxy A32; очистка watcher/таймера при onUnmounted; чистая уборка app.zedone.local с сохранением app.zedone.nightly."
result: "verified локально в ветке fix/bug-044-picker-ready-timeout (без commit, push, PR и удалённого CI). BUG-044 переведён в in_progress до интеграции и проверки на новом подписанном Nightly вместе с BUG-025."
evidence:
  - "RED на прежней сборке до FIX.48: failProbe (403 access_denied на visibilitychange) не показал alert за 3 000 мс (ждал старый 10 с таймер); на подписанном 0.1.0.91 Galaxy A32 (EV-234) 13–14 с probe 3/3 раза срывал выбор SAF-папки на 12,6 с."
  - "GREEN после FIX.48: checkBackupCatalog (desktop + touch) пройден с failProbe (< 3 с) и 10,5 с задержкой space.list; bun run check:comments PASS (595 файлов); package-notices.mjs PASS (521 компонент); cargo fmt --check PASS; cargo clippy -D warnings PASS; bun run ui:check --main PASS (5м 26с, локальный Node 26.8.1 при baseline 24.22.1); build-ui-android.mjs aarch64 --release PASS (2м 33с); физический Galaxy A32 (app.zedone.local release, Device): первичная настройка, отмена SAF, local -> SAF (Documents/ZeDone-FIX48-Backups), возврат SAF -> local и уборка app.zedone.local PASS."
next: "По поручению разработчика опубликовать PR fix/bug-044-picker-ready-timeout в nightly, пройти полный CI, собрать подписанный Nightly 0.1.0.92 и завершить проверку BUG-044 + BUG-025 на физическом Galaxy A32 для закрытия P09.02."
```

## Причина дефекта BUG-044

После возврата из Android `DocumentsUI` событие `visibilitychange` запускает `App.vue:probe()`
(`space.list(include_contents: false)`), для которого задан единый таймаут
`commandResponseTimeoutMs = 60 000` мс (`App.vue:81`). На накопленной 26-пространственной
базе Galaxy A32 (~1,6 ГБ) `probe()` занимает `~13–14` с (`EV-234`).

В `ui/src/BackupCatalog.vue:55` и `ui/src/MissingRecovery.vue:42` вспомогательная функция
`readyAfterPicker()` использовала устаревший жёсткий таймаут `10 000` мс и не различала
«проверка ещё выполняется» (`connection === "checking"`) и «проверка уже завершилась отказом»
(`denied` / `unavailable` / `unconfigured`). В результате:
1. При `probe()` длительностью `> 10` с выбор папки/архива неизменно отваливался по таймауту
   с отбрасыванием `reply.folder`, а затем завершающийся `probe()` через `work(refresh)`
   стирал даже сообщение об ошибке.
2. При реальном быстром отказе `probe()` (`access_denied` / `unavailable`) `readyAfterPicker()`
   напрасно ждал весь таймер вместо немедленного завершения.
3. При позднем срабатывании `visibilitychange` во время `await refresh()` в `BackupCatalog.vue`
   условие `if (current !== generation || !props.ready) return` могло молча потерять выбор.

## Внесённые изменения

- **[App.vue](../../../ui/src/App.vue)** и **[SpacesView.vue](../../../ui/src/SpacesView.vue):**
  передаётся состояние `:checking="connection === 'checking'"` в `BackupCatalog` и через
  `SpacesView` в `MissingRecovery`.
- **[BackupCatalog.vue](../../../ui/src/BackupCatalog.vue):**
  - `readyAfterPicker(deadline)` переведена на единый `commandResponseTimeoutMs` из
    `../../client/commands`, завершается немедленно при `!props.ready && !props.checking`
    и корректно освобождает watcher и таймер при `onUnmounted`.
  - В `choose()` цикл ожидания и `refresh()` при сдвиге `generation` / позднем `visibilitychange`
    повторно ждёт готовность в пределах того же общего `deadline`, сохраняя проверку `identity`
    и `alive`.
- **[MissingRecovery.vue](../../../ui/src/MissingRecovery.vue):**
  - `readyAfterPicker(deadline)` аналогично переведена на `commandResponseTimeoutMs`,
    немедленный отказ при `!props.ready && !props.checking` и освобождение таймера/watcher в
    `onUnmounted`.
- **[check-ui-backup-catalog.mjs](../../../scripts/check-ui-backup-catalog.mjs):**
  добавлены две регрессии:
  - быстрый отказ (`< 3` с) без показа «Подтвердить смену папки» при `403 access_denied` на
    `visibilitychange`-проверке с последующим восстановлением через «Проверить снова»;
  - успешное отображение подтверждения и перенос папки после `10,5` с задержки `space.list`
    (`> 10` с прежнего жёсткого лимита).

## Результаты проверок

| Проверка | Результат |
| --- | --- |
| RED до исправления (`checkBackupCatalog` на прежнем `shell-fixture`) | FAIL на `failProbe` (`alert` не появился за 3 с); на Galaxy A32 `0.1.0.91` (`EV-234`) `3/3` срыва при `13–14` с `probe()` |
| GREEN `checkBackupCatalog` (desktop + touch) | PASS (быстрый отказ `< 3` с + перенос после `10,5` с `space.list`) |
| `bun run check:comments` | PASS (`595` файлов, `0` комментариев) |
| `bun run scripts/package-notices.mjs` | PASS (`521` сторонний компонент) |
| `cargo fmt --check` | PASS |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| `bun run ui:check --main` (локальный Node `26.8.1`, baseline `24.22.1`) | PASS (`5м 26с`: `vue-tsc`, `ui:build`, `ui/src-tauri` fmt/clippy/test, `check-desktop-lifecycle`, все desktop/touch сценарии `check-ui-browser --main` включая `BackupCatalog` и `Reinstallation`, `check-ui-large-import`, `check-ui-maintenance`, `check-ui-installation-cleanup`) |
| `bun run scripts/build-ui-android.mjs aarch64 --release` | PASS (`2м 33с`, манифест и категории проверены) |
| Физический Galaxy A32 (`app.zedone.local` release, Device) | PASS: настройка, отмена SAF, `local → SAF` (`Documents/ZeDone-FIX48-Backups`), возврат `SAF → local`, уборка `app.zedone.local` и `/sdcard`; `app.zedone.nightly` не затронут |

## Ограничения

- Проверка выполнена локально (без commit, push, PR и удалённого CI) с локальным Node `26.8.1`
  (pinned baseline `24.22.1` проверяется в GitHub Actions CI).
- Окончательное закрытие `BUG-044`, `BUG-025` и шага `P09.02` выполняется на новом подписанном
  кандидате `Nightly` (`0.1.0.92`) на физическом Galaxy A32 поверх 24 прежних пространств.
