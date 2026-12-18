# EV-195: FIX.22 — большие UI-намерения в IndexedDB

```yaml
step: FIX.22
date: 2026-12-06
base_revision: 035ac5547afb0ce710809a78eae0c4458d3b95a1
branch: fix/bug-023-indexeddb
goal: "Устранить зависимость UI-намерений от маленькой квоты localStorage, сохранив точный повтор и старые незавершённые команды."
requirements: [A25, T09, A61]
dependencies_evidence: ["BUG-023 / EV-194 / LOG-1181", "локальный FIX.21"]
scope: ["IndexedDB intention store", "миграция пяти пространств имён UI", "подтверждённая очистка", "регрессия", "документация"]
checks: ["реальный browser IndexedDB", "большой import/recovery", "миграция/перезапуск/потерянный ответ", "отказ записи/конфликт/повреждение", "Windows и Android WebView", "типы/build/comment policy"]
reverse_and_failure: "Сохранение завершается до отправки. Исходные ID/subject/operation/body не меняются; ошибки не переключают на память. Подтверждённые/забытые намерения удаляются; backend продолжает проверять права и replay."
result: verified_local
next: "Ревью/CI/интеграция FIX.21 и FIX.22; отдельный FIX.23/BUG-024 для памяти Android File/SAF, затем новый кандидат и P09.01."
```

Исходные 39 dirty/untracked файлов, включая локальный FIX.21, сохранены
побайтно с SHA-256 в ignored `docs/reports/fix-22/`. Новая ветка наследует
незакоммиченный FIX.21; отдельной интегрированной базы этого исправления нет.
Критерии приёмки и память пока не объявляются пройденными.

## Реализация

UI использует общий `indexedDbIntentionStore` для shell, updates,
maintenance, installation-cleanup и installation-setup. IndexedDB
`zedone.pending.v2` хранит прежний объект Intention без повторного
JSON-конверта. `list` получает только ключи. Запись ждёт transaction.complete
с запрошенной strict durability. Соединения закрываются после операции;
ошибка открытия/записи/блокировки запрещает продолжение без fallback.

Один Web Lock сериализует операции между вкладками. Перед операцией все
legacy-записи namespace проходят общий parseIntention, затем копируются
или сверяются в одной транзакции. После commit удаляются только прежние
точные localStorage-значения. Отказ до commit сохраняет исходник; отказ
после commit сохраняет две сверяемые копии. Различие/повреждение запрещает
отправку и не отбрасывает данные. Удаление выполняется после завершения
миграции, поэтому legacy не воскрешает завершённую/забытую команду.

Подтверждённый reset рабочих данных очищает оба хранилища под тем же
Web Lock, затем пишет reset_epoch. Повтор эпохи не стирает новые данные.
Тема/черновики и продуктовый API не менялись; SQLite/Service/права/receipts
остаются авторитетными. Договор —
[ADR-0096](../../architecture/decisions/0096-indexeddb-intentions.md),
процедуры — [UI-намерения](../../development/ui-intentions.md).

## Проверки

- Настоящий Chromium и установленный Chrome: миграция пяти namespaces,
  параллельное чтение и две вкладки одного профиля, точные Unicode/body,
  immutable ID, abort до commit, отказ legacy-remove после commit,
  совпадающая повторная копия, конфликт/повреждение, quota/abort после
  request.success, SecurityError/onblocked и отсутствие Web Locks passed.
  Неуспешное сохранение не вызвало transport. Reset обоих stores и
  сохранность данных новой эпохи passed.
- Import/recovery-намерения по 8 МиБ бинарных данных в hex пережили полное
  закрытие browser process. Три потерянных ответа, исходный hash, отказ
  доступа, смена subject, точный replay/явное забывание и удаление passed.
  В Chrome тот же тест прошёл на точных 128 МиБ, то есть 256 МиБ hex.
  Это синтетическое сохранение/доставка в контролируемый transport,
  без продуктового графа и без приёмки памяти.
- Windows:30 client/file tests,330 assertions passed; Vue types/Vite,
  comment policy, fmt/Clippy и штатные shell Rust tests passed.
  Первичный `check-ui.mjs --main` остановился на устаревшем ожидании
  localStorage в workspace-тесте; исправлена проверка настоящего IDB.
  Финальный `check-ui-browser.mjs --main` прошёл lifecycle/board/touch,
  включая editor/права/отказы/точный повтор, File/import/recovery,
  updates/setup/backups/catalog и accessibility. Отдельные maintenance
  desktop/touch и все шесть cleanup-сочетаний passed. Fault injection
  теперь блокирует IDB.add, проверки сохранённых запросов читают IDB.
- Валидный синтетический архив 9 438 206 bytes (длинное имя колонки,
  обычная карточка) прошёл настоящий Windows File/UI→prepare→IndexedDB→HTTP.
  Отказ IDB до отправки, три потерянных ответа, reload, исходные bytes,
  ровно одна независимая копия, весь текст и trash/restore passed.
  Storage-fixture изолирует объём запроса и не является профилем P09.01.
- Android debug APK собран штатным build-ui-android; прежний APK и private
  data сохранены до обновления. Приложение запускалось/перезапускалось,
  ввод и выбор SAF выполнялись Device/agent-device. Изолированная suite
  на настоящем WebView прошла все отказы/миграцию/reset и import/recovery
  по 8 МиБ с restart APK и проверкой hash/старых прав/subject/replay.
  Та же suite включена в Android CI runner; новый CI ещё не запускался.
  Первоначальная настройка через UI прошла на отдельной временной базе.
- Тот же валидный файл 9 438 206 bytes выбран через Android SAF и
  импортирован через production UI/IPC. Общий API подтвердил ровно одну
  копию, одну колонку с 9 437 184 bytes имени и одну неизменную карточку;
  trash/restore и следующий restart сохранили active/одну копию.
  Попытка перехвата invoke не создала контролируемой потери ответа:
  этот запуск принят как обычный импорт, не как lost-reply9 МиБ.
  Неопределённый исход/restart/replay на APK подтверждён отдельно
  изолированными import/recovery-намерениями по 8 МиБ выше.

## Отказы и границы

Первые диагностические наборы не считаются passed: подготовка 150 длинных
карточек была прервана; большой граф с 9 МиБ описания достиг UI/IDB, но
не завершил итоговую проверку повторной доставки в срок; подготовка
варианта с длинным именем тега прервана. Финальная fixture с именем
колонки прошла Windows. Эти пробы не принимают P09.01, latency или ОЗУ.
Ручная сборка fixture первоначально попала в другой target и запустился
старый binary; правильный target пересобран, финальный сценарий прошёл.
Исходные логи сохранены отдельно от успешных.

BUG-024/FIX.23: Android выбрал через настоящий SAF полный файл 18 875 344
bytes. APK завершился с Java OutOfMemoryError при попытке выделить
150 994 952 bytes, growth limit201 326 592. Стек:
SnapshotFilesPlugin.selected → Invoke.resolve → JSONObject.toString.
Ошибка до prepare/IndexedDB/space.import, импорт не отправлен. Это
самостоятельная граница hex/JSON File-моста, не отказ IndexedDB.
Она зарегистрирована отдельно; повышение Java heap или изменение
порционной передачи в этот срез не включается.

Полный профиль EV-193, EXE/поставляемые APK, физический Android, обе ABI,
память 4/2 ГБ, реальные 128 МиБ полного графа, CI/интеграция не принимаются.
128 МиБ входа не гарантируют обработку на каждом устройстве, а IndexedDB
также ограничена квотой, свободным местом и политикой профиля. Без Web Locks
store отказывает; persist() и новый permission flow не добавлялись.
FIX.21 остаётся локальной зависимостью, BUG-022/A25/P09 сохраняют ограничения.

Логи, fingerprints, большие синтетические файлы и локальная конфигурация
находятся только в ignored `docs/reports/fix-22/`. Коммит/PR/push отсутствуют.
Исходные product/WebView восстановлены: все 25 файлов совпали с исходными
SHA-256, установленный прежний APK также совпал побайтно. Собственные
тестовые данные сохранены в локальном отчёте, временные файлы устройства
удалены; эмулятор выключен через Device. Другие приложения не менялись.

Пять правил: подтверждённые/забытые намерения удаляются, импортная копия
проверена trash/restore; общий human/agent API и свежие права сохранены;
user/agent/development/architecture документация обновлена; один store
проверен Windows/Android WebView и 9 МиБ File/SAF, полный большой Android
путь ограничен BUG-024; SQLite/Rust Service остаются источником истины.
FIX.22 verified локально, BUG-023 in_progress до интеграции; A25 failed,
T12/A36/A61 not_run и P09 blocked сохраняются. BUG-024 открыт отдельно.


Продолжение: FIX.23/[EV-196](EV-196-snapshot-streams.md) заменил полный Android File hex/JSON на64 КиБ chunks, подтвердил18 МиБ import и точный SAF save. IndexedDB сохранён: возврат localStorage снова вводит маленькую квоту для исходных запросов. Бюджеты и SAF backup IO дополнены FIX.24–26/EV-197–199; исходные ограничения и failed/not_run P09 выше не переписываются.
