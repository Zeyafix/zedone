# ZeDone

Минималистичный локальный инструмент для структурирования мыслей и дел на Windows и Android с общим API человека и AI-агента, резервными копиями и синхронизацией между устройствами.

## Установка

Готовые сборки (`stable` и предварительные `nightly`) публикуются в [GitHub Releases](https://github.com/Zeyafix/zedone/releases). Перед установкой можно сверить контрольную сумму по `SHA256SUMS.txt`.

- **Windows (x64):** запустите установщик `ZeDone-stable-*-windows-x64.exe` и укажите папку установки (или передайте `/DIR="D:\Apps\ZeDone"`). Права администратора не требуются. Рабочие данные (`Data/`) и автоматические копии (`Backups/`) хранятся рядом с `zedone-desktop.exe`. Для удаления используйте `Uninstall.cmd` в папке установки (данные и копии сохраняются, пока их очистка не выбрана явно).
- **Android:** установите APK для вашей архитектуры (`aarch64` для большинства смартфонов, `x86_64` для эмуляторов). Каналы `stable` (`ZeDone`) и `nightly` (`ZeDone Nightly`) устанавливаются и хранят данные раздельно.
- **Первый запуск:** откройте раздел «Пространства» и подтвердите создание локального администратора.
- **Лицензии и сторонние уведомления:** встроены в приложение (раздел «Настройки → Лицензии и сторонние компоненты») и доступны без сети.

## Разработка и проверки

Закреплённые версии инструментов (Rust, Bun, Android SDK/NDK, Inno Setup) заданы в [`scripts/environment-versions.json`](scripts/environment-versions.json).

```sh
bun install --frozen-lockfile
bun run check:comments
bun run test:comments
bun run impact:check
bun scripts/check-product.mjs --host-tests
bun run native:check -- --list
bun run native:check -- --suite shared
bun run native:build:windows -- --release
bun run native:build:android -- --target aarch64 --release
bun run native:verify:artifacts -- --windows target/x86_64-pc-windows-msvc/release/zedone-desktop.exe --apk android/app/build/outputs/apk/release/app-release-unsigned.apk --abi arm64-v8a
```

Планирование, баги и архитектурные решения ведутся через [GitHub Issues](https://github.com/Zeyafix/zedone/issues) (Issues Driven Development). Правила работы с кодовой базой описаны в [`AGENTS.md`](AGENTS.md). Исторический архив документации и приёмки этапов `P00–P09` сохранён в git-теге [`v0.1.0`](https://github.com/Zeyafix/zedone/tree/v0.1.0).

## License

This software is licensed under [CC BY-NC-SA 4.0](LICENSE) — free for non-commercial use, with adaptations distributed under the same license. This license applies to ZeDone's own code and does not cover user notes, spaces, or third-party components (listed in `packaging/legal/`). For commercial licensing, contact the author.
