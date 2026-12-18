# EV-174 — P08.02: установка Windows и изоляция каналов

Итог LOG-988: P08.02.3 и родитель P08.02 `done`, GAP-058 `resolved`.
Полная матрица точных EXE ниже прошла на чистой Hyper-V Windows без SDK,
обычным интерактивным vmtester: видимые мастера и штатный Edge, без silent flags.
A37/T11 остаются `partial`: GitHub-поставка и полный P08/P09 ещё не приняты.
LOG-989: по завершении работы VM штатно выключена, состояние Off подтверждено.
Ниже исторические checkpoints до этой чистой приёмки.

## Чистая headed-приёмка P08.02.3 / LOG-987–988

- База `65947edd8f6596e3961302d4d978e4167a96a319`; три пакета имеют ровно
  прежние installer SHA-256 из таблицы EV-174. Продуктовый код не менялся.
- Официальная Windows Enterprise Evaluation 26H2, build 26300.9457, штатный
  Edge 158.0.4370.45. Старое поле реестра ProductName сообщает Windows 10;
  версия фиксируется также DisplayVersion/build и исходным ISO, а не этим полем.
  VM на M:, 8 vCPU / 16 ГиБ fixed; checkpoint Clean-OS-8CPU-16GB до переноса
  инструмента. Видимая обычная VMConnect подтверждена снимком самого окна.
- До теста и после него нет Bun/Rust/Node/MSVC/PowerShell7 и System32
  VCRUNTIME140.dll; vmtester не входит в Administrators. Прежний smoke без
  fixture/runner подтверждает самостоятельный запуск приложения. Новая полная
  матрица использует только готовый fixture и EXE с companion playwright-core;
  гостевая автономная Edge probe passed. SDK в гостя не устанавливались.
- Сохранены все 59 извлечённых assert statements исходной матрицы. Адаптации:
  переносимый корень, системные PowerShell5/Edge, headless=false, UI driver
  обычных мастеров и отдельные stdout/stderr. Launch снимается явным действием
  на странице Finish для контролируемого lifecycle; просмотренный снимок и
  отсутствие Run entry в Inno log подтверждают выбор. Assertions не ослаблялись.
- Все 13 видимых запусков дали ожидаемый исход: initial/stable/upgrade/reinstall
  и три uninstall — exit0; чужой каталог, downgrade до/после uninstall, чужая
  идентичность и denied-update — exit7; denied-uninstall — exit1 с ожидаемым
  диалогом. У каждого шага есть PNG/текст окна/actions, silent flags отсутствуют.
- Семь групп исходного runner passed: per-user установка/HKCU/no HKLM и реальные
  ярлыки; одновременные каналы и отдельные данные/origins/queues; running upgrade;
  отказы без замены/убийства host; running uninstall/reinstall; сохранение bytes
  базы и синтетического backup sentinel; точный replay исходной команды после
  update и reinstall без дубликатов. Другой канал продолжал работать.
- Финальный runner exit0, stderr0, scheduled task result0. Программы удалены
  штатно; fixture OS secrets очищены, свои данные архивированы с проверкой
  каждого файла до удаления. Независимый guest readback подтвердил отсутствие
  binaries/каталогов данных/ярлыков/HKCU uninstall keys обоих каналов и процессов
  runner/driver/host. Browser-profile и session files остаются private/ignored.
- Исходные неуспешные/прерванные попытки сохранены раздельно: packaging Playwright,
  caption/foreground driver, пауза разработчика, postinstall Launch и обрезанный
  native stderr. Неполный экспорт самых ранних открытых логов явно обозначен;
  поздний shared-read экспорт исправляет обвязку, не выдаёт ранние отказы за pass.
  Финальные 220 файлов экспортированы и сверены по SHA-256 на хосте; комплект
  перенесённого инструмента/fixture/companion (121 файл) также сверен в госте
  с исходным tool-manifest, включая исполняемый EXE и UI driver.
- Артефакты: ignored `docs/reports/p08-02/clean-vm/headed-final-20261129-231851/`:
  `baseline.json`, `tool-manifest.json`, `tool-receipt.json`, `verification.json`,
  `final-guest-check.json`, `final-vm.json`, `latest-export.json` и
  `guest-export-20261129-232423/`. Предыдущие попытки — соседние headed*/autonomous*
  каталоги; guest timestamps после restore отличаются от host timestamps и не
  используются для сравнения длительности разных прогонов.
- P08.02/.3 done локально по runtime evidence, GAP-058 resolved; A37/T11 partial,
  все 98 определений/состояний критериев и 79 остальных problem states сохранены.
  После приёмки VM оставалась Running; по LOG-989 штатно выключена, Off проверено.
  Автоматических тестовых процессов нет.
  Нет commit/push/PR/нового CI/релиза; P08/P09, APK и A63 не принимаются.

Пять правил: install/uninstall/reinstall обратимы и сохраняют данные; человек
и агент используют прежние owner CLI/прикладной API, UI автоматизирует обычные
кнопки; EV/журнал/очередь/development обновлены; Android runtime не менялся и
новая Device-приёмка не заявляется; channels.json и core/SQLite остаются
единственными авторитетными источниками. Следующий шаг — P08.03, ещё не начат.

Итог LOG-986: P08.02.1/.2 `done`, приняты PR146/head920a57e в nightly65947ed
после всех37 SUCCESS/required4 и полного feedback без замечаний.
P08.02.3/родитель остаются `blocked` GAP-058; A37/T11 partial.

## Карточка

- Поручение: приступить к следующему шагу в отдельной ветке, LOG-982.
- Ветка `feat/p08-02-windows-installer`, база `00b0bfb` (`nightly`).
- Зависимости P08.00/P08.01/P07.08 приняты; EV-170/173/054.
- Требования: P08.02, T11/A37, ADR-0017/0087, DEC-008.
- Срезы: .1 идентичности и изоляция каналов; .2 сборка Inno Setup;
  .3 установка/обновление/удаление/повторная установка и отказы.
- Исходные четыре dirty документа сохранены побайтово в ignored
  `docs/reports/p08-02/start`. История P08.01 не удаляется.
- Не входят: очистка пользовательских данных A63/P08.05, APK/P08.03,
  проверка обновлений P08.04, публикация/релиз и полная приёмка P08/P09.

## План проверки

Проверить разные идентичности, каталоги установки/данных и origins каналов;
перезапуск сохраняет адрес и очередь. Отказы конфигурации/занятого порта
не открывают базу и не переходят к другому каналу. Установщик работает
с обычными правами; ярлык и CLI запускают один host. Обновление и удаление
корректно останавливают host; отказ запрещает замену, без force kill.
Удаление файлов программы сохраняет базу, копии и browser storage;
повторная установка возвращает тот же канал без отката базы.

## Локальный результат LOG-983

P08.02.1/.2 `verified`. Настоящие установщики работают на Windows x64
машины разработчика с обычными правами (не elevated). P08.02.3 и родитель
P08.02 `blocked` по GAP-058: отдельная чистая Windows без Rust/Bun/SDK/VC
Redistributable недоступна, Windows Sandbox отсутствует. Локальная машина,
dependency inspection и ограничение PATH эту обязательную матрицу не заменяют.
A37 `not_run` → `partial`; T11/A11/A27 и остальные 97 состояний прежние.
Новый CI/публикация пакета с GitHub, интеграция и полная приёмка не выполнены.

Реализованы:

- Один `channels.json` для AppId/имени/каталогов/портов в Rust, Vite и Inno.
  Компилируемые channel/version, проверяемые через `--installation-info`;
  пакет не принимает чужой `--data-directory`.
- Per-user установка/ярлык/регистрация удаления без повышения прав, разные
  установки/SQLite/device namespaces/origins/очереди nightly и stable.
- Общий owner CLI Stop/wait и OS update handle: отказ прав, lock или чужой
  идентичности запрещает замену; принудительного завершения нет.
- Сохранение пользовательских данных, копий и browser storage при uninstall;
  отдельный постоянный version marker запрещает downgrade после удаления.
- Закреплённые x64 MSVC/static CRT и Inno 6.7.4; сборка проверяет native imports
  через `dumpbin`, принимает только 15 Windows system DLL из allowlist.
  Установщик не требует VC Redistributable, Bun, SDK или WebView2 по составу
  прямых импортов; запуск на чистой Windows ещё не подтверждён.

## Выполненные проверки

Итоговая `matrix2` использовала настоящие три EXE-установщика и установленный
бинарник, отдельные синтетические данные, общий HTTP/CLI и persistent Chromium.
Успешно проверены:

- Обычная учётная запись, HKCU-регистрация и отсутствие HKLM-записей обоих
  каналов; правильные targets и настоящий повторный запуск ярлыков меню «Пуск».
- Одновременные hosts, разные базы, порты и заголовки вкладок; stable не видит
  nightly-объекты и локальную незавершённую очередь в том же browser profile.
- Обновление работающего host: штатный exit 0, новая версия и прежние данные.
  Lost reply после commit сохраняет исходные bytes/ID намерения; после
  обновления host/browser точный replay даёт один объект и очищает очередь.
- Отказы чужому `/DIR`, чужой программной идентичности, downgrade до/после
  uninstall и update/uninstall при недоступном owner control. Бинарник
  неизменен, работающий host не убит; после восстановления owner control работает.
- Удаление работающей программы и повторная установка: другой канал работает,
  hash сохранённой SQLite до/после самой установки совпадает, пространства и
  синтетический файловый backup sentinel сохраняются. Незавершённая очередь
  повторно переживает uninstall/reinstall и выполняет исходную команду один раз.
- Штатная финальная деинсталляция обеих программ, удаление fixture OS secrets,
  полный SHA-256 каждого архивируемого файла перед удалением своих синтетических
  каталогов. Demo и прежние пользовательские данные не используются.

`retained-backup.bin` доказывает сохранность синтетического файла, не чтение
или восстановление настоящего снимка. Существующая P07-матрица и startup
gate не заменяются этим тестом. Начальная настройка доступа не добавлялась;
fixture не включён в установщик. Пустая установка сохраняет прежнее состояние
«Доступ не настроен», не выдаётся за готовый пользовательский выпуск.

Shell: 20 passed (5 application, 5 instance, 3 installation, 3 shell,
4 shutdown), `fmt --check` и `clippy --all-targets -D warnings` passed.
Comment policy: 520 файлов; 30 tests / 66 expects passed, включая новые
Inno section/ISPP/Pascal cases. Итоговый default Vite build после упаковки
восстановлен без package env. Audit подтвердил 98 прежних определений,
только изменение A37 и сохранность 79 прежних problem states; 78 строк
побайтово прежние, DEC-008 дополнен доказательством Windows без закрытия.
Добавлен GAP-058.
Два исходных dirty release-workflow/EV-173 файла побайтово прежние.

## Сохранённые исходные отказы

- Первый полный shell run отказал в прежнем instance test: при отказе второго
  процесса появлялся update lock. Создание handle перенесено после instance
  lock; исходный red сохранён, итоговые 20 tests passed.
- Первые Inno compile прогоны обнаружили неподдерживаемые NativeInt,
  INVALID_HANDLE_VALUE и INI flag. Исправлены тип/явный handle и штатные
  INI/uninstall правила; исходные логи сохранены.
- Первый binary с обычными MSVC defaults импортировал VCRUNTIME140.dll.
  В итоговых трёх пакетах статический CRT, только allowlist15 system imports.
- `matrix1` прошёл функциональные сценарии, но финальный archive получил EBUSY:
  background часть uninstaller ещё держала update handle. Runner теперь ждёт
  process close и до 10 секунд освобождения handle перед архивом. Исходный
  log и первые данные сохранены; `matrix2` на тех же пакетах полностью passed
  с финальным cleanup. Это исправление runner, продуктовый bypass не добавлен.

## Артефакты и воспроизведение

Команды — [сборка и матрица](../../development/windows-installer.md).
Private receipts/dependencies/logs/events/fixture archives находятся в ignored
`docs/reports/p08-02`: `static/`, `matrix1/`, `matrix1-recovered/`, `matrix2/`,
`final-shell-tests.log`, `clippy.log`, `final-comment-tests.log`, `audit.json`.
Данные/ключи/session files в Git не включаются. Собственные OS browser tabs
закрыты только после проверки точных localhost origins 47635/47636.

У каждого пакета base `00b0bfb693488dabe9a8f735ac56c42bc59d5c8c`, dirty=true,
target x86_64-pc-windows-msvc, CRT static, compiler 6.7.4. Fingerprints:

| Пакет | Binary SHA-256 | Installer SHA-256 |
| --- | --- | --- |
| nightly 0.1.0.1 | ff30cbd7342e149885dee46eaec9f5b293e65bef3d22b048dad8fb0fc693276c | eee278d8faf64d4ced8e048e48205db0e8279b3b0b92e699b5eac73513724253 |
| nightly 0.1.0.2 | db6497840dd368b2d68cd678bcfcb0bcd1c457d1b7b8e8742af02f0588f70332 | c4b4e14d92f2a629bf4a2b025d2457d11ada301b428a8119d059ccc871cc0183 |
| stable 0.1.0.1 | 56dd006438113cde09a808df69809ea5b7851847dcf050bd5f6178bbff8aa35e | 05131e8f33216161fcbe59cb78467228f41c4d674ce67c9a68bb73598479fedb |

После изменения product/installer code эти fingerprints и локальная матрица
не доказывают новую сборку. Dirty proof не заменяет exact-head CI после commit.

## Пять правил и следующий шаг

Установка/удаление/reinstall обратимы с сохранением данных; человек/агент
используют тот же owner CLI и прикладной API; user/agent/development/ADR
обновлены. Android runtime не менялся, новая Device-проверка не заявляется;
изоляция APK-каналов остаётся P08.03. Метаданные имеют один источник,
прежние core/SQLite остаются источником прикладных данных.

Следующий шаг — выполнить P08.02.3 на чистой Windows и закрыть GAP-058
по исходным логам точных пакетов. Затем применимые ревью/фиксация/CI и
интеграция. В этой работе commit/push/PR/merge/release не выполнялись.

## Публикация: поручение LOG-984

Разработчик поручил PR реализации/локального proof и при успешных проверках
merge в nightly с удалением ветки. GAP-058/.3 остаются blocked, A37/T11 partial.
База после fetch00b0bfb; до commit проверены весь diff и сохранность исходных
checkpoints. Перед PR сняты настоящие native Before/After изображения меню
(accepted baseline DC624450 → packaged nightly DB649784), 400x272, одинаковые
синтетические данные/тема/framing, neutral native backdrop без композиции.
Картинки просмотрены, читаемы и без private data; вне Git, GitHub attachments.
Native Stop exit0 и fixture OS keys/browser tabs cleanup подтверждены.
Новый CI/feedback/интеграция ещё ожидаются и не объявляются успешными.

## PR146 / LOG-985

Commit `920a57e136a817f72c63c6def88accc6453e935d`, 32 файла,1452+/42−,
создан [PR #146](https://github.com/Zeyafix/zedone/pull/146) в nightly.
Staged review/privacy/noreply/audit passed; production/test source неизменен
после локального proof. Title/body/credit/base/head readback совпал, behind0,
ready/mergeable; весь feedback пуст, pagination нет. Обе attachments HTTP200
и побайтово равны просмотренным оригиналам. Initial CI2 SUCCESS/31 pending,
failures0; полный итог ещё ожидается, merge не выполнен. Пользователь разрешил
merge/delete после успеха, не закрытие GAP-058/.3/A37 или публикацию release.
Checkpoint публикации локальный, без нового commit/push.

## Интеграция PR146 / LOG-986

Все37 checks на 920a57e136a817f72c63c6def88accc6453e935d SUCCESS, required4 SUCCESS,
полный feedback без замечаний/pagination. Runs46277145380/46277145448/
46277145541 attempt1 completed/success (14/20/3 jobs). Original metadata/
jobs/ZIP logs и SHA-256 сохранены в ignored docs/reports/p08-02/pr146-ci.
Четыре native gates показали ROUTING success/REQUIRED true/RESULT success.

Protected merge 65947edd8f6596e3961302d4d978e4167a96a319 в nightly имеет родителей
00b0bfb693488dabe9a8f735ac56c42bc59d5c8c / 920a57e136a817f72c63c6def88accc6453e935d и
tree cedb2ab838de38b31b7c3eedfe4056702cc620f7, равный проверенному head.
Local nightly/origin совпадают, main883e0ea76c769183ec86a49aefcfcfbc1bb3953b сохранён.
Оба dirty checkpoint побайтово прежние после equal-tree switch. Feature
удалена local/remote/tracking, другие worktrees не менялись. P08.02.1/.2
done; .3/родитель blocked GAP-058, A37/T11 partial. Остальные состояния и
обязательства прежние; чистая Windows/поставка/релиз не принимаются.
Post-merge push CI не объявляется завершённым. Итоговые записи локальные,
без нового commit/push; наблюдение PR снимается при передаче.
