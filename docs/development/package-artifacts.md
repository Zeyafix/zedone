# Комплекты EXE/APK

P08.06, [ADR-0093](../architecture/decisions/0093-delivery-artifacts-and-notices.md).
Наличие workflow не подтверждает реальный CI, постоянные ключи, P09 или выпуск;
фактические результаты — EV-179.

## CI

В Actions выберите `Package artifacts` → `Run workflow`.

| Вход | Nightly | Stable |
| --- | --- | --- |
| Workflow ref | `nightly` | Неизменяемый тег `vX.Y.Z` |
| channel | `nightly` | `stable` |
| version | Например `0.1.0.9` | `X.Y.Z.0` |
| source_sha | Полный текущий SHA nightly | Полный SHA коммита тега в истории main |

Три platform workflows на этом SHA должны полностью завершиться успешно:
четыре итоговых gates, не только отдельные тесты. Pending/failure/cancel,
неверный SHA/ref/тег отклоняются. Если nightly ушёл вперёд, выбрать и проверить
новый текущий SHA. Создание/продвижение/публикация тега и P09 выполняются
отдельно; этот workflow их не выполняет и не разрешает публикацию.

Android Gradle wrapper `ui/src-tauri/gen/android/gradlew` хранится в Git
с режимом `100755` и окончаниями LF. Закреплённый Tauri CLI добавляет права
исполнения на Unix и нормализует CRLF; неверные метаданные исходника могут
сделать checkout изменённым прямо во время успешной сборки APK. В таком
случае исправлять исходник и повторять CI/интеграцию, сохраняя отказ
публикации из изменённого checkout; не фильтровать `source_status`.

Однократно подготовить отдельные постоянные ключи каналов с защищённым
хранением и проверенной резервной копией. Имена repository secrets/variables:

| Вид | Nightly | Stable |
| --- | --- | --- |
| Secret: base64 JKS bytes | `ZEDONE_NIGHTLY_ANDROID_KEYSTORE` | `ZEDONE_STABLE_ANDROID_KEYSTORE` |
| Secret: пароль хранилища | `ZEDONE_NIGHTLY_ANDROID_STORE_PASSWORD` | `ZEDONE_STABLE_ANDROID_STORE_PASSWORD` |
| Secret: пароль ключа | `ZEDONE_NIGHTLY_ANDROID_KEY_PASSWORD` | `ZEDONE_STABLE_ANDROID_KEY_PASSWORD` |
| Variable: alias | `ZEDONE_NIGHTLY_ANDROID_ALIAS` | `ZEDONE_STABLE_ANDROID_ALIAS` |
| Variable: SHA-256 DER сертификата | `ZEDONE_NIGHTLY_ANDROID_CERTIFICATE` | `ZEDONE_STABLE_ANDROID_CERTIFICATE` |

Не публиковать ключи/пароли в исходниках, логах или EV. Отпечаток — 64 hex
символа. Пустые/неверные значения останавливают job, без генерации ключа или
подстановки другого канала. Для локальной приёмки использовать отдельные
тестовые ключи по [инструкции APK](android-packages.md).

Резервирование ключей подписи относится к разработке и выпуску APK. Это
другие файлы, чем резервные копии пользовательских пространств: они не входят
в установку ZeDone, продуктовую базу или каталог автоматических копий.
Перед созданием ключа проверить, не существует ли уже постоянный ключ
соответствующего канала; тестовые `LOCAL ACCEPTANCE` не переименовывать
в постоянные. Для опубликованного APK сверить сертификат установленного
пакета с выбранным ключом, прежде чем настраивать очередную сборку.

Основное защищённое хранилище и независимое место резервирования выбираются
явно. В копии должны быть keystore, alias, отпечаток сертификата и способ
восстановить оба пароля. Копия рядом с исходником на том же накопителе,
GitHub Actions secrets без возможности выгрузки и пароль, доступный только
на исходной машине, не подтверждают восстановление после потери машины.
Не сохранять пароли открытым текстом в Git или общем отчёте.

Проверить резервную копию отдельно: прочитать восстановленный keystore,
экспортировать DER-сертификат и сравнить SHA-256, затем выполнить
`keytool -certreq` с восстановленными паролями для проверки закрытого ключа.
Записать результат без секретных значений. После настройки repository
secrets/variables проверить названия и реальный подписанный APK через
Package artifacts. При отсутствии хранилища или проверенной копии отмечать
эту часть P08.06 незавершённой; подпись тестовым ключом её не заменяет.

Для переносимой USB-копии можно использовать парольный OpenPGP-архив GnuPG
с AES-256 и шифровать весь комплект: оба keystore, их относительные профили,
alias, DER-сертификаты и оба пароля каждого канала. Пароль архива хранить
отдельно в менеджере паролей; не помещать его на тот же USB. DPAPI-файлы
исходной Windows не заменяют переносимые пароли внутри шифрованного архива.
На USB оставлять только шифрованный архив, его SHA-256 и инструкцию
восстановления без секретов и путей исходной машины.

Проверку выполнять из архива, прочитанного обратно с USB, в новом закрытом
временном каталоге: расшифровать, сверить точный состав и хеши, затем
экспортировать сертификаты и выполнить `keytool -certreq` с восстановленными
паролями. Эта проверка не должна читать исходные DPAPI-файлы. Неверный
пароль и повреждённый архив должны отклоняться. После проверки удалить
временный открытый комплект, сохранив исходные ключи и шифрованную USB-копию.
Удаление папки копии убирает только эту копию и не отзывает ключ подписи.
Вторую копию хранить на другом физическом носителе; две папки одного USB
не дают независимого резервирования. Фактическое число проверенных носителей
и ожидаемые действия указывать явно в локальном отчёте и точке продолжения.

Успешный запуск даёт три артефакта с каналом/версией/полным SHA в имени:
Windows x64, Android x86_64 и aarch64. Нужны успех всего workflow и все три
результата. Хранение — семь дней; прежние runs не перезаписываются, Release
не создаётся. Инструменты/actions закреплены, обычные матрицы не ослаблены.

Windows использует детерминированную линковку `/Brepro /INCREMENTAL:NO`
и Inno `notimestamp` для payload. Эти средства поддерживаются
[MSVC tooling Microsoft](https://github.com/microsoft/BuildXL/blob/main/Public/Sdk/Experimental/Msvc/Native/Tools/Link/Link.dsc)
и [Inno Setup](https://jrsoftware.org/inno-setup/documentation/topic_filessection.htm).
Повторяемость проверяется сравнением готовых файлов; настройка сама по себе
не доказывает равенство на другой машине/версии инструментов.

Комплект Windows содержит внешний EXE, который запрашивает путь до запуска
вложенного Inno Setup. Для тихого режима передать абсолютный `/DIR=`.
Вложенный EXE нужен при сборке и запускается с временным каталогом внутри
выбранной папки. Установка под корнем проекта используется для локальной
приёмки. [ADR-0099](../architecture/decisions/0099-explicit-windows-installation-root.md)

## Состав

Каждый каталог содержит ровно семь файлов: EXE либо APK; `LICENSE.txt`,
`CC-BY-NC-SA-4.0.txt`, `THIRD_PARTY_NOTICES.txt`, `ANDROID-SERVICES.txt`;
`manifest.json` и `SHA256SUMS`.

Manifest хранит source SHA/tree, канал/версию/тег, CI evidence, платформу/ABI,
SHA-256/размер каждого payload-файла и Android сертификат. SHA256SUMS также
включает manifest. Digest Actions — хеш внешнего архива, он отличается от
хешей файлов. Скачивать из выбранного доверенного repository/run и сверять SHA;
суммы не являются самостоятельной подписью издателя.

```powershell
bun scripts/delivery-artifact.mjs --verify docs/reports/downloaded-package
```

Проверка отклоняет лишний/пропавший файл, некорректный manifest, небезопасный
путь и изменённый хеш. При отказе сохранить свидетельство и сравнить с исходным
run; не редактировать receipt/manifest/суммы ради успешной проверки.
Стадирование выпускного комплекта требует clean checkout и совпадения receipt
с provenance. Локальный `--acceptance` пишет `acceptance_only: true`; такой
комплект не публикуется. При dirty source коммитный tree не описывает локальные
правки: сохранить их fingerprints в ignored отчёте, не объявлять exact-SHA CI.

## Уведомления

Сначала frozen install и locked/offline Cargo metadata:

```powershell
bun install --frozen-lockfile --ignore-scripts
cargo metadata --manifest-path ui/src-tauri/Cargo.toml --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc > docs/reports/notices-windows.json
cargo metadata --manifest-path ui/src-tauri/Cargo.toml --locked --offline --format-version 1 --filter-platform aarch64-linux-android --features android-shell > docs/reports/notices-android.json
```

Подготовить Android проект обычной сборкой, затем экспортировать POM/уведомления:

```powershell
$env:ZEDONE_ANDROID_NOTICES_OUTPUT = [IO.Path]::GetFullPath('docs/reports/notices-runtime.json')
$env:ZEDONE_ANDROID_NOTICES_VARIANT = 'arm64'
$noticeInit = [IO.Path]::GetFullPath('scripts/export-android-notices.gradle')
./ui/src-tauri/gen/android/gradlew.bat -p ui/src-tauri/gen/android --no-configuration-cache -I $noticeInit :app:exportReleaseNotices
bun scripts/refresh-package-notices.mjs --windows docs/reports/notices-windows.json --android docs/reports/notices-android.json --runtime docs/reports/notices-runtime.json
bun scripts/package-notices.mjs
```

Для x86_64 повторить экспорт с `ZEDONE_ANDROID_NOTICES_VARIANT=x86_64` и сверить
тот же состав. APK-сборщик проверяет собственный вариант автоматически.
Экспорт может догрузить POM, но не устанавливает приложение на устройство.
Изменение graph/POM/notices требует пересмотра, а не удаления guard.
Экспорт включает вложенные `third_party_licenses.txt/json` SDK; все runtime
компоненты должны иметь разрешённый POM. Отсутствующий POM даёт отказ,
даже если его нет в прежнем каталоге.

Проверить diff каталога/supplements/текста, права распространения и обязательные
уведомления новых компонентов. Неизвестная Maven-лицензия и отсутствующий
текст останавливают генератор. Supplements берутся из upstream с URL и текстом;
при недоступном package VCS commit явно указать отдельный license revision.
Общие тексты/источники — `packaging/legal/`, metadata/пути машины — reports.

Целевые проверки:

```powershell
bun test ./tests/delivery-artifacts.test.mjs ./tests/package-notices.test.mjs ./tests/android-package.test.mjs ./tests/ci-routing.test.mjs ./tests/release-source.test.mjs
bun run check:comments
bun run ui:check --main
```

Также actionlint/shellcheck, реальные EXE/APK, чистая Windows и Device.
Windows/Android упаковку не запускать параллельно: Vite assets общие.
Сохранить прежние APK/данные/сессии. На итоговом комплекте проверить пустую
установку, сохранность при обновлении, изоляцию каналов, lifecycle после
закрытия вкладки, лицензии, ручные проверки версий, отмену/отказы/удаление.

Приёмка жизненного цикла настоящих nightly15 EXE/APK дополнена
[EV-182](../agent/verification/EV-182-delivery-lifecycle-acceptance.md).
Синтетический доступ, подготовленный shell-fixture, проверяет работу с уже
разрешёнными данными и не подтверждает первоначальную настройку новой
установки. Пустой запуск без seed обязателен отдельно: пока обе платформы
показывают «Доступ не настроен», T11/P08.06.3 не закрываются. Контракт
первоначальной настройки — P08.07.1/GAP-060 в очереди агента; не добавлять
неавторизованный сетевой bootstrap ради прохождения приёмки.
