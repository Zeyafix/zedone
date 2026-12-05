# EV-181 — Android text input GAP-059 и приёмка P08.06

Дополнение EV-187/LOG-1128: PR161 принят nightlyc7f883f после полного
CI39/required4 и recovery native Markdown. GAP-059 остаётся in_progress:
controlled IME composition воспроизводит suffix при полном выделении;
состояние IME исходного CI/безопасный fix ещё не доказаны. FIX.18 отдельно.

Дополнение EV-187/LOG-1127: на PR161/head6f06de1 повторилась неполная
замена Markdown после установленного guard. GAP-059 снова in_progress,
отдельный FIX.18; FIX.16 done и результаты ниже сохранены как история
проверенного scope. Один адресный recovery pending, merge161 отложен.

Дополнение EV-182/LOG-1095–1096: отдельная packaged lifecycle приёмка
подтвердила A11/A27/A37 на actual source9ad3683. FIX.16/GAP-059 прежние.
T11 partial/P08.06.3 blocked на начальном доступе GAP-060, следующий
P08.07.1; BUG-021 not_reproduced/открыт до повтора, GAP-061 локальные
CI guard5s timeouts отдельно. Ниже история FIX.16.

Текущая точка LOG-1093: PR157/head0003d71 → nightly7cb2ad2, checked tree
равен. Исходный и replacement CI37/required4 SUCCESS, полный feedback пуст;
FIX.16 done/GAP-059 resolved только в scope helper. Точный исходный WebView
timing неизвестен. Full P08.06/P09 не принят, BUG-021 not_reproduced/открыт.
Ветка сохранена, active_work null; ниже исторические локальные evidence.

## Рабочая карточка

- Шаг: FIX.16, затем сведение P08.06.3/P08.06 по поручению разработчика.
- База: nightly9eb1f7a94554c378a4c1dc3c8e0a8a82cacbe819;
  отдельная ветка fix/gap-059-android-input. Три исходных изменённых документа
  сохранены побайтно с binary patch в ignored docs/reports/fix16/checkpoint.
- Цель FIX.16: установить причину неверного native заполнения Markdown,
  проверить минимальное исправление без ослабления assertions/10000ms/15m.
- Scope: native input helper, причинная регрессия и необходимые evidence/docs.
  Продуктовый код меняется только при доказанном продуктовом дефекте.
- Требования: T08/T16/A41 для FIX.16; T11/A11/A27/A37/A60/A63 для P08.06.
- Зависимости: EV-180/LOG-1080/1084, P08.06.1/.2 done; EV-179/LOG-1070/1073
  подтверждает actual Actions nightly15 и две независимые signing copies.
- Проверки: исходные CI logs, причинный red→green, host native-controls,
  Android через Device/agent-device, сохранность исходных APK/данных;
  затем аудит поставляемой матрицы и доступные проверки P08.06.
- Обратимость/отказы: синтетические fixtures удаляются, APK/данные и права
  восстанавливаются; неверный ввод обязан завершать проверку отказом.
- Результат: FIX.16 verified локально; сведение P08.06 выполнено в доступном
  scope ниже. Новый exact-head Android CI/интеграция ещё не выполнены.
- Следующий шаг: проверить изменённый helper полным exact-head Windows/Linux/
  Android CI, затем завершить сведение P08.06.3; BUG-021 возобновить при повторе.

## Исходное свидетельство

Android run47110694122 attempt2/d1746e7, shell: ожидаемый новый Markdown
появился в начале поля, но после него остался хвост исходного текста начиная
с `*важно**`. Фокус был на card-description; та же смешанная строка сохранилась
через общий API, статус «Сохранено», pageErrors пусты. Это исключает полную
потерю доставки текста; механизм неполного выделения ещё требует проверки.
Исходный полный log/annotations сохранены в ignored reports EV-180.

## FIX.16 — LOG-1086

Дефект helper: после подтверждения CDP `Ctrl+A` сразу выполнялась вставка,
без проверки фокуса, доступности и полного выделения. В контролируемом host
browser выделение сначала ограничено первыми10 UTF-16 единицами (граница
исходного CI), затем завершается через animation frames. Прежний helper
получает новый текст плюс старый хвост и падает на исходном10000ms assertion;
исправленный выполняет точную замену одним касанием/выделением/вставкой.
Это причинный red→green для неполного выделения, но точный источник задержки
в прежнем Linux WebView не восстановлен и нативный CI failure не воспроизведён.

Теперь helper ждёт фокус/доступность, затем диапазон0..value.length до
единственной вставки. Точное итоговое значение проверяется как раньше.
Все ожидания после касания делят прежние10000ms;15m workflow, матрица,
исходные прикладные assertions и cleanup не меняются. Повторной вставки,
DOM value assignment, изменения продукта/API/SQLite нет.

Проверены Unicode/многострочный Markdown, задержанное полное выделение,
очистка/возврат и незавершённое выделение. Последнее заканчивается исходным
TimeoutError без изменения текста; счётчики подтверждают отсутствие повторов
и вставки при отказе. Регрессия включена в прежний checkNativeControls,
поэтому выполняется существующим host CI без нового маршрута.

## Локальные результаты — LOG-1087

- `bun run ui:check --main` с существующим закреплённым Node24.22.1:
  exit0; TypeScript/Vite, fmt/clippy,25 shell Rust tests, штатные30 Bun tests/
  187 expectations, desktop lifecycle, три browser slices и maintenance/
  unsupported schema/все6 cleanup combinations passed. Native-controls guard
  и общий touch Markdown/search прошли с изменённым helper. По умолчанию PATH
  указывал Node26.8.1, guard правильно отказал до прогона; baseline использован
  через UI_NODE_PATH без изменения требований/установки нового инструмента.
- Пять целевых delivery suites:28 tests/632 expectations passed.
- Native-controls guard отдельно прошёл Chrome158.0.8127.107 и
  Opera158.0.8127.37: delayed selection, exact replacement, clear/reverse,
  refusal без вставки и moving/busy touch target. Это целевые проверки helper,
  не новый полный UI-прогон этих двух браузеров.
- Source comment policy565 files и diff checks passed. Нового exact-head
  GitHub CI, commit/push/PR/merge нет.
- Device Android13/AOSP x86_64: exact Actions nightly0.1.0.15, source9ad3683,
  package run47063608077; APK SHA проверен до установки в отсутствующий пакет.
  Чистая unconfigured shell открылась. Настройка доступа пользователем не
  проверялась: для Markdown использован отдельный API-created synthetic owner
  fixture. Device/agent-device выполнил все UI launch/tap/fill/Back/restart.
- Device exact AX values подтвердили60 UTF-16 units нового Markdown и334
  исходного текста при обратной замене, включая Unicode/переносы. После
  перезапуска новый Markdown отрисован; скопированный native persisted snapshot
  прочитан через общий Service/HTTP API: точная правка в истории, исходное
  описание восстановлено, заголовок/completion прежние. Прямая запись SQLite
  для проверки продукта не использовалась.
- Native test использовал Device input, а не CI CDP helper. Это проверка
  продукта/данных, не native runtime-проверка нового helper. Та требует CI.
- Перед synthetic тестом исходные local APK/product/WebView сохранены;
  старая development APK не открыла новый fixture, scope не принят и не выдан
  за GAP-059. Все25 исходных файлов и APK восстановлены по SHA-256; дальнейшая
  приёмка шла в отдельном own nightly. Он удалён после проверки; nightly/stable
  отсутствуют, staging удалён, исходная APK прежняя, Device выключен.

## Сведение P08.06

Три локальных actual Actions archives повторно сверены с ранее сохранёнными
GitHub digests; штатный verifyArtifact подтвердил7 файлов/manifest/checksums,
точные source/tree, source_dirty=false и acceptance_only=false. Хеши всех13
прежних evidence проверены. Это повторная проверка сохранённого комплекта,
не новый download/package run. Предыдущая чистая Windows19 events/585 hashes/
runner0/stderr0 и manual Android13→15 остаются принятыми LOG-1070; новые VM,
переустановка Windows и portable signing restore не запускались.

Два независимых encrypted signing backups и оба portable restores приняты
LOG-1073; сохранённый отчёт проверен отдельно от устаревшего checkpoint,
где второго USB ещё не было. Секреты/пути/пользовательские данные вне Git.

P08.06.1/.2 done остаются прежними; .3/родитель in_progress. GAP-059/FIX.16
ждёт нового native CI/интеграции; BUG-021 not_reproduced/открыт. Полные T11,
A11/A27/A37 остаются partial; A60/A63 passed не расширяются. Все98 определений
и состояний сохранены. Stable actual Actions/main/tag/Release, physical ARM64
и P09, а также первоначальная настройка доступа не принимаются этим срезом.

Пять правил AGENTS в scope: обратная замена/отказы/cleanup/SHA restoration;
общий API человека и агента; agent/development docs актуализированы;
Windows и native Android проверены с явной границей CI helper/physical ARM64;
единые продуктовые данные/source guards/manifest/signing pins сохранены.
Raw logs, snapshots и машинные manifests находятся в ignored docs/reports/fix16.

## Продолжение — LOG-1088

Разработчик поручил продолжить. Подготовлены ревью/фиксация и PR к nightly
из прежней отдельной ветки; полный новый exact-head CI ещё не пройден.
Код после локальных проверок не менялся. Связанные исторические checkpoints
PR156 включены в scope по происхождению. Объём больше300 строк объясняется
одним результатом FIX.16 и необходимыми evidence/передачей P08.06, независимой
продуктовой реализации нет. Прежние границы приёмки сохраняются.

## PR157 — LOG-1089

[PR157](https://github.com/Zeyafix/zedone/pull/157),
head0003d71fe6e56a15c3441439a5d6f67aca621b28,
fix/gap-059-android-input → nightly. Коммит включает8 согласованных файлов,
332 additions/23 deletions; staged review/privacy/noreply/audit98/90/diff passed.
Native create связал PR; readback title/body/head/base совпал, behind0/mergeable,
полный начальный feedback пуст. Full exact-head CI/required4 ещё pending.
FIX.16 verified локально; GAP-059/P08.06.3/full P08/P09/BUG-021 и все98 states
прежние. Merge/main/tag/Release не выполнялись. Итоговые checkpoints локальны
после push, выполняющийся head не меняется.

## Промежуточный CI — LOG-1090

Exact head0003d71:34 зарегистрированных outcomes,10 SUCCESS/1 expected legacy
skip/23 pending; environment required SUCCESS, будущие3 aggregates ещё
не зарегистрированы. Full37/required4 pending, ошибок и замечаний нет.
Behind0/mergeable, полный feedback пуст. Уведомление об одной успешной required
проверке не означает полный CI. Source head прежний, существующее наблюдение
продолжается; merge/изменения приёмки не выполнялись. Checkpoint локален.

## Android CI принят, host pending — LOG-1091

Exact head0003d71:29 SUCCESS/1 expected legacy skip/5 pending из35
зарегистрированных outcomes. Required Android/environment SUCCESS; будущие2
host aggregates ещё не зарегистрированы. Full37/required4 pending.
Native [android(shell)](https://github.com/Zeyafix/zedone/actions/runs/47135577627/job/144356755294)
SUCCESS: ci_logs tail подтверждает полный UI от workspace до Markdown, exact
API source/UI edit/agent reverse и probe cleanup. Новый CDP helper проверен
на настоящем Linux Android; первоначальный timing trigger не установлен.
Ошибок/замечаний нет, behind0/mergeable, полный feedback пуст. Source head
не меняется, merge/закрытие приёмки пока не выполнены; наблюдение продолжается.

## Полный исходный CI и replacement — LOG-1092

Исходный exact-head0003d71 принят:37 outcomes36 SUCCESS/1 expected legacy
skip, required4 SUCCESS, полный feedback пуст, behind0/mergeable. Все3
workflows47135577746/47135577627/47135577453 attempt1 success; полные
metadata/jobs/ZIP logs с CRC/SHA-256 сохранены privately. Native Markdown/
probe cleanup и новые guards Windows/Linux подтверждены полными logs.

Уточнение Testing в PR body запустило3 новых workflows через pull_request
edited на том же source. Body прочитан обратно и совпал, но latest CI
снова pending (новые host47140310225/Android47140310580). Агент не учёл
edited trigger заранее; исходный успех не заменяет новый результат.
Merge не выполнялся, больше body до интеграции не редактируется. Source
не меняется, отмен/обхода CI нет; существующее наблюдение продолжается.
FIX.16/GAP-059/P08.06.3 и все98 states прежние, ветка сохраняется.

## Интеграция — LOG-1093

Replacement runs47140310225/47140310580/47140310432 attempt1 SUCCESS;
37 outcomes36 SUCCESS/1 expected legacy skip, required4 SUCCESS, полный
feedback пуст, behind0/mergeable. Metadata/jobs/full ZIP logs/CRC/SHA-256
сохранены отдельно от исходного полного успешного CI. Combined Android log
содержит точный Markdown/UI/API/reverse/cleanup result; локальный архивный
индексатор поддерживает combined и per-step ZIP layouts. Source не менялся.

Native merge checked head0003d71fe6e56a15c3441439a5d6f67aca621b28 →
nightly7cb2ad2d23a607c86aa0932155519a9070cdbdbb; parents9eb1f7a+0003d71,
tree1c2a4d52689289b1eb67172d9abce7b5c845feda равен checked head.
Local nightly=origin/nightly, обе feature refs0003d71 сохранены;3 dirty docs
SHA-preserved при CAS reference update. Main/tag/Release прежние, watch off.

FIX.16 done, GAP-059 resolved в scope helper. Unknown original WebView timing
не объявляется установленным, продуктовый Markdown fix не заявляется.
Все98 definitions/states и89 других issue rows прежние; T08/T11/T16/A41
дополнены ограниченными evidence. T11/A11/A27/A37/P08.06.3/full P08/P09
не закрыты, BUG-021 not_reproduced/открыт. Пять правил AGENTS подтверждены
в прежнем scope: reverse/refusal/API/docs/Windows-native Android/единые data,
physical ARM64/user initial access/stable actual остаются отдельно.
Active_work null; checkpoints локальны после merge, post-merge CI и новый
Package artifacts не принимаются этой записью. Далее сведение P08.06.3.
