# EV-191 — Итоговая приёмка актуальных комплектов P08.06.3

Полный итог родителя принят LOG-1178 — [EV-192](EV-192-delivery-summary.md):
PR168/nightly1f3ed99/equal checked tree, исходный и edited docs CI11/required4,
feedback пуст. P08.06/P08 done, T11 passed, DEC-008 resolved. Сам P08.06.3
по-прежнему done; source-specific runtime и ограничения ниже прежние.

Итоговое сведение родителя — [EV-192](EV-192-delivery-summary.md), LOG-1176:
P08.06 verified локально, T11 partial/DEC-008 open/P08 in_progress до
CI/ревью/интеграции нового отчёта. Этот P08.06.3 уже done. Source-specific
приёмка ниже сохранена; новый runtime/Device/Package run не выполнялся.

Текущий итог LOG-1174: **P08.06.3 done**. [PR167](https://github.com/Zeyafix/zedone/pull/167)
принят в `nightly96b41e6` с деревом проверенного head `2efeca4`: docs CI11
(7 SUCCESS/4 expected skips), required4 SUCCESS, feedback пуст. Ветка удалена.
Итоговое сведение T11/P08.06 отдельно; T11 partial/P08 in_progress сохраняются.
Ниже сохранены исходная карточка и последовательные checkpoints.

Текущая подготовка к интеграции: ветка `docs/p08-06-delivery-acceptance` от той же базы
`2e970aa`, LOG-1172. Исходная ветка приёмки и её файлы сохранены.
P08.06.3 остаётся verified; CI и интеграция этого отчёта ещё ожидаются.

Публикация LOG-1173: [PR167](https://github.com/Zeyafix/zedone/pull/167),
head `2efeca4`, draft. Exact body/head/base и local/origin equality проверены.
На снимке5 passed/4 pending/failed0; полный CI/интеграция ещё ожидаются.

## Рабочая карточка

- Шаг: P08.06.3; поручение разработчика 2026-12-05, отдельная ветка разрешена.
- База: `nightly/2e970aad88eac2778bb8232acb1f024d2996b7cc`, ветка
  `feat/p08-06-current-delivery-acceptance`. Три исходных изменённых документа
  с итогами P08.07 сохранены побайтно и включены в связанный охват документации;
  резервные копии и binary patch находятся только в ignored reports.
- Цель: принять оставшийся охват T11 на поставляемом комплекте с первоначальной
  настройкой доступа, затем согласовать итог P08 по фактическим доказательствам.
- Требования: T11, A11/A27/A37/A60/A63, product-spec §11, ADR-0087/0088/0093/0095.
- Зависимости: P08.06.1/.2 — EV-179; лицензии, actual nightly15 и постоянная подпись,
  две независимые копии/portable restore приняты ранее. EV-181 — native input
  и source-specific ограничения. EV-182 — actual Windows/APK lifecycle и исходный
  отказ пустой установки. P08.07/EV-190/LOG-1167 — общий setup, packaged Windows/
  Android, cleanup→retry→новая настройка и CI39/required4 приняты, GAP-060 resolved.
- Scope: source-specific post-merge CI; настоящий nightly Actions-комплект;
  происхождение/хеши/подпись/notice/ABI; чистая Windows и Device Android;
  необходимый повтор first-run/update/restart/reverse/общего API; документация.
  Продуктовый код меняется только при воспроизведённом дефекте в этом охвате.
- Проверки: штатный `deliverySource`, `verifyArtifact`, signature/manifest/alignment,
  полный источник CI; Windows EXE на чистой среде без SDK/VC runtime и обычном
  пользователе; Android APK через Device/agent-device; человек и агент используют
  production API без fixture для первоначального доступа.
- Обратимость и отказы: архивировать исходные тестовые состояния, использовать
  собственные установки/синтетические данные; явно подтвердить начальную выдачу;
  проверить restart и отсутствие повторной выдачи, корзину/восстановление;
  штатная очистка/удаление и возврат исходного состояния, без затрагивания чужих
  session/данных. Cleanup остаётся принятым исключением из обратимости A63.
- Результат: весь оставшийся scope P08.06.3 локально **verified**: source CI,
  три настоящих Actions-комплекта и Windows/Android packaged-матрица пройдены.
  Документы ещё не закоммичены/не интегрированы; полный T11/P08 не объявлен принятым.
- Ограничения: BUG-021 остаётся not_reproduced/открыт до нового отказа, GAP-059/061
  не закрываются успешной проверкой. Physical ARM64 runtime, P09, продвижение
  `main`, stable tag/Actions и публикация Release не входят в это поручение.
- Далее: итоговый аудит и интеграция связанного отчёта в nightly обычным PR;
  после принятия документации завершить P08.06.3/P08 и выбрать следующий шаг.

## Матрица оставшейся приёмки

| Область | Принято ранее | Что требуется сейчас | Состояние |
| --- | --- | --- | --- |
| Источник и CI | PR166/checked head7a89340/equal merge tree; EV-190 | Полные post-merge workflows и canonical source gates на 2e970aa | passed |
| Actual Actions kits | Nightly15/source9ad3683, три архива, EV-179 | EXE и APK x86_64/ARM64 на текущем source с setup, digest/семь файлов/manifest/notices/signature | passed |
| Windows lifecycle | Clean Windows/update/uninstall/reinstall, native tray/CLI, A11/A27/A37; EV-179/182 | Актуальный EXE: пустая установка без seed, production setup, сохранность после restart/update; применимая clean-VM матрица | passed |
| Android lifecycle | Manual update/isolation/Keystore; EV-175/179; setup/cleanup APK74 EV-190 | Актуальный permanently signed APK через Device: first-run без fixture, обычные действия/restart/reverse/update | passed |
| Общий API | Windows↔Android actual15, EV-182; setup HTTP/CLI/IPC, EV-190 | Подтвердить новый packaged путь человека/агента без подмены production host | passed |
| Обновления и очистка | A60/A63 passed, EV-176/178/188; setup-after-cleanup EV-190 | Проверить применимость существующих доказательств к source и повторить затронутые границы | passed |
| Подпись и восстановление | Постоянный signer, две независимые physical copies/portable restore, EV-179 | Сверить signer нового APK с принятым; не заменять существующие ключи/копии | passed |
| Итог T11/P08 | T11 partial; P08.06 in_progress | Сопоставить полные требования с evidence, явно сохранить непроверенные границы | verified; интеграция документов pending |

## LOG-1168 — Начальное состояние

Post-merge host47554536562 и Android47554536605 ещё выполняются, environment47554536612
SUCCESS. Успех PR166 не подменяет проверку нового merge SHA. Новый dispatch не выполнен.
Прежние artifacts и source-specific результаты не выдаются за текущие.
Runtime/CI/source не менялись, критерии и реестр проблем сохранены.


## LOG-1169 — Принят источник текущей сборки

Post-merge source2e970aa принят: full39 (38 SUCCESS/1 expected environment skip), required4 SUCCESS, все3 workflows attempt1 completed/success; metadata/jobs/full ZIP/SHA сохранены. Настоящий Package artifacts47556585375/nightly0.1.0.75 запущен, source gate SUCCESS; EXE/две APK и текущая Windows/Device матрица ещё pending. T11 partial/P08.06.3 in_progress; критерии/проблемы прежние.

Сборка: [Package artifacts47556585375](https://github.com/Zeyafix/zedone/actions/runs/47556585375),
канал nightly, версия 0.1.0.75, source
`2e970aad88eac2778bb8232acb1f024d2996b7cc`.
Это один новый dispatch после полного source CI. Сохранены полные logs ZIP
и SHA-256 трёх platform workflows; canonical deliverySource подтвердил
все четыре gate с точными check/run/attempt и неизменность nightly.

VM-обвязка сохраняет прежнюю полную upgrade/isolation/replay/refusal матрицу.
Дополнительный fresh-current сценарий теперь начинает работу без fixture:
явный UI setup и затем production agent API; после uninstall/reinstall/restart
проверяются прежняя прикладная сессия и отсутствие повторной выдачи.
Подготовка обвязки не является runtime-проверкой. Исходный helper LF/CRLF
assertion не скрыт, исправлен до запуска VM.


## LOG-1170 — Актуальный Windows-комплект принят локально

Актуальный Windows Actions75/source2e970aa принят на чистой VM без SDK/VC runtime, обычным интерактивным пользователем и с видимыми мастерами/Edge: runner0/stderr0/22 events/757 guest→export SHA-256 совпали. Новый production first-run без fixture, explicit confirmation и исходная сессия после uninstall/reinstall/restart passed. VM Off. Source CI39/required4 принят; actual Android APK/Device и полный P08 пока pending.

| Проверка | Результат |
| --- | --- |
| Actual Actions EXE | Windows job SUCCESS, archive digest/семь файлов/manifest/source/tree/checks/notices verified. Это настоящий downloaded artifact, не локальная acceptance-сборка. |
| Чистая среда | Без SDK/Bun/Node/Rust/MSVC и отдельно установленного VC runtime; обычная интерактивная учётная запись; 8 CPU/16 GiB и видимая VMConnect console. |
| Полная прежняя матрица | Видимые мастера, per-user/HKCU/ярлык, оба канала/разные origins, running upgrade, missing legacy folder, точный replay, общий перенос копий/хеши/чужой файл, downgrade/foreign identity/owner refusals, uninstall/reinstall и сохранение очереди passed. |
| Новый first-run | После полной очистки собственного стенда установлен actual75, local-session отсутствовал. Видимый Edge: unchecked confirmation/disabled initialize, явная выдача администратора, reload без повторной настройки. Production агент создал пространство обычной space.create. |
| Сохранность новой сессии | Создана копия рядом с EXE. Обычные uninstall/reinstall/restart сохранили каждый байт копий, пространство и SHA-256 первоначальной local-session; повторная настройка не предлагалась. |
| Лицензии | Точные hashes установленных notices и offline UI/раскрытие/закрытие проверены. |
| Завершение | Собственные программы штатно удалены; синтетические данные/копии архивированы и сверены, собственные OS secrets очищены. Все757 файлов guest→export совпали, runner exit0/stderr0, 22 события. VM штатно Off. |

Stable companion — прежние локальные acceptance0.1.0.0/0.1.3.0; это
не новый actual stable Actions run/выпуск. Actual75 был nightly. Видимый
чистый браузер — Edge; Chrome/Opera нового source подтверждаются отдельной
EV-190 и source CI, не выдаются за новые guest-прогоны. Общая матрица
Windows↔APK source9ad3683 остаётся EV-182; здесь её повтор не заявляется.

На этом checkpoint новая подпись/оба APK и Device ещё pending;
итоговая проверка приведена в LOG-1171 ниже.


## LOG-1171 — Итог локальной приёмки

P08.06.3 локально verified на source2e970aa: source CI39 (38 SUCCESS/1 expected skip)/required4 и actual Package47556585375/jobs4 SUCCESS; три downloaded kits/source/signature/notices verified. Windows actual75 clean VM22 events/757 hashes/runner0/stderr0, Android13 actual75 manual15→75/8 unchanged files/legacy-journal refusal/confirmed cleanup→retry→setup/card reverse/restart/pure fresh install passed. Свой Device/VM Off, стенд очищен. Source/CI не менялись, T11 partial/полный P08 ещё не принят до итоговой интеграции документов; P09/main/tag/Release не выполнялись.

### Настоящие Actions-комплекты

[Package artifacts47556585375](https://github.com/Zeyafix/zedone/actions/runs/47556585375),
канал nightly, версия **0.1.0.75**, source
`2e970aad88eac2778bb8232acb1f024d2996b7cc`, attempt1, все4 jobs SUCCESS.
Три архива скачаны из Actions. Для каждого проверены digest/размер, ровно семь
файлов, manifest/SHA256SUMS, clean source/tree/check IDs/run IDs/attempts, канал,
версия и полные notices. Для APK x86_64 и aarch64 отдельно проверены тот же
принятый permanent nightly certificate, v2/v3, manifest/release flags/ABI/version
и 16-KiB alignment. Полный workflow ZIP прочитан, SHA сохранён приватно.
ARM64 здесь — build/package verification, без утверждения о физическом runtime.

### Android Device: update, отказ и новая пустая база

1. На отдельном ранее пустом Android13 Device установлена сохранённая настоящая
   nightly15/source9ad3683 без fixture. UI показал unconfigured. После закрытия
   через agent-device сохранены tar и SHA-256 всех8 product files.
2. Через Files открыт точный скачанный APK75 и явно подтверждён системный Update.
   До первого запуска все8 файлов совпали побайтно; installed APK SHA-256 и
   versionCode/versionName соответствуют проверенному комплекту.
3. Ожидание формы setup после такого legacy update завершилось timeout: UI
   показывал blocked. Исходный отказ/диагностика/снимок сохранены. Приватный
   архив подтвердил отсутствие поля setup в старом owner journal; source
   serde/default и проверка missing journal в setup/tests закрепляют отказ.
   Это предусмотренное ADR-0095 поведение, не исправление или скрытый повтор.
4. В UI выбраны только рабочие данные; копии остались невыбранными. Показан
   состав, принято предупреждение и отдельное подтверждение. После завершения
   нажато «Открыть пространства после очистки»; relaunch показал available,
   unchecked confirmation и disabled initialize. Только явное подтверждение
   создало администратора новой пустой базы.
5. Через обычный UI созданы пространство Actions75, колонка To do, карточка
   First task с описанием Verified signed Actions75. После relaunch доступ
   и всё содержимое сохранились; настройки повторной выдачи не было.
   Card trash и restore в исходную колонку выполнены с обоими подтверждениями;
   заголовок/описание сохранены. SHA-256 исходной local-session до/после restart
   и reverse совпал. Действия проходили через production packaged IPC.
6. После архивации собственного состояния APK штатно удалён. Тот же APK75
   установлен заново через видимый Files/Install. До первого запуска product
   directory отсутствовал — seed не создавался. Чистый first-run снова показал
   unchecked confirmation/disabled initialize; explicit grant и relaunch
   подтвердили доступ. Новая session отличается от прежней установки.
7. Оба своих состояния и исходная legacy-база архивированы с SHA-256. Собственный
   APK и staged Download удалены, исходный набор приложений и Files permission
   сохранены, временный root adbd возвращён в non-root. Свой Device выключен
   штатным Device tool; занятая другой session установка не менялась.

AX snapshot иногда исключал interactive узлы или не распознавал границу scroll;
полный snapshot/визуальная проверка и обычный agent-device pan открыли restore
в видимой области. Ошибки передачи @ref/selector в PowerShell были отклонены
до input и исправлены по подсказке CLI. Это не доказательство причины GAP-059.

### Сведение требований и границы

- **A11/A27:** остаются passed. Полный actual Windows↔APK/tray/CLI exchange
  scope принят EV-182; новый current source CI и clean-VM safe lifecycle
  подтверждены здесь. Новое Windows↔Android pairing не заявляется.
- **A37:** остаётся passed; actual75 clean Windows дополняет EV-174/179/182.
- **A60:** остаётся passed. Production updates/storage/API/UI source не изменён
  по существу от EV-176/179: только видимость внутреннего KEY для setup guard.
  Current full source CI прошёл; новая публикация Release/feed не выполнялась.
- **A63:** остаётся passed. Общие cleanup/API/UI и installer source прежние,
  кроме принятого сброса setup journal после полного working-data cleanup.
  EV-190 подтверждает Windows/native follow-up и Device; здесь actual75
  повторил явный состав/предупреждение/подтверждение/сохранение выбора копий,
  retry и новую настройку. Прежняя полная six-case/SAF матрица сохранена.
- **T11/P08:** все оставшиеся packaged-проверки выполнены локально,
  P08.06.3 **verified**. Финальные документы ещё не интегрированы; T11 partial
  и P08 in_progress сохраняются до итоговой приёмки через обычный PR.
- BUG-021 not_reproduced, GAP-059/061 и другие открытые проблемы сохраняются.
  Успех новых прогонов не доказывает устранение прежней причины.
- Постоянные ключи и две независимые USB-копии/portable restores приняты ранее;
  новые keys не создавались, новое восстановление USB не заявляется.
- Physical ARM64, P09, stable Actions/main/tag и Release не входят в результат.

User/agent инструкция первого доступа уточняет observed legacy-journal отказ
и отдельный подтверждённый путь новой пустой базы; данные не удаляются
автоматически. Architecture/API/runtime исходники не менялись. Авторитетным
источником прав/данных остаётся SQLite, journal отвечает за доставку сессии.

Пять правил AGENTS: обратные действия/явное исключение cleanup подтверждены;
человек и агент используют общий production API/IPC/HTTP; user/agent docs,
EV/queue/journal обновлены; Windows и Android проверены отдельно; новые
параллельные источники истины не вводились. Все98 определения/состояния
критериев и94 issue IDs/states/scopes сохранены, прежняя LOG-история сохранена.


## LOG-1172 — Повторный аудит перед интеграцией

6 декабря 2026 проверены существующие доказательства на неизменённом source
`2e970aad88eac2778bb8232acb1f024d2996b7cc`. Live GitHub readback
подтвердил принятый PR166, четыре точных source gate и все4 jobs
Package47556585375/attempt1. Все три source workflows завершены SUCCESS.
Новых runtime, Device, Package, signature или USB restore проверок нет.

Три архива совпали по размеру и SHA-256 с Actions. Штатный
`verifyArtifact` повторно проверил содержимое каждого комплекта,
source/tree/check IDs/run IDs/attempts, version/channel и notices.
SHA-256 проверенных EXE/APK:

| Комплект nightly0.1.0.75 | SHA-256 бинарного файла |
| --- | --- |
| Android aarch64 | `7708388f95d7e7a8b8e84da2b30f67b9d1d45c1b28454fc2c2d7d4d9d949ace9` |
| Android x86_64 | `9753eca23753930d321c7a27264b62f91ba8285a032430e629cff3861455932a` |
| Windows x64 | `63507c4951a034c17fe9f4df0b9eb6813448a1f44b503672d74cba483097fd9c` |

Все757 Windows guest-export hashes и11 Android evidence hashes/размеров
повторно совпали. Сохранённый Windows headed result подтверждает runner0,
stderr0 и22 события, включая новый first-run и сохранность исходной сессии.
Сохранённые APK signature logs совпадают с принятым сертификатом и v2/v3;
повторная подпись или новый физический ARM64 runtime не заявляются.

Сохранены три исходных root checkpoints, все семь latest документов
и полные LOG-истории обеих рабочих копий и accepted base. Исходная копия
приёмки не изменена.98 определений/состояний критериев сохранены; из94
issue IDs к committed базе добавлен только уже принятый переход GAP-060
в resolved по LOG-1167. Остальные проблемы и ограничения прежние.

Охват больше300 строк неделим: итог приёмки текущего комплекта ссылается
на ещё не включённые в Git результаты интеграции P08.07. Они сохраняются
вместе с исходными failed checkpoints. Product/API/workflow source прежний;
общие инструкции обновлены по фактически наблюдавшемуся legacy отказу.
Отчёт готов к обычному docs PR; CI/feedback/интеграция ещё впереди.

Дополнительно прошли `bun run check:comments` (578 исходных файлов),
`git diff --check`, проверка noreply и состава публикуемых файлов.
Полный текст доказательств всех 192 строк критериев и проблем сохранён;
17 добавленных относительных ссылок разрешаются. Локальные скрипты аудита,
резервные копии и подробные результаты остаются в ignored reports.


## LOG-1174 — Интеграция отчёта

PR167/head2efeca4 принят в nightly96b41e6 обычным merge с деревом, равным проверенному head. Docs CI11 terminal:7 SUCCESS/4 штатных skips, required4 SUCCESS, feedback пуст. Три workflow metadata/jobs/full ZIP22/15/15 и SHA-256 сохранены. Локальная/remote/tracking ветка удалены, nightly совпадает с origin, safety checkpoints/stashes сохранены. P08.06.3 done; итоговое сведение T11/P08 отдельно, новых runtime/Device/package/Release запусков нет.

До merge сохранены полные metadata/jobs/ZIP трёх docs workflows;
архивы полностью прочитаны и хешированы. Два локальных publication
checkpoints сохранены побайтно, stash восстановлен без конфликта и оставлен
как резервная копия. Обновлённый nightly совпадает с origin; удаление
local/remote/tracking feature refs проверено. Новых runtime проверок нет.

Приёмка этого среза не меняет состояния 98 критериев и 94 проблем.
Пять правил проекта и все source-specific ограничения выше сохранены.
Следующий шаг — отдельное итоговое сведение T11/P08.06; P09, физический
ARM64, stable main/tag/Release не объявляются принятыми.
