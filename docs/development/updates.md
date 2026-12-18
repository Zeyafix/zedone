# Реализация проверки выпусков

Контракт и сравнение версии: `crates/core/src/updates.rs`; состояние и атомарные команды: `crates/storage/src/updates.rs`; worker/HTTPS: `crates/adapters/src/updates/`; UI: `UpdatesPanel.vue` и `updates-api.ts`. Конкретные правила — [ADR-0090](../architecture/decisions/0090-update-checks.md).

Worker подключается к обычному Service вместе с ежедневными копиями и возобновляется после служебного восстановления через тот же constructor. При shutdown сеть отменяется до остановки хранилища. Обычный `Service::new` без worker допускает изолированные проверки контракта; прямой CLI подключает worker только для `updates.execute`. Настроенные endpoint/TLS overrides в продукте отсутствуют. `UpdateSource` внедряется только кодом сборки/тестов.

Сведения текущей сборки читаются из `ZEDONE_PACKAGE_VERSION`/`ZEDONE_PACKAGE_CHANNEL` при Cargo build с отслеживанием env; обычная development сборка обозначается `0.0.0.0/development`. Производственные metadata задаются прежними package builders. Формат тегов выпусков P08.06 должен соответствовать ADR-0090.

Проверки:

- `cargo test --workspace --locked --offline` — общие API/storage/worker и прежняя регрессия.
- `cargo test -p zedone-adapters --lib updates::tests::github_live_https_probe -- --ignored --exact` — явный сетевой probe без credentials; не включается автоматически в CI.
- `bun scripts/check-product.mjs --android-native` — общие нативные тесты Android и контракт; обе ABI также проходят обычные release проверки.
- `bun scripts/check-ui.mjs --main` — типы/Vite/shell и UI desktop/touch, включая `check-ui-updates.mjs` с `update-fixture`.
- `bun scripts/build-ui-android.mjs x86_64 --pairing-acceptance` и Device — отдельная изолированная установка для проверки Android UI; тестовый feature запрещён в release.

`update-fixture` — отдельный тестовый executable с синтетическим `UpdateSource` и данными в явно указанном временном каталоге. Он не расширяет production API. Проверяет новую/отсутствующую версию/сетевую ошибку, ручную проверку при выключенной автоматике, оба обратных выбора, сохранность после reload и продолжение обычной работы. CI использует эту фикстуру без зависимости от публичных релизов.

Результаты конкретной машины и сырые логи/снимки — только ignored `docs/reports/p08-04/`. Локальная проверка не подменяет CI/интеграцию и итоговую поставку P08.06.
