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
next: "Отправить Linux product-build15m и guards, затем принять новый полный CI/markers/feedback и merge/delete."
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

## Отказ Windows CI

На head `b9e74ef54958d7face46e7ce01e1b6e6d3e35ed0` job
`windows-checks (product)` run47643360931/job146062745421 отказал в
`updates::tests::shutdown_cancels_stalled_network_without_waiting_for_next_tick`:
`tests.rs:33`, `Elapsed(())`. Существующий секундный deadline охватывает
не только отмену pending fetch, но и сохранение результата в SQLite.
Исходники обновлений в PR не менялись; весь job не принимается как passed.

В рамках FIX.27 проверка переводится на остановленное время Tokio с явным
сигналом первого poll сетевого запроса. Ожидается shutdown без продвижения
виртуального времени; ожидание network timeout15s или tick30s должно
по-прежнему отклоняться. Реальные операции SQLite и финальная очистка
in-progress сохраняются. Dev-only test-util не меняет runtime/production
deadlines. Отрицательный контроль с удалённой отменой fetch отказал:
виртуальное время продвинулось ровно15s, real test duration0.02s.
Временная мутация удалена, `updates.rs` совпадает с опубликованным продуктом.
Полный `check-product.mjs --host-tests` после восстановления прошёл:
609 обычных Rust tests + один search probe, client28/309 assertions,
fmt/Clippy/OpenAPI/types/11 invalid shapes passed. Игнорируемые не приняты.

## Android CI и изоляция тестовых данных

На том же b9e74ef `android (shell)` run47643360972/job146062947474
прошёл native128 МиБ stream и новые IndexedDB migration/restart/replay,
затем отказал в старом `checkWorkspaceTouch:151`: localStorage.length1
вместо0. Тип записи не попал в старую диагностику. Такой исход уже описан
в GAP-032; причина этого GAP остаётся неизвестной и не объявляется исправленной.

Очистка namespace новых store-checks перенесена после последнего restart
WebView, в ту же сессию, в которой начинается workspace-проверка. Это убирает
зависимость границы сценариев от сохранения localStorage перед force-stop.
Проверки пустого localStorage сохранены; после подтверждения/forget операций
Android отдельно проверяет отсутствие shell intentions в IndexedDB.
Диагностика возвращает только категории оставшихся записей, без ключей/значений.
Standalone browser checks подтвердили cleanup собственного namespace и
сохранность чужой настройки через restart; CDP helper cleanup также passed.
Настоящий CDP failure diagnostic с подставленными private key/value вернул
только категорию `other`, без исходных строки ключа и значения.
Новый Android CI ещё ожидается; локальный Device повторно не запускался,
исходный APK/данные остаются восстановленными по EV-196.

## Точные пути и повторная проверка

Локальный `bun test tests/...` оказался фильтром: в запуск попали также
ignored baseline-копии из reports. Этот диагностический запуск не используется
как доказательство текущего набора. Routing action теперь передаёт `./tests/...`;
host runners уже передавали абсолютные пути. Checkout CI не содержит ignored
reports, cache не восстанавливает их; новые guards и suites исполняются явно.
Точный routing/File запуск дал10 tests/357 assertions из двух текущих файлов;
точный action routing/release/delivery/notices плюс readiness дал32/640.

Dev-only test-util изменил manifest fingerprint: первая локальная полная
проверка action корректно отказала в четырёх notices assertions. Штатный
generator после свежих locked/offline Windows/Android Cargo metadata и
Gradle arm64 POM export обновил только hash `crates/adapters/Cargo.toml`.
Все521 компонента, версии, лицензии и notices text прежние. Финальные32/640,
comment policy589, JS syntax и diff checks passed. Полные логи двух исходных
CI failures, mutation и локальных проверок сохранены в ignored fix-23.

## Второй Windows отказ и отмены на88bb5ad

Все39 исходов завершены:32 success,7 неуспешных (один Rust test,
три отменённых jobs и три strict aggregate). Windows product
run47645554280/job146069678510: storage457 passed/1 failed/5 ignored;
`concurrent_edit_and_group_deletion_serialize_without_losing_text` получил
`Unavailable` вместо `StaleState`. Shutdown test и новый15511-change passed.
Две независимые SQLite connections имеют bounded busy policy; старый test
ожидал только stale после сериализации, не учитывая безопасный отказ до
начала второй транзакции. Причина конкретного Unavailable старым логом не
разделена; нужен явный lock/busy контроль и неизменённый original retry.

Linux shell job146069678511 исчерпал10m, Windows shell146069678534 —20m,
Android product-native146069699157 —15m. Логи отменены без нового assertion:
оба shell уже прошли release18 МиБ import и maintenance, остановлены внутри
installation-cleanup; native прошёл adapters/shutdown и выполнял storage.
Strict aggregates корректно отказали. Все проверки остаются обязательными.

План FIX.27: один явный повтор исходного проигравшего запроса только после
завершения обеих операций; конечный результат обязан быть StaleState, winner
и обратное восстановление прежние. Детерминированная пара случаев с реальным
SQLite lock/нулевым test busy wait проверит safe refusal и оба порядка winner.
Runtime busy policy не меняется. Холодные job budgets повышаются только для
shell Linux15m/Windows25m и product-native Android25m; прочие сроки, сценарии,
strict gates и product/P09 performance budgets прежние. Это ограничение CI,
не принятие производительности продукта. Локальные проверки/новый CI нужны.

Реальный lock regression сохраняет serialized исходные request bytes с ID и
expected version. Пока winner удерживает write lock, вторая connection с
нулевым test busy wait обязана отказать Unavailable. После release/commit
повтор тех же bytes обязан вернуть StaleState; обе проекции неизменны,
удалённая колонка восстанавливается. Проверены edit-first и delete-first.
В естественной гонке ровно один winner по-прежнему обязателен; только
Unavailable допускает один явный original retry после завершения обоих.

Red control с прежним ожиданием немедленного StaleState воспроизвёл ровно
`Unavailable != Rejected(StaleState)` за0.10s. Мутация удалена; targeted
trash-group suite11/0 passed, включая оба winner. Exact CI action/readiness
32 tests/671 assertions и Android routing/tool-cache/Rust guards passed.
GitHub check annotations трёх отменённых jobs прямо подтверждают превышение
10m0s/20m0s/15m0s. Полный host product повтор ещё выполняется; новые Android
test и реальные job budgets должен подтвердить следующий CI head.

Финальный `check-product.mjs --host-tests` после восстановления red control
прошёл:610 ordinary Rust/0 failed/9 ignored в обычном запуске; отдельно
один search probe passed. Сумма ordinary groups35+63+6+3+4+32+8+459.
Client28/309, fmt/Clippy/OpenAPI/types/11 invalid-shape passed. Предыдущий
shutdown log содержит609 ordinary + probe1;608 в LOG-1189 — арифметическая
описка, уточнённая здесь и LOG-1191. Ignored не считаются исполненными.
Comment policy589/diff checks passed, новые records и tests только в scope
FIX.27. Runtime/SQLite policy/API/UI/зависимости не менялись относительно88bb5ad;
исходные APK/данные остаются восстановленными. Новый CI и merge ожидаются.

## Prototype host guard на36d7afc

Windows `prototype-native`, run47672655390/job146155346799, отказал до
Rust tests: отдельный `check-host-ci-suites.mjs:283` сравнивает выражение
per-suite timeout с прежним scalar10/20. Этот guard был пропущен в предыдущем
аудите; routing и Android guards уже проверяют новые значения правильно.
Полный поиск `timeout-minutes` в scripts/tests/prototypes/scripts/workflows
нашёл этот оставшийся scalar assertion; остальные относятся к неизменённым
gate/environment/source jobs или уже исполняют выражения для каждой suite.

FIX.27 продолжен: host guard исполняет budget для каждого элемента обеих
матриц и требует только shell+5m при прежних10/20 для остальных. Все прежние
checks/gates/cache/failure assertions сохраняются. Нужен полный штатный
`bun run check --host-native`, включающий оба guards и настоящие Rust/
Automerge/restart/contract checks. Runtime и сами job budgets не меняются.

Штатный `bun run check --host-native` на Windows passed целиком: host/Android
matrix/budget/cache/failure guards,20 main UI slices, fmt/Clippy, workspace
Rust tests, Automerge/restart/purge/history/compaction/lifecycle smoke,
OpenAPI/TypeScript и12 invalid-shape controls. Этот smoke не принимает P09.
Повторный общий поиск `timeout-minutes` без ограничения типов файлов
подтвердил все три per-suite guards и неизменённые scalar gate/environment/
release jobs. Comment policy589 и diff checks passed. Product610+probe1
по LOG-1191 относятся к неизменённому runtime; нового Device не требовалось.
Новый общий CI/интеграция ещё ожидаются; старый failure сохранён.

## Linux product-build наa6f8ac7

Run47673556980/job146158225610: release all-targets build completed за7m46s,
после чего job продолжал isolated source-comment/unsafe negative controls.
GitHub annotation подтверждает превышение10m0s; ошибки сборки/assertion до
отмены нет. В логе прошли source-comment refusal/recovery и unsafe rejection
core lib/bin/test/build-script, storage lib, adapters lib/bin; отмена во время
следующего test target не принимается за полный успех.

FIX.27 продолжен: Linux `product-build` получает15m, как Linux shell;
Windows budgets и все другие jobs прежние. Routing и prototype host guard
сверяются для каждой suite; Android guard сохраняет свой прежний policy.
Все39 исходов/4 strict gates и полный набор release/negative checks прежние.
Нужны локальный полный `check-product.mjs --host-build`, CI guards и новый CI.

Host/Android standalone guards passed с новой Linux policy. Первый
параллельный exact action/readiness запуск во время cold release дал29 passed/
3 failed: существующие real Git/aggregate/source Git fixtures превысили5s,
Bun завершил дочерние процессы (status null). Budget assertions прошли.
Этот запуск не принимается как полный успех. После полного release/unsafe
runner требуется один последовательный повтор того же набора с прежними
5s/assertions; исходный failed log сохраняется. Runtime/test deadlines прежние.

Полный локальный Windows `check-product.mjs --host-build` passed: release
all-targets build4m22s, source-comment refusal/recovery, все12 unsafe target
rejections core/storage/adapters (lib/bin/test/build-script). Полный command
завершился exit0 с обычной очисткой isolated workspace. Это проверка состава
сценария; исполнение нового15m Linux job должен подтвердить GitHub CI.

После завершения build/negative controls один последовательный exact
action/readiness run прошёл32/0,671 assertions за6.43s, с прежними5s на test.
Initial29/3 сохраняется как failed under concurrent local release; причина
не объявляется отдельной регрессией продукта, таймауты не менялись. Host и
Android guards, comment policy589 и diff checks passed. Runtime/API/UI/данные
не меняются; Device повторно не запускался, прежнее восстановление сохранено.
