# EV-189 — Linux host instance startup после освобождения lock

Дата: 2026-12-05. FIX.20/GAP-063; T16/T11.
Статус: done в scope test-release; PR165/head4dde2ea принят в nightly7011285 после full CI39/required4/equal tree. Исходная Linux причина неизвестна.

## Карточка

- Цель: проверить механизм отказа host после release тестовой блокировки,
  не ослабляя исключительное владение каталогом и readiness/refusal проверки.
- Источник: PR163/head0d6c118, replacement host47488415576/Linux
  shell145575490836. Instance test occupied_directory_is_refused_before_database_or_http_and_unlock_allows_start
  failed на endpoint assertion47,4/5 tests passed за0.04s. Browser/Markdown
  не достигнуты. Исходный stderr/точная stdout line helper не сохранил;
  metadata/jobs/annotations/full job log/SHA сохранены privately.
- Исходная ревизия: test/instance/serve-shell blobs равны nightlyc242f06,
  четыре diagnostics source PR163 не меняли запуск процесса.
- Гипотезы: lifetime duplicated/inherited lock descriptor против early IO/
  owner/control startup errors. Нельзя объявлять отсутствие endpoint
  доказательством конкретного flock отказа без дополнительного evidence.
- Scope: bounded synthetic file-lock/host experiment. При подтверждении —
  минимальная детерминированная regression и explicit test unlock отдельно
  от input diagnostics; product ownership/API/runtime не менять без причины.
- Проверки: сохранение refused до release/no DB/no HTTP, original15s ready
  после release, alias/concurrent ownership/independent dirs/crash restart,
  clone lifetime/negative control при применимости, fmt/clippy/Windows и
  обязательный actual Linux CI. Локальная Linux среда недоступна; не выдавать
  Windows за Linux приёмку, не устанавливать WSL в рамках этой задачи.
- Обратимость/отказ: отдельные synthetic dirs, child kill/wait и descriptor
  release; исходные refs/checkpoints/CI failure сохраняются. Нет retry/sleep/
  увеличения15s/снятия production owner gate/нового полномочия агенту.

## Основание эксперимента

[Rust std File](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock)
описывает освобождение lock после закрытия всех duplicated/inherited handles
или explicit unlock. [Unix flock](https://www.man7.org/linux/man-pages/man2/flock.2.html)
связывает lock с open file description. Это обосновывает проверку семантики,
но не восстанавливает исходный stderr и не исключает другие причины CI.

## Воспроизводимый механизм и граница вывода

Без unsafe и изменения host два независимых synthetic lock-файла показали:
закрытие исходного `File` при живом `try_clone` сохраняет блокировку;
`File::unlock` освобождает её при ещё живом клоне. Все probe files удалены.
Проверка с настоящим `serve-shell` подтвердила переходы одним стартом на
каждый: held lock → отказ без БД/HTTP; close-only с клоном → тот же отказ;
explicit unlock с живым клоном → валидный ненулевой loopback и созданная БД.
Дочерний host завершён/ожидаем, дескрипторы освобождены. Подробные результаты
и исходники эксперимента остаются локально в игнорируемых отчётах.

Это доказательство ошибочной предпосылки «drop одного handle снимает lock».
Существование дубликата/унаследованного FD в исходном Linux CI не доказано:
старый helper не сохранил stderr. Другие ранние startup ошибки не исключены.
Успешный новый run не восстанавливает причину старого отказа.

## Независимое исправление

Ветка `fix/gap-063-instance-test-release` от принятой nightlyc242f06.
Только `ui/src-tauri/tests/instance.rs` меняет исполняемый код:

- Тест явно снимает свою блокировку до следующего старта, удерживая клон
  вплоть до успешного readiness. Это регрессия именно release, а не ожидание
  подходящего планирования процессов.
- При EOF/неожиданном stdout helper завершает и ожидает child, читает не
  более4096 bytes stderr и публикует только класс `already_running`,
  `startup_unavailable` либо `other` и booleans. Сырые строки/пути не выводятся;
  произвольные не-UTF8 bytes не ломают классификацию.
- Прежние no HTTP/no DB/refusal, loopback/nonzero port,15s, один старт после
  каждого перехода, alias/crash restart/concurrent exactly-one/independent
  directories/invalid lock assertions сохранены. Production Instance/host/
  API/SQLite/workflows не меняются; нет retry/sleep/увеличения timeout.

PR163/head0d6c118/source diagnostics/body сохранены; изменения его четырёх
input source не перенесены в эту независимую ветку. Safety stash и побайтовые
checkpoints plan/queue/EV-187/188/189 сохранены перед сменой базы. Связанные
незакоммиченные записи принятого FIX.19 и отказов PR163 включаются по
происхождению, чтобы не потерять историю. Превышение ориентира300 строк
объясняется одной неделимой передачей evidence; нового поведения здесь нет.

## Положительный и отрицательный контроль

Первый полный instance suite:5/5 passed. После замены чтения диагностики
на bounded bytes из final source создана временная копия теста, в которой
удалена только строка explicit unlock. Точный occupied-directory test
детерминированно failed: stdout empty, stderr class already_running,
0 passed/1 failed, exit101. Временная копия удалена в finally; final source
не менялся. Это ожидаемый отрицательный контроль, не failed приёмка.
Окончательный `cargo +1.99.1 test --manifest-path ui/src-tauri/Cargo.toml
--locked --offline` passed:25 tests, включая все5 instance и прежние
application/installation/cleanup/shell/shutdown. `cargo +1.99.1 fmt
--manifest-path ui/src-tauri/Cargo.toml -- --check` и `cargo +1.99.1 clippy
--manifest-path ui/src-tauri/Cargo.toml --all-targets --locked --offline
-- -D warnings` passed; `bun run check:comments` —569 source files passed.
Source после negative control и этих проверок не менялся. Это локальный
Windows результат, actual Linux/full CI ещё не принят.

## Завершившийся исходный CI

PR163/head0d6c118: все39 outcomes terminal —36 SUCCESS/1 expected skip/
2 failures, только Linux shell и его strict aggregate. Windows и Android
SUCCESS, полный feedback пуст. Replacement workflows47488415576/47488415634/
47488415506 attempt1: failure/success/success, jobs14/22/3; сохранены полные
metadata/jobs/ZIP121/478/15 entries/CRC/SHA. Исходный отказ не перезапускался,
не отменялся и не переименовывался в успешный; startup stderr неизвестен.
PR163 blocked на отдельной приёмке FIX.20, watch выключен после terminal
readback. После её интеграции — обычный merge базы и новый полный CI163.

## Пять правил

Обратимость — explicit release и cleanup synthetic children/handles проверены;
отказы и восстановление владельца сохраняет instance suite. Человек/агент —
продуктовый API и полномочия прежние, нового действия нет. Документация —
этот EV, журнал, очередь и developer shell guide. Паритет — это desktop-only
process test, локальный Windows evidence не заменяет actual Linux CI;
Android runtime не меняется, отдельной UI-приёмки здесь нет. Источник истины —
прежний OS lock и одна SQLite, тест не создаёт дополнительного owner gate.

Следующий шаг: отдельный PR от nightly и полный actual CI/feedback до
решения об интеграции. GAP-063 in_progress, исходная CI причина неизвестна;
GAP-059/P08/P09 не закрыты.

## Публикация — LOG-1146

[PR165](https://github.com/Zeyafix/zedone/pull/165),
head4dde2ea7ed720669589f78e77dc384cf051a9417,
fix/gap-063-instance-test-release → nightlyc242f06.7 files/439 additions21
deletions, только один executable test source. Stage/source-tested equality/
privacy/noreply/98 definitions-states/94 IDs/обе истории passed; local/origin
head равны. Native create auto-linked, title/body/head/base readback совпал,
behind0/mergeable/autoMerge=false, feedback пуст без pagination/threads.
Начальные3 route checks pending, failed0; full actual CI/интеграция впереди.
Source/body после публикации прежние. PR163 blocked/watch off/source0d6c118
сохранён, retries нет. FIX.20 verified локально/GAP-063 in_progress; далее
CI165/feedback перед отдельной интеграцией, затем обычная новая база163.
GAP-059/исходная Linux причина остаются неизвестными.

## Первая required — LOG-1147

PR165/head4dde2ea:6 SUCCESS/1 expected skip/29 pending, failed0;
environment (windows-2025) required SUCCESS. Полные workflow47491298837/
attempt1 metadata/jobs3/ZIP15 entries/CRC/SHA и native log tail сохранены.
Linux/Windows shell, native Android и три platform aggregates ещё не
приняты; full39/required4/интеграция pending. Feedback пуст без pagination,
behind0/mergeable/autoMerge=false. Source/body/retries прежние, watch уже
активен и не менялся. FIX.20 verified локально/GAP-063 in_progress;
исходная Linux причина неизвестна, далее полный CI165/feedback.

## Android CI принят, host pending — LOG-1148

PR165/head4dde2ea:26 SUCCESS/1 expected skip/10 pending, failed0;
required Android/environment SUCCESS. Android47491298806/attempt1 completed
SUCCESS, все22 jobs SUCCESS, native edit/agent reverse/cleanup подтверждены
полным shell log. Metadata/jobs/ZIP478 entries/CRC/SHA и native gate tail
сохранены. Linux shell с изменённым instance test и остальные Windows/Linux
checks ещё pending; full39/required4/интеграция не приняты. Feedback пуст,
behind0/mergeable. Source/body/retries/watch прежние; next — полный CI165.
GAP-063 in_progress; actual original Linux причина неизвестна.

## Actual Linux/Windows instance прошла — LOG-1149

Head4dde2ea:36 SUCCESS/1 expected skip/1 pending, failed0;
required Windows/Android/environment SUCCESS. Linux shell145584496970 и
Windows shell145584496950 SUCCESS, native logs подтвердили exact occupied
test и instance5/5 (0.05s/0.96s). Windows gate145590161709 подтвердил
ROUTING/REQUIRED/RESULT=success/true/success. Tails bounded/truncated и
readback сохранены, полный host ZIP ожидает terminal workflow. Linux
prototype-ui и будущий Linux gate ещё не приняты, full39/required4/
интеграция pending. Feedback пуст/behind0/mergeable/source/body/retries/watch
прежние. Это actual regression evidence, не причина исходного CI: startup
stderr неизвестен. GAP-063 остаётся in_progress до full CI/интеграции.

## Интеграция — LOG-1150

PR165/head4dde2ea принят:38 SUCCESS/1 expected skip/required4 SUCCESS,
полный feedback пуст. Host/Android/environment workflows attempt1 SUCCESS,
jobs14/22/3, полные metadata/jobs/ZIP121/478/15 entries/CRC/SHA сохранены.
Actual Linux/Windows instance5/5 и все6 cleanup combinations, прежняя native
Android edit/reverse/cleanup матрица passed. Native merge создал nightly
7011285e97286038650d053b50d85a1eead520bb, parentsc242f06+4dde2ea,
tree14d03e8937acc78c3bc4aa19a777eb034b7cc9b0 равен checked head.
Три dirty checkpoints/patch сохранены до merge, feature local/origin
сохранена, watch165 off. Body закрытого PR не редактируется.
FIX.20 done/GAP-063 resolved только для доказанной test-release предпосылки;
original startup stderr/точная причина исходного Linux CI неизвестны.
Далее обычный merge новой базы в163 и новый полный CI, input diagnostics
source остаётся прежним. GAP-059/полный P08 не закрываются.
