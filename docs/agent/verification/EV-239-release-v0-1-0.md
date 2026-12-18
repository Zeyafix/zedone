# EV-239 — Выпуск v0.1.0 (Stable 0.1.0.0): продвижение main, упаковка, smoke-test и GitHub Release

```yaml
step: release-v0.1.0
date: 2026-12-18
branch: docs/release-v0-1-0-record
release_tag: v0.1.0
release_commit: 268bd2978154e5015ed8508464e63ec6fd098369
release_tree: 0b4599b24c856ed39bd6975ccc91b9ad7376f037
nightly_return_commit: cb571d4ce167c7b5bdbc80a629a54e4753c3cd75
package_run_id: 50290001851
github_release_id: 487881224
github_release_url: "https://github.com/Zeyafix/zedone/releases/tag/v0.1.0"
goal: "Выполнить выпуск первого стабильного релиза ZeDone v0.1.0 (пакеты 0.1.0.0, канал stable): обновить пользовательские инструкции установки, продвинуть nightly в main под 5 обязательными gate (с узкой политикой Actions для release-source), выполнить обратное слияние main в nightly, создать неизменяемый тег v0.1.0, собрать и проверить 3 подписанных комплекта Stable 0.1.0.0, провести живой smoke-test на Windows и Android (Device) и опубликовать GitHub Release v0.1.0."
requirements: [T11, T12, A36, A60]
dependencies_evidence:
  - "P09.03 / P09 done: EV-238, PR #195 (nightly 3acfc18c), PR #196 (nightly 3f1548a9)"
  - "P09.02: EV-236 (Nightly 0.1.0.92 на 2b552b7d — все 12 производственных/упаковочных/CI поддеревьев побайтово равны 268bd297)"
  - "P08: EV-170 (P08.00), EV-176 (ADR-0090), EV-179 / EV-192 (P08.06 / ADR-0093)"
scope:
  - "Обновление пользовательских инструкций (PR #197) перед продвижением main"
  - "Узкая политика GitHub Actions id=35695 только для .github/workflows/release-source.yml (обход дефолтного запрета pull_request_target в публичных репозиториях с 2026-12-02)"
  - "Продвижение nightly -> main (PR #198, merge 268bd297), обратное слияние main -> nightly (PR #199, merge cb571d4c) и неизменяемый тег v0.1.0"
  - "Ручной Package artifacts №50290001851 (stable 0.1.0.0) и полная проверка 3 комплектов (ZIP digests, delivery-artifact --verify, manifest provenance, 4/4 юридических файла, apksigner v2/v3 постоянный сертификат stable 761738ff..., aapt2 badging)"
  - "Живой smoke-test подписанных Stable 0.1.0.0 на Windows 11 (Chrome + HTTP RO/RW + перезапуск + удаление с сохранением SQLite) и Android 13 x86_64 через Device (agent-device + device_screenshot + переустановка поверх + удаление)"
  - "Публикация GitHub Release v0.1.0 (--verify-tag --latest, 7 артефактов) и сверка публичного Releases API"
checks:
  - "PR #197 (docs CI 50278803661/50278803549/50278803559), PR #198 (5/5 gates, включая Release source 50287544315), post-merge main CI (50287841838/50287841697/50287841694), PR #199 (4/4 gates), post-merge nightly CI (50289988903/50289988981/50289989052)"
  - "Package artifacts №50290001851 (4/4 jobs SUCCESS), delivery-artifact.mjs --verify (3 комплекта), apksigner build-tools 37.0.0, aapt2"
  - "docs/reports/release-v0.1.0/smoke-v0.1.0/win-smoke-v0.1.0.mjs (Windows Stable 0.1.0.0 + Chrome)"
  - "Эмулятор zedone_api33_aosp_x86_64 через T3 Code Device (agent-device + device_screenshot)"
  - "Публичный https://api.github.com/repos/Zeyafix/zedone/releases?per_page=100 и дайджесты всех 7 файлов"
reverse_and_failure: "Подтверждены: отказ установщика Windows без /DIR (exit 1); отказ RO-записи по HTTP (access_denied); корзина и восстановление карточки; отзыв обоих агентских ключей (access_denied); обычное удаление Windows с побайтовым сохранением SQLite; обратимая политика Actions id=35695 со снимком before/after; переустановка Android APK поверх с сохранением данных, чистое удаление и выключение эмулятора через Device."
result: "done — стабильный выпуск ZeDone v0.1.0 (0.1.0.0) собран, проверен и опубликован в GitHub Releases; все 7 загруженных файлов подтверждены по SHA-256 через публичный Releases API."
evidence:
  - "Локальные пакеты, снимки политики Actions, отчёты smoke-test, скриншоты и снимок опубликованного релиза в игнорируемом каталоге docs/reports/release-v0.1.0/"
next: "Выпуск v0.1.0 опубликован. Следующие задачи после основного плана — POST.01 (i18n) и POST.02 (визуальная полировка) по отдельным поручениям разработчика."
```

## 1. Документация, политика Actions, ветки и тег

1. **Интеграция `P09` acceptance record:** [PR №196](https://github.com/Zeyafix/zedone/pull/196) (`bf4c288f`) влит в `nightly` коммитом `3f1548a9` (post-merge CI `50257355495`, `50257355402`, `50257355449` — `SUCCESS`).
2. **Пользовательские инструкции установки для `v0.1.0`:** обновлены `README.md`, `docs/user/windows-installation.md`, `docs/user/android-installation.md` и `docs/user/quick-start-windows.md` — [PR №197](https://github.com/Zeyafix/zedone/pull/197) (`68bc0752`) прошёл 4/4 обязательных gate (`50278803661`, `50278803549`, `50278803559`) и влит в `nightly` коммитом `21794c67` (дерево `0b4599b2`). Все 12 производственных, упаковочных, CI и lockfile поддеревьев побайтово совпадают с `2b552b7d` (`Nightly 0.1.0.92`).
3. **Узкая политика GitHub Actions (`id: 35695`):** с 2 декабря 2026 года GitHub по умолчанию блокирует `pull_request_target` в публичных репозиториях (`startup_failure` на запуске `50279177532`). По явному разрешению разработчика создана узкая политика `Allow pull_request_target for release-source gate` (`enforcement: active`), разрешающая `pull_request_target` **только** для `.github/workflows/release-source.yml` (снимки до/после сохранены в `docs/reports/release-v0.1.0/actions-policies-{before,after}.json`).
4. **Продвижение `nightly → main`:** [PR №198](https://github.com/Zeyafix/zedone/pull/198) прошёл все 5 обязательных ворот, включая живой `Release source` (`50287544315`: `PR #198: accepted nightly source`), и влит обычным merge-коммитом **`268bd2978154e5015ed8508464e63ec6fd098369`** (дерево `0b4599b24c856ed39bd6975ccc91b9ad7376f037`). Все 3 пост-мерж workflow на `main` (`50287841838`, `50287841697`, `50287841694`) завершились `SUCCESS`.
5. **Обратное слияние `main → nightly`:** [PR №199](https://github.com/Zeyafix/zedone/pull/199) (нулевой diff файлов) прошёл 4/4 обязательных gate и влит в `nightly` коммитом **`cb571d4ce167c7b5bdbc80a629a54e4753c3cd75`** (`main` является предком `nightly`, деревья равны; пост-мерж CI `50289988903`, `50289988981`, `50289989052` — `SUCCESS`).
6. **Неизменяемый тег:** создан и отправлен аннотированный тег `v0.1.0` (`28be6011bd6a7d6c26a347206e706d2795e90b96`) на коммит `268bd2978154e5015ed8508464e63ec6fd098369`.

## 2. Сборка и проверка 3 комплектов Stable 0.1.0.0

Ручной запуск [Package artifacts №50290001851](https://github.com/Zeyafix/zedone/actions/runs/50290001851) (`ref: v0.1.0`, `channel: stable`, `version: 0.1.0.0`, `source_sha: 268bd297...`) завершился `SUCCESS` с первой попытки по всем 4 задачам (`source`, `windows`, `android (aarch64)`, `android (x86_64)`). Все 3 архива проверены локально (`delivery-artifact.mjs --verify`, точные 7 файлов, 4/4 юридических текста, provenance `manifest.json`, `apksigner` v2+v3 и `aapt2`):

| Комплект | Artifact ID | ZIP SHA-256 | Payload (размер) | Payload SHA-256 | `manifest.json` SHA-256 |
| --- | --- | --- | --- | --- | --- |
| `windows-x64` | `17223862424` | `a7e10a2fc487b63a39e5bbe6cbf9b2b7273ff560ad0c481b2f9da47d818649a1` | `ZeDone-stable-0.1.0.0-windows-x64.exe` (`8 888 832` Б) | `b2939e648e9b4996aab60d55490149d59b5375abe744f855bba95f8364fe9122` | `7ddd239b142c266d7eebfa7d79f9d4673e3b4c687bd261c355d3854d152635b6` |
| `android-aarch64` | `17224726388` | `d9fd771a3c3bd9b599c7dd6702cadee0c77dede35897b67de71bc56a76f198fd` | `ZeDone-stable-0.1.0.0-android-aarch64.apk` (`45 048 170` Б) | `5640ece6dc3bc9757412f3d01ed4d0667e6e8170e0e00a3a55ee098a2d04cd4a` | `92ec17e687aa5bdcfcb325874c76df9e9e49c69cf6574b163a79231fa96c157c` |
| `android-x86_64` | `17224288237` | `7097ea2611ec4e873d7a33f0e0b8fa03503f13a2a2eb90537db829d23a83d8bf` | `ZeDone-stable-0.1.0.0-android-x86_64.apk` (`45 637 985` Б) | `f020bad7858a680aaf7408c28b08aa254fe59c03500941b06cd697bc30bc74b1` | `cbdfd05e39a80fa36becdbd8c2d8d4b286e8c599633fed63a7ddf25c17e8af16` |

- **Android подпись и метаданные (оба APK):** `apksigner` (`build-tools 37.0.0`) — `Verifies`, v2=`true`, v3=`true`, `CN=ZeDone stable Android signing`, SHA-256 сертификата `761738ff32faa5a72527227f0b3c858d6093695204f425ef37fc73805633bd71` (отдельный от Nightly `1e490f45...`); `aapt2` — `package: name='app.zedone.stable' versionCode='100000' versionName='0.1.0.0'`, `application-label:'ZeDone'`.

## 3. Живой smoke-test подписанных сборок Stable 0.1.0.0

- **Windows 11 (`win-smoke-v0.1.0.mjs`, изолированная установка):**
  - Отказ установщика без `/DIR` (`exit 1`); установка с `/DIR` установила `zedone-desktop.exe` (`SHA-256: 21816e5d62ba68831b5151cd6012029ce9bec2a86bb2578c12660df1b88496f5`), `--installation-info`: `channel: stable`, `version: 0.1.0.0`, `app_id: ZeDone.Stable`, `http_port: 47635`.
  - Все 4 юридических файла совпали побайтово между комплектом, диском и офлайн-ответами HTTP `/legal/*`.
  - В реальном Chrome: первичная настройка администратора (`Доступ подтверждён`), экран настроек (`0.1.0.0`, канал по умолчанию `stable`, офлайн-просмотр `CC BY-NC-SA 4.0`), UI-создание пространства, колонки и карточки.
  - По общему HTTP API: `updates.execute` (`installation_channel: stable`, `installed_version: 0.1.0.0`, `channel: stable`, `automatic: true`), выдача RO/RW ключей, отказ RO-записи (`access_denied`), правка RW, корзина и восстановление карточки, отзыв обоих ключей (`access_denied`).
  - Холодный перезапуск (`session.status: configured`, сохранность карточки) и обычное удаление (`Uninstall.cmd`) с удалением `zedone-desktop.exe`, сохранением `Uninstall.cmd` и побайтовым сохранением `Data/zedone.sqlite` (`2473b41f...`).
- **Android 13 (`zedone_api33_aosp_x86_64`, T3 Code Device `agent-device` + `device_screenshot`):**
  - Чистая установка `ZeDone-stable-0.1.0.0-android-x86_64.apk`, совпадение SHA-256 на устройстве (`f020bad7...`), `versionCode=100000`, `versionName=0.1.0.0`.
  - Первый запуск (`Доступ не настроен`), первичная настройка администратора (`Доступ подтверждён`), создание пространства `Smoke Stable v0.1.0`, колонки `Check` и карточки `Release v0.1.0`.
  - Холодный перезапуск (`--relaunch`) с сохранением пространства, экран настроек (`Установлено: 0.1.0.0 · stable`, `Стабильные версии`, автоматика включена, живая проверка GitHub Releases `Новых версий в выбранном канале нет`), офлайн-текст `Лицензия ZeDone` (`CC BY-NC-SA 4.0`).
  - Переустановка поверх (`adb install -r`) с сохранением данных, чистое удаление `app.zedone.stable` и выключение эмулятора через `device_close`.
  - **Граница охвата:** для `android-aarch64` выполнена проверка пакета/манифеста/подписи/badging (без установки на физическое устройство в этом прогоне; полная ARM64-приёмка выполнена на `Nightly 0.1.0.90`/`0.1.0.92` с побайтово идентичными производственными поддеревьями).

## 4. Публикация GitHub Release v0.1.0

Опубликован [ZeDone v0.1.0](https://github.com/Zeyafix/zedone/releases/tag/v0.1.0) (`release_id: 487881224`, `published_at: 2026-12-18T12:45:08Z`, `--verify-tag --latest`, `draft: false`, `prerelease: false`). Через неавторизованный публичный endpoint `https://api.github.com/repos/Zeyafix/zedone/releases?per_page=100` (используемый проверкой обновлений по ADR-0090) подтверждены все 7 загруженных артефактов (`digest_matched: true` для каждого, `SHA256SUMS.txt` `e96a37a47aab332c30448ebfa93e8f5b0ac180de87b1cffb7abd3fa5bbd9efee` скачан и сверен побайтово):
- `ZeDone-stable-0.1.0.0-268bd2978154e5015ed8508464e63ec6fd098369-windows-x64.zip` (`id: 901068933`)
- `ZeDone-stable-0.1.0.0-268bd2978154e5015ed8508464e63ec6fd098369-android-aarch64.zip` (`id: 901068926`)
- `ZeDone-stable-0.1.0.0-268bd2978154e5015ed8508464e63ec6fd098369-android-x86_64.zip` (`id: 901068925`)
- `ZeDone-stable-0.1.0.0-windows-x64.exe` (`id: 901068929`)
- `ZeDone-stable-0.1.0.0-android-aarch64.apk` (`id: 901068927`)
- `ZeDone-stable-0.1.0.0-android-x86_64.apk` (`id: 901069244`)
- `SHA256SUMS.txt` (`id: 901069324`)
