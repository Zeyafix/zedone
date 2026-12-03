# EV-180 — Причина Android pairing startup BUG-021

## Рабочая карточка

- Шаг: FIX.15 / P08.06.3, BUG-021; поручение разработчика от 2026-12-03.
- База: nightly1a6f7c6, отдельная fix/bug-021-android-startup. Два исходных
  изменённых документа журнала/EV-179 сохранены в ignored reports.
- Цель: установить воспроизводимую причину отсутствия public.json при initial
  Android Rust-host readiness и проверить исправление.
- Scope: startup fixture/его runner и необходимая регрессия; продуктовый код
  только при доказанной причине. Лимиты25s/15m, selectors, assertions и полная
  очистка/восстановление сохраняются.
- Требования: T09/T11/T16; приёмка прежних98 критериев не расширяется.
- Проверки: исходный CI log, причинный red→green, применимые локальные
  автоматические проверки и native Device, SHA-256 восстановления APK/данных.
- Обратимость: изолированные fixtures удаляются, OS keys/transport очищаются,
  исходные APK/данные восстанавливаются; общий API человека/агента сохраняется.
- Результат: исследование начато; причина и исправление ещё не доказаны.
- Далее: сопоставить исходный CI failure с воспроизведением, затем изменить
  только причинный участок и проверить неизменённую матрицу.

## Локализация — LOG-1077

Исходный CI PR153 attempt2/job144058739720 не имеет process/stage/logcat
снимка. Convergence и names прошли, deletion остановился до tag assertions.
Локальный первоначальный runner в текущем окружении отказал раньше startup
на30s streaming install большой debug APK. Оригинальная установка сохранилась;
этот иной отказ не считается воспроизведением BUG-021.

Временно добавлены фиксированные startup stages только в debug acceptance
fixture. Двенадцать новых изолированных native fixtures через Device прошли
startup, OS-key cleanup и удаление. Исходная APK и все58 app files восстановлены
по SHA-256. Это локализация, не полная tag-матрица и не исправление причины.
Проверенные Tauri mobile/plugin manager и Wry main pipe исходники побайтно
совпали с закреплёнными registry archives; локальная подмена этих файлов
не объясняет различие с CI.

На неизменённой nightly1a6f7c6 запущен исходный Android workflow47108464318
с интегрированной FIX.14. Результат ещё ожидается. Отдельная локальная
диагностическая сборка без debug symbols уменьшает только объём APK для
native установки;25s readiness/15m CI и assertions не меняются. Продуктового
исправления, нового commit/push/PR нет; BUG-021 остаётся in_progress.

## Диагностический срез — LOG-1078

Полная локальная последовательность convergence/names/deletion прошла
с прежними assertions/readiness/cleanup. Все три восстановления APK/app files
подтверждены runner SHA-256. Использована временная debug acceptance сборка
с фиксированными stage markers и отключёнными debug symbols; последний
вариант классификатора с проверкой процесса этим прогоном ещё не проверялся.
Основной Device выключен; его исходные APK/данные сохранены.

Для следующего Linux failure добавлен debug-only startup.stage: фиксированный
этап и process identity остаются в sandbox, в отчёт допускается только
разрешённое имя этапа и совпадение с наблюдаемым процессом. Это отличает старый
marker после restart от текущего этапа, не публикуя PID/paths/секреты. Новый
probe делит прежний общий2s/per-probe500ms budget, исходная ошибка сохраняется.
Release feature guard,25s readiness,15m workflow, selector union, прикладные
assertions и lifecycle/cleanup не меняются. Product runtime/API прежние.

Последний диагностический вариант:9 unit tests/54 expectations, исходные
CI routing/cache/Rust guards, source comment policy и Rust fmt passed;
x86_64 acceptance APK собрана. Создан отдельный свежий AOSP API33 Device
с2 cores/2GiB/software GPU для приближения к CI; исходный AVD не менялся.
На свежем Device полная tag-матрица ещё выполняется. Исходный Linux workflow
на nightly также pending. Дальше — отдельный source commit/ветка CI для
наблюдения failure, без объявления root cause или продуктового исправления.
