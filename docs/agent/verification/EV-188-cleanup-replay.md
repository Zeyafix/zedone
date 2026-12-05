# EV-188 — Windows cleanup replay

Дата: 2026-12-05. Шаг FIX.19; GAP-062, T16/A63.
Статус: verified локально в scope host readiness guard; новый CI/интеграция ещё впереди. Точный timing исходного CI неизвестен.

## Карточка

- Цель: установить механизм отказа очистки после lost outcome/reload/точного
  replay, не подменяя источник новым нажатием или ослабленным assertion.
- Источник: PR163/head7173c70142a0a692495bcb891db3951f659cd2f4,
  Windows shell145261320447, host47395894462 attempt1. Input regressions,
  Markdown, main lifecycle/touch и maintenance до cleanup passed.
  Первое false/true/desktop cleanup: repeat button не скрылась за30000ms;
  Windows gate145275574366 корректно failed.
- Evidence: metadata/jobs14/annotations/job logs/полный original ZIP28/CRC/
  SHA сохранены privately; workflow artifacts0. CI failure.txt/screenshot
  не были опубликованы, точный backend/UI исходного сбоя неизвестен.
  Шесть cleanup/client/fixture blobs равны nightlyc7f883f, input diagnostics
  не импортируется cleanup runner. Один unchanged local run6 cases passed.
- Scope: ограниченный controlled reload/readiness/layout/click/request
  эксперимент в isolated synthetic fixture; при доказанном механизме
  минимальный helper/test fix отдельно от PR163. Product/API/SQLite/права,
  стирание рабочих данных, повтор клика,30s/workflow limits вне scope.
- Гипотеза: асинхронная загрузка UpdatesPanel после reload может перемещать
  кнопку между pointerdown/up; исходный CI это пока не доказал. Проверить
  настоящим DOM/layout/network barrier, без искусственного DOM value/click.
- Проверки: исходный assertion red→green только если механизм подтверждён;
  один реальный click, exact same request, финальные все6 cleanup scenarios,
  Chrome/Opera, docs/privacy/comments/история; новый CI ещё не выполнялся.
- Обратимость/отказ: prepare/cancel и все прежние keep/delete combinations,
  original pending intention/посторонние файлы/другая установка сохраняются;
  только синтетическое хранилище fixture, удаляемое после завершения.
- Передача: active_work FIX.19; PR163 source/body прежние, watch off,
  retries/merge нет. GAP-059 остаётся отдельным неизвестным IME расследованием.

## Причинный эксперимент и исправление — LOG-1136

В isolated real cleanup fixture удержан настоящий updates.execute/inspect
после reload. Старый single click с контролируемым интервалом pointerdown/up
начат на repeat target y430.8125. Настоящая загрузка UpdatesPanel переместила
его на y895.0625 до pointerup: trusted pointerdown по кнопке, pointerup/click
мимо. Счётчик apply requests остался3→3, сохранённый pending body неизменен;
исходный30000ms hidden assertion корректно red. Без DOM click/value mutation,
второго нажатия или backend repair. Guard появления реальных update-fields
перед тем же одиночным нажатием дал3→4 requests и exact original replay,
trusted click по repeat/исходные protected-file assertions green.

Это доказанный механизм недостаточной готовности host test, не запись
точного layout/input состояния исходного GitHub runner. В исходном CI
DOM failure artifact отсутствует, поэтому совпадение timing не заявляется.

Отдельная fix/gap-062-cleanup-replay-readiness создана от актуальной
nightlyc7f883f, PR163/local-origin остаются7173c70. Safety stash и шесть
связанных checkpoint документов сохранены побайтно; EV-181/185/187 и
журнал сохраняют происхождение принятого порта/предыдущего CI. Четыре
source-файла диагностики PR163 в fix не переносятся; product Rust/UI/API/
SQLite/workflows прежние. Runtime diff — только существующий host runner.

Теперь общая readiness подготовительных действий ждёт connection ready,
видимые enabled update-fields и прежний updates aria-busy=false. После
copies-only reload тот же guard выполняется до одного repeat.click, затем
ожидается свободная cleanup section. Если working data удалены, UpdatesPanel
отсутствует и его поля не ожидаются. Исходные body/ID/expected/plan/
confirmation assertions, final hidden/success30s, независимые выборы/foreign
copies/manual export/другая установка/reopen и cleanup сохранены.

В обеих copies-only desktop/touch ветвях регрессия удерживает updater ответ,
ждёт ready connection/idle cleanup, проверяет отсутствие полей и что
readiness ещё не наступила после двух кадров. Затем освобождает response и
проверяет прежний replay. Gate освобождается и в finally. Детерминированный
negative control без единственной update-fields wait строки корректно red
на readiness assertion; source runner не менялся между финальными тестами.

## Локальные результаты

- Штатный Chromium:6/6 desktop/touch cleanup combinations passed.
- Установленные Chrome/Opera:12/12 combinations passed с теми же assertions.
- Controlled old30000ms red→guarded green, one click/request/pending/body и
  реальный layout/event trace проверены; отдельный negative control red
  в предназначенной точке, не произвольная ошибка окружения.
- Source comment policy569 и diff/privacy/история/source equality passed.
  Новых Rust/product/Device/APK/Package прогонов нет: меняется только host
  test readiness; полный новый host/Linux/native CI/интеграция впереди.

Пять правил: все прежние cancel/keep/delete/refusal/scope/reopen проверки
сохранены и passed; общий human/agent cleanup API не менялся; developer/agent
документация обновлена; продуктовый Windows/Android код прежний, новый
native run не заявляется; authoritative storage/команды прежние. A63/T16
получают только evidence, full P08/P09 не принимаются.

FIX.19 verified локально, GAP-062 in_progress до actual CI/интеграции;
исходный CI failure сохранён и не подменяется локальным успехом. Далее
самостоятельный PR в nightly, его полный CI и feedback; после приёмки
обычный merge новой базы в PR163 и полный новый CI без old-head retry.
GAP-059 и его actual native причина остаются отдельно открыты.
