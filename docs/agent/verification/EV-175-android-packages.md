# EV-175 — P08.03: подписанные APK nightly/stable

Итог LOG-996: P08.03 `done`, [PR #148](https://github.com/Zeyafix/zedone/pull/148)
headcd341ed принят в nightlyc3c3105 после полного CI36 SUCCESS/1 expected
skip/required4 SUCCESS и пустого feedback. Tree merge равен checked head,
ветка удалена local/remote/tracking; исходные cancelled runs сохранены.
T11 partial, следующий P08.04 planned/не начат; ниже локальные и CI checkpoints.

Дата: 2026-11-30. База `3c2d1c0eaf985a3b354f5a0bbbc63059e9c2b293`,
ветка `feat/p08-03-android-packages`, исходное дерево чистое.
Решение — [ADR-0089](../../architecture/decisions/0089-android-channel-packages.md).
Продуктовые критерии и схемы не изменены; T11 остаётся `partial`.

## Рабочая карточка

- Шаг P08.03; цель — устанавливаемые подписанные APK двух независимых
  каналов с воспроизводимой сборкой и ручным обновлением без потери данных.
- Требования: T11, идентичности/версии/изоляция каналов из очереди и DEC-008;
  прежние гарантии SQLite/P07 и единый прикладной API сохраняются.
- Зависимости: P08.00/EV-170, P01.04/EV-016, P07.08/EV-052–054 доступны
  в базе; Windows P08.02/EV-174 и итоговые records PR147 также в ней.
- Scope: Android channel metadata, Gradle/manifest, Tauri package config,
  внешний signing profile, zipalign/apksigner/проверка APK, Vite title,
  тесты и документация. Rust core/storage/API, зависимости и CI workflows
  не меняются. Новый unit suite включён в прежний host `check-ui`.
- Отказ/обратное действие: отказ неверной конфигурации до компиляции;
  Android отказывает downgrade и чужому сертификату; новое приложение
  удаляется штатно. Обновление сохраняет sandbox, обычное удаление Android
  удаляет внутренние данные/ключи — это явно описано, нужны экспорт/копия.
- Локальные доказательства: ignored `docs/reports/p08-03/`; все шесть APK
  проверены по receipts и SHA-256, девять изменённых source/test файлов
  имеют отдельные fingerprints. Ключи/пароли/профили/данные/PNG/сырые логи
  не включаются в Git. Пакеты не опубликованы.

## Сборка и подпись

Закреплённые Bun 1.4.4, Rust 1.99.1, Tauri CLI 2.12.4, JDK 25.0.3,
NDK 30.0.16248370 и Build Tools 37.0.0. Применён frozen lockfile;
Cargo locked/offline, прежние Gradle wrapper/зависимости и SDK.

`bun scripts/build-android-package.mjs --channel <nightly|stable>
--version <major.minor.patch.build> --target <x86_64|aarch64>
--signing <profile.json> --output <new-directory>` строит release,
проверяет SHA-256 сертификата до компиляции, выравнивает и подписывает APK,
затем проверяет v2/v3, alignment 16 KiB, ID/версию/ABI/launcher/имя,
FileProvider и отсутствие debug/testOnly/Android backup. Пароли store и private key проверяются до компиляции; `keytool -certreq`
проверяет чтение закрытого ключа без изменения keystore. Пароли не передаются
компиляторам и не входят в argv/receipt. Обычная debug-сборка сохраняется.

Использованы отдельные локальные тестовые RSA-3072 ключи каналов и третий
тестовый ключ для отрицательной проверки. Это не выпускные сертификаты.

| Канал/версия | ABI | SHA-256 APK |
| --- | --- | --- |
| nightly 0.1.0.1 | x86_64 | `b270c390eac35b7500a6b7fbd3289f1d7a0ee854c8d2569d0c333e2325e3e530` |
| nightly 0.1.0.2 | x86_64 | `add97cccb966404d4a08ff2a02795e1f255648097d94d74ef5878b137bd32f49` |
| stable 0.1.0.1 | x86_64 | `486979c8c0a320d291cb211756b7cf895b42a2c2dd44033bf9de849a4672c25c` |
| stable 0.1.0.2 | x86_64 | `02643f12abb8d75145325d46f506a0173e9a08e6711caaba369a98d47d897da2` |
| nightly 0.1.0.2 | arm64-v8a | `47d14d58492f1d5f147c89a3aa9d703e0f4572d3e3c19dac503921cd3d9f3c29` |
| stable 0.1.0.1 | arm64-v8a | `c63a86dc25926c8e5f733fb8d051db6b106330a56a3319e19790e7232c91b56f` |

Сертификат nightly: `0a159d090cc5869f0163d807f3bdf261acb668ac36e04619b9814e7d440217bd`.
Сертификат stable: `2164f0f9d3ca6c587f484fb508f499c26e37cb6923bd9e6511b5e9460bd0661c`.

Три независимых запуска сборки nightly 0.1.0.1 (`nightly-1b`/`nightly-1c`/
`nightly-final`)
дали побайтово одинаковые подписанные APK с указанным SHA-256. У первого
не прошёл только разбор нового вывода apksigner, а не сама подпись;
оба повтора целого исправленного builder завершились exit0 со всеми receipts.
Последний повтор включает раннюю проверку private-key password и финальный
manifest guard; итоговый APK снова побайтово равен прежнему.
Это локальная повторяемость закреплённой среды, не межмашинное доказательство.

## Device-приёмка

Встроенный T3 Code Device, AOSP Android 13/API33 x86_64. Открытие/выключение
через Device tools; все запуски, касания, ввод, прокрутка и PNG через точную
команду agent-device из device_open; экран также просмотрен device_screenshot.
CLI использовались для установки, metadata, SHA-256 и подготовки фикстур.

Новые release APK не содержат test-feature и не являются debuggable.
Пока нет начальной настройки доступа, собственные пустые sandbox получили
синтетические SQLite/local-session из прежнего `shell-fixture --prepare`.
Это подготовка эмуляторной фикстуры через root, не пользовательский путь
выдачи доступа, миграция или прикладной API. Последующие пространство,
колонка и карточка созданы обычным UI/общим Rust API, а не SQL.

| Сценарий | Фактический результат |
| --- | --- |
| Первый запуск обоих release APK | passed; правильные имена, «Доступ не настроен», диагностическое приложение не затронуто |
| Параллельные установки | passed; разные application ID/UID, пространства и WebView-настройки; stable пуст при заполненном nightly |
| Прикладные данные | passed; nightly-пространство, колонка, Unicode/emoji заголовок и Markdown-описание карточки созданы через Device |
| Ручное обновление nightly 0.1.0.1→0.1.0.2 | passed; APK открыт из Files, штатные предупреждение/UPDATE/App installed/OPEN видимы; работающий APK заменён без uninstall |
| Сохранение после обновления | passed; прежние пространство/колонка/карточка/описание, local access и выбранная тёмная тема доступны после запуска |
| Копия/ключи | passed; настоящие daily snapshot/commit, local-session, namespace и encrypted identity bytes сохранены; TLS listener повторно стартовал с прежним Keystore без замены identity |
| Обновление stable 0.1.0.1→0.1.0.2 | passed; Package Manager install -r при работающем APK, прежнее stable-пространство и доступ сохранены |
| Downgrade nightly | passed; `INSTALL_FAILED_VERSION_DOWNGRADE`, installed version100002 сохраняется |
| Чужой сертификат nightly | passed; `INSTALL_FAILED_UPDATE_INCOMPATIBLE`; все product/no_backup files до/после обоих отказов побайтово равны |
| Неподдерживаемая SQLite schema99 | passed; release UI показал рекомендацию подходящей версии/служебный режим, без обычного доступа/обмена; SHA-256 базы неизменен |
| Возврат после schema refusal | passed; после возврата собственной поддерживаемой фикстуры обычный UI и прежний ключ снова доступны |
| Удаление/повторная установка nightly | passed; Android удалил sandbox, повторная установка чистая/не настроена; все product bytes остановленного stable до/после равны |
| Cleanup | passed; свои APK удалены, данные заранее архивированы; временные remote fixtures/APK/tar очищены; прежние app.zedone.local/prototype/test остались |

При обновлении работающего nightly SHA-256 SQLite main/credential/namespace,
копии и encrypted identity сохранились. WAL/SHM изменились при фоновой
остановке приложения; полная побайтовая неизменность live SQLite-комплекта
не заявляется. Сохранность прикладного содержимого проверена в UI.
Полные frozen product/no_backup hashes проверены отдельно на отказах.
Долговечная очередь незавершённых команд и восстановление настоящей копии
в этом шаге отдельно не воспроизводились; прежние доказательства сохраняются.

Проверены исходные SHA-256 базы/local-session диагностического приложения:
после матрицы они прежние. Пользовательские/демонстрационные установки не
удалялись. Device штатно выключен после cleanup, VM Windows не запускалась.

## Проверки и ограничения

- `bun test ./tests/android-package.test.mjs`: 5 passed / 52 assertions —
  изоляция ID, границы/порядок версии, ранние отказы профилям без вывода пароля
  и отрицательные проверки debug/testOnly/cloud-backup flags. Финальный
  guard отдельно применён ко всем шести настоящим manifest.txt — passed.
- Настоящие wrong-password/wrong-key-password/wrong-fingerprint preflight controls: exit1,
  выходной каталог не создан, пароль не попал в stdout/stderr.
- Вместе с `source-comments.test.mjs`: 35 passed / 118 assertions.
- Host и Android CI routing/cache/toolchain/suite guards passed локально;
  прежние suites/budgets/strict gates сохранены, настоящего нового CI нет.
- Обычная `build-ui-android.mjs x86_64`: debug APK и androidTest APK собраны,
  manifest/launch categories verified. Существующий диагностический APK
  не заменялся; нативные тесты на нём заново не выдаются за новую приёмку.
- `check-ui.mjs --main` с закреплённым Node 24.22.1 passed: TypeScript,
  Vite, fmt, clippy all-targets с `-D warnings`, 20 Rust shell tests,
  сборка binaries/examples/CLI, desktop lifecycle, полный main desktop/touch
  UI и maintenance/unsupported-schema desktop/touch. Ожидаемые сетевые,
  stale/access/invalid отказы внутри сценариев сохранены в исходном логе.
- Общая comment policy passed: 523 source files. В финальном отчёте также
  подтверждены неизменность 98 определений/состояний критериев и 80 состояний
  проблем, относительные ссылки документации и полный diff.

Сохранены исходные failures: nullable versionCode в Kotlin DSL и старый
формат имени подписанта в разборе вывода apksigner. Также сохранены
исправленные CLI quoting/ref-frame ошибки драйвера и первая неверно
закавыченная hash-команда (прочитала имена файлов, данных не меняла).
Ожидаемые Android отказы не скрыты. Обычные предупреждения Gradle/JDK и
размера Vite bundle не подавлялись.

Физический телефон не использовался: ARM64 подтверждён сборкой/подписью/
metadata, runtime/UI — эмулятором. Измерения Galaxy A32 относятся к P09.01.
Постоянные выпускные ключи, CI secrets/артефакты P08.06, P08.04/.05,
полная T11/P08/P09-приёмка и публикация не приняты этим результатом.
Общие лицензионные уведомления и начальная настройка доступа не завершены.

Локальная реализация P08.03 — `verified`, active_work очищен, LOG-991.
Ревью/CI/интеграция ещё не приняты, последний интегрированный done — P08.02.

Пять правил: обратные действия/отказы проверены с явной семантикой Android
uninstall; прикладной API человека/агента прежний; user/agent/development/ADR
документы обновлены; упаковка обеих платформ реализована отдельными OS
механизмами, полная поставляемая приёмка остаётся P08.06; channel JSON и
прежние Rust/SQLite/контракты остаются авторитетными источниками.

Следующий шаг: ревью/фиксация результата P08.03 и применимые CI/интеграция.
Commit/push/PR/merge/release в этом поручении не выполнялись.

## Подготовка PR / LOG-992

Разработчик разрешил PR в nightly и merge/delete ветки после успешного CI.
Проверенный production/test source по девяти fingerprints прежний; в scope
включены все связанные records. Публичная Before/After пара — статические
Android App info1080x2340 в одинаковой светлой теме/кадрировании: baseline
APK из точной3c2d1c0 и checked final nightly0.1.0.2. Kotlin cached-generated
TauriActivity baseline потребовал материализации из тех же pinned SDK sources;
первый failure и успешный recovery сохранены отдельно. Media вне Git, GitHub
user attachments. Исходные development APK/database/session восстановлены
и проверены, свой nightly удалён, Device штатно Off. Новый CI/merge ещё
не приняты; будущая публикация не меняет частичный T11 или ограничения выше.

## PR148 / LOG-993: CI ожидается

Опубликован [PR #148](https://github.com/Zeyafix/zedone/pull/148), head
`cd341edc8b2bbbd4d1dd12e022f9545f1fc069e7`,17 файлов/665 additions/14 deletions.
Staged source совпал с tested bytes с учётом штатной Git CRLF→LF нормализации.
Повторные unit35/118/comments523, реестры98/80, ссылки/privacy/noreply passed.
Readback title/body/credit/base/head точный, behind0/ready/mergeable, полный
feedback пуст. Две реальные GitHub user attachments доступны HTTP200/png
и совпадают SHA-256 с оригиналами после привязки к PR.
Первый CI snapshot5 SUCCESS/29 pending/0 failed; окончательная приёмка CI
и merge ещё впереди. P08.03 verified/T11 partial, P08.04 не начат.

## LOG-994: проверка required-события и исправление кодировки body

Required2 wake наcd341ed не означает полного CI: live readback показал
27 passed/8 pending/0 failed, ready/mergeable/behind0, полный feedback пуст.
При readback исправлена mojibake пунктуации в описании (Python Windows
прочитал UTF-8 без явного encoding); новый ASCII body сверён точно.
Изображения/код/head прежние. Edited CI ещё не принят, исходные snapshots
сохранены; merge/delete ждут окончательного полного успеха.

## LOG-995: исходные cancelled workflows и новые матрицы

Оба объявленных отказа required gates относятся к прежним
Android46374068894/host46374068792: ci_logs показал RESULT=cancelled при
ROUTING=success/REQUIRED=true, exit1. Полные original metadata/jobs/ZIP logs
с SHA-256 сохранены. Native Android:16 success/3 cancelled/1 gate failure;
host:12 success/1 cancelled/1 Linux gate failure; non-gate failures0.
Original Windows environment46374068999 success:2 success/1 expected skip.
Это последствия concurrency cancellation после body edit; продуктовый
код не менялся. Новые46375997410/46375997587/46375997463 уже выполняются
наcd341ed, дополнительного rerun нет, окончательная приёмка/merge ожидаются.

## LOG-996: CI и интеграция приняты

Head `cd341edc8b2bbbd4d1dd12e022f9545f1fc069e7`,37 завершённых checks:
36 SUCCESS/1 expected legacy skip, required4 SUCCESS, полный feedback пуст.
Final runs46375997410/46375997587/46375997463 attempt1 success, полные
metadata/jobs/log ZIP с SHA-256 сохранены рядом с первоначальными cancelled
runs. Три product gates REQUIRED=true/RESULT=success, environment gate
REQUIRED=false/RESULT=skipped даёт штатный SUCCESS, без bypass.

Merge `c3c3105192a4fc43719845da1a7711aeed9f7cf5`, parents3c2d1c0/cd341ed,
tree `25de3ea804917ee0f2805c1d8559445ed7351f58` совпадает с checked head.
Local nightly/origin равны, main прежний; dirty checkpoint bytes сохранены.
Feature удалена local/remote/tracking, остальные worktrees не менялись.
P08.03 done, T11 partial; P08.04 planned/не начат. Все98 definitions/states
и80 problem states прежние. Итоговые records локальные без нового commit/push;
post-merge CI/публикация выпуска не заявляются успешными этим checkpoint.
