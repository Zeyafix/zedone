# EV-238 — P09.03: закрытие FIX.38 (GAP-064) и итоговый отчёт готовности выпуска v0.1.0

```yaml
step: P09.03
date: 2026-12-18
branch: docs/p09-03-readiness-report
base_revision: 54b31011ef619990810cbef5758b62c30e99ea3c
base_tree: 7f0e0c4ae681f0cbd7fe7495634bc34418b7dc7d
verified_package_source: 2b552b7ded5beb2180ff545ac8580f8e62332a6b
verified_package_tree: cbb576d96dde173d8ba76888e751fdb6f6dcd75b
candidate_nightly: "Nightly 0.1.0.92 (Package artifacts 50016366896)"
planned_stable_tag: v0.1.0
planned_stable_version: 0.1.0.0
goal: "Подтвердить фактический Linux/Windows/Android CI и интеграцию FIX.38 (PR #194 / nightly 54b31011, закрытие GAP-064), провести полную итоговую сверку всех 98 критериев приёмки, 118 записей проблем/решений (включая решение разработчика по DEC-009), документации, лицензий, проверенных артефактов Nightly 0.1.0.92 и правил P08.00, и оформить отчёт готовности для планируемого стабильного тега v0.1.0 (пакеты 0.1.0.0) с явными ограничениями и отсрочками POST.01/POST.02."
requirements: [T12, T16, A36, A61]
dependencies_evidence:
  - "P09.01: EV-231, PR #190 / nightly 2abf9cff (Nightly 0.1.0.90, 63b96eaa)"
  - "P09.02: EV-232, EV-234, EV-236, PR #193 / nightly 067a623c (Nightly 0.1.0.92, 2b552b7d)"
  - "FIX.38 (GAP-064): EV-237, PR #194 (aecb9800 -> nightly 54b31011, равное дерево 7f0e0c4a; PR CI 50240375527/50240375488/50240375486 и post-merge CI 50242661341/50242661529/50242661542)"
  - "P08: EV-170, EV-179, EV-190, EV-191, EV-192, PR #168 / nightly 1f3ed992"
  - "P07: EV-165 (ADR-0047/POST.02), EV-166 (PR #132 / e8dad9d)"
  - "P06: EV-143 (LOG-781/POST.01), EV-146 (PR #120 / d25f673)"
scope:
  - "Подтверждение интеграции PR #194 (FIX.38 / GAP-064) по фактическим прогонам PR и post-merge CI на 54b31011"
  - "Полная сверка всех 98 критериев приёмки (YAML <-> таблица), 118 записей реестра проблем и решений и незавершённых строк очереди"
  - "Проверка всех 3 подписанных комплектов Nightly 0.1.0.92 (50016366896), побайтового равенства всех продуктовых поддеревьев между 2b552b7d и 54b31011 и живых настроек защиты веток nightly/main по P08.00"
  - "Аудит 205 отслеживаемых Markdown-документов и EV-230..238, исправление 3 битых ссылок в ADR-0101, фиксация решения DEC-009 в performance-measurements.md, повторная проверка 521 стороннего уведомления и политики комментариев (595 файлов)"
  - "Оформление отчёта готовности EV-238 и обновление plan-journal.md и work-queue.md в локальной ветке docs/p09-03-readiness-report без изменения продуктового кода, без commit/push/PR, без продвижения main, создания тега v0.1.0 и публикации Release"
checks:
  - "gh pr view 194, gh run view 50240375527/50240375488/50240375486 и 50242661341/50242661529/50242661542 + проверка сырых логов Linux/Windows/Android для tls_incomplete_command_body_keeps_connection_deadline"
  - "git diff --name-status 2b552b7d..54b31011 и побайтовое сравнение всех продуктовых поддеревьев (git rev-parse)"
  - "bun scripts/delivery-artifact.mjs --verify на всех трёх скачанных комплектах Nightly 0.1.0.92 (50016366896)"
  - "bun run scripts/package-notices.mjs (521 компонент), побайтовое сравнение SHA-256 4 юридических текстов с packaging/legal/ и LICENSE"
  - "bun run check:comments (595 исходных файлов), git diff --check и автоматическая сверка всех локальных Markdown-ссылок (205 документов + EV-230..238)"
  - "Сверка настроек защиты веток nightly/main (gh api), истории main (883e0ea7) -> nightly (54b31011), отсутствия тегов и публикаций GitHub Releases"
reverse_and_failure: "Срез содержит только документацию и отчёт готовности: его можно полностью откатить обычным diff/revert без влияния на продуктовый код, данные, ключи, ветку main или релизы. Продвижение main, создание тега v0.1.0 и публикация GitHub Release не выполнялись и требуют отдельных авторизованных задач. Неподтверждённые и отложенные области (A61 дискретный сбор, POST.01/A47, POST.02/M01–04/M07–08, BUG-021 и 22 исторических наблюдения CI) сохранены открытыми без подмены успехом."
result: "verified локально в ветке docs/p09-03-readiness-report от nightly 54b31011 (без commit, push и PR). FIX.38 переведён в done, GAP-064 — в resolved; по прямому решению разработчика закрыт DEC-009 и закреплён планируемый стабильный тег v0.1.0 (0.1.0.0); DEC-001..005 и DEC-007 переведены в resolved по принятым ADR/EV, DEC-006 оставлен open для POST.02. До интеграции docs PR в nightly сохраняются P09.03 verified, P09 in_progress, A36/T12 partial; A61 остаётся partial постоянно для v0.1.0."
evidence:
  - "Локальный протокол аудита, хешей поддеревьев и проверок сохранён в игнорируемом каталоге docs/reports/p09-03/audit-54b31011.log."
  - "Исходные доказательства этапов: EV-143, EV-146, EV-165, EV-166, EV-170, EV-179, EV-190, EV-191, EV-192, EV-231, EV-232, EV-234, EV-236, EV-237."
next: "По поручению разработчика зафиксировать и опубликовать обычный docs PR docs/p09-03-readiness-report -> nightly; после 4/4 обязательных gate CI и merge в nightly перевести P09.03 -> done, A36 -> passed, T12 -> passed и P09 -> done (при A61 = partial). Продвижение nightly -> main, обратное слияние main -> nightly, создание тега v0.1.0, сборка подписанных Stable 0.1.0.0 через Package artifacts и публикация GitHub Release выполняются только по отдельному поручению разработчика."
```

## 1. Подтверждение интеграции FIX.38 (PR #194) и закрытие GAP-064

[PR №194](https://github.com/Zeyafix/zedone/pull/194) (`fix/gap-064-tls-deadline-test`,
head `aecb980051c708a789a8a44faacabf1a6b402a9f`) интегрирован в `nightly` обычным
merge-коммитом `54b31011ef619990810cbef5758b62c30e99ea3c` (`2026-12-18T06:46:17Z`) с
побайтово совпадающим деревом `7f0e0c4ae681f0cbd7fe7495634bc34418b7dc7d` и без
неразрешённых замечаний ревью (`0` комментариев/ревью).

Подтверждены оба полных цикла CI — на PR и на `push` после слияния в `nightly`:

| Прогон | Событие / SHA | Workflow | Run ID | Итог и ключевые job |
| --- | --- | --- | --- | --- |
| PR #194 | `pull_request` / `aecb9800` | `Prototype foundation` | [50240375527](https://github.com/Zeyafix/zedone/actions/runs/50240375527) | `success`: `linux-checks (product)` (`154953692127`), `windows-checks (product)`, `product-build`, `shell`, `shell-conflicts`, `check (ubuntu-24.04)`, `check (windows-2025)` |
| PR #194 | `pull_request` / `aecb9800` | `Android environment and prototype` | [50240375488](https://github.com/Zeyafix/zedone/actions/runs/50240375488) | `success`: все 7 Android suites + `android` |
| PR #194 | `pull_request` / `aecb9800` | `Windows environment` | [50240375486](https://github.com/Zeyafix/zedone/actions/runs/50240375486) | `success`: `route` + `environment (windows-2025)` (`windows-checks` штатно `skipped`) |
| Post-merge | `push` / `54b31011` | `Prototype foundation` | [50242661341](https://github.com/Zeyafix/zedone/actions/runs/50242661341) | `success`: `linux-checks (product)` (`154958795776`), `windows-checks (product)` (`154958795616`), `check (ubuntu-24.04)`, `check (windows-2025)` |
| Post-merge | `push` / `54b31011` | `Android environment and prototype` | [50242661529](https://github.com/Zeyafix/zedone/actions/runs/50242661529) | `success`: `android (product-native)` (`154958809854`), все 7 Android suites + `android` |
| Post-merge | `push` / `54b31011` | `Windows environment` | [50242661542](https://github.com/Zeyafix/zedone/actions/runs/50242661542) | `success`: `route` + `environment (windows-2025)` (`windows-checks` штатно `skipped`) |

Сырые журналы GitHub Actions явно подтверждают прохождение исправленного теста
`test snapshots::tls_incomplete_command_body_keeps_connection_deadline ... ok` на всех
трёх платформах:
- Linux PR #194 (`50240375527` / job `154953692127`, `06:36:53Z`) и Linux post-merge `54b31011` (`50242661341` / job `154958795776`, `06:48:44Z`);
- Windows post-merge `54b31011` (`50242661341` / job `154958795616`, `06:50:36Z`);
- нативный Android post-merge `54b31011` (`50242661529` / job `154958809854`, `06:54:41Z`).

**Итог:** шаг **`FIX.38` → `done`**, проблема **`GAP-064` → `resolved`**, определение и статус `T16` (`passed`) сохранены и дополнены фактическим Linux/Windows/Android CI.

## 2. Привязка кандидата, артефактов, контрольных сумм и планируемого тега `main` (`v0.1.0`)

### 2.1. Точное соответствие исходного дерева (`2b552b7d` ↔ `54b31011`)

Подписанный кандидат, на котором завершена полная приёмка `P09.02` ([EV-236](EV-236-p09-02-nightly-92.md)),
собран из `nightly` `2b552b7ded5beb2180ff545ac8580f8e62332a6b` (`tree cbb576d96dde173d8ba76888e751fdb6f6dcd75b`)
в [Package artifacts №50016366896](https://github.com/Zeyafix/zedone/actions/runs/50016366896)
(`Nightly 0.1.0.92`, все 4 обязательных gate CI на `2b552b7d`: `50014117967`, `50014117937`,
`50014118006`, попытка 1).

Сверка `git diff --name-status 2b552b7d..54b31011` подтверждает ровно **5 изменённых файлов**
и **0 изменений в продуктовом коде, UI, клиенте, сборке, упаковке, CI и зависимостях**:
- `M crates/adapters/tests/commands/snapshots.rs` (только интеграционный тест `FIX.38`);
- `M docs/agent/plan-journal.md`, `M docs/agent/work-queue.md`,
  `A docs/agent/verification/EV-236-p09-02-nightly-92.md`,
  `A docs/agent/verification/EV-237-fix-38-tls-deadline-test.md`.

Побайтовая сверка поддеревьев (`git rev-parse`) между `2b552b7d` и `54b31011`:

| Поддерево / файл | Object SHA в `2b552b7d` и `54b31011` | Совпадение |
| --- | --- | --- |
| `crates/core` | `38e092ee4b50...` | Идентично |
| `crates/storage` | `679c3f5947df...` | Идентично |
| `crates/adapters/src` | `10656042aa5d...` | Идентично |
| `ui` | `08cdd6347585...` | Идентично |
| `client` | `206108ab39d6...` | Идентично |
| `packaging` | `2a84cc9ad70c...` | Идентично |
| `scripts` | `0560ef501417...` | Идентично |
| `.github` | `63428578719c...` | Идентично |
| `Cargo.toml` / `Cargo.lock` | `eb1d5a585dfe...` / `ef534eaabd04...` | Идентично |
| `package.json` / `bun.lock` | `96916f9bd736...` / `70e75610a78b...` | Идентично |

Срез `P09.01` ([EV-231](EV-231-nightly-90.md)) и первая часть `P09.02` ([EV-232](EV-232-p09-02-acceptance.md))
выполнены на подписанном Nightly `0.1.0.90` (`63b96eaa` / `49242369971`); между `63b96eaa` и
`2b552b7d` вошли ровно два адресных исправления, повторно принятых на подписанном Nightly `0.1.0.92`
([EV-236](EV-236-p09-02-nightly-92.md)):
- `FIX.47` (`BUG-025`, PR #191 / `07b47540`): потоковый Android SAF backup I/O и off-worker перенос копий;
- `FIX.48` (`BUG-044`, PR #192 / `2b552b7d`): перевод `readyAfterPicker()` на единый `commandResponseTimeoutMs` (`60 000` мс).

### 2.2. Проверенные комплекты Nightly `0.1.0.92` (`50016366896`)

Все три скачанных комплекта повторно прошли `bun scripts/delivery-artifact.mjs --verify` (`exit 0`,
`acceptance_only: false`, `source_dirty: false`, по `7` файлов в каждом комплекте):

| Платформа / ABI | Artifact ID | Actions ZIP Digest (SHA-256) | Файл и размер (Б) | SHA-256 файла | SHA-256 `manifest.json` |
| --- | --- | --- | --- | --- | --- |
| Windows `x64` (`x86_64-pc-windows-msvc`) | `17099061021` | `08be74252d8af9fffbb1ccc1ec12a60d131f0765967eef880e7719c981aa46d2` | `ZeDone-nightly-0.1.0.92-windows-x64.exe` (`8 886 272`) | `4d7170fc8c64eb3dc914b004d30433e4787ed980c383c1c3e2d9b8d0980973a2` | `03f05c2596a16f487cf6e5be5dca17bc7534257e01155f48c0c04c91c167a6f0` |
| Android `arm64-v8a` (`aarch64`) | `17099337600` | `d5a9854248be8f2b1d12622b3c4b1aef2d6166a5d7646a4686f6505cd81a0b20` | `ZeDone-nightly-0.1.0.92-android-aarch64.apk` (`45 048 170`) | `03cba2d77cc4886641541aa72cafef9e86e9fca9115511a500f14bcd1965e3f3` | `d19cef20afec1c3702c02b282a298139aee79eecda9607c7535cfe33429ef6b2` |
| Android `x86_64` | `17099801192` | `b70986b7c1565177d6ed9819fba77a1c01093e69a0fda84e4fe892ef65241991` | `ZeDone-nightly-0.1.0.92-android-x86_64.apk` (`45 637 985`) | `d5ad15d0a88d5139a31181dddfdcc5b09eae314f2bdf1812ddf6ce53356a4b64` | `51da7b10d4353b7825391a231ffff99e1975d64112cac7953b0a574f86e8ccb4` |

Дополнительно подтверждены:
- Установленный Windows EXE (`zedone-desktop.exe`): `a0ddd5876d1a24d2ffbcc272f7dad90deaaa52ee00f472ef05da1f2d8fb48034`, CLI `zedone.exe`: `3edca3171bec5ff961e7a8bb984bfb322fb2066cc1192f2e3d88ba3c9d332fe5`.
- Сертификат подписи Nightly обоих APK (`apksigner` v2/v3): `1e490f45a0d8a8fb5462aa915d943980aa6afa80f14d308aaf24efe3b6b2642d`.
- Все 4 юридических уведомления побайтово совпадают между корнем/`packaging/legal/` и всеми тремя комплектами:
  - `LICENSE.txt` (`1 462` Б): `3fac1aed3e9b75505b15330ed7db675ab6804443857a55e7d0fa7ba984759f88`
  - `CC-BY-NC-SA-4.0.txt` (`20 850` Б): `e66c269d4819aaab34b49ef5220c4ddab6756f21bb5180761a4eb8561f2b7bbd`
  - `THIRD_PARTY_NOTICES.txt` (`4 435 812` Б, `521` сторонний компонент): `fc25377cf69f37a62dcb56433f97361f33a9481a7c64b8c28974938c056c09af`
  - `ANDROID-SERVICES.txt` (`828` Б): `ebfe5558c2b16ef7b16bb49ea1ae16ba1ffa129a33629a87a06a7aa819f2d572`

### 2.3. Планируемый стабильный тег `main` и процесс выпуска по P08.00

По решению разработчика от 2026-12-18 для первого стабильного выпуска закреплён:
- **Планируемый неизменяемый тег на `main`:** **`v0.1.0`**
- **Планируемая версия пакетов Windows EXE и Android APK канала `stable`:** **`0.1.0.0`** (согласовано с `ADR-0090` / `ADR-0093`, продолжает линейку Nightly `0.1.0.92` до реализации `POST.01`/`POST.02`).

Живая проверка настроек репозитория (`gh api`) подтверждает полную сохранность правил `P08.00`:
- ветка по умолчанию: `nightly` (`54b31011ef619990810cbef5758b62c30e99ea3c`);
- защита `nightly`: `enforce_admins: true`, `strict: true`, `required_conversation_resolution: true`, 4 обязательных gate (`check (ubuntu-24.04)`, `check (windows-2025)`, `android`, `environment (windows-2025)`);
- защита `main`: `enforce_admins: true`, `strict: true`, `required_conversation_resolution: true`, 5 обязательных gate (те же 4 + exact-head `release-source`);
- `main` (`883e0ea76c769183ec86a49aefcfcfbc1bb3953b`) является чистым предком `nightly` (`git merge-base main nightly == 883e0ea7`), тегов `0`, GitHub Releases `0`.

Порядок выпуска и возврата исправлений в разработку (только по отдельной авторизованной задаче после интеграции этого отчёта):
1. Интегрировать docs PR `docs/p09-03-readiness-report → nightly` (4 обязательных gate, нулевой diff в продуктовых поддеревьях `crates/*/src`, `ui`, `client`, `packaging`, `scripts`, `.github`, lockfiles относительно `2b552b7d` / `54b31011`).
2. Проверить равенство итогового продуктового дерева принятому кандидату `2b552b7d` (`Nightly 0.1.0.92`), затем открыть релизный PR `nightly → main` (5 обязательных gate, включая свежий `release-source` именно для этого PR) и влить обычным `merge commit` без `squash`/`rebase`.
3. Выполнить обязательное обратное слияние `main → nightly` (обычный `merge commit`, чтобы общая история сохраняла коммит выпуска; то же правило действует для любых будущих релизных/hotfix-исправлений: `hotfix/*` от `main` → проверенный PR в `main` → обязательный возвратный PR в `nightly`).
4. Создать неизменяемый тег `v0.1.0` на принятом коммите `main`, выполнить ручной `Package artifacts` (`ref: v0.1.0`, `channel: stable`, `version: 0.1.0.0`, `source_sha: <main-commit>`) с постоянными ключами подписи `stable`, проверить все три стабильных комплекта через `delivery-artifact.mjs --verify` и `apksigner` (сертификат `stable`, отличный от Nightly `1e490f45...`) и только по отдельному поручению разработчика опубликовать GitHub Release `v0.1.0`.

> **Важная граница:** `Nightly 0.1.0.92` (`50016366896`) доказывает работоспособность продуктового дерева на Windows 11, Galaxy A32 и эмуляторе Android 13, но не подменяет реальную сборку и проверку подписанных стабильных комплектов `Stable 0.1.0.0` из тега `v0.1.0` на `main` (и реальный прогон Actions с repository secrets канала `stable`).

## 3. Полная сверка всех 98 критериев приёмки

Сверка верхнего YAML-блока и таблицы реестра в [plan-journal.md](../plan-journal.md) подтверждает
ровно **98 критериев**: **`80 passed`**, **`18 partial`**, **`0 failed`**, **`0 blocked`**,
**`0 stale`**, **`0 not_run`** (состав `passed_acceptance` в YAML побайтово совпадает с таблицей).

### 3.1. Пройденные критерии (`80 / 98 passed`, по этапу закрепления в реестре)

- **P00 (`5/5`):** `T13`, `T14`, `T15`, `T16`, `T17` ([EV-017](EV-017-p00-acceptance.md), [EV-237](EV-237-fix-38-tls-deadline-test.md), `EV-238`).
- **P01 (`1/5`):** `T03` ([EV-018](EV-018-sqlite-storage.md)).
- **P02 (`2/2`):** `T05`, `S10` (PR #35 / `d3ba079`, [EV-025](EV-025-automerge-persistence.md)–[EV-043](EV-043-automerge-model-measurements.md)).
- **P03 (`2/2`):** `T06`, `A17` ([EV-084](EV-084-adapter-acceptance.md), [EV-146](EV-146-current-exchange-verdict.md)).
- **P04 (`1/1`):** `T07` ([EV-076](EV-076-offline-acceptance.md)).
- **P05 (`14/14`):** `T08`, `A01`, `A02`, `A07`, `A18`, `A21`, `A30`, `A33`, `A34`, `A41`, `A50`, `A54`, `A55`, `A56` ([EV-092](EV-092-local-ui-acceptance.md), [EV-232](EV-232-p09-02-acceptance.md)).
- **P06 (`35/36`):** `T09`, `A03`, `A04`, `A05`, `A06`, `A08`, `A12`, `A14`, `A15`, `A16`, `A19`, `A20`, `A22`, `A23`, `A24`, `A26`, `A31`, `A35`, `A38`, `A39`, `A40`, `A48`, `A49`, `A51`, `A52`, `A53`, `S01`–`S09` ([EV-144](EV-144-current-exchange-acceptance.md)–[EV-146](EV-146-current-exchange-verdict.md), [EV-190](EV-190-initial-local-access.md)).
- **P07 (`13/23`):** `A09`, `A13`, `A25`, `A29`, `A32`, `A42`, `A43`, `A46`, `A57`, `A58`, `A59`, `M05`, `M06` ([EV-164](EV-164-emergency-database-recovery.md), [EV-165](EV-165-backup-recovery-acceptance.md), [EV-166](EV-166-unsupported-schema.md), [EV-236](EV-236-p09-02-nightly-92.md)).
- **P08 (`6/6`):** `T11`, `A11`, `A27`, `A37`, `A60`, `A63` ([EV-191](EV-191-current-delivery-acceptance.md), [EV-192](EV-192-delivery-summary.md), [EV-232](EV-232-p09-02-acceptance.md)).
- **P09 (`1/4` до интеграции `P09.03`):** `A10` ([EV-232](EV-232-p09-02-acceptance.md), [EV-236](EV-236-p09-02-nightly-92.md)); после интеграции `P09.03` — `3/4` (`A10`, `A36`, `T12` `passed`, `A61` `partial`).

*(Итого: `5 + 1 + 2 + 2 + 1 + 14 + 35 + 13 + 6 + 1 = 80 passed` и `4 + 1 + 10 + 3 = 18 partial`, всего **98 критериев**.)*

### 3.2. Частичные критерии (`18 / 98 partial`) и их точный статус

| Группа | Критерии | Текущий статус | Статус после интеграции `P09.03` | Основание и граница |
| --- | --- | --- | --- | --- |
| P01 (4) | `T01`, `T02`, `T04`, `A62` | `partial` | `partial` | Этап P01 завершён решением разработчика с принятым неполным охватом прототипов (`LOG-187`, `GAP-006 accepted`, [EV-024](EV-024-prototype-review.md)); продуктовые аналоги приняты в P03–P09. |
| POST.01 (1) | `A47` | `partial` | `partial` | Явная отсрочка межверсионной пары протокола/формата обмена в **`POST.01`** по решению разработчика от 2026-11-21 (`LOG-781`, [EV-143](EV-143-sync-version-pair-selection.md), `GAP-050 open`). |
| POST.02 (10) | `T10`, `A28`, `A44`, `A45`, `M01`, `M02`, `M03`, `M04`, `M07`, `M08` | `partial` | `partial` | Явная отсрочка исторической совместимости выпущенных схем SQLite и форматов снимков в **`POST.02`** по [ADR-0047](../../architecture/decisions/0047-initial-schema-until-plan-complete.md) и [EV-165](EV-165-backup-recovery-acceptance.md); инфраструктура и синтетические миграции проверены на обеих платформах, единая стартовая схема `v1` принята. |
| P09 (2) | `A36`, `T12` | `partial` | **`passed`** | Вся функциональная и нагрузочная матрица Windows 11 (Chrome 158/159, Opera 141, HTTP, CLI), физического Galaxy A32 (Android 13 / WebView 158) и отдельно эмулятора Android 13 пройдена на подписанных Nightly `0.1.0.90`/`0.1.0.92`; `FIX.38` (`GAP-064`) закрыт, `DEC-009` закрыт решением разработчика. Переход в `passed` фиксируется вместе с `P09.03 → done` и `P09 → done` после интеграции PR отчёта в `nightly`. |
| P09 (1) | `A61` | `partial` | **`partial`** | Превышений потолков ОЗУ `4 ГБ` / `2 ГБ` не зафиксировано во всех сериях ([EV-231](EV-231-nightly-90.md): ПК `44 090/44 855` выборок, пик working set `2 811 445 248` Б = `2 681,20` МиБ; Galaxy A32 `2 461/2 502` выборок, пик резидентного PSS `1 235 132 416` Б = `1 177,91` МиБ / RSS `1 335 199 744` Б; эмулятор `1 726/1 748`, пик PSS `897 650 688` Б; [EV-232](EV-232-p09-02-acceptance.md): Chrome `1 200,30` МиБ, Opera `1 577,05` МиБ, Galaxy A32 `1 026,26` МиБ; [EV-236](EV-236-p09-02-nightly-92.md): Galaxy A32 ~97 мин `2 910/2 914` выборок при SAF-переносе `4,10`/`4,12` ГБ, пик резидентного PSS `1 005 435 904` Б = `958,86` МиБ / RSS `1 045,09` МиБ). Критерий **сохраняет `partial` для `v0.1.0`** по решению разработчика из-за честных границ методики: дискретный сбор `100` мс / `2` с (`absolute_peak_proven: false`), 20 с спокойные интервалы, базовый профиль без тегов/конфликтов/изображений и обмен `k1` (не `k5`). |

> **Честная граница отчёта:** наличие отчёта `P09.03` **не** объявляет прохождение всех `98/98` критериев (после интеграции `P09.03` итоговое распределение составит **`82 passed` / `16 partial`**), не заявляет межверсионную совместимость обмена (`POST.01`) и не заявляет историческую миграцию выпущенных схем (`POST.02`).

## 4. Сверка проблем и решений (118 записей реестра)

### 4.1. Решения (`DEC-001`–`DEC-010`)

- **`DEC-009` → `resolved`** (прямое решение разработчика от 2026-12-18):
  - Нагрузки масштабирования (`k1`, `k5`, `10×500`), точные метрики/единицы (`4 000 000 000` / `2 000 000 000` Б, Windows working set, Android resident PSS = `TOTAL PSS − TOTAL SWAP PSS`), длительность наблюдений и проверка на физическом Samsung Galaxy A32 определены и выполнены ([performance-measurements.md](../../development/performance-measurements.md), [EV-193](EV-193-performance.md), [EV-219](EV-219-android-resident-memory.md), [EV-231](EV-231-nightly-90.md), [EV-236](EV-236-p09-02-nightly-92.md)).
  - Фактические измеренные показатели подписанных Nightly `0.1.0.90`/`0.1.0.92` приняты как базовая линия выпуска `v0.1.0` без жёстких временных порогов задержек (пороги 600 с и запуска ранее сняты в `LOG-1219` и `LOG-1309`) и без отдельной проверки на более слабом ПК.
  - Жёсткие потолки ОЗУ `4 ГБ` / `2 ГБ` (`ADR-0019`) и единый клиентский таймаут `60` с (`ADR-0100`) сохраняются; `A61` остаётся `partial` с явным ограничением дискретного сбора (`absolute_peak_proven: false`).
- **`DEC-001`, `DEC-002`, `DEC-003`, `DEC-004`, `DEC-005`, `DEC-007` → `resolved`** в охвате `v0.1.0` по уже принятым и интегрированным ADR и EV:
  - `DEC-001`: `ADR-0001`, `ADR-0003`, `ADR-0026`, `ADR-0027`, `ADR-0039`, `EV-024`, `EV-084`, `EV-092`, `EV-232` (при сохранении `T01/T02/T04/A62` в `partial` и `GAP-006 accepted` от P01).
  - `DEC-002`: `ADR-0002`, `ADR-0028`, `ADR-0032`, `ADR-0041`–`0084`, `ADR-0101`, [automerge-model.md](../../architecture/automerge-model.md), `EV-043`, `EV-231`, `EV-236`.
  - `DEC-003`: `ADR-0007`–`0010`, `0014`, `0029`, `0030`, `0037`–`0041`, `0043`–`0046`, `0050`, `0051`, `0053`–`0060`, `0062`, `0084`, `0091`, `0092`, `0095`, `0096`, `0098`, `0100`, `EV-084`, `EV-146`, `EV-192`, `EV-232`.
  - `DEC-004`: `ADR-0013`, `ADR-0049`, `ADR-0052`, `EV-078`, `EV-087`, `EV-091`, `EV-138`, `EV-232`.
  - `DEC-005`: `ADR-0011`, `ADR-0012`, `ADR-0046`, `ADR-0048`, `ADR-0066`–`0074`, `EV-111`–`EV-118`, `EV-146`, `EV-232`.
  - `DEC-007`: `ADR-0004`–`0006`, `ADR-0042`, `EV-064`, `EV-080`, `EV-082`, `EV-092`, `EV-232`.
- **`DEC-008`, `DEC-010`:** уже `resolved` (`LOG-1178`, `LOG-297`).
- **`DEC-006` остаётся `open`:** все технические решения `v0.1.0` (формат `ZEDSPACE v1`, ежедневные копии/часы/повтор 5 мин, каталог без индекса, перенос/SAF-потоки, восстановление после переустановки и аварийное восстановление всей базы) определены и приняты в `ADR-0015`, `0016`, `0032`–`0036`, `0075`–`0084`, `0094`, `0097`, `0099`, `EV-147`–`166`, `EV-236`; открытой частью остаётся только отложенная в **`POST.02`** историческая миграция реально выпущенных схем и форматов снимков (`ADR-0047`).

### 4.2. Открытые баги и недочёты (без блокеров `P09`)

- **Открытый баг (1):** `BUG-021` (`not_reproduced`, `FIX.15` в `work-queue.md`) — одиночный исторический таймаут готовности Android acceptance fixture `25` с на PR #153; диагностика `FIX.14` принята, причина не воспроизводилась, не блокирует `P09`, расследование возобновится при повторе.
- **Принятый недочёт (1):** `GAP-006` (`accepted`, `LOG-187`) — ограничение кадрового наблюдателя прототипа P01.
- **Открытые/наблюдаемые `GAP` (23 после закрытия `GAP-064 → resolved`):**
  - `GAP-050` (`open`) — межверсионная пара обмена (`A47`), официально отложен в **`POST.01`** (`LOG-781`).
  - 22 исторических CI/harness-наблюдения с неустановленной первопричиной одиночных сбоев (`GAP-007`, `GAP-012`, `GAP-013`, `GAP-020`, `GAP-028`, `GAP-032`, `GAP-034`, `GAP-035`, `GAP-036`, `GAP-038`, `GAP-039`, `GAP-042`, `GAP-043`, `GAP-046`, `GAP-047`, `GAP-049`, `GAP-053`/`FIX.09`, `GAP-054`, `GAP-055`, `GAP-056`, `GAP-059`/`FIX.18`, `GAP-061`). Ни одно из них не является доказанным продуктовым дефектом и не блокирует `v0.1.0`; по правилам журнала они не закрываются задним числом успехом последующих прогонов.
- **Незавершённые строки [work-queue.md](../work-queue.md):** `P00.01`–`P00.04` (шаблонные локальные шаги подготовки конкретной машины, общий этап `P00` и `T13`–`T17` — `passed`), диагностические `FIX.09`/`FIX.15`/`FIX.18` (ожидают повтора исходных CI-сбоев), `P09.03` (`verified` в этой ветке), а также отложенные `POST.01` и `POST.02` (`planned`).

## 5. Сверка документации, лицензий, чистоты и пяти правил `AGENTS.md`

- **Структура `docs/`:** проверены `205` отслеживаемых Markdown-файлов (`README.md`, `AGENTS.md`, `28` руководств `docs/user/`, `33` руководства `docs/agent/`, `37` руководств `docs/development/`, `5` обзорных архитектурных документов + `101` ADR в `docs/architecture/decisions/`) и отчёты `EV-230`–`EV-238`.
- **Исправленные неточности документации в этом срезе:**
  - Исправлены 3 битые относительные ссылки на `ADR-0035` (`0035-schema-admission.md`) и `ADR-0036` (`0036-atomic-migration-startup.md`) в [ADR-0101](../../architecture/decisions/0101-fast-startup-admission-and-board-loading.md); после правки число битых ссылок по всем 205 файлам и `EV-230`–`EV-238` равно **`0`**.
  - В [performance-measurements.md](../../development/performance-measurements.md) зафиксировано решение `DEC-009` от 2026-12-18 со ссылкой на `EV-238`.
  - Отмечено без изменения корневого `AGENTS.md` (вне охвата `P09.03`): в тексте `AGENTS.md` упомянут путь `docs/glossary.md`, тогда как фактический глоссарий ведётся в [product-spec.md §2](../../architecture/product-spec.md#2-термины-и-модель-продукта). Пометки «пользовательского выпуска пока нет» в `README.md` и `docs/user/*-installation.md` сохраняют актуальность до фактической публикации Release `v0.1.0`.
- **Лицензирование и чистота кода:** `bun run scripts/package-notices.mjs` подтвердил `521` сторонний компонент; `bun run check:comments` прошёл на `595` исходных файлах (`0` комментариев); `git diff --check` чист; все 4 юридических текста идентичны по SHA-256 между репозиторием и всеми тремя комплектами Nightly `0.1.0.92`. Принятый разработчиком риск `CC BY-NC-SA 4.0` для собственного кода/документации сохраняется; пользовательские данные и сторонние лицензии не перелицензируются.
- **Проверка пяти правил `AGENTS.md`:**
  1. *Обратные состояния:* подтверждены во всех функциональных срезах P04–P09.02 (переименования, перемещения, выполнение, корзина/восстановление, парная история, перенос/возврат папки копий, выбор/возврат канала обновлений, подключение/отвязка и отзыв прав); согласованные исключения (удаление тега, ручная очистка истории и подтверждённая окончательная очистка установки) явно задокументированы.
  2. *Общий API человека и агента:* подтверждён паритет UI/HTTP/CLI/IPC и Rust-контракта `api/openapi.json` на Windows и Android (`EV-084`, `EV-190`, `EV-232`, `EV-236`).
  3. *Актуальная документация `docs/`:* `docs/user`, `docs/agent`, `docs/development`, `docs/architecture` и `docs/architecture/decisions` (101 ADR) сверены, битые ссылки ADR-0101 устранены.
  4. *Паритет ПК и Android:* все прикладные операции, автономность `A10`, большие переносы File/SAF, SAF-автокопирование `4,10`/`4,12` ГБ, изоляция каналов и офлайн-уведомления подтверждены на Windows 11 (Chrome 158/159, Opera 141) и физическом Samsung Galaxy A32 (Android 13 `arm64-v8a`), а также отдельно на эмуляторе Android 13 `x86_64`.
  5. *Единый источник истины:* авторитетное состояние данных, прав, настроек и контрактов остаётся в Rust/SQLite и производных OpenAPI/channel-манифестах; UI-состояние, IndexedDB-намерения, поисковый индекс и `summary_cache` остаются строго производными.
