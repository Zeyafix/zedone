# Работа с ветками P08.00

Текущая конфигурация: default `nightly`, nightly4/main5 обязательных contexts,
включая `release-source` для main; owner enforcement и merge commit без
squash/rebase. Новые обычные ветки/PR создавать от/в nightly. P08.00 принят:
ordinary/release/hotfix/return и settings restore/reapply verified, EV-170.
P08.01 принят в nightly00b0bfb через PR #145: полный CI37/required4 и
feedback без замечаний, EV-173/LOG-981. Точку продолжения брать из журнала/очереди.
Main становится стабильным выпуском только после P09 и отдельной публикации.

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
