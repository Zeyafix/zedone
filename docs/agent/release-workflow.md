# Работа с ветками P08.00

Текущая конфигурация: default `nightly`, nightly4/main5 обязательных contexts,
включая `release-source` для main; owner enforcement и merge commit без
squash/rebase. Новые обычные ветки/PR создавать от/в nightly. P08.00 принят:
ordinary/release/hotfix/return и settings restore/reapply verified, EV-170.
P08.01 принят в nightly00b0bfb через PR #145: полный CI37/required4 и
feedback без замечаний, EV-173/LOG-981. Точку продолжения брать из журнала/очереди.
Main становится стабильным выпуском только после P09 и отдельной публикации.

Подготовка P08.06 описана в [комплектах EXE/APK](../development/package-artifacts.md)
и ADR-0093; фактическая приёмка — EV-179. Ручной `Package artifacts` создаёт
Actions-комплекты из проверенного SHA nightly либо тега в принятой истории
main. Он не создаёт тег, не публикует Release и не заменяет P09.
Проверить четыре platform gates и полное завершение трёх workflows на том же
SHA, канал/версию/ref и внешние signing prerequisites. После скачивания нужны
весь успешный workflow, три артефакта и `delivery-artifact.mjs --verify`.
Не обходить отказы правкой checks/receipts/сумм. `acceptance_only`/dirty source
не принимать как выпуск, тестовые ключи не выдавать за постоянные.

Человек и агент читают одинаковые тексты в пакете. HTTP оболочки также отдаёт
`/legal/LICENSE.txt`, `/legal/CC-BY-NC-SA-4.0.txt`, `/legal/THIRD_PARTY_NOTICES.txt`,
`/legal/ANDROID-SERVICES.txt`. Это публичные статические тексты без полномочий
на пользовательские данные. Человек читает их в настройках без сети.
Изменение зависимостей требует проверки и обновления каталога уведомлений;
несовпадение Android runtime graph/POM/notices нельзя игнорировать.
Машинные paths/metadata/ключи/логи остаются в reports; Android UI — через Device.

Сначала прочитать текущий статус [журнала](plan-journal.md) и строку
P08.00.1/.2 [очереди](work-queue.md). Общие правила и возврат настроек —
[процесс разработки и выпуска](../development/release-workflow.md).

P08.00.1 только подготавливает CI. Пока .2 не введён и не проверен, не считать
`nightly` веткой по умолчанию и `main` стабильным выпуском. Проверенный .1
должен быть интегрирован до зависимого изменения настроек .2; сохранять
исходные dirty документы и не переносить пользовательские данные в Git.

Для .1 проверить события обеих веток, docs-only и смешанный diff, удаление/
переименование, большую выборку файлов, ошибки/отмены/неожиданные skips,
владельцев кэшей. Routing не изменяет assertions, таймауты или набор suites.
Реальные CI outcomes и локальные fixtures фиксировать раздельно.

В .2 снять фактические настройки/PR/SHA, проверить guards источников PR,
затем вводить default/protection и проверять readback/возврат без потери
работы. Не считать имя release/hotfix доказательством происхождения.
После активации обычные PR идут в `nightly`, релиз/hotfix — по описанному
процессу с возвратом в разработку. Выпуск требует отдельного поручения.

P08.00.2 выполняется через .2.1 (trusted source gate) и .2.2 (activation).
Для main дополнительно нужен свежий `release-source` от GitHub Actions:
описание `PR #N`, live head/base и текущий завершённый metadata workflow.
Commit status другого PR с тем же SHA не заменяет эту проверку.
Не исполнять/не checkout PR head в privileged workflow и не ослаблять отказ
при API error. Release-head должен уже содержаться в nightly; hotfix не
переносит невыпущенную историю и возвращается в nightly после main.
Перед удалением gate сначала восстановить прежнюю обязательность checks.

Bootstrap .2.2: принятый nightly защищается четырьмя platform gates до выбора
default. Только после real positive/negative source proof вводится main
protection с `release-source`. Дефект trusted gate исправлять обычным PR
nightly с полным CI; не подделывать status и не запускать PR head с write token.
