# EV-176: GitHub Releases и настройки проверки версий

## Карточка

- step: P08.04, весь шаг по прямому поручению разработчика.
- base_revision: nightly c3c3105192a4fc43719845da1a7711aeed9f7cf5; три исходных dirty документа сохранены в ignored reports/p08-04/start.
- branch: feat/p08-04-update-checks.
- goal: общий безопасный суточный/ручной поиск новой версии с выключением/включением и явным выбором канала на Windows/Android.
- requirements: T11, A60, DEC-008, ADR-0018; P08.00/P03.03/P05.01 доступны в базе.
- scope: контракт, SQLite-состояние без изменения схемы v1, worker и HTTPS клиент, UI и общие проверки/документация.
- checks: управляемое время/сеть/повторы/права/ошибки/изоляция, host/native Android, UI desktop/touch, Device APK и обе ABI.
- reverse_and_failure: automatic on/off, stable/nightly/stable, сетевой отказ без ложной актуальности и блокировки пространств, отсутствие скачивания/установки/отката базы.
- result: P08.04 done; PR149/head36410cf принят в nightlyd1ce048 после полного CI36 SUCCESS/1 expected skip/required4 SUCCESS и пустого feedback; A60 passed, T11 partial.
- next: P08.05 planned, не начат; проверить зависимости P08.02/P08.03/P07.05/P05.08 и A63/ADR-0021 перед реализацией.

Исходные артефакты машины, логи/снимки/fixtures и source fingerprints хранятся только в ignored `docs/reports/p08-04/`.

## Реализованный охват

`updates.execute` объединяет inspect/configure/check с обычными конвертами,
fresh administration rights, исходной ревизией настройки и receipts. SQLite v1
хранит общий локальный результат; записи не входят в обмен пространств.
Расписание, атомарный захват попытки, restart/прерывание, лимит ручных повторов,
ETag/304, ограниченные страницы GitHub и обработка rate limit описаны в
[ADR-0090](../../architecture/decisions/0090-update-checks.md).

В UI есть настройка on/off, stable/nightly/stable, ручной запрос, даты,
различимые ошибка/ожидание/нет новой версии/новая версия и переход на страницу
выпуска. На странице пространств доступно уведомление. Не добавлены скачивание,
установка, смена package identity или откат базы.

Охват больше ориентира малого PR: по поручению выполнен весь шаг в одной
локальной ветке. Контракт, его хранение, worker и доступный обеим платформам UI
проверяются как одна завершённая операция с обратными настройками. Артефакты
API генерируются; публикации такого diff и решения о границе PR пока нет.

## Проверки и исходные отказы

- Первые новые Rust-тесты: исправлены синтаксис `json!` и фикстура времени
  выдачи доступа (контракт требует целые миллисекунды). Изолированная storage
  сборка также выявила зависимость теста от невыбранного Tokio time feature;
  ожидание перенесено на blocking task без расширения production dependencies.
  Assertions прав, срока, replay и исходной ревизии сохранены.
- Два старых contract tests остановились на ожидаемом числе операций 94.
  Добавлена проверка реализованного `updates.execute`, ожидается 95. Смысл
  прежних проверок не удалялся; генерация/сравнение OpenAPI/TS прошли.
- Первые UI-попытки сохранены: одна запустила прежний executable до окончания
  сборки; другая перезагружала страницу до подтверждения асинхронного сохранения.
  Итоговый тест ждёт завершения операции, затем проверяет именно сохранённое
  значение. Assertions не ослаблены, общий таймаут 10 секунд прежний.
- Первый native Android прогон смешал CLI release до уточнения внутреннего
  состояния и более новый test binary: replay уже сохранённого результата
  работал, новое чтение CLI отказало. Артефакты сохранены, весь финальный
  native прогон строится заново из одного неизменного набора исходников.
- Device выявил слитые подписи формы: добавлены явные интервалы/раскладка.
  Отдельный review worker выявил ожидание следующего тика после отмены сети;
  исправлено и покрыто stalled-source shutdown test с пределом 1 секунда.
- Финальный review кэша уточнил границу пагинации: страница из ровно 100
  элементов больше не сохраняет ETag, даже без Link, чтобы будущая вторая
  страница не скрылась за 304 первой. Граница 99/100 проверена отдельно.

Успешные отдельные проверки уже подтверждают numeric/channel selection,
недопустимую ссылку/JSON, pagination/loop/bounds, rate limit/304, суточный и
ручной допуск, единственный захват, сохранность кэша/настройки после restart,
административные/space-only/истёкшие/отозванные права и replay. Реальный HTTPS
probe GitHub без credentials passed. Самостоятельный сетевой probe остаётся
ignored для обычного test run и запускается явно.

HTTP/IPC/реальный CLI проверены общей integration suite. UI прошёл полную
матрицу new/current/network × desktop/touch viewport в Chrome и Opera:
ручная проверка при выключенной автоматике, оба обратных выбора, reload,
сохранение работоспособности пространств и уведомление о кандидате.

На Device уже проверены реальная успешная проверка, выключение автоматики,
явный nightly, сохранение после relaunch, offline manual failure с прежней
датой успеха, продолжение работы с пространствами, stable/on и ручное
восстановление после возврата сети. Для кандидата новая синтетическая база
подготовлена обычным авторизованным API и Rust worker отдельной тестовой
фикстуры; product API не получил тестовый endpoint/обход TLS. В APK подтверждены
уведомление о версии 0.2.0.1, переход в настройки, явный nightly с кандидатом
0.3.0.1 и возврат stable с кандидатом 0.2.0.1. Форму и видимое подтверждение
сохранения проверили на снимке. При многострочной ссылке центр AX-рамки попал
в пробел; переход выполнен по видимому тексту на снимке средствами Device,
без JS/ADB управления UI. Все кандидаты синтетические, выпуска не создавалось.

Полный host all-features: **554 passed, 8 штатно ignored, 0 failed**;
финальные адресные adapter/cache tests: **4 passed, 1 live probe ignored**;
storage updates/прежний related recovery test: **7 passed**. Shell:
**20 passed**, полный `check-ui --main`, lifecycle/maintenance и Chrome/Opera
матрица новой панели passed. Fmt/clippy `-D warnings`, OpenAPI/TS/type-error
guards, Vue types, Vite, host/Android CI guards и comments **535** passed.
Initial failure logs сохраняются отдельно от финальных.

## Итоговая матрица и передача

- Финальный `--android-native`: **553 passed, 8 штатно ignored**, отдельный
  isolated search probe passed; все native HTTP/IPC/CLI, обе пары Windows↔Android
  TLS/pending controls, одинаковый OpenAPI, release binaries, comment/unsafe
  negative controls и удаление собственного remote run passed. Первый отказ
  смешанным артефактам не скрывается финальным прогоном.
- Финальные APK: x86_64 debug acceptance/AndroidTest и ARM64 release без
  acceptance feature собраны, manifests/ABI/launch verified. Финальный x86_64
  установлен и запущен через Device: прежние выбранные stable/off и кандидат
  сохранились после обновления APK/relaunch, общий IPC и новая панель доступны.
  Release APK не подписывался выпускным ключом и не публиковался; упаковка
  и выпускные ключи остаются в ранее определённых границах P08.03/.06.
- Финальная Chrome/Opera матрица desktop/touch viewport повторена после
  правок формы и bounded HTTP/IPC read. Изменение черновика убирает прошлую
  отметку сохранения; исходная ревизия не подменяется фоновым чтением.
- Снимки финальной формы просмотрены. Source fingerprints, hashes APK/logs
  и сводки проверок сохранены локально. Последующие изменения затрагивают
  только records/документацию. Сырые файлы, ключи, данные и APK ignored.
- Исходный диагностический APK установлен обратно без запуска; его SHA-256
  и все исходные durable-файлы `product`/local session совпали с baseline.
  Обе собственные scoped базы, marker и remote fixtures удалены. Исходные
  остальные каталоги приложения не удалялись. Wi-Fi/mobile data возвращены
  в on, Device штатно выключен через Device; Windows VM не запускалась.

Пять правил проекта соблюдены в scope P08.04: on/off и stable/nightly/stable
обратимы; UI и агент используют общий авторизованный API с fresh rights,
expected и receipts; user/agent/development/spec/ADR docs обновлены; поведение
проверено на Windows и Android; одна SQLite-запись и Rust/build metadata
остаются авторитетными, UI не создаёт независимый набор настроек/результатов.
Ручная проверка — получение сведений, не добавление пользовательского объекта;
отменять уже отправленный сетевой запрос как изменение пространства не нужно.

Все **98 определений критериев сохранены**. Только A60 `not_run → partial` по
полной локальной матрице; T11 `partial`, остальные 97 states и все 80 прежних
problem states сохранены. DEC-008 дополнен ADR-0090, остаётся open для очистки/
поставки и прочих прежних границ. P07/FIX.09/POST/P09 не расширены. P08.04
`verified`, P08 `in_progress`, последний `done` P08.03, active_work null.

Ветка `feat/p08-04-update-checks`, без commit/push/PR/нового CI/merge/release.
Три исходных dirty records предыдущей интеграции сохранены; EV-175 побайтово
равен стартовому checkpoint. Далее ревью/фиксация и CI/интеграция всего P08.04.

## Публикация по поручению 2026-12-01

Разработчик разрешил PR и, при полном успехе, merge в nightly с удалением
ветки. В публикацию входят связанные исходные records P08.03. Проверенные336
source fingerprints совпали; identities noreply и отсутствие tracked ignored
files подтверждены. Реальная статическая пара Before/After готовится из
c3c3105 и финального результата вне репозитория. Новый CI/merge ещё не приняты;
исходная локальная приёмка и её ограничения сохранены. LOG-999.

Пара static Before/After 1440×1080/light просмотрена и загружена в GitHub user attachments; файлы вне репозитория, source fingerprints прежние. Новый CI ожидается после публикации PR; hosted body/media проверяются readback.

PR [#149](https://github.com/Zeyafix/zedone/pull/149) опубликован в nightly:
head36410cf96843dea1fb70eb94bf32851dbe66729e,41 файл/3451 additions/29 deletions.
Exact title/body/credit/base/head readback совпал, ready/mergeable/behind0,
полный feedback пуст. Оба hosted PNG после привязки дали200/image-png и
SHA-256 совпал с просмотренными исходниками. CI snapshot0 passed/3 pending,
failed0; финальные checks/merge ещё не приняты. LOG-1000; итоговые records
локальные без нового commit/push, A60/T11 partial и прежняя приёмка сохранены.

LOG-1001: wake двух required проверен на прежнем head36410cf. Полный список:
27 SUCCESS/1 expected legacy skip/7 pending, failed0; required Linux/Android
ещё не завершили матрицы. Ready/mergeable/behind0, feedback пуст без pagination.
Merge/delete не делались; полный CI не принят, наблюдение149 остаётся активным.

LOG-1002: третий required wake на том же36410cf дал34 SUCCESS/1 expected
legacy skip/1 pending Linux prototype-ui; Linux gate ещё не создан. Остальные
три required SUCCESS; Android gate ROUTING/RESULT success, REQUIRED true.
Ready/mergeable/behind0, полный feedback пуст. Merge/delete ещё нет, полный
CI не принят; records локальные и наблюдение149 уже активно.

## Принятая интеграция P08.04 — LOG-1003

PR [#149](https://github.com/Zeyafix/zedone/pull/149) слит штатным merge с
expectedHeadSha36410cf96843dea1fb70eb94bf32851dbe66729e после полного успеха:
37 завершённых checks =36 SUCCESS и1 expected legacy windows-checks skip;
required4 SUCCESS, pending/failed0. Полные comments/reviews/threads пусты,
truncated=false/nextCursor=null. Workflows46589734461/46589734639/
46589734511 attempt1 SUCCESS на точном head; routing/gates не обойдены,
reruns нет. Metadata/jobs/полные ZIP logs и SHA-256 сохранены в ignored
reports/p08-04/pr149-success-ci; итоговые readback/integration там же.

Merge nightlyd1ce04840729dc279c91499555ba0698df6ef940 имеет родителей
c3c3105192a4fc43719845da1a7711aeed9f7cf5 и проверенный36410cf; tree
7618e629b6c9d735b8a57592a5c8c8d284758ced равен checked head. Local nightly
и origin совпадают; main883e0ea прежний. Feature удалена remote с точным
head lease и local через branch -d; local/remote/tracking отсутствие проверено.
Два dirty checkpoint journal/EV сохранены побайтово через равенство tree.

Полный scope P08.04 done, A60 partial→passed: runtime/отказы/обратные
действия/суточное расписание/ручной вызов при on/off/общие права и API/
Windows и Android покрыты локальной матрицей выше и принятым CI. Все98
definitions,97 прочих criterion states и80 problem states прежние; T11
partial, DEC-008 open для оставшегося P08. Все336 source fingerprints
совпадают. Пять правил проекта соблюдены, как описано выше.

Active_work null, P08 in_progress, последний done P08.04; следующий P08.05
planned/не начат. Прежние ограничения выпуска/физического ARM64 сохраняются.
Новых commit/push/release/tag/Device изменений нет; финальные records
journal/queue/EV локальные, post-merge CI не объявляется принятым.
