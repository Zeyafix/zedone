# EV-196: FIX.23 — порционная передача Android File/SAF

```yaml
step: FIX.23
date: 2026-12-06
base_revision: 035ac5547afb0ce710809a78eae0c4458d3b95a1
branch: fix/bug-023-indexeddb
goal: "Устранить Java OOM большого File/SAF без повышения heap и сохранить точные bytes общего API."
requirements: [A25, A61]
dependencies_evidence: [EV-193, EV-194, EV-195]
scope: ["порционные чтение/сохранение File/SAF", "закрытие/отмена/ошибки", "регрессия и документация"]
checks: ["исходный отказ 18 МиБ", "предел/превышение/пустой файл", "точные bytes/сохранение/импорт", "Windows/Android"]
reverse_and_failure: "Выбор не импортирует; отмена и закрытие освобождают поток, незавершённый output удаляется. Изменения пространства проходят прежний авторизованный API с durable intention/replay."
result: verified_local
next: "Интегрировать локальные FIX.21–26, закрепить production кандидат и возобновить EV-193; полный профиль/ОЗУ ещё не измерены."
```

Исходные 70 dirty/untracked файлов сохранены с SHA-256 в ignored
`docs/reports/fix-23/baseline/`. Локальные FIX.21/22 сохранены.
IndexedDB остаётся хранилищем точных незавершённых запросов; localStorage
не вмещает большие архивные тела. Память полного приложения и P09.01
этим исправлением отдельно не принимаются.

## Проверки и фактические границы

- 31 client/File tests,346 assertions passed; Vue types, Vite, comment policy,
  контракт/OpenAPI и Clippy passed. Финальная workspace suite609 passed,
  0 failed;9 штатных ignored не считаются выполненными.
- Native Kotlin instrumentation: SHA-256 roundtrip1/65536/65537 bytes,
  18 МиБ и ровно128 МиБ, short reads, пустой/oversized input, offset,
  corrupt hex, запись после close и ошибки write/flush/close passed.
  Каждое сообщение не больше64 КиБ binary. Измеренный внутри этой
  синтетической suite peak Java used201327784 bytes не является
  совокупной памятью APK или приёмкой A61.
- Windows release fixture + настоящий Chromium/File/UI: валидный архив
  18875391 bytes прошёл отказ IDB до send, три потерянных ответа,
  reload/exact replay, одну независимую копию, весь текст и trash/restore.
- Android API33/x86_64: исходный проблемный файл18875344 bytes выбран
  через Device/SAF без Java OOM. Его тяжёлый граф не завершён в диагностике;
  pending и профиль сохранены отдельно, этот импорт не считается passed.
- Окончательная fixture изолирует объём:18875391 bytes, имя колонки18 МиБ,
  обычная карточка. Настоящие UI/SAF→prepare→IDB→IPC импортировали ровно
  одну копию. Общий API проверил точный текст/колонку/карточку, trash/restore.
  Первоначальный ответ не подтверждён по штатному timeout; ручной повтор
  прежнего ID в UI подтвердил импорт и удалил pending. Дубликатов нет.
- Общий prepare/store создал export intention; обычная кнопка проверки
  доставила его и подготовила архив. Отмена системного сохранения прошла.
  Из-за медленного debug space.list повторная проверка доступа скрыла панель;
  сохранение затем вызвано тем же production File helper в test runner,
  все действия picker/filename/SAVE выполнены Device/agent-device.
  Файл18876417 bytes побайтно соответствует SHA-256 исходного export receipt.
  Это проверка File/SAF helper; полный production Android UI/release профиль
  и задержки отдельно не принимаются.

Первый Windows debug запуск отказал по30s route.fetch. Повтор с ожиданием
backend180s дошёл до успешного импорта/reload, но10s connection probe оставил
кнопку повтора disabled. Оба исходных лога сохранены. Финальная release
проверка прошла; продуктовые таймауты и согласованные latency targets не
изменялись ради теста. Все большие fixtures синтетические и не заменяют
наборы1000/5000/5000 из EV-193.

ADR-0097 описывает bounded File bridge. Полные hex/JSON/receipts/Automerge
по-прежнему требуют памяти. IndexedDB сохранён из-за размера исходных
запросов; квоты и ресурсные отказы остаются корректными отказами до отправки.
Пять правил: выбор/отмена/удаление и trash/restore обратимы; общий API и
fresh authority/replay сохранены; user/agent/development/architecture docs
обновлены; File bytes подтверждены Windows/Android; SQLite/Service остаются
источником прикладных данных. Реальные P09 и память4/2 ГБ не приняты.

Финальная native Android suite607 passed/0 failures, включая отдельный
1000-card search probe и парные проверки. Сборка x86_64 APK и test APK
прошла. Host609 passed/0 failures, Clippy, OpenAPI/types и UI build passed.

Исходный APK и34 критических product/WebView/no_backup файлов восстановлены
с равными SHA-256. Тестовые профили сохранены локально; собственные файлы,
папка, namespace locks и instrumentation APK удалены. Эмулятор выключен
через Device. Итоги всех четырёх карточек — LOG-1185; локальные fingerprints
исходников и evidence находятся в ignored `docs/reports/fix-23/`.
