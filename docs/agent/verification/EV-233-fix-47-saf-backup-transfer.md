# EV-233 — FIX.47: потоковый Android SAF backup I/O и вынос переноса копий вне worker хранилища (BUG-025)

```yaml
step: FIX.47
date: 2026-12-16
branch: fix/bug-025-saf-backup-transfer
base_revision: "2abf9cff5d6d12f3202b9c38299a5c1c85af4dba (сохранены EV-232, plan-journal.md и work-queue.md из P09.02)"
goal: "Устранить >10-минутное зависание и удержание блокировки хранилища при смене папки резервных копий на Android SAF и операциях SAF-автокопирования большого профиля k5 (~101–106 МБ) без изменения API/OpenAPI, формата ZEDSPACE v1, схемы SQLite v1 и гарантий сохранности/авторизации/replay."
requirements: [T12, A10, A25, A36, A42, A61]
dependencies_evidence:
  - "EV-232: воспроизведение BUG-025 на подписанном Nightly 0.1.0.90 на физическом Galaxy A32 (зависание backups.location.change >10 мин при копии k5 105 731 158 Б)"
  - "EV-198 (FIX.25), EV-161 (P07.05), EV-231 (P09.01)"
scope:
  - "ui/src-tauri/gen/android/app/src/main/java/app/zedone/local/BackupTrees.kt"
  - "ui/src-tauri/gen/android/app/src/main/java/app/zedone/local/SnapshotFilesPlugin.kt"
  - "ui/src-tauri/gen/android/app/src/androidTest/java/app/zedone/local/BackupFolderProbe.kt"
  - "crates/storage/src/backup_io.rs и crates/storage/src/backup_io/tests.rs"
  - "crates/storage/src/backup_catalog.rs, crates/storage/src/backup_catalog/migration.rs, crates/storage/src/backup_catalog/tests.rs"
  - "crates/storage/src/snapshot.rs, crates/storage/src/daily_backup.rs, crates/storage/src/lib.rs, crates/storage/src/startup.rs"
  - "crates/adapters/src/lib.rs"
  - "docs/development/product-core.md, docs/agent/verification/EV-233-fix-47-saf-backup-transfer.md, docs/agent/plan-journal.md, docs/agent/work-queue.md"
checks:
  - "cargo fmt --check"
  - "cargo clippy --workspace --all-targets -- -D warnings"
  - "bun run check:comments (595 source files)"
  - "bun run scripts/package-notices.mjs (521 components)"
  - "bun run scripts/check-product.mjs --host-tests (все Rust/TS/OpenAPI/CI-guards, включая 494 теста zedone-storage и новые регрессии)"
  - "bun run scripts/build-ui-android.mjs aarch64 --release и gradlew :app:assembleArm64DebugAndroidTest -x :app:rustBuildArm64Debug"
  - "Физический Samsung Galaxy A32 (Android 13, arm64-v8a, локальный release APK app.zedone.local через Device): отмена SAF, перенос local -> SAF (121,5 МБ и 142,0 МБ с 41 параллельной командой), прямое чтение k1/k5 из SAF со сверкой SHA-256, восстановление+страховочный снимок в SAF+откат, прямая ежедневная копия в SAF, отказ на коллизии и правах, возврат SAF -> local (142,0 МБ с 15 параллельными командами), каталог копий после холодного перезапуска и непрерывный сбор резидентного PSS (< 2 ГБ)"
reverse_and_failure: "Подтверждены: перенос local -> SAF и возврат SAF -> local с полной очисткой исходников; отмена SAF-диалога без смены папки; отказ на повреждённой коллизии в SAF без перезаписи чужого файла, сохранение незавершённого намерения в IndexedDB и его успешный повтор («Проверить результат»); отказ кросс-субъектной смены папки и записи по RO-ключу (`access_denied`), устаревшей версии (`stale_state`), ошибок потока с освобождением дескрипторов; отзыв временных ключей (`access_denied`), остановка приёма и полная сохранность `app.zedone.nightly`."
result: "verified локально в ветке fix/bug-025-saf-backup-transfer (без commit, push, PR и удалённого CI). BUG-025 переведён в in_progress до интеграции и проверки на новом подписанном Nightly в P09.02."
evidence:
  - "Локальный хост Windows: cargo fmt --check PASS, cargo clippy --workspace --all-targets -- -D warnings PASS, check:comments PASS (595 файлов), package-notices.mjs PASS (521 компонент), check-product.mjs --host-tests PASS (494 passed / 0 failed в zedone-storage, 30/30 source-comments, OpenAPI/TypeScript contract + 11 invalid-shape checks)."
  - "Android сборка и AndroidTest: build-ui-android.mjs aarch64 --release PASS (2м 32с), :app:assembleArm64DebugAndroidTest (BackupFolderProbe.kt) BUILD SUCCESSFUL (26с)."
  - "Физический Samsung Galaxy A32 (app.zedone.local release, Device): local -> SAF 121,5 МБ (~23 с) и 142,0 МБ (28,41 с, 41/41 параллельных команд: card.edit 32–74 мс, space.read 572–800 мс); SAF -> local 142,0 МБ (50,02 с с 15 параллельными командами включая space.read k5, card.edit 43–115 мс; 42,75 с без нагрузки); SAF space.backups.read k1 20,2 МБ за 4,37 с и k5 101,3 МБ за 22,14 с (SHA-256 совпал); restore k1 со страховочным снимком 20,5 МБ в SAF 9,73 с и откат 16,75 с; прямая ежедневная копия в SAF 1,63 с; каталог в UI после холодного перезапуска 7,39 с (unreadable=0); непрерывный резидентный PSS за 30 мин (898/899 полных выборок): пик 586 521 600 Б (559,35 МиБ), RSS 752 896 000 Б (718,02 МиБ) < 2 ГБ."
next: "По поручению разработчика зафиксировать и опубликовать PR в nightly, пройти полный CI, собрать подписанный Nightly и повторить BUG-025 для закрытия P09.02."
```

## Причина дефекта BUG-025

На подписанном `Nightly 0.1.0.90` (`EV-232`) при переносе существующей копии `k5` (`105,7 МБ`) в папку Android SAF через `backups.location.change` складывались пять узких мест:

1. `BackupTrees.kt` (`append`): на каждый 64 КиБ чанк выполнял повторный обход `children()`, упаковку `JSONArray(65536)` и отдельный `output.fd.sync()` (~1 614 fsync на один файл `k5`, ~4 минуты записи).
2. `BackupTrees.kt` (`read_chunk`): на каждый 64 КиБ чанк заново открывал `InputStream`, пропускал смещение линейным `input.skip(offset)` (сложность $O(N^2)$ по размеру файла) и упаковывал `JSONArray(65536)`.
3. `backup_catalog.rs` (`file_records`, `inspect_copy`, `backup_change`): загружал `105 МБ` `space.bin` в память целиком дважды и строил граф `Automerge` дважды даже когда `CatalogCopy` сразу отбрасывался при переносе.
4. `backup_catalog/migration.rs` (`transfer_record`): выполнял три полных прохода `measure(target)` подряд (внутри `copy_file`, в дублирующем цикле `transfer_record` и в `check_record`) плюс четвёртый проход в `cleanup_backup_location`.
5. `backup_catalog.rs` (`backup_change`, `backup_cleanup`, `cleanup_backup_location`): выполнял весь тяжёлый файловый ввод-вывод прямо на однопоточном воркере `zedone-storage` внутри транзакции SQLite, блокируя все переднеплановые команды до `ETIMEDOUT` (`> 60 с`).

## Внесённые изменения

- **Android Kotlin SAF-мост** ([BackupTrees.kt](../../../ui/src-tauri/gen/android/app/src/main/java/app/zedone/local/BackupTrees.kt), [SnapshotFilesPlugin.kt](../../../ui/src-tauri/gen/android/app/src/main/java/app/zedone/local/SnapshotFilesPlugin.kt)):
  - Добавлены ограниченные потоковые операции `open_read`, `stream_read`, `open_write`, `stream_write`, `close_stream` (максимум 16 открытых потоков, чанк до `512 КиБ`, Base64 `NO_WRAP`, удержание одного `ParcelFileDescriptor`, ровно один `output.flush(); output.fd.sync()` при `close_stream(limit=1)`, автоочистка дескрипторов при ошибке и в `SnapshotFilesPlugin.onDestroy`).
  - Добавлена однопроходная нативная операция `measure` (буфер `256 КиБ`, подсчёт `(size, sha256)` в 40 байтах без передачи содержимого через JNI/JSON).
  - В совместимом `read_chunk` линейный `input.skip` заменён на $O(1)$ `FileChannel.position(offset)`, в `remove_checked` буфер увеличен до `256 КиБ`.
- **Rust потоковый SAF-слой без `unsafe`** ([backup_io.rs](../../../crates/storage/src/backup_io.rs)):
  - Добавлены строгие `encode_base64`/`decode_base64` без новых зависимостей (`Cargo.lock` и `THIRD_PARTY_NOTICES.txt` не менялись), `measure`, `open_reader_any`, `verify_prefix_and_offset`, `copy_file_range`.
  - `ExternalWriter`, `BackupReader::External`, `read`, `read_hex_with_digest`, `write`, `write_stream` переведены на 512 КиБ Base64 потоки с `Drop`-закрытием и единственным `close_stream(1)`.
- **Валидация снимков и перенос каталога копий** ([snapshot.rs](../../../crates/storage/src/snapshot.rs), [backup_catalog.rs](../../../crates/storage/src/backup_catalog.rs), [backup_catalog/migration.rs](../../../crates/storage/src/backup_catalog/migration.rs), [daily_backup.rs](../../../crates/storage/src/daily_backup.rs), [lib.rs](../../../crates/storage/src/lib.rs), [startup.rs](../../../crates/storage/src/startup.rs), [adapters/src/lib.rs](../../../crates/adapters/src/lib.rs)):
  - Добавлены `SpaceSnapshot::decode_with_names` (однократное пакетное построение `Automerge`) и `verify_archive_stream` (потоковая проверка заголовка, изменений, SHA-256 и EOF без аллокации 105 МБ `Vec<u8>`).
  - `file_records` и `migration::measure` переведены на `io::measure`; `inspect_copy` читает `space.bin` и `commit.json` ровно один раз; `copy_file` использует `copy_file_range`/`verify_prefix_and_offset`; убран дублирующий цикл `measure()` из `transfer_record` при сохранении проверки `measure(target)` до снятия `transfer.json` и итогового `check_record`.
  - Тяжёлый файловый ввод-вывод `backups.location.change`, `backups.location.cleanup` и `cleanup_backup_location` вынесен в `tokio::task::spawn_blocking` по схеме preflight → off-worker transfer/cleanup → короткий атомарный коммит SQLite с повторной проверкой состава исходной папки и общей блокировкой `backup_transfer_lock` с `daily_tick` (не блокирующей переднеплановые команды).
- **Регрессионные тесты и документация** ([backup_io/tests.rs](../../../crates/storage/src/backup_io/tests.rs), [backup_catalog/tests.rs](../../../crates/storage/src/backup_catalog/tests.rs), [BackupFolderProbe.kt](../../../ui/src-tauri/gen/android/app/src/androidTest/java/app/zedone/local/BackupFolderProbe.kt), [product-core.md](../../development/product-core.md)):
  - Добавлены проверки Base64 (положительные и 10 негативных), 512 КиБ SAF-потоков с проверкой ровно одного `sync` на файл и отсутствия утечки потоков при ошибке, `copy_file_range`/`verify_prefix_and_offset`, параллельной переднеплановой команды `create_card`+`space_snapshot` при приостановленном переносе `execute_backup_location_change`, отказов по правам/устаревшей версии/повреждённому назначению и повторных квитанций `replayed`, а также расширен `BackupFolderProbe.kt` для `measure`, `open_write`/`stream_write`/`open_read`/`stream_read`/`close_stream`.

## Результаты проверок

### 1. Хост Windows и контракты

| Проверка | Результат |
| --- | --- |
| `cargo fmt --check` | PASS |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS (`0` ошибок/предупреждений) |
| `bun run check:comments` | PASS (`595` исходных файлов, `0` комментариев) |
| `bun run scripts/package-notices.mjs` | PASS (`521` сторонний компонент, зависимости не менялись) |
| `bun run scripts/check-product.mjs --host-tests` | PASS (`6м 04с`; `zedone_storage`: `494 passed, 0 failed`; `30/30` comment tests; `Product OpenAPI matches Rust`; `Product TypeScript matches Rust/OpenAPI`; `11` invalid calls/shapes rejected; `#![forbid(unsafe_code)]`) |
| `bun run scripts/build-ui-android.mjs aarch64 --release` | PASS (`2м 32с`, локальный release `app.zedone.local`) |
| `gradlew :app:assembleArm64DebugAndroidTest -x :app:rustBuildArm64Debug` | PASS (`26 с`, компиляция `BackupFolderProbe.kt`) |

### 2. Физический Samsung Galaxy A32 (Android 13, `arm64-v8a`, локальный release `app.zedone.local`, Device)

Все взаимодействия с интерфейсом выполнялись через встроенный T3 Device (`agent-device` и снимки экрана), а пакет `app.zedone.nightly` оставался нетронутым (сырые журналы, снимки и временные скрипты сохранены только в игнорируемой `docs/reports/fix-47/`).

| Сценарий (физический Galaxy A32) | Объём / состав | Время / результат |
| --- | --- | --- |
| Импорт (staged upload) `k1` и `k5` | `20 246 212` Б (`1 000` карт.) и `101 261 932` Б (`5 000` карт.) | `4,51 с` и `20,87 с`; ежедневные копии сохранены |
| Отмена системного SAF-диалога | — | `is_default: true` сохранён без изменений |
| `UI local → SAF` (первый перенос `k1 + k5`) | `121 508 144` Б (`2` каталога) | `~23 с` (`is_default: false`, `cleanup_pending: false`, `0` `transfer.json`; до FIX.47: `>10 мин` зависание) |
| Прямое потоковое чтение `k1` из SAF (`space.backups.read`) | `20 246 212` Б | `4,37 с`, корректный заголовок `ZEDSPACE` |
| Восстановление `k1` (со страховочным снимком `20,5 МБ` в SAF) и откат | `20 502 135` Б в SAF | восстановление `9,73 с`, откат `16,75 с`, правка возвращена |
| Прямое потоковое чтение `k5` из SAF (`space.backups.read`) | `101 261 932` Б | `22,14 с`, побайтное совпадение SHA-256 с файлом в SAF |
| Прямая ежедневная копия нового пространства в SAF | новое пространство | `1,63 с`, файл создан в SAF |
| Негативные контроли прав | кросс-субъектная папка, запись по RO-ключу | `access_denied` / `access_denied` |
| `UI SAF → local` под нагрузкой (`15` параллельных команд, включая `space.read k5` и `card.edit k1`) | `142 010 549` Б (`4` каталога) | `50,02 с` (`is_default: true`, `cleanup_pending: false`, `0` `zedone-*` в SAF); все `15/15` параллельных команд успешны, **`card.edit k1` — `43–115 мс`** |
| Отказ на повреждённой коллизии в SAF (`space.bin = "broken"`) | конфликтный файл в целевой SAF-папке | отказ без смены папки (`is_default: true`), чужой файл `"broken"` не перезаписан, намерение сохранено в IndexedDB |
| `UI local → SAF` (повтор сохранённого намерения «Проверить результат») под нагрузкой (`41` параллельная команда) | `142 010 549` Б (`4` каталога) | **`28,41 с`** (`is_default: false`, `cleanup_pending: false`, `0` `transfer.json`); все **`41/41`** параллельных команд успешны (**`card.edit k1` — `32–74 мс`**, `space.read k1` — `572–800 мс`) |
| Финальный возврат `UI SAF → local` (без параллельной нагрузки) | `142 010 549` Б (`4` каталога) | **`42,75 с`**, SAF-папка полностью очищена от `zedone-*` |
| Отзыв ключей, остановка слушателя, холодный перезапуск и каталог копий в UI | `3` пространства (`k1`, `k5`, новое) | `RO`/`RW` → `access_denied`, слушатель выключен, после перезапуска каталог в UI загружен за `7,39 с` (`unreadable: 0`, все 3 пространства видны) |
| Непрерывный сбор резидентного PSS (`collect-android.mjs`, `meminfo`, без Swap PSS) | `1 801,7 с`, `898 / 899` полных выборок | пик резидентного PSS **`586 521 600` Б (`559,35` МиБ)**, RSS **`752 896 000` Б (`718,02` МиБ)** — существенно ниже лимита `2 ГБ` |
| Уборка тестового пакета | — | `app.zedone.local` удалён, проброс снят, временные файлы удалены, остался только нетронутый `app.zedone.nightly` |

## Ограничения и следующий шаг

- Проверка проведена на локальной ветке `fix/bug-025-saf-backup-transfer` и локальном release APK `app.zedone.local` (без commit, push, PR и удалённого CI).
- Статус `BUG-025` переведён в `in_progress`, статус `FIX.47` — в `verified`. Для окончательного закрытия `BUG-025` и завершения `P09.02` требуются публикация PR в `nightly`, прохождение всех обязательных проверок CI, выпуск нового подписанного `Nightly` и повтор сценария `BUG-025` на подписанном APK.
