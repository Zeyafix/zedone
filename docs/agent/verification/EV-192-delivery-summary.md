# EV-192 — Итоговое сведение P08.06 и T11

## Рабочая карточка

```yaml
step: P08.06
base_revision: 96b41e6f2e8cbdfe1dcbd73351ba88d0a2bc12f0
branch: docs/p08-06-final-acceptance
goal: "Сопоставить весь охват P08.06/T11 с принятыми доказательствами и определить готовность к закрытию P08."
requirements: [T11, A11, A27, A37, A60, A63]
dependencies_evidence:
  - "P08.06.1: EV-179, PR151/nightlyd35da82"
  - "P08.06.2: EV-179, actual Actions47063608077/source9ad3683; signing backups LOG-1073/1075"
  - "P08.06.3: EV-191, actual Actions47556585375/source2e970aa; PR167/nightly96b41e6"
  - "P08.07: EV-190, PR166/nightly2e970aa; GAP-060 resolved"
scope: ["матрица полных требований и источников", "применимость прежних проверок к текущему source", "EV/журнал/очередь и передача"]
checks: ["происхождение и хеши сохранённых доказательств", "сравнение исходников между принятыми срезами", "полнота матрицы/ссылок и сохранность истории", "git diff --check", "bun run check:comments"]
reverse_and_failure: "Документацию можно отменить обычным diff/revert; ключи, пакеты и пользовательские данные не меняются. Неизвестные причины BUG-021/GAP-059/GAP-061 не закрывать успехом последующих прогонов."
result: "verified локально: полная матрица P08.06/T11 сведена, доказательства и применимость исходников проверены; новые CI/интеграция отчёта ещё ожидаются. T11 partial/P08 in_progress."
evidence: [EV-173, EV-174, EV-175, EV-176, EV-178, EV-179, EV-182, EV-190, EV-191]
next: "Обычный docs PR в nightly; после CI/feedback/интеграции принять итог P08.06/T11/DEC-008/P08 по этой матрице, затем выбрать P09.01."
```

Поручение разработчика от 6 декабря 2026 — продолжить P08.06 в отдельной
ветке. Четыре исходных локальных документа содержат связанные LOG-1173/1174
и результаты интеграции PR167; они входят в этот охват по содержанию.
Машинные пути, подробные отчёты, исходный patch и контрольные суммы копий
остаются в игнорируемой `docs/reports/`.

Исходное состояние: P08.06 in_progress, дочерние .1/.2/.3 done,
P08.07 done, T11 partial, P08 in_progress. Новый runtime, Device,
Package artifacts, подпись/восстановление ключей и публикация Release
этой карточкой не объявляются выполненными. P09, physical ARM64,
продвижение main и stable tag/Actions остаются за её пределами.

## Итог локального сведения — LOG-1176

**P08.06 verified.** Требования подготовки поставки покрыты принятыми
срезами ниже; дополнительный продуктовый дефект в этом аудите не найден.
Дочерние P08.06.1/.2/.3 и P08.07 уже интегрированы. Новому итоговому отчёту
ещё нужны применимый CI, ревью и интеграция; до этого **T11 partial,
P08 in_progress, DEC-008 open** сохраняются. `verified` не означает `done`.

Источники требований: [спецификация §3](../../architecture/product-spec.md#3-предлагаемое-устройство-приложения),
[сценарии §11](../../architecture/product-spec.md#11-проверяемые-сценарии-будущей-спецификации),
строка T11 и этап P08 в [журнале](../plan-journal.md), очередь P08.06.
Технические решения — ADR-0087/0088/0089/0090/0092/0093/0094/0095.

| Требование | Доказательство и принятая граница |
| --- | --- |
| Жизненный цикл: ручной запуск, один host, трей/CLI, работа после закрытия вкладки, корректное завершение; A11/A27 | [EV-173](EV-173-desktop-application-lifecycle.md), [EV-182](EV-182-delivery-lifecycle-acceptance.md): настоящий Actions EXE/source9ad3683, native tray/CLI, Chrome/Opera, агентский HTTP и двусторонний обмен с APK при закрытых вкладках, Stop/restart/replay/reverse. [EV-191](EV-191-current-delivery-acceptance.md) дополняет текущим clean-VM lifecycle; A11/A27 passed сохраняются. |
| Windows EXE: Inno Setup, только текущий обычный пользователь, без UAC/SDK/VC runtime, ярлык, обновление с сохранением данных; A37 | [EV-174](EV-174-windows-installer.md): чистая headed-матрица и отказы. EV-179/191: настоящие скачанные EXE, оба канала, running upgrade, очередь/replay, uninstall/reinstall. Actual75/source2e970aa: обычный пользователь, 22 события, runner0/stderr0; A37 passed. Чистый браузер здесь Edge; Chrome/Opera — отдельные проверки EV-182/190. |
| Android APK: ручная установка/обновление, оба канала и ABI, изоляция и сохранность данных/ключей | [EV-175](EV-175-android-packages.md): nightly/stable, Files update, sandbox/Keystore, отказ downgrade/чужой подписи, неподдерживаемая схема без мутации, удаление своего приложения. EV-179/191: permanent signer, x86_64 и aarch64 комплекты; Device Android13/x86_64 actual15→75, восемь файлов неизменны до запуска, данные и сессия после restart сохранены. Физический ARM64 runtime не заявляется. |
| GitHub Releases: сутки/ручная проверка, automatic off/on, явный nightly/возврат stable, новая/текущая версия и сетевая ошибка; A60 | [EV-176](EV-176-update-checks.md): управляемое время/сеть, общий HTTP/CLI/IPC, права/replay/restart/кэш/лимиты, реальный HTTPS probe, Chrome/Opera desktop/touch и Device/offline. EV-179: stable `vX.Y.Z`→`X.Y.Z.0` с исходным URL, прежние stable4/nightly4, регрессия и browser-матрица; P08.06-код принят PR151. A60 passed; создание нового Release/feed не требуется для этих контролируемых сценариев и не выполнялось. |
| Подтверждённая очистка: независимые off/off выборы, отмена, состав/предупреждение/подтверждение, без чужих файлов/экспортов/удалений другого устройства; A63 | [EV-178](EV-178-installation-cleanup.md): общий Rust owner-only HTTP/CLI/IPC, Windows-деинсталлятор, six-case UI, SAF/Keystore, сбои/restart/точный replay. EV-179: повтор чистой Windows-матрицы после default Backups. [EV-190](EV-190-initial-local-access.md)/191: сброс setup journal только после полного working-data cleanup, явные retry и новая настройка. A63 passed; окончательная очистка остаётся подтверждённым исключением из обратимости. |
| Чистая установка без служебной fixture: явный первый доступ, однократность, полномочия, сбой/отмена/restart, человек и агент | EV-190/PR166/nightly2e970aa: durable owner-authorized setup, Windows/native Android/HTTP/CLI/IPC, process-exit/reopen, Chrome/Opera и packaged APK. EV-191 actual75: чистые EXE/APK, unchecked/disabled до подтверждения, обычные пространство/колонка/карточка, restart/trash/restore. GAP-060 resolved; A08 passed. |
| Лицензия и обязательные уведомления в EXE/APK и без сети, одинаковый текст человеку/агенту | [EV-179](EV-179-delivery-artifacts.md)/PR151: CC BY-NC-SA 4.0, 521 компонент и вложенные SDK notices, отказ неполному/stale каталогу; HTTP/bundled asset/offline UI, failure/retry/close. EV-191: hashes четырёх текстов в каждом actual75 комплекте и установленной Windows. Повторный `package-notices.mjs` подтвердил 521 компонент. Принятый разработчиком риск CC для собственного кода сохраняется; пользовательские данные и чужие лицензии не перелицензируются. |
| Nightly/stable, проверенный SHA/tree/версия/тег/CI, полный состав и контрольные суммы | EV-179, [ADR-0093](../../architecture/decisions/0093-delivery-artifacts-and-notices.md): CI/source guards, exact SHA, ref move/pending/failed/pagination/dirty отрицательные проверки, stable tag в принятой истории main; локальные acceptance-комплекты обоих каналов явно отделены. EV-191: source CI39/required4 и actual Package47556585375/attempt1/jobs4, три upload/download комплекта nightly0.1.0.75, каждый ровно семь файлов, clean provenance и Actions digest. |
| Постоянная Android-подпись и независимое резервирование | EV-179/LOG-1054/1073/1075: разные постоянные ключи nightly/stable, repository prerequisites, две физически независимые encrypted copies, readback и оба portable restore/exportcert/certreq без DPAPI; wrong password/corrupt archive отказали. EV-191: actual75 APK обоих ABI с тем же pinned nightly signer/v2/v3/alignment. Новый restore, ротация или тест stable secrets через Actions не заявляются. |
| Воспроизводимая подготовка, бесплатная цепочка CI и отказы сборки | EV-179: закреплённые инструменты/actions, frozen/locked входы, детерминированные Windows binary/installer и подписанные APK побайтово равны при локальном повторе. Обычные три CI-матрицы и required gates сохранены, Package artifacts только ручной, без обязательного nightly schedule/внешнего платного сборщика. Это воспроизводимый процесс и локальная повторяемость; тождество бинарников разных машин/toolchains не доказано и не обещается. |
| Документация запуска/установки/обновления/восстановления и общий источник истины | [Windows](../../user/windows-installation.md), [Android](../../user/android-installation.md), [обновления](../../user/updates.md), [очистка](../../user/installation-cleanup.md), [первый доступ](../../user/interface-shell.md#первый-доступ-на-этом-устройстве), [агент](../access.md), [поставка](../../development/package-artifacts.md), [выпуск](../../development/release-workflow.md). SQLite хранит данные/права/настройки; channel manifests и Rust-контракты авторитетны для своих производных. Журнал доставки сессии не выдаёт самостоятельных прав. |

## Применимость к текущему исходнику

Аудит выполнен без новых сетевых запросов или runtime-прогонов:

- Принятый source `2e970aa` имеет tree `ef11f092`; текущий base `96b41e6`
  отличается только семью документами. Его tree равен checked head PR167.
- Packaging, channel manifests, зависимости/lockfiles, notice inputs и
  `package-artifacts.yml` побайтово прежние от actual15/source9ad3683 до
  actual75/source2e970aa. Штатный verifier повторно принял все три комплекта,
  manifest/check/run/attempt, бинарные SHA-256 и архивные Actions digest.
- Windows application/instance, devices/pairing/exchange исходники прежние
  от EV-182/source9ad3683. Изменённая общая сборка Shell/HTTP/CLI добавляет
  owner-only setup и проверку незавершённой доставки сессии; EV-190 и полный
  CI39 покрывают этот стык. Новая runtime-проверка Windows↔APK не заявляется.
- В updates после принятого stable3-среза изменена только видимость `KEY`
  для setup guard. Основные cleanup-модули прежние от PR150/a9391a2;
  единственная правка emergency cleanup — `Journal::Available` после полного
  удаления рабочих данных. Она отдельно проверена EV-190/191. Изменения
  установщика — notices, deterministic payload и default Backups — приняты
  EV-179/ADR-0094 и повторены actual75 на чистой Windows.
- Сохранённые source metadata/jobs: три завершённых workflow, 39 outcomes
  (38 SUCCESS/один штатный environment skip), required4 SUCCESS. Package:
  четыре SUCCESS. Это повторное чтение принятого evidence, не новый CI.
- Совпали все 757 Windows guest-export SHA-256 и 11 Android evidence hashes,
  22 headed-события/runner0/stderr0, first-run и сохранность новой сессии.
  Семь полных архивов прочитаны с проверкой CRC: source121/478/15 entries,
  Package54, docs PR167 22/15/15; шесть прежних архивных SHA-256 совпали.

Подробный аудит и исходные checkpoints находятся только в ignored reports.
Ни одна соседняя рабочая копия, установка, ключ или пользовательский файл
не изменены. Новые Device/VM не открывались, новые APK/EXE не собирались.

Проверки самого сведения: `package-notices.mjs` — 521 компонент,
`check:comments` — 578 исходников, `git diff --check` — passed.
Документальный аудит подтвердил 25 добавленных ссылок/якорей, сохранность
98 определений/состояний критериев, 94 проблем и всех 192 evidence cells
по исходной копии и committed базе; полная LOG-история обеих сохранена.
Единственное новое изменение состояния очереди — P08.06→verified.
Охват — пять документов, включая четыре исходных связанных checkpoints;
продуктовых исходников и новых тестов нет.

## Ограничения и передача

BUG-021 остаётся открытым `not_reproduced`: диагностика старта принята,
причина прежнего native readiness failure неизвестна. GAP-059/FIX.18
остаётся открытым: принят observer ввода, causal safe fix ждёт нового
native failure evidence. GAP-061 сохраняет исходные локальные grouped
guard timeouts при штатных 5 секундах; лимиты не увеличивались. Эти проблемы
не закрываются успешным CI/Device и не обозначены блокерами текущего P08.
Остальные BUG/GAP/DEC и критерии вне T11 не расширяются этим отчётом.

DEC-008 перечислял упаковку/версии, lifecycle, сетевой клиент/расписание,
права/принадлежность/сбои очистки и поставку/CI. Все эти технические решения
определены ADR-0087–0095 и подтверждены матрицей. После принятия отчёта
можно зафиксировать `DEC-008 resolved` вместе с итогом T11; пока он open.

Stable Actions из принятого main/tag, физический Galaxy A32/ARM64,
полная регрессия/память/производительность кандидата и отчёт готовности —
P09 и отдельный процесс выпуска. Их отсутствие не подменяется локальными
stable acceptance kits. P08.06 по очереди и ADR-0093 готовит поставку
без продвижения main, создания тега или публикации Release. GitHub Releases
здесь проверен как источник сведений обновления; новый выпуск не создан.

Следующий шаг — обычный docs PR в nightly. После применимого CI,
ревью без нерешённых замечаний и интеграции проверить неизменность scope,
затем записать P08.06 done, T11 passed, DEC-008 resolved и P08 done
со ссылкой на интегрированную ревизию. Если появится новый отказ, открыть
его отдельным малым шагом; до этой проверки текущие состояния не повышать.
После принятия P08 готов P09.01; его карточка/измерения ещё не начаты.

Пять правил AGENTS соблюдены в пределах этого сведения: обратные действия
и исключение cleanup сохранены; общий API человека/агента подтверждён;
agent/user/development/architecture docs согласованы; отдельные Windows/
Android доказательства и ограничения указаны; новых источников истины нет.
