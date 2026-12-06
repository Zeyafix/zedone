# EV-200: FIX.27 — новые проверки большого переноса в CI

```yaml
step: FIX.27
date: 2026-12-06
base_revision: 035ac5547afb0ce710809a78eae0c4458d3b95a1
branch: fix/p09-performance-blockers
goal: "Подготовить PR FIX.21–27 и убедиться, что обязательные CI jobs действительно выполняют новые регрессии."
requirements: [A25, T09, T12, A61]
dependencies_evidence: [EV-193, EV-194, EV-195, EV-196, EV-197, EV-198, EV-199]
scope: ["аудит CI routing/build/cache", "профиль большой fixture", "защита entrypoints", "PR/CI/интеграция по прямому поручению"]
checks: ["полные host/Android matrices", "новые IDB/File/large-import/Rust tests", "текущие исходники после cache restore", "CI exact head/feedback/merge/delete"]
reverse_and_failure: "Права/replay и критерии не ослабляются; пропуски/старый успешный run не принимаются. Публикуются только исходники/общие EV, локальные данные и медиа остаются вне Git."
result: verified_local
next: "Проверить локальный CI runner, опубликовать PR; после успешных CI/feedback merge в nightly и удаление ветки."
```

Прямое поручение разработчика: PR, при успехе merge и удаление ветки;
дополнение — проверить, что CI не использует старые тесты.

## Маршрут и актуальность

`ci-routing.mjs` сравнивает точные commits события; исходники, тесты и
скрипты включают полные host/Android matrices. Четыре агрегирующих gate
отказывают failure/cancelled/неожиданному skipped, а не принимают часть jobs.
Checkout и обычные Cargo/Gradle build выполняются после восстановления cache.
Cache ускоряет сборку; скачанного готового тестового бинарника вместо сборки нет.

Host main запускает новые IndexedDB browser checks и File tests, затем
большой UI import. Android shell пересобирает APK/test APK и запускает
IndexedDB migration/отказы/restart/replay, а native instrumentation —
128 МиБ stream/hash/отказы с обязательным marker. Rust product suites на
host и Android включают15511-change roundtrip, SAF IO и TLS9 МиБ boundaries.
Оставшиеся localStorage tests проверяют legacy migration/reset и черновики.

Новый тест `ci-routing.test.mjs` исполняет настоящий host dispatcher с
подменённым только запуском subprocess. Он требует новые main suites и
сборку release fixture перед большим импортом; отдельно проверяет Android
entrypoints/обязательный native stream marker. Это защита от отключения
новых проверок, а не замена самих интеграционных тестов.

## Большая fixture

Прежний standalone runner выбирал debug binary, тогда как успешная локальная
18 МиБ проверка была release. В debug полный `space.list` после reload
превышал10s connection probe и оставлял retry disabled. Большой CI-сценарий
теперь явно пересобирает release fixture из текущего checkout и выбирает её
в текущем target. Остальные debug Rust/UI проверки сохраняются. Объём,
negative storage control, три потерянных ответа, reload/exact replay,
одна копия, точный текст и trash/restore прежние; таймауты продукта не менялись.

Одним PR публикуется связанный путь FIX.21–27: общий budget, transport,
durable UI intention и native file/backup IO должны согласованно обрабатывать
один архив. Это причина превышения ориентира300 ручных строк. Несвязанных
изменений зависимостей или функций нет. Все исходные результаты и условия
EV-193 сохранены; публикация не принимает полный P09 или память4/2 ГБ.

Статические before/after PNG сняты с настоящих frontend исходников base035ac55
и текущего дерева на одинаковом изолированном product fixture, с одинаковыми
данными/theme/viewport1280×900; кадр области переноса970×182. Файлы и body
сохранены в ОС temp вне репозитория. В PR показывается изменение текста
бюджета1 MiB→128 МиБ; остальных визуальных изменений нет.

Локальная проверка перед публикацией: CI-routing/client/File38 passed,
666 assertions; Android dispatch/cache/preparation checks passed. Текущий
standalone large runner после явной release build прошёл18875391-byte import,
quota refusal before send, lost replies/reload/exact replay, одну копию,
точный текст и trash/restore. CI удалённого PR ещё ожидается.


## Публикация

[PR170](https://github.com/Zeyafix/zedone/pull/170),
`fix/p09-performance-blockers` → `nightly`, исходный head
`5c99ce0a78b5e5116bafaa2d4a4f029955a7de2f` от035ac55.
Включены89 связанных файлов,2814 additions/274 deletions; публикация
сырого source/evidence inventory и private reports исключена. Noreply
обеих Git identity и staged/privacy/scope проверены. Медиа загружены как
GitHub attachments; title/body/sections/два изображения/credit прочитаны обратно.

Первый readback: mergeable/behind0, feedback пуст,3 routing checks passed,
32 jobs pending, failed0; четыре итоговых gate ещё не приняты. Это не
успешный полный CI. Следующий docs commit фиксирует публикацию; код после
5c99ce0 не меняется. Принимать нужно финальный head и реальные markers новых
host/Android тестов, затем merge и удаление ветки по поручению разработчика.
