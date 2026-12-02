# Сборка подписанных APK

P08.03, [ADR-0089](../architecture/decisions/0089-android-channel-packages.md).
Публикация и выпускные ключи не входят в локальную приёмку.

Нужна закреплённая среда из `scripts/environment-versions.json`, включая
JDK/keytool, SDK Build Tools 37.0.0 (zipalign/apksigner/aapt), NDK, Cargo
Tauri CLI и Bun. Сначала `bun install --frozen-lockfile`. Проверка обычной
диагностической сборки `bun scripts/build-ui-android.mjs x86_64` сохраняется.

Подготовьте внешний JSON-профиль подписи, например в ignored
`docs/reports/android-signing/nightly.json`:

```json
{
  "channel": "nightly",
  "keystore": "C:/private/zedone-local-acceptance.jks",
  "alias": "acceptance",
  "certificate_sha256": "64 hexadecimal characters from the DER certificate"
}
```

Путь keystore абсолютный; профиль и пароли не добавляются в Git.
Для локальной приёмки создайте отдельные тестовые ключи каналов штатным
keytool `-genkeypair`, RSA 3072, JKS, сроком 3650 дней; явно назовите их
`LOCAL ACCEPTANCE` и сохраните в ignored каталоге. `-storepass:env` и
`-keypass:env` читают пароли из окружения. SHA-256 считается по DER bytes
`keytool -exportcert`, без `-rfc`. Не выдавайте тестовый сертификат за
готовый постоянный ключ выпуска. Перед публикацией нужны постоянный ключ,
защищённое хранение и проверенная резервная копия; замена ключа обычным новым
сертификатом нарушает возможность обновления уже установленных APK.

В процессе сборки задать `ZEDONE_ANDROID_STORE_PASSWORD` и
`ZEDONE_ANDROID_KEY_PASSWORD` из защищённого источника, затем:

```powershell
bun scripts/build-android-package.mjs --channel nightly --version 0.1.0.1 --target x86_64 --signing docs/reports/android-signing/nightly.json --output docs/reports/android-packages/nightly-0.1.0.1-x86_64
```

Для телефона используйте `--target aarch64`; для stable — `--channel stable`
и его профиль подписи. Выходной каталог должен отсутствовать. Не запускайте
Android-сборки параллельно: Tauri/Gradle используют общий generated project,
assets и jniLibs. Для повтора задайте новый выходной каталог с прежними
каналом/версией/ключом. Сравните APK SHA-256, отдельно metadata и сертификат.
Сравнение разных ABI или разных версий не является проверкой повторяемости.

До компиляции проверяются пароль keystore, пароль закрытого ключа и
отпечаток сертификата. Чтение ключа проверяется локальным `keytool -certreq`,
без изменения keystore и обращения к центру сертификации.

Сборщик отклоняет неизвестный канал/ABI, неоднозначную или выходящую за
пределы версию, профиль другого канала, неверный пароль/сертификат. Он не
генерирует ключ автоматически и не подменяет release debug-подписью.
Готовый каталог содержит APK, receipt, подпись и manifest/metadata. Промежуточный
unsigned APK не предназначен для установки. После работы удалите пароли
из окружения родительского процесса; сборщик не передаёт их компиляторам.

Локальная установка выполняется поверх пакета тем же Android Package
Manager: `adb -s <serial> install -r <apk>`. Отказ подписи/версии должен
сохранить прежнее приложение и данные. Не использовать `-d`, uninstall,
root-изменения базы или повторную подпись для обхода отказа. Синтетические
фикстуры можно подготовить отдельно в эмуляторе, но это не пользовательская
миграция и не доказательство восстановления реальной копии.

Локальные UI-проверки — через Device: device_list, device_open и возвращённый
agent-device для каждого запуска/ввода/касания. Снимки — device_screenshot.
Проверить обычный первый запуск, обновление работающего приложения,
сохранение пространств/карточек/темы, независимость каналов, отказ downgrade
и чужой подписи без изменения sandbox. Диагностические приложения и чужие
данные сохранить. После удаления собственных тестовых установок проверить
cleanup и штатно закрыть свой Device. Физические измерения — отдельно P09.

Проверки сборочной логики: `bun test ./tests/android-package.test.mjs`,
`bun run check:comments`, обычная debug-сборка и instrumentation прежнего
среза. Изменения CI-артефактов и выпусков относятся к P08.06.

P08.06 включает полную лицензию и сторонние уведомления в bundled assets,
добавляет `source_tree` в receipt. После сборки Gradle проверяется реальный
runtime graph/POM/notices до подписи APK. Несовпадение требует пересмотра
каталога. Регенерация и CI-комплекты описаны в [package-artifacts](package-artifacts.md),
фактическая приёмка — EV-179.
