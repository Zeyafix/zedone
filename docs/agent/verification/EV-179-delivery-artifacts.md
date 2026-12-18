# EV-179 — Подготовка артефактов поставки P08.06

Принятый итог LOG-1178 — [EV-192](EV-192-delivery-summary.md):
P08.06/P08 done, T11 passed, DEC-008 resolved по полной матрице,
интегрированной PR168/nightly1f3ed99/equal checked tree после исходного
и edited docs CI11/required4/empty feedback. Runtime evidence прежний;
BUG-021/GAP-059/061, P09/physical ARM64/main/tag/Release не расширяются.
Ниже исторические checkpoints подготовки и приёмки.

Итоговое сведение LOG-1176 — [EV-192](EV-192-delivery-summary.md):
полная матрица P08.06/T11 и применимость прежних исходников проверены,
P08.06 verified локально. T11 partial/DEC-008 open/P08 in_progress до
CI/ревью/интеграции отчёта. Три actual75 комплекта и сохранённые Windows/
Android доказательства повторно проверены; новых runtime/Package runs нет.
Ниже сохранена полная история подготовки и приёмки.

Текущий итог LOG-1174: отчёт [EV-191](EV-191-current-delivery-acceptance.md)
принят PR167/nightly96b41e6 с равным checked tree после docs CI11/required4
и пустого feedback. P08.06.3 done, ветка удалена. Source-specific packaged
результаты LOG-1171/1172 прежние; новых runtime нет.
Полное сведение T11/P08.06 ещё отдельно, T11 partial/P08 in_progress.
Ниже предыдущие checkpoints.

Текущий итог LOG-1171 — [EV-191](EV-191-current-delivery-acceptance.md):
actual nightly75/source2e970aa, source CI39/required4 и Package4/три kits,
Windows clean VM757 hashes/22 events/runner0/stderr0 и Android13 actual75
manual update/legacy-journal refusal/confirmed cleanup/retry/setup/card reverse/
restart/pure fresh install verified локально. Стенд Off/очищен; P08.06.3
verified, итоговая интеграция docs впереди, T11 partial/полный P08 не принят.
Ниже исторические checkpoints; прежние artifacts не выдаются за текущие.

Текущий срез LOG-1168: P08.07/PR166 принят в nightly2e970aa, GAP-060
resolved. P08.06.3 возобновлён; рабочая карточка и оставшаяся матрица —
[EV-191](EV-191-current-delivery-acceptance.md). Нужен актуальный actual Actions
комплект с setup; прежний nightly15/source9ad3683 не содержит этой функции.
T11 partial, полный P08/P09/Release не приняты. Ниже исторические checkpoints.

Текущий дополнительный срез EV-182/LOG-1095–1096: actual source9ad3683
Windows tray/CLI/Chrome/Opera и двусторонний release APK обмен/restart/reverse
приняты, A11/A27/A37 passed. T11 partial/P08.06.3 blocked на GAP-060:
первоначальная настройка доступа без fixture отсутствует на обеих платформах.
Следующий P08.07.1; GAP-061 локальные guard5s timeouts отдельно. P08/P09,
stable Actions/main/tag/Release не приняты; ниже исторические checkpoints.

LOG-1093: FIX.16 принят PR157/nightly7cb2ad2 после двух полных CI37/required4
и пустого feedback; GAP-059 resolved только в scope helper, [EV-181](EV-181-android-text-input.md).
Точный исходный WebView timing неизвестен; BUG-021 not_reproduced/открыт,
P08.06.3/full P08/P09 отдельно. Ветка сохранена, active_work null.
Ниже исторические checkpoints.

Текущая точка LOG-1087: продолжение приёмки в отдельной
fix/gap-059-android-input от nightly9eb1f7a, [EV-181](EV-181-android-text-input.md).
Три сохранённых actual kits/13 evidence hashes reverified; новый Device
nightly15 exact Markdown/restart/reverse/history/shared API passed.
Две signing copies/portable restores приняты LOG-1073. FIX.16 verified
локально, новый native-helper CI/интеграция pending; BUG-021 not_reproduced/
открыт. P08.06.1/.2 done, .3/родитель/full P08/P09 не закрыты. Device Off,
original APK/25 files restored, own nightly removed, active_work null.
Ниже исторические checkpoints, новые результаты и ограничения — EV-181.

Текущая точка LOG-1075: PR155/headab25a70 → nightly1a6f7c6/tree84204267
равны, full routed11:7 success/4 expected skips/required4 и feedback пуст.
Две independent signing copies/оба portable restore/cleanup и actual3
nightly15 kits/Windows/Device source9ad3683 приняты. Backup prerequisite
выполнен; остаётся BUG-021 startup root cause, full P08/P09/Release открыты.
Active_work null; final checkpoint records локальные после merge.
Ниже исторические checkpoints.

Текущая точка LOG-1073: две независимые physical signing copies приняты:
оба канала в encrypted archive, readback3 files на обоих носителях равен;
fresh second restore10 files без DPAPI/DER/exportcert/certreq passed.
Original signing files/первая копия прежние, temporary plaintext/secret
file удалены. Backup prerequisite выполнен; остаётся BUG-021 root cause.
Actual source9ad3683/3 kits/Windows/Device и PR154/nightly71c5c40 прежние;
full P08/P09/Release не приняты. Ниже исторические checkpoints.

Текущая точка LOG-1072: PR154/head27c9e18 → nightly71c5c40/equal tree73b06dee,
full routed11/required4 success и feedback пуст. Второй physical USB copy
и3-file readback passed; fresh portable restore pending прежнего archive
password через private card. Actual3 kits source9ad3683 прежние, full P08/
BUG-021 root cause/P09/Release не приняты. Ниже исторические checkpoints.

Текущая точка LOG-1070: actual [Package artifacts47063608077](https://github.com/Zeyafix/zedone/actions/runs/47063608077)
nightly0.1.0.15/source9ad3683 attempt1 SUCCESS. Все3 скачанных комплекта
verified; обе APK source-clean/permanent signing/ABI/manifest. Windows
runner0/stderr0/19 events/585 guest hashes; Device manual13→15/11 files
unchanged/card/dark/restart/restoration passed. FIX.13 done/BUG-020 resolved,
P08.06.2 done; .3/родитель pending второй USB/BUG-021 root cause. Physical
ARM64/stable actual/tag/main/P09/Release отдельно; все критерии прежние.
Полный accessibility snapshot большого license text не принят; text
виден визуально, relaunch восстановил snapshot. Ниже исторические checkpoints.

LOG-1067: [PR153](https://github.com/Zeyafix/zedone/pull/153) integrated
nightly9ad3683, checked head56d4131/tree2c15fbb равны, full CI36 SUCCESS/
1 expected skip/required4 и feedback пуст. FIX.14 diagnostic done, BUG-021
root cause открыт; FIX.13/BUG-020 ждут actual clean staging. Продолжение
feat/p08-06-actions-verification: post-merge CI9ad3683 pending перед
actual nightly0.1.0.15. Все критерии прежние, полный P08/P09 не принят.

Текущая точка LOG-1064: исходный PR153 CI/recovery не принят. FIX.14 verified
локально только как безопасная startup-диагностика; исходный25s Rust-host
failure не воспроизведён и не объявляется исправленным. Baseline3 suites/
instrumented deletion/native observer/unit tests/restoration passed, Device
Off. BUG-021/root cause и BUG-020/actual artifacts открыты; новый head CI впереди.

LOG-1058 / 2026-12-03: FIX.13 продолжен, подготовка коммита/PR в
feat/p08-06-usb-actions от неизменного origin/nightlyba9b089. Новый CI/
интеграция/actual artifacts ещё не приняты. Предыдущие результаты ниже.

Текущая точка LOG-1057: первая независимая USB-копия с переносимым recovery
принята, второго носителя нет. Post-merge CI ba9b089/37 outcomes/required4
принят. Actual Package artifacts46905970392 failure: Windows artifact/полная
clean-VM матрица passed, оба Android build/sign passed, staging правильно
отказал dirty gradlew. FIX.13 executable100755/LF verified локально,22 tests/
323 expect/comments563/diff checks passed; BUG-020 открыт до нового CI/
интеграции/actual run. Все критерии прежние. Device/VM Off, active_work null.
Ниже исторические checkpoints.

Текущая точка LOG-1055: feat/p08-06-usb-actions от nightlyba9b089. Одна
независимая USB-копия обоих ключей с переносимым recovery проверена;
второго носителя нет. Post-merge CI37/required4 принят на том же SHA.
Настоящий Package artifacts46905970392/nightly0.1.0.14 выполняется;
его результат/скачанные комплекты ещё не приняты. P08/P09/Release прежние.
Ниже предыдущие checkpoints.

Дата: 2026-12-02. PR152 принят в nightlyba9b089 с checked head93babbc
и тем же tree. Полный CI37:36 SUCCESS/1 expected skip, required4 SUCCESS;
feedback пуст. P08.02.4/FIX.11/FIX.12 done, BUG-017/018/019 resolved в scope;
A29/A42/A57/A63 снова passed. Feature удалена local/remote/tracking.
P08.06 in_progress: USB-копии/переносимое recovery ключей и настоящий Actions
комплект ещё впереди. Итоговые записи локальные; post-merge CI не принят.
LOG-1053; последние результаты ниже. Предыдущие checkpoints исторические.

Исторический принятый срез: реализация, локальная матрица и platform CI приняты;
[PR #151](https://github.com/Zeyafix/zedone/pull/151) интегрирован в nightlyd35da82
с тем же tree, что checked headfd0b317. Все37 checks/required4 SUCCESS,
feedback пуст. Реальный Package artifacts и постоянные signing prerequisites
не приняты. P08.06 `in_progress`, .1 done, .2 verified, .3 in_progress.

Итог LOG-1042: host46835690425 attempt1, Android46835690256 attempt2,
environment46835690220 attempt1 completed/success. Metadata/jobs/полные ZIP logs
и хеши сохранены в ignored reports/p08-06/integration, исходные отмены и15m
timeout — там же и wake1/wake2. Feature удалена local/remote/tracking;
main/tag/Release/P09 прежние. A60 снова passed, прочие97 states и98
определений прежние. Итоговые journal/queue/EV records локальные без нового
commit/push; post-merge CI не принимается. Далее — постоянные keys/backups/
secrets и настоящий Actions-комплект; stable требует отдельного разрешённого
тега main. Нижние сведения о паузе/локальной приёмке — исторические срезы.

## Продолжение P08.06 — LOG-1043–1049

```yaml
step: P08.06.3
base_revision: d35da82307590c61f02d70bfd1e2d1b66b881f92
branch: feat/p08-06-signing-acceptance
goal: "Принять постоянную подпись и настоящий Actions-комплект в оставшемся охвате P08.06."
scope: ["FIX.11: корректное завершение replay в CI-тесте", "P08.02.4: default копий рядом с EXE", "P08.06.2/.3: подпись/резервирование/комплекты"]
checks: ["источник и полный CI того же SHA", "подпись и восстановление резервной копии", "upload/download и проверка трёх комплектов", "применимая Windows/Device матрица"]
reverse_and_failure: "Не заменять прежние ключи; исходные пакеты/данные сохранять; отказы CI/подписи фиксировать, gates не обходить."
result: "FIX.11/P08.02.4 verified locally; host582/native580 + probes, shell25, final13/1.3.0 Windows583 hashes/Device and6 acceptance kits passed. Permanent signing ready; USB recovery/actual Actions/new CI integration pending."
next: "Ревью/фиксация FIX.11/P08.02.4, CI и интеграция того же SHA; независимые копии ключей после подключения двух флешек; настоящий Package artifacts."
```

Историческая карточка реализации ниже сохранена с прежней базой и результатами.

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
result: "PR151/headfd0b317 → nightlyd35da82, CI37/required4 SUCCESS; .1 done, .2 verified, .3 ждёт настоящего Actions-комплекта. LOG-1042."
next: "Постоянные signing prerequisites с резервным хранением; затем реальный Actions-комплект без публикации Release. Stable требует отдельно разрешённого тега main."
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

## FIX.11 — завершение replay перед навигацией в приёмочном тесте

Post-merge host run46840294602/Windows shell143318983782 упал на pending1
вместо0, строка122. Исходные metadata/jobs/log/SHA-256 сохранены в ignored
reports/p08-06-continuation/post-merge-ci. Inspect после потерянного ответа
уже показывает completed; ожидание этого текста не ждало повторную доставку.

Причинный red: исходный тест с задержкой replay1500ms на той же fixture
получает completed1/pending1 до нажатия и исходный отказ после навигации.
Исправление: ждать скрытия кнопки replay после завершения обработки, затем
выполнять прежние проверки. Задержка сохранена в тесте, чтобы гонка не
скрывалась быстрым ответом. Проверки/тайм-ауты не ослаблены, продукт не менялся.
Chromium/Chrome/Opera: по6 сценариев desktop/touch, всего18 passed.
Red/green и снимки — reports/p08-06-continuation/cleanup-race-*.

Историческая граница LOG-1044: постоянные ключи ещё не созданы; разработчик не располагает сведениями о них.
Место независимого резервирования выясняется. Копии ключей не относятся
к пользовательской папке копий пространств. Product backup root не менялся:
по умолчанию он рядом с SQLite в каталоге данных, отдельно от программы;
смысл уточнения разработчика о корне ожидает ответа.

## P08.02.4 и постоянные ключи — checkpoint LOG-1046/1047

По уточнению разработчика installer создаёт Backups рядом с EXE своего
канала; старые папки и пользовательский выбор сохраняются. Общая Location
хранит default_root, runtime и Maintenance retry передают одну конфигурацию.
Штатный API выполняет явный перенос/возврат с сохранением копий и чужих файлов.
ADR-0094 и product/user/agent/development docs описывают новое требование.

Проверено: storage12/1 прежний ignored (3 новых), shell25 (2 новых), shell
clippy, native Android579/9 прежних ignored + isolated search probe, contracts/
unsafe и host↔native TLS/pending pairs. Полные host/UI/main и финальные пакеты
ещё проверяются. UI Node26 вместо закреплённого24 ограничивает локальное
соответствие CI, как в прежней матрице; CI не заменён этой проверкой.

Разные постоянные JKS nightly/stable созданы по указанным разработчиком путям,
RSA3072/10000days. Пароли random256bit защищены Windows DPAPI CurrentUser;
каталог имеет owner/SYSTEM-only ACL. Export DER и certreq после DPAPI recovery
проверены для обоих ключей. Шесть repository secrets переданы stdin без логов,
четыре variables прочитаны обратно и совпали с профилями. GH secret readback
подтверждает имена, не содержимое; реальная CI-подпись ещё не проверена.

Разработчик подключит две флешки позже. Нужны независимые копии и переносимый
защищённый способ восстановить оба пароля: DPAPI-файл не подтверждает recovery
на другой машине. Локальное хранение не закрывает эту часть P08.06.
Machine metadata и evidence — ignored reports/p08-06-continuation; private
material остаётся вне репозитория. Публикация Release/тега/main/P09 отдельно.

## Заключительное ревью — LOG-1048

Предварительный срез nightly12/stable1.2.0 проверен: host581+probe/native579+probe,
shell25, UI/main,18 browser cleanup cases; подписанные APK обеих ABI и оба EXE,
побайтовые повторы. Чистая Windows runner0/stderr0,588 файлов guest→host SHA-256
совпали; VM Off. Исходные PS disconnect и debug-fixture exit53 сохранены отдельно,
исправленный static CRT helper прошёл без смены assertions. Device manual update
сохранил11 product files до запуска, карточку/описание/доступ/dark theme; чужая
подпись и downgrade отказали без изменений. Stable fresh изолирован.

Ревью выявило BUG-018 в локальной реализации: пропавший legacy root мог считаться
новой установкой. Причинный red сохранён; default_root/наличие авторитетной политики
теперь удерживают прежний адрес даже без папки. Рабочая модель доступна, перенос
отказывается без изменения версии, после возврата папки проходит. Дополнительный
случай — relocation заданного default до первой копии. Catalog13 passed/1 ignored.

После этого изменения предварительные комплекты не являются окончательной
приёмкой нового источника. Новые nightly13/stable1.3.0 собираются заново;
полные host/native runtime и применимая матрица повторяются. Доказательства
и исходные отказы — ignored reports/p08-06-continuation. Независимые копии
ключей/настоящий Actions-комплект/CI-интеграция ещё не приняты.

## Окончательный локальный результат — LOG-1049

Окончательный runtime после BUG-018 заморожен и сверён по12 SHA-256;
источник — dirty worktree от d35da823, не новый принятый CI SHA. Host582 и
native Android580 passed, отдельно по1 isolated search probe; штатные ignored
сохранены. Contracts/types, native TLS/pending request pairs, shell25/clippy,
fmt/comments563/notices521 passed. Полные UI/main и18 browser cleanup cases
прошли до последнего backend-only edge; новый edge повторён host/native и
в реальном EXE. Node26 вместо закреплённого24 — ограничение локального UI/CI.

Nightly0.1.0.13/stable0.1.3.0: два EXE и четыре APK x86_64/aarch64, реальные
разные постоянные сертификаты совпали с профилями. Повтор EXE/APK одинаков
побайтово. Шесть комплектов, каждый из7 файлов, verified; все явно
acceptance_only/source_dirty=true. Negative production staging отказал из-за
dirty checkout. GitHub upload/download и exact-SHA Actions gates не проверены.

Чистая Windows8CPU/16GiB без SDK/VC runtime: обычный vmtester, видимые мастера
и Edge, оба update/лицензии offline, exact replay/изоляция, пропавшая старая
папка без fallback, явный API перенос с точными хешами/чужими файлами,
отказы owner/downgrade, uninstall/reinstall и fresh Backups passed.
Runner0/stderr0,583 файла guest-source→host SHA-256 verified. Raw cold-start
shutdown/ранний PS session отказ сохранены; guest штатно выключен изнутри,
загружен заново и прошёл неизменённые assertions. VM Off.

Device nightly12→13 через Files:11 файлов до запуска одинаковы; downgrade
отказал и сохранил11 файлов. Карточка/описание/доступ/dark theme/version13
подтверждены UI. Stable1.2→1.3 сохранил8 файлов до запуска;11 nightly файлов
прежние после установки и UI stable. Свои каналы/два download APK удалены
после архивирования; diagnostic APK/product tar SHA-256 прежние, adb uid2000,
Device Off. Harness неверно ожидал физический старый APK по записи Files:
старые entries всё ещё видны при пустом physical Downloads, прежние cleanup
scripts фиксируют удаление этих fixtures. Physical baseline Downloads не
снимался, external восстановление и полная byte-preservation не заявляются.

Ключи по заданным разработчиком путям и repository settings готовы в охвате
LOG-1046/1047; реальные APK signatures проверены. Нет независимых копий и
переносимого recovery паролей: ждём две флешки. Actual Actions signing/три
комплекта одного channel run, новый CI/ревью/интеграция, stable main/tag,
Release и P09 остаются отдельными незавершёнными условиями.

P08.02.4/FIX.11 verified, P08.06.3/родитель in_progress; BUG-017/018 пока
in_progress. A29/A42/A57/A63 partial до новой CI-интеграции. Все98 определений,
94 прочих состояний и84 исходных issue rows сохранены. Active_work null;
commit/push/PR/новый CI/refs/release отсутствуют. Пять правил AGENTS проверены:
обратная смена/отказы/reinstall; общий API человека/агента; документация;
Windows/native Android/Device с physical ARM64 отдельно; одна Location,
авторитетная политика копий и pinned signing profiles без второго источника.

Ignored evidence: reports/p08-06-continuation/final-verification.json,
final-kits.json, vm-final/verification.json (583 hashes),
android-final-restoration.json, final-runtime-fingerprints.json и raw logs.
Следующий конкретный шаг: ревью/фиксация локального diff и полный CI того же
SHA перед настоящим Package artifacts. Носители для независимых копий
подключает разработчик позже; этого ожидания локальное хранение не закрывает.

## PR и условная интеграция — LOG-1050

По поручению разработчика подготовлены PR в nightly, полный CI/feedback и
merge/delete при успехе. Повторная сверка12 source fingerprints с матрицей
LOG-1049 прошла; новые runtime changes не внесены. Коммиты разделяют FIX.11,
P08.02.4 и документацию приёмки. Visible UI/layout не меняются.
До завершения точного CI и ревью локальные статусы не повышаются;
независимые USB-копии ключей/actual Actions package/P09 остаются открыты.

## PR152: готовность формы выбора — LOG-1051

Первый headf9b3f4d не принят: Windows shell143488105919 упал на setChecked
рабочего выбора в touch, после4 успешных cleanup cases. FIX.11 replay wait
прошёл. BUG-019/FIX.12: перед выбором после refresh/cancel теперь ожидаются
ready connection, updates panel aria-busy=false и enabled fieldset. Read-only
updates inspect задержан1500ms. Нет новых force/retry, ослабленных assertions
или увеличенных тайм-аутов; пользовательский UI/продукт не менялись.

Chromium6/Chrome6/Opera6 passed; comments563/diff --check passed. Delayed
baseline6 также passed, controlled red не получен; CPU4 дал другой timeout
на visibility replay, не доказал CI root cause. Исходные логи/trace сохранены;
reflow/readiness — inference. Принимается только полный новый CI того же head.
Все11 остальных frozen runtime fingerprints совпали с LOG-1049; повторные
пакеты/Device/VM для test-only правки не требуются. BUG-019 in_progress,
FIX.12 verified локально. Merge/delete ждут полного CI и пустого feedback.

## Recovery подготовки CI — LOG-1052

PR body edited после push93babbc отменил первые same-head runs по concurrency.
Исходные aggregate failure содержат RESULT cancelled; сохранены полные ZIP
logs/metadata/SHA-256. Replacement host46893740398: Windows prototype-ui
143504830294 превысил20m на setup; bun install597.32s, тесты не достигнуты.
Annotation подтверждена, прежний неизменённый prototype job143488105889
прошёл за5m12s. Один targeted recovery на том же head принят (accepted1/limit1),
код/assertions/timeout20m не менялись. Реальный scope повторных jobs и полный
итог нужно сверить перед merge; Android pairing-tags пока pending. Нового
commit/push из-за progress records нет; merge/delete ещё не выполнены.

## Интеграция PR152 — LOG-1053

Checked head93babbc46f0b191f453c2924504b83df9cfbc882 принят в nightly
ba9b0899d80fa67fd9f55c5e431c2a9ae36933f8; parentsd35da823/93babbc и одинаковый checked
tree52f0236fc6dd1e7280dc2b6dce9dafbf7d7ab1f7 сверены. Feature удалена local/remote/tracking,
local nightly=origin/nightly; обе dirty записи сохранены побайтово, main прежний.

Полные37 outcomes:36 SUCCESS/1 expected legacy skip, required4 SUCCESS,
pending/failed0. Host46893740398 attempt2, Android46893740427 attempt1,
environment46893742192 attempt1 SUCCESS. Полный feedback пуст без pagination.
Metadata/jobs/ZIP logs/SHA-256 включают принятые runs, первоначальный f9b3
отказ, cancelled edited runs и timeout Windows setup. После targeted recovery
GitHub переиздал14 IDs, но timestamps и ZIP доказывают повтор только2 jobs:
prototype-ui и Windows aggregate; остальные12 retained из attempt1. Оба
shell suite logs содержат6 cleanup passes. Источник/assertions/20m неизменны.

P08.02/.4/FIX.11/FIX.12 done, BUG-017/018/019 resolved в проверенном scope.
Для BUG-019 сохраняется inference: точного локального red нет, принят новый
readiness guard с локальными18 cases и полным CI. A29/A42/A57/A63 passed;
все98 definitions/states и84 прежних issue rows сохранены. Пять правил
AGENTS подтверждены LOG-1049/1051/1053 в применимом scope.

P08.06/.3 in_progress: независимые копии ключей на двух флешках с переносимым
восстановлением паролей, actual Package artifacts/signing/upload/download
ещё не приняты. Новый post-merge CI не проверен; Release/tag/main/P09 отдельно.
Active_work null; итоговые journal/queue/EV локальные без нового commit/push.
Следующее условие Package artifacts — успешный CI нужного nightly SHA.

## USB recovery и post-merge CI — LOG-1054/1055

```yaml
step: P08.06.3
branch: feat/p08-06-usb-actions
base_revision: ba9b0899d80fa67fd9f55c5e431c2a9ae36933f8
goal: "Проверить независимое переносимое резервирование подписи и настоящий nightly Actions-комплект."
scope: ["USB recovery nightly/stable без смены ключей", "post-merge CI и upload/download точного SHA", "сведение фактической приёмки и документации"]
checks: ["readback/hash/ошибочный пароль/повреждённый архив", "restore без DPAPI, DER и certreq обоих ключей", "source CI и три подписанных/проверенных комплекта"]
reverse_and_failure: "Новая папка USB; исходные ключи/пакеты/данные не заменяются; отказ не обходится, удаление копии не отзывает ключ."
result: "Первая USB-копия и post-merge CI passed; настоящий Package artifacts выполняется; второго носителя нет."
next: "Проверить завершение Actions46905970392 и скачать/проверить все три комплекта."
```

Переносимый OpenPGP/AES256 архив включает JKS/относительные профили/сертификаты,
оба пароля каждого канала и отдельный verification script. Пароль архива получен
защищённой формой; снаружи только encrypted archive/SHA256SUMS/README. USB readback
SHA-256 совпал;10 восстановленных файлов/хеши, оба DER и keytool certreq passed
без исходного DPAPI. Неверный пароль и изменённый ciphertext отклонены.
Временные открытые файлы/полученные файлы паролей удалены, исходные signing
files неизменны. Первоначальный GPG Windows/MSYS path отказ сохранён; исправлен
только локальный runner. Machine metadata/пути/логи остаются ignored reports.
Вторая папка одного USB не считается независимым носителем; второго USB нет.

Post-merge sourceba9b089/tree52f0236 принят штатным deliverySource:
host46899671456, Android46899671638, environment46899672032, все attempt1
completed/success. Полные37 outcomes36 SUCCESS/1 expected legacy skip,
required4 SUCCESS; metadata/jobs/ZIP logs сохранены локально. Package artifacts
46905970392/nightly0.1.0.14 запущен без Release/тега/main; результат ожидается.
Все98 criterion definitions/states и прежние issue rows пока сохранены.

## Actual artifacts и FIX.13 — LOG-1056/1057

Ветка feat/p08-06-usb-actions, база nightlyba9b089. Actual Package artifacts
[46905970392](https://github.com/Zeyafix/zedone/actions/runs/46905970392)
attempt1 завершился failure: source и Windows success; обе Android ABI build/
sign success, затем source recheck success и dirty-source staging refusal.
Оба receipts содержат только изменённый gradlew в source_status. Исходные
metadata/jobs/artifacts/full ZIP logs/job logs/receipts сохранены локально.
Ни одна APK не загружена в Actions, новый actual Android UI не принят.

FIX.13 сохраняет wrapper в Git100755 с прежним blob и закрепляет LF.
Первичный published Tauri CLI2.12.4 ensure_gradlew добавляет executable bits
на Unix и нормализует CRLF; новый metadata contract тест получил ожидаемый
red100644 и green после исправления.22 целевых tests/323 expect, comments563,
staged/unstaged diff checks passed. Нативная Linux-приёмка исправления ещё не выполнена;
новый полный CI/интеграция/actual nightly run впереди.
Dirty-source guard не фильтруется и не отключается, receipt не редактируется.
FIX.13 verified локально, BUG-020 in_progress; все98 критериев прежние.

Actual Windows artifact ba9b089/nightly0.1.0.14 принят по outer SHA256 digest
GitHub, точным7 файлам, source/tree/clean flags/лицензиям. Unchanged full clean
Windows runner с actual nightly14 и локальным stable1.3 companion: exit0,
stderr0,19 events,588 guest→host file hashes совпали. Update/lifecycle/replay/
legacy missing folder/API transfer/отказы/uninstall/reinstall/fresh Backups/
offline licenses passed. Это не actual stable Actions и не полный success run.
Предтестовый cold-start snapshot delay/session refusal сохранены, VM Off.

Device baseline до/после совпал: исходные local APK/product bytes и physical
Downloads hashes прежние, nightly/stable отсутствуют. Новая установка/UI не
выполнялись из-за отказа staging; Device Off. Первая независимая USB-копия
оба ключа/readback/restore без DPAPI/DER/certreq/wrong password/corruption
passed; второго физического носителя нет. Все private materials/raw logs/
machine paths остаются только вне Git/в ignored reports/p08-06-usb-actions.

Следующий шаг: ревью/фиксация подготовленного FIX.13, новый полный head CI и
интеграция в nightly перед новым Package artifacts. Тексты commit/PR готовы;
commit/push/PR/merge/main/tag/Release/P09 не выполнены. Active_work null.

## PR153 — LOG-1059

Commit e5ca72e156e00259337c691f71601a008c7725b8, [PR153](https://github.com/Zeyafix/zedone/pull/153)
в nightly.7 согласованных файлов; wrapper blob прежний, mode100755/LF.
22 tests/323 expect/comments563/diff/privacy/audit98 definitions/states и
87 прежних issue rows passed. Title/body/ветки/SHA прочитаны обратно; полный
начальный feedback пуст, без pagination. Host47046491897, Android47046491900,
environment47046491933 выполняются; полный успех/интеграция/новый Package
artifacts ещё не приняты. FIX.13 verified, BUG-020 in_progress, критерии прежние.

## FIX.14 — LOG-1063/1064

PR153 attempt2 реально повторил pairing-tags и зависимый aggregate;
остальные18 Android jobs сохранили исходные timestamps. Первые2 tag fixtures
passed/restored, третий --tags-deletion failed initial Android Rust host
readiness до tag assertions. Full attempt2 logs/metadata/annotations/hash
сохранены. Same-head retry больше нет, причина старта неизвестна.

Локально original runner3 suites и instrumented deletion через Device passed
с полной очисткой и SHA restoration. Исходный CI failure не воспроизведён.
FIX.14 failure-only снимок ограничен2s/500ms per observation, классифицирует
process/marker/failed/public/namespace без значений/секретов/raw stderr.
Исходная ошибка сохраняется даже при observer/report failure или late ready.
25s wait/predicate/selectors/lifecycle/cleanup/tag assertions/workflow15m
сохранены, product runtime/release code прежний.7 tests/35 expect, combined
29/358, comments565 и native synthetic read-only observer230ms passed.
Success path не запускает диагностику; marker/Downloads/APK/product baseline
после4 fixtures прежний, Device Off. Новый CI/интеграция впереди; FIX.14
verified в диагностическом scope, BUG-021/root cause остаётся in_progress.

## PR153 head56d4131 — LOG-1065

FIX.14 опубликован commit56d4131d97c317f54df44c33653e13559dc0c37e,
8 файлов; финальные29 tests/359 expect, diagnostic7/36, comments565 и
staged diff/privacy passed. Исходные25s/15m/predicate/selectors/cleanup
не менялись. Missing classification требует exit1; unknown command errors
не принимаются за missing. Native baseline3/instrumented deletion и observer
230ms подтверждают локальный диагностический scope; CI root cause не найден.
Title/body/SHA/base прочитаны обратно, полный feedback пуст. После edited
event зарегистрированы replacement47055717391/47055717490/47055717445;
их success/интеграция/actual artifacts ещё не приняты. Старые e5ca72e
failures сохранены, BUG-020/021 открыты, критерии прежние. Device Off.

## Интеграция PR153 — LOG-1067

Merge9ad368354b8bb24e0e71a0fec9896b3ad481911c, parentsba9b089/56d4131,
tree2c15fbb014e7426784d91c2f10de42870c916f18 равен checked head. Все37
latest outcomes:36 SUCCESS/1 expected legacy skip, required4 SUCCESS;
pending/failed0 и полный feedback пуст без pagination. Replacement3
workflows attempt1 success; полные logs/metadata/hash сохранены рядом с
первыми e5ca72e failures и edited/concurrency cancellations56d4131.
Raw API74 rows не смешиваются с37 latest-per-name; все4 selected gates
принадлежат принятому replacement. Новые тесты подтверждены в Linux/Windows logs.

FIX.14 done в диагностическом scope; BUG-021/root cause in_progress. FIX.13
metadata source/CI/integration accepted, source-clean actual APK staging ещё
не принят. Ни один из98 criterion states не расширен. Новый branch
feat/p08-06-actions-verification от merge SHA, dirty journal/EV bytes
сохранены; local nightly=origin/nightly, main прежний, старый feature retained.
PR watch завершён. Post-merge CI9ad3683 выполняется; actual nightly0.1.0.15
потребует его успеха по штатному deliverySource, затем verify3 kits/Device.
Одно USB recovery принято; второй носитель/P08/P09/Release отдельно.

## Post-merge finalization timeout — LOG-1068

Android47059229674 attempt1 merge9ad3683:18 jobs success, pairing-tags
15m cancelled, dependent aggregate failure. Полные logs/annotations
сохранены: все3 tag suites и3 SHA-restorations passed, probe cleanup passed;
лимит сработал после runtime при job finalization. Startup BUG-021 не
воспроизведён. Один recovery failed jobs запрошен на том же SHA без
изменения кода/проверок/25s readiness/15m. Пока pending; actual Package
artifacts не запускался и не принят. Критерии/проблемы прежние.

## Actual nightly0.1.0.15 запущен — LOG-1069

Exact merge9ad368354b8bb24e0e71a0fec9896b3ad481911c/tree2c15fbb принят
полным CI37:36 SUCCESS/1 expected skip/required4. Host/environment attempt1,
Android attempt2;18 retained jobs timestamps равны, recovered tags715s
success. Полные accepted logs и исходный finalization timeout сохранены.
[Package artifacts47063608077](https://github.com/Zeyafix/zedone/actions/runs/47063608077)
dispatched nightly0.1.0.15 после штатного deliverySource; source job success,
3 package jobs pending. Состав/чистый источник/подпись/actual UI ещё не
приняты. Device synthetic configured13/card/dark/11-file snapshot готов;
чистая Windows готовится. BUG-020/021/критерии прежние, второй USB отсутствует.

## Actual Actions nightly0.1.0.15 — LOG-1070

Source9ad368354b8bb24e0e71a0fec9896b3ad481911c/tree2c15fbb. Run47063608077
attempt1 success,4 jobs success. Полный latest SHA41:40 SUCCESS/1 expected
skip (37 CI +4 packaging), pending/failed0. Все3 GitHub ZIP digest/size
проверены,7 flat files/manifest/source/check IDs/clean flags/4 legal payloads
штатным verifyArtifact. Обе APK pinned permanent nightly signer/v2/v3/
16KiB/version/application ID/ABI/release manifest passed; local accepted
stable matrix прежняя, stable Actions/main/tag отдельно. FIX.13 done,
BUG-020 resolved; P08.06.2 done в этом workflow/signing scope.

Actual Windows15 в чистой Windows без SDK/VC runtime, обычный headed user:
19 events/exit0/stderr0,585 guest→host SHA-256 files passed. Оба канала
(local stable1.3.0 companion), update/data/queue/replay/lifecycle, исчезнувшая
legacy folder, общий API transfer копий, отказы/чужие файлы, uninstall/
reinstall/fresh default Backups и legal UI. Переданный installer SHA совпал.

Device manual Files update synthetic configured nightly13→15 установил
exact Actions APK. Все11 product hashes до первого запуска прежние; UI
card title/description/dark/version15/restart passed. Текст notices визуально
открыт, но полный accessibility snapshot большого текста не принят:
settle stalled/6 nodes; collapse тем же Device CLI и relaunch восстановили
обычный snapshot. Initial user access setup не проверялся. Свой APK удалён
через Files, свой nightly uninstall, исходные APK/product/physical Downloads/
Files permission/adb UID прежние, staging отсутствует. Device/VM Off.

Результаты/metadata/raw logs/hash manifests/изображения в ignored reports;
публичные claims ограничены проверенным scope. Пять правил AGENTS подтверждены
LOG-1070. Все98 criterion definitions/states и87 прежних issue rows сохранены.
P08.06.3/родитель остаются in_progress: второй независимый USB пока не указан,
BUG-021 startup root cause открыт. Physical ARM64 runtime/stable actual
Actions/main/tag/Release/P09 не расширены.

## Публикация итоговых записей — LOG-1071

[PR154](https://github.com/Zeyafix/zedone/pull/154), head27c9e18f0726441cf08eda9b0db85e11b4308926,
feat/p08-06-actions-verification → nightly. Только3 agent docs; staged
review/audit98/87/1020/diff/privacy/noreply passed. Body/head/base/credit
прочитаны обратно, behind0/mergeable и полный feedback пуст. Initial
routed CI11:6 success/4 expected skips/1 required pending; required3/4
success. Full source/artifact evidence остаётся9ad3683/run47063608077.
CI/integration записей ещё не приняты; запись локальная после push.
Второй USB/BUG-021 root cause/full P08/P09/Release прежние.

## Второй носитель: copy/readback — LOG-1072

PR154 integrated nightly71c5c40e9ac32910f458737310703f81740db243, checked
head27c9e18/tree73b06dee равны; full routed11:7 success/4 expected skips,
required4 success и пустой feedback. Source/runtime acceptance9ad3683
сохранён отдельно от docs-only CI. Новая feat/p08-06-second-usb от merge,
2 dirty docs SHA-preserved при equal-tree switch, local nightly обновлён CAS.

По новому указанию разработчика создана копия на втором физическом носителе.
Разные disk numbers/paths/labels и healthy removable data state проверены,
новая папка содержит только ciphertext archive/README/SHA256SUMS. После
flush/readback все3 SHA-256 равны первой проверенной копии, первая прежняя.
Fresh restore непосредственно со второго USB без DPAPI ещё не выполнен:
прежний archive password не сохранялся, запрашивается через private card.
Временные private workspace/cleanup/manifest/DER/certreq проверки готовы.
P08.06.3/полный P08 и BUG-021 root cause не закрываются этим копированием.

## Две независимые signing copies — LOG-1073

Второй носитель предоставлен разработчиком. Разные physical disks проверены;
новая папка второго носителя содержит только прежний OpenPGP/AES256 encrypted
archive обоих permanent nightly/stable keys, README и SHA256SUMS. Readback
всех3 SHA-256/bytes на обеих копиях равен; первая копия/исходные signing files
прежние. Paths/volume inventory/key material остаются вне Git.

Прежний пароль принят через private card/file, передан GnuPG stdin и не
сохранён. Fresh restore непосредственно второго archive без DPAPI passed:
10 flat ZIP files/manifest hashes, trusted verifier hash, два pinned DER,
оба store passwords и оба private-key passwords через exportcert/certreq.
Temporary private decrypted workspace/one-use secret file удалены, isolated
agent остановлен. Первые wrong-password/corrupt-archive negatives остаются
принятыми для identical ciphertext, повтор negative runs не заявляется.

Backup prerequisite P08.06.3 выполнен. Пять правил AGENTS подтверждены в
LOG-1073; actual source9ad3683/nightly15/Windows/Device приёмка прежняя,
PR154 интегрирован71c5c40. Все98 criterion definitions/states и87 прежних
issue rows сохранены. BUG-021 root cause остаётся in_progress, full P08/
P09/Release/stable tag/physical ARM64 runtime отдельно. Следующее — commit/
PR этих записей; bounded diagnostic evidence при повторе startup failure.

## Публикация двух backup records — LOG-1074

[PR155](https://github.com/Zeyafix/zedone/pull/155), headab25a70dd5c228ac9b1311ab68cdc4fafd9f2709,
feat/p08-06-second-usb → nightly. Только3 agent docs/119 additions4 deletions;
staged review/audit98/87/1020/diff/privacy/noreply passed. Body/head/base/
credit readback равны, behind0/mergeable, полный feedback пуст. Routed CI
ещё выполняется; full set/required4 не принят. Backup2/recovery accepted
LOG-1073, actual source9ad3683/runtime evidence прежние. BUG-021/full P08/
P09/Release открыты, Device/VM Off. Запись локальная после push.

## Интеграция signing backup records — LOG-1075

PR155/headab25a70 → nightly1a6f7c6213e65a98137078707ce8ae1928859779,
parents71c5c40+ab25a70/tree8420426792f091b1f55097e3d184627a0db7967a
равен checked head. Полный routed CI11:7 SUCCESS/4 expected skips, required4
SUCCESS; pending/failed0 и полный feedback пуст. Три attempt1 workflows
47071803430/47071803394/47071803404 success, полные logs/metadata/hash сохранены.

Две independent physical signing copies и оба portable restore приняты
LOG-1073; actual runtime/3 kits/nightly15 source9ad3683 приняты LOG-1070.
Local nightly=origin/nightly1a6f7c6, отдельная feature сохранена, dirty2 docs
SHA-preserved при CAS reference update; main/tag/Release прежние. Пять правил
AGENTS в scope LOG-1070/1073 подтверждены, все98 criteria states/definitions
и87 прежних issue rows сохранены. Device/VM Off; active_work null.

BUG-021 root cause остаётся in_progress; P08.06.3/родитель/full P08/P09
не закрыты. Next: classified state FIX.14 при повторе startup readiness
для причинного исправления без ослабления проверок/лимитов/cleanup. Stable
actual Actions/main/tag/Release/physical ARM64/initial user access отдельно.
Final checkpoint records локальны после merge, runtime/source/key files прежние.
