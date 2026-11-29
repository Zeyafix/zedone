# EV-174 — P08.02: установка Windows и изоляция каналов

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
