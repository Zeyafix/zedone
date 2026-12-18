# Постоянные намерения интерфейса

UI создаёт намерение через общий `prepare` и передаёт его `CommandClient`
только после сохранения. Adapter `ui/src/intention-store.ts` выбирает
IndexedDB для всех пяти namespaces. Реализация, миграция старого
localStorage и очистка описаны в [ADR-0096](../architecture/decisions/0096-indexeddb-intentions.md).

Контракт `IntentionStore` не менялся. Хранилище не содержит ключей доступа;
исходные ID, subject, operation и JSON body не меняются при restart/replay.
Права и результат команды определяет Rust Service. `list()` читает только
ключи, не загружая тела всех крупных запросов. Соединения короткоживущие;
сохранение ждёт завершения транзакции с запрошенной strict durability.

Перенос namespace выполняется перед load/list/save/remove под общим
Web Lock. Сначала валидация всех legacy-записей, затем атомарная запись и
сверка в IndexedDB, после commit — удаление точных legacy-значений.
Сбой удаления оставляет исходники для повторной сверки. Конфликт или
повреждение блокирует отправку и не исправляется заменой ID.
При подтверждённом reset рабочих данных очищаются оба хранилища, затем
сохраняется reset_epoch. Повтор эпохи не удаляет новые намерения.

Проверки:

- `bun scripts/check-indexeddb-intentions.mjs` — настоящий Chromium,
  миграция пяти namespaces, сбои до/после commit, конфликт/повреждение,
  quota/abort/blocked open, очистка, import/recovery 8 МиБ, полный
  перезапуск browser process и прежние права/subject/replay.
- `INDEXEDDB_BOUNDARY=true` включает отдельную проверку намерения с
  архивом ровно 128 МиБ. Это синтетическая проверка сохранения и доставки
  в тестовый transport, без построения продуктового графа и приёмки ОЗУ.
- `bun scripts/check-ui.mjs --main` включает store-проверки и UI-регрессию.
  `scripts/ui-pending.mjs` читает сохранённые IndexedDB-намерения и
  инъецирует отказ записи для проверок запрета отправки.
- `scripts/check-ui-android-ci.mjs` запускает ту же изолированную browser
  suite через `scripts/indexeddb-browser-suite.mjs`, включая import/recovery
  по 8 МиБ и настоящий restart APK. Этот runner предназначен только для CI;
  локальная проверка использует Device для запуска и перезапуска.
- `bun scripts/check-ui-large-import.mjs` экспортирует синтетическую
  Storage-fixture с 9 МиБ имени колонки через продуктовый API и проверяет File/UI, отказ записи до отправки,
  lost reply/reload/replay, одну независимую копию и обратные действия.

Скрипт store использует отдельную временную browser profile и origin;
данные пользователя не открываются. Browser suite также пригоден для
Android WebView через тестовый runner: он использует отдельную базу и
префикс localStorage, не очищая продуктовые данные. Локальный запуск и
ввод приложения выполняются только через Device/agent-device.
Результаты текущей локальной проверки — [EV-195](../agent/verification/EV-195-indexeddb-intentions.md).

BUG-024/FIX.23 отдельно фиксирует Java OOM Android File/SAF при упаковке
18 МиБ в полный hex/JSON до IndexedDB. Действующий store не исправляет
этот мост и не обещает обработку полного 128 МиБ графа в памяти устройства.
