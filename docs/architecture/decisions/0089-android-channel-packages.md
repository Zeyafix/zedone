# ADR-0089 — Подписанные Android-пакеты и изоляция каналов

Дата: 2026-11-30. Техническое решение P08.03; проверка —
[EV-175](../../agent/verification/EV-175-android-packages.md).

`packaging/android/channels.json` определяет Android application ID и видимое
имя: `app.zedone.stable` / ZeDone, `app.zedone.nightly` / ZeDone Nightly.
Прежний `app.zedone.local` остаётся отдельной диагностической установкой.
Идентичность APK задаёт Gradle из этого файла; Vite читает тот же источник.
Namespace Kotlin/JNI остаётся `app.zedone.local`: это имя классов, а не
идентичность установки. Manifest содержит полное имя MainActivity и
FileProvider authority своего application ID.

Android выделяет отдельные UID, sandbox, WebView storage, Keystore и
разрешения URI каждому приложению. Общий Rust core/SQLite/API не меняется.
Nightly не открывает базу stable; автоматического переноса между каналами
или из диагностического приложения нет. Перенос пространства выполняется
существующим экспортом/импортом или явным подключением устройств.

Версия задаётся как `major.minor.patch.build` без ведущих нулей.
`versionCode = major*10000000 + minor*100000 + patch*1000 + build`:
major 0–209, minor/patch 0–99, build 0–999, итог положительный и не более
2100000000. Пределы исключают коллизии и сохраняют порядок всех компонентов.
Tauri получает semver `major.minor.patch+build` и явный Android versionCode;
Gradle проверяет совпадение и сохраняет исходную строку как versionName.
Версию назначает сборка; локальные часы и число запусков её не меняют.

Поставляемый APK — release без debuggable/testOnly и acceptance-feature.
Подпись выполняется после zipalign штатным apksigner из закреплённых
Build Tools 37.0.0: v2/v3, без v1/v4 (minSdk 24). Сборщик проверяет
сертификат ключа и оба пароля до компиляции (пароль закрытого ключа —
немутирующим `keytool -certreq`), сертификат APK после подписи, alignment,
идентичность, версию, ABI, имя, launcher и отключённый Android backup.
Профиль подписи содержит канал, путь к keystore, alias и SHA-256 DER
сертификата. Пароли передаются через окружение только keytool/apksigner,
не Gradle/Cargo, командную строку или receipt. Закрытый ключ, профиль и
пароли не попадают в Git. Локальные приёмочные ключи не являются
выпускными; постоянные ключи требуют отдельного защищённого хранения и
резервной копии перед первой публикацией. Ротация ключей здесь не вводится.

Обновление требует того же application ID, сертификата и не меньшего
versionCode. Android Package Manager отклоняет чужую подпись и downgrade
до запуска Rust; сборщик не обходит отказ удалением приложения. Прежний
startup gate SQLite продолжает отклонять неподдерживаемую схему без её
пересоздания или отката. Выбор другого канала запускает другую установку,
а не разрешает несовместимую замену базы.

Обычное удаление Android-приложения удаляет его внутренние данные и ключи;
это штатное поведение ОС, которое должно быть ясно описано пользователю.
Для сохранения пространств перед удалением нужен явный экспорт/копия.
Вариант очистки данных/внешних копий внутри продукта остаётся P08.05.
Ручное обновление через установку поверх сохраняет sandbox; uninstall ради
устранения ошибки подписи или downgrade не является обновлением.

P08.03 не публикует APK, не определяет выпускные ключи, не завершает
проверку обновлений P08.04, поставку P08.06 или физические измерения P09.01.
Повторная сборка проверяется отдельно на закреплённой среде; receipt хранит
SHA-256 APK, сертификат, версию, инструменты и исходную Git-ревизию/dirty status.

Основания: [application ID и namespace](https://developer.android.com/build/configure-app-module),
[версии и downgrade](https://developer.android.com/studio/publish/versioning),
[подпись и обновления](https://developer.android.com/studio/publish/app-signing),
[apksigner](https://developer.android.com/tools/apksigner),
[zipalign](https://developer.android.com/tools/zipalign).
