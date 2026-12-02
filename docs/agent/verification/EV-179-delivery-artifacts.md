# EV-179 — Подготовка артефактов поставки P08.06

Дата: 2026-12-02. Реализация и локальная матрица проверены; реальный CI,
постоянные ключи и интеграция ещё не приняты. P08.06 `in_progress`.

## Карточка

```yaml
step: P08.06
base_revision: a9391a26a29c584d922f658e649fd2a233ae9826
branch: feat/p08-06-delivery-artifacts
goal: "Подготовить проверяемый комплект EXE/APK nightly/stable без публикации выпуска."
requirements: [T11, A11, A27, A37, A60, A63]
dependencies_evidence:
  - "P08.00: EV-168–171; protected nightly/main и source gate"
  - "P08.02: EV-174; установщик и чистая Windows"
  - "P08.03: EV-175; подписанные APK обоих каналов/ABI"
  - "P08.04: EV-176; проверки GitHub Releases"
  - "P08.05: EV-177–178; PR150/nightlya9391a2"
  - "P07.10: EV-165/nightlyea7df1d; матрица копий"
  - "P07.11: EV-166/nightlye8dad9d; отказ неподдерживаемой схеме"
scope:
  - "P08.06.1: лицензия, уведомления и включение в пакеты"
  - "P08.06.2: CI-комплекты, SHA/версии/каналы и контрольные суммы"
  - "P08.06.3: итоговый комплект и сведение T11 с явными границами"
checks:
  - "27 целевых tests/627 expect; comments/actionlint/shellcheck"
  - "UI/main, host/native Android, три браузера desktop/touch"
  - "EXE/APK обоих каналов, Android обеих ABI, чистая Windows и Device"
reverse_and_failure: "Закрытие/повтор лицензий, update/uninstall/reinstall; неверные происхождение/подпись/состав/версии отклоняются."
result: "Локальная матрица passed; .1/.2 verified, .3 ждёт принятого CI-комплекта. LOG-1037."
next: "Ревью diff, фиксация/CI/интеграция; отдельно реальный артефакт и постоянные signing prerequisites."
```

Родитель разделён до реализации. Три среза находятся в одной локальной ветке
по поручению всего P08.06; стек PR не создавался. Лицензионные данные
сгенерированы отдельно от ручного кода. Stable-тег/updater и детерминированная
линковка — необходимые исправления стыка поставки. Границы будущих PR — при ревью.

## Реализация

- Уточнена область LICENSE и включён полный текст CC BY-NC-SA 4.0.
  Пользовательские заметки исключены; сторонние компоненты сохраняют свои права.
- Каталог521 компонентов:357 Cargo,56 npm,108 Maven. Консервативный состав
  включает build dependencies, без утверждения о включении всего в каждый binary.
  Включены copyright/NOTICE, вложенные third_party_licenses.txt/json Google SDK,
  upstream supplements и источники MPL соответствующих версий. Неполное POM
  resolution, неизвестная лицензия, изменённые graph/POM/notices дают отказ.
  Повторная генерация дала те же байты; полный текст4,435,812bytes.
- Четыре общих текста входят в Vite assets, EXE/APK и внешний комплект.
  В настройках доступны offline; lazy load, ошибка/повтор, закрытие, ограниченная
  высота с прокруткой. HTTP разрешает только четыре фиксированных имени.
- Ручной Package artifacts имеет только contents/actions/checks read.
  Nightly требует текущий полный SHA nightly; stable — тег vX.Y.Z на принятом
  коммите main, package X.Y.Z.0. Четыре gates и полные три workflows проверяются
  на том же SHA; source перепроверяется после сборки. Нет Release/записи refs.
- Tools/actions закреплены. Android использует разные внешние ключи/отпечатки
  каналов без fallback, пароли не передаются компиляторам, временный ключ
  удаляется. Комплект: пакет + четыре legal text + manifest + SHA256SUMS.
  Receipts связывают SHA/tree, версию/канал/ABI, хеш и сертификат.
- Updater принимает stable vX.Y.Z как X.Y.Z.0 с исходным URL; прежние stable4/
  nightly4 и строгие условия сохранены. Production feed→storage→Service API
  и browser fixture v0.2.0 проверены.
- Windows использует /Brepro /INCREMENTAL:NO и Inno notimestamp.
  Окончательные binary и весь установщик при повторе побайтово одинаковы.

## Локальная проверка

Логи, fingerprints исходников, receipts, signing profiles, резервные копии
и снимки находятся в ignored docs/reports/p08-06/. Секреты и абсолютные пути
машины в общий отчёт не включаются.

| Проверка | Результат и границы |
| --- | --- |
| Целевые Bun tests |27 pass/0 fail/627 expect, пять файлов. Production HTTP transport, pagination/ref move, неверные receipts/хеши/состав и stale notices. unit-final-accepted.log |
| Host |578 Rust tests + отдельный1000-card probe passed;9 прежних ignored. Client28 tests/308 expect,11 отрицательных TS shapes, contracts/fmt/clippy/unsafe passed. product-host-final.log |
| Native Android x86_64 |576 tests + отдельный probe passed;9 прежних ignored. IPC/HTTP/CLI/contracts, host↔native TLS wrong-pin/persisted identity/bidirectional payload и pending pairing passed. product-android-native-final.log |
| UI/main |Полные lifecycle/maintenance/schema99/шесть cleanup-сценариев desktop/touch passed. Локально Node26.8.1 вместо закреплённого24. Прогон предшествовал окончательному каталогу/ограничению высоты/stable3; эти изменения проверены следующим прогоном. ui-main-resumed.log |
| Окончательные браузеры |Chromium156/Chrome158/Opera157: HTTP-хеш полного текущего текста, lazy load/failure/retry/close/reopen/layout и все шесть update-сценариев desktop/touch, URL v0.2.0 passed. Заново собранные fixtures из ui/src-tauri/target. current-browsers.log |
| Статические проверки |actionlint, shellcheck, comments563 sources, diff whitespace passed; регенерация byte-identical. actionlint-final.log, shellcheck.log, comments-final-accepted.log, notices-repeat.log |
| Комплекты |Windows2/Android4: ровно семь файлов, SHA-256/manifest/receipt согласованы. Production staging реальных dirty receipts отказал. acceptance_only/source_dirty=true, без фиктивного CI evidence. final-kits.json/log |
| Повторяемость |Windows binary/installer и два подписанных nightly x86_64 APK совпали побайтово. Повтор на этой машине, без утверждения о других toolchains/hosts. windows-deterministic-repeat.json, android-repeat.json |

Итоговые локальные версии nightly0.1.0.10/stable0.1.1.0 собраны с dirty diff
от указанной базы. Новый принятый SHA отсутствует. Android ключи только тестовые.
Комплекты нельзя объявлять выпускными или связывать с коммитным tree без diff.

| Пакет | SHA-256 |
| --- | --- |
| Windows nightly x64 |235b60f7f954237aeeb70826eea97da436f84b2760ef222e927483fc63cf3362 |
| Windows stable x64 |2092ffc7bd47cb08fb3f1282792987b746c4c7d5de7f48f2de84fbffdb5e558e |
| Android nightly x86_64 |2b882850bd5f7ab87d1978da3ec0ec90e7000f1cce2efa26e9d7352ac755605f |
| Android stable x86_64 |cda19c9208dcf42eb87111e9431cebe889a16d130cc91dae9212a9bb55fd22e2 |
| Android nightly aarch64 |30902bec975a1760d7b21a3941c06f3eba29d67ad14a0a52ff5044e0e11496aa |
| Android stable aarch64 |fdf884f9ce12638b1a43850d6bb72619b7428b183358a940487761403f6b607d |

### Чистая Windows

Выделенная Hyper-V Windows26H2 без SDK/VC runtime, обычная интерактивная
учётная запись, видимые мастера и Edge. Окончательные детерминированные пакеты:
per-user install, оба канала, update прежних nightly9/stable0, данные/очередь/
reload/exact replay, lifecycle после закрытия вкладки, изоляция origin/data,
downgrade и denied owner-control update/uninstall, удаление/переустановка
с сохранением, точные хеши legal files и offline UI/close/reopen passed.

Runner exit0/stderr0,502 экспортированных файла сверены SHA-256.
vm-verified/export-current.txt указывает на экспорт; VM штатно Off.
Программы и fixture OS secrets удалены, синтетические данные архивированы.
Прежний успешный VM-прогон сохранён отдельно как предварительный.

### Android Device

Android13/API33 x86_64, T3 Device/связанная команда agent-device для всех
запусков/нажатий/снимков/сетевых настроек. CLI — сборка/install/логи/native tests.

1. Исходный диагностический APK и все данные сохранены; packaged channels
   отсутствовали. Изолированный fixture дал доступ тестовому nightly;
   пространство/колонка/карточка созданы через Device UI, выбрана тёмная тема.
2. Airplane on/Wi-Fi off: окончательный nightly APK открыт в Files, системный
   update подтверждён вручную. До первого запуска все11 product files совпали.
   Карточка/описание, доступ, тёмная тема сохранены, версия0.1.0.10 показана.
3. Полные окончательные уведомления открылись offline и закрылись. Снимки
   android-card-after-update.png и android-final-notices-offline.png.
   Downgrade до nightly9 отказал без изменения всех product files.
4. Stable: светлое оформление/нет доступа и данных nightly. Update stable0→1
   сохранил собственные файлы и не изменил nightly. Полные лицензии доступны
   offline без настроенного доступа: android-stable-final-notices-offline.png.
5. Обе ABI/канала: manifest/identity/version/release/ABI, zipalign16KiB,
   один сертификат, v2/v3 и live notices passed. Физический ARM64 UI не проверен.
6. Тестовые приложения/собственный APK удалены после архивации; исходные APK
   и полный tar данных диагностического приложения имеют первоначальные SHA-256.
   Airplane off/Wi-Fi on восстановлены, adb shell UID2000, Device штатно Off.
   android-restored.json фиксирует cleanup.

### Сохранённые отказы

Первый UI/main остановился на fmt добавленной строки, после исправления прошёл.
Старый Gradle daemon после перезапуска не находил bun; локально использован
GRADLE_OPTS daemon=false без общей перенастройки/остановки чужих daemons.
Первая VM PowerShell Direct session оборвалась при загрузке; подготовка
продолжена в той же выделенной VM через Windows PowerShell5.

Промежуточные Windows binaries расходились в PE timestamps/debug GUID;
окончательная линковка дала равенство. Первый browser harness ошибочно запустил
старую fixture из root target; отказ сохранён, исправленный harness сверяет
HTTP-хеш до сценариев. Ранний неполный каталог/пакеты сохранены как промежуточные.

## Статусы и передача

Пауза LOG-1034/возобновление LOG-1035 сохранены в журнале; checkpoints и
исходные dirty snapshots проверены. EV-178 побайтово прежний. Все98 определений
и97 прочих состояний критериев сохранены; только A60 passed→partial по LOG-1036
до принятия нового updater в CI. T11/A11/A27/A37 partial, A63 passed в прежнем
охвате. Прежние BUG/GAP/DEC не закрыты этим локальным результатом.

.1/.2 verified — локальная реализация. .3 in_progress содержит завершённую
локальную матрицу и ожидание реального CI-комплекта. Постоянные signing secrets/
резервное хранение ключей, upload/download Actions и exact-SHA artifact не
проверены. Stable workflow требует разрешённый тег принятого main; искусственный
тег не создавался. Release/тег, продвижение main, P09/полный T11 не приняты.
Commit/push/PR/новый CI/merge не выполнялись; active_work null.

Пять правил AGENTS.md в проверенном охвате:

- Обратимость: раскрытие/закрытие/повтор, update/uninstall/reinstall и отказы
  проверены. Прежнее явное исключение окончательной очистки не менялось.
- Человек/агент: те же статические legal bytes и общий Service API updater;
  отдельной бизнес-логики/прямой записи агента в пользовательскую БД нет.
- Документация: user licenses/installation, agent release workflow,
  development packaging и ADR-0093/уточнение0090 обновлены.
- Паритет: Windows/Android x86_64 UI и обе Android ABI сборки проверены;
  физический ARM64/P09 остаются непроверенными.
- Единый источник: lockfiles/runtime graph→catalog→одни тексты UI/HTTP/пакетов;
  общие версии/каналы, provenance связан с receipts и SHA-256.

### PR review: сохранность уведомлений в Git

Полный staged diff выявил перенос четырёх CRLF внутри upstream legal texts:
при text/eol=lf индекс отличался от локального THIRD_PARTY_NOTICES.txt и
fresh checkout не прошёл бы verifyNotices. Для этого генерируемого файла
установлен -text; импортированные *.txt исключены из whitespace style check,
чтобы не переписывать upstream license text. После git add --renormalize
SHA-256 индекса и рабочего файла совпали. Экспорт полного индекса в отдельный
временный каталог: verifyNotices521 и девять packaging tests/85 expect passed;
полный staged diff --check passed. Пакеты и runtime bytes не изменены.

Пара статических снимков получена из base a9391a2 и окончательной оболочки:
Chromium156, светлая тема, viewport1280x900, пустой fixture, одинаковый участок
от «Оформление» до footer. Оба изображения просмотрены. Изолированная сборка
base успешна; capture scripts/data/images находятся вне репозитория.
