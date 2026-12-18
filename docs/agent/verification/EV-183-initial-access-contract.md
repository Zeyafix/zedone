# EV-183: контракт первоначальной настройки доступа

Дата: 2026-12-04. Шаг P08.07.1; GAP-060, T11/A08.
Статус: P08.07.1 done; контракт интегрирован в nightlye8814e6.
Продуктовая реализация и runtime-проверки не выполнены.

LOG-1104: PR159/head0c487bd интегрирован с equal tree4ea3ed78 после
полного docs CI11:7 SUCCESS/4 expected skips/required4 SUCCESS и пустого
feedback без pagination. Все3 workflows attempt1 SUCCESS, полные logs и
metadata сохранены/проверены. Feature local/origin сохранена, watch выключен.
Далее P08.07.2.1 в отдельной ветке от merge SHA; прежние ограничения ниже.

Текущая точка LOG-1103: [PR159](https://github.com/Zeyafix/zedone/pull/159),
head0c487bd100564557b6d945342d504aa6e51b36ef, base nightly. Семь docs,
392 additions/10 deletions; staged privacy/scope/noreply/diff checks passed.
Readback title/body/head/base совпал, behind0/mergeable, feedback пуст.
Начальные3 routing checks pending; полный применимый CI/интеграция ещё
не приняты. После успеха продолжить .2.1; feature сохранить. Checkpoint локален.

Продолжение LOG-1102: разработчик поручил продолжить; подготовка commit/PR
в nightly после проверки полного docs scope. Новый CI/feedback/интеграция
ожидаются; прежний локальный результат ниже не выдаётся за их успех.

## Рабочая карточка

```yaml
step: P08.07.1
base_revision: a3f9d88392a17f1c2547851eeed4cbc3a1f35673
goal: "Определить проверяемый безопасный контракт первого локального доступа без fixture"
requirements: [T11, A08, GAP-060, ADR-0037, ADR-0040, ADR-0053]
dependencies_evidence: [EV-058, EV-173, EV-174, EV-175, EV-182]
scope: [ADR-0095, "уточнение ADR-0037", "agent access", "work-queue", "plan-journal", EV-183]
checks: ["сопоставить контракт с кодом storage/shell/transports", "проверить ссылки и полный diff", "сохранить определения/состояния 98 критериев и прежние issue rows"]
reverse_and_failure: "Отмена до выдачи, отказ существующей установке, атомарность/неизвестный commit, отзыв/замена без повторного bootstrap"
result: "verified локально: контракт/ссылки/diff/audit passed; только документация, без commit/PR/CI"
evidence: [EV-182]
next: "Подготовить интеграцию .1; после неё развернуть P08.07.2.1"
```

Исходные изменения `plan-journal.md` и EV-182 сохранены побайтно при
создании `feat/p08-07-initial-access-contract`; резервные копии и SHA-256
находятся только в ignored `docs/reports/p08-07-contract/baseline`.

## Основание и проверенная граница

[ADR-0095](../../architecture/decisions/0095-initial-local-access.md) задаёт
одну доверенную точку: авторизованный владелец установки явно подтверждает
первую прикладную выдачу, затем работает обычный API данных. Объём больше
300 строк вместе с исходными checkpoints объясняется одним контрактом и
его неделимой матрицей сбоев/транспортов; продуктовой реализации здесь нет.

Осмотрены исходники базы a3f9d88:

- [access.rs](../../../crates/storage/src/access.rs): bootstrap проверяет
  subjects/marker и записывает только Administration; не доставляет сессию,
  не проверяет полноту пустой установки или внешний owner credential.
- [lib.rs](../../../ui/src-tauri/src/lib.rs): session определяется файлом,
  поэтому Unconfigured не доказывает отсутствие уже выданных прав;
  Shell связывает Service, Maintenance и Android IPC.
- [maintenance.rs](../../../crates/adapters/src/maintenance.rs) и
  [emergency.rs](../../../crates/storage/src/emergency.rs): отдельные owner
  session/авторизация, блокировки и durable recovery epoch уже существуют.
- [web.rs](../../../ui/src-tauri/src/web.rs) и
  [http.rs](../../../crates/adapters/src/http.rs): local host и maintenance
  маршрутизация отличаются от Service/сети устройств; расширить dispatch
  надо явно, сохранив Bearer/origin/Host guards.

Это статическое сопоставление, не новый runtime-прогон. Зависимости:
[EV-058](EV-058-p03-05-acceptance.md),
[EV-173](EV-173-desktop-application-lifecycle.md),
[EV-174](EV-174-windows-installer.md), [EV-175](EV-175-android-packages.md).
Фактический отказ пустой поставляемой установки остаётся в
[EV-182](EV-182-delivery-lifecycle-acceptance.md).

## Выполненные проверки документации

- `python docs/reports/p08-07-contract/update-and-audit.py`: passed;
  98 определений/состояний критериев и 92 issue IDs/состояния сохранены.
  T11/A08 и GAP-060 получили только дополнительную evidence; остальные
  96 критериев и 91 issue row прежние. Вся прежняя история сохранена.
- Проверены 36 относительных ссылок, готовность интегрированных зависимостей
  .1 и состав diff: только документы; исходный EV-182 побайтно прежний.
  Machine-specific SHA-256/audit находятся в ignored reports этого шага.
- `git diff --check`: passed. Полный scope просмотрен, новые ADR/EV
  проверены отдельно от tracked diff; отсутствуют продуктовые/CI изменения.

Новых runtime-тестов, Device, EXE/APK и CI здесь нет: проверяется контракт,
а не его реализация. Групповые локальные timeouts GAP-061 не перепроверялись
и не закрывались документационным аудитом.

## Обязательная матрица реализации

Все строки ниже — **planned/not_run**, не результаты этого шага.
Каждое изменение состояния проверяется после reopen/restart; общие storage
и controller случаи обязательны на Windows и нативном Android.

| Случай | Ожидаемый результат | Шаг |
| --- | --- | --- |
| Пустой startup; inspect/открытие формы без подтверждения | Нет subjects/ключа/выдачи; доступна явная настройка | .2.1–.3 |
| Owner + свежее expected + confirmed | Один бессрочный Administration, marker/receipt атомарны; никаких неявных прав на старые пространства | .2.1/.2.2 |
| Нет ключа, business Administration/RW/Read, делегированный maintenance key, подставленный subject | Отказ до чтения состояния/replay и без эффекта | .2.2/.2.3 |
| Пустая база с чужой/повреждённой session; существующие subjects/marker; nonempty legacy без прав | Отказ без перезаписи/присвоения данных | .2.1/.2.2 |
| Неизвестная/повреждённая схема, recovery/cleanup/stopping, потерянная внешняя привязка | Blocked/unavailable; bootstrap не используется для восстановления | .2.1/.2.2 |
| Fault до durable pending / до commit любого DB компонента | Нет полномочий/частичной выдачи; pending с доказанным отсутствием эффекта безопасно повторим/отменяем | .2.1/.2.2 |
| Process-exit после pending, после DB commit, после session, до completed и до удаления pending secret | Restart обнаруживает pending; тот же ID/ключ завершает исходную доставку; новый ключ/subject не появляются | .2.2 |
| Неизвестный commit; несовпадающие journal/receipt/ключ/owner/epoch | Только доказанный исходный повтор; несовпадение закрывает запись и сохраняет диагностику | .2.2 |
| Cancel до commit, late cancel, повтор отменённого initialize | До commit отмена удаляет только свой секрет; после commit отказ; отменённый ID не возобновляется | .2.2 |
| Две вкладки/CLI; тот же ID с иными параметрами; новый ID при pending | Один победитель; изменённое намерение/устаревшее expected отклоняется; исходный retry без дублей | .2.1–.2.3 |
| Отзыв/replace после commit и поздний initialize/replay | Старый ключ не публикуется/не оживает; marker не сбрасывается | .2.2/.2.3 |
| Передача администрирования, отзыв прежнего; попытка отзыва последнего | Обычный общий access API; последний бессрочный администратор защищён | .2.3/.3 |
| Local HTTP, CLI, Android IPC с одинаковым намерением и owner credential | Один controller/результат; никто не вызывает raw bootstrap напрямую | .2.3 |
| Чужие/дублированные Origin/Host/Authorization, Fetch-Site, большой/нестрогий JSON | Отказ, без утечки ключа, состояния и эффекта | .2.3 |
| Сеть устройств/Tailscale и прямой Service, включая предъявленный owner key | Setup и получение локального владельца недоступны | .2.3 |
| Проверка pending/receipt/ответов/logs/intentions/снимка | Секрет только в разрешённом локальном secret-bearing состоянии; не в обычных receipts/JSON/логах/argv | .2.2/.2.3 |
| Чистые реальные EXE/APK без seed: setup → пространство/колонка/карточка человеком и агентом | Chrome/Opera и Android Device: обычный общий API, restart, обратные действия; каналы изолированы | .3 |

Process-exit не выдаётся за аппаратный power-loss; физический ARM64 runtime
сохраняет отдельную границу. Сценарии .3 выполняются на новых поставляемых
артефактах после .2, а не на прежнем APK с тестовым доступом.

## Передача и правила проекта

Очередь делит P08.07.2 на внутреннюю транзакцию (.2.1), durable controller
(.2.2) и общий wire/transports (.2.3). Следующая реализация начинается после
интеграции контрактного шага; рабочая карточка и точные команды определяются
по фактическому исходному коду, размер контроллера оценивается до кода.
Документация пользователя пока честно описывает отсутствие настройки;
обновление реального пользовательского сценария входит в .3.

Пять правил AGENTS на уровне контракта: cancel/отзыв/замена и их границы;
один API человека/агента; ADR/agent docs/очередь актуализированы; общая модель
Windows/Android с обязательными будущими native проверками; SQLite — источник
прикладных прав, journal — только доставка, типы API производны от core.
GAP-060 остаётся open, T11 partial/P08.06.3 blocked, A08 passed не расширен.
GAP-061/BUG-021 и остальные критерии/проблемы прежние. CI/интеграции,
Device/новых пакетов, P09/main/tag/Release в этом шаге нет.
