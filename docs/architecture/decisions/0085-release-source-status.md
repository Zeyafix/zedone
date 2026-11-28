# ADR-0085 — Доверенная проверка источника PR в main

Дата: 2026-11-29. P08.00.2.1; план LOG-900, результаты —
[EV-169](../../agent/verification/EV-169-release-source.md).

Имена веток сами по себе не подтверждают происхождение коммита. Для `main`
вводится отдельный `release-source` commit status, затем в P08.00.2.2 он
добавляется к четырём обязательным platform gates. Для `nightly` остаются
четыре platform gates. Требования сохраняются и для обычной работы владельца.

Проверяющий workflow использует `pull_request_target` и checkout точного
`github.sha` доверенной ветки по умолчанию. [GitHub определяет этот контекст
отдельно от merge commit PR](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#pull_request_target).
Код PR не checkout/build/execute, не читается как исполняемая конфигурация.
Нет установки зависимостей проекта, cache/artifact restore или пользовательских
secrets. Закреплённые checkout/setup-bun используются с persist-credentials=false
и no-cache=true. Права: contents:read, pull-requests:read и statuses:write; токен нужен только
для GitHub metadata и записи статуса, без публикации/merge/изменения refs.

`GITHUB_SHA` этого события не является проверяемым head. Поэтому публикуется
[commit status через REST](https://docs.github.com/en/rest/commits/statuses#create-a-commit-status)
на SHA head из события, после проверки canonical repository и PR number.
До проверки — pending, затем success/failure. Текущий PR читается перед и после
проверки: номер, state, head SHA/ref/repo и base SHA/ref/repo должны совпасть
с событием. Изменение, API error или недоступная история не дают success.
Отказ записи конечного статуса завершает job ошибкой; pending не разрешает merge.
API destination фиксирован, redirects запрещены, timeout каждого запроса15s;
ошибки не выводят token или API body.

HTTP path проверяется по decoded segments `.`/`..` и backslash, а не по
наличию substring `..`: диапазон GitHub `/compare/<base>...<head>` допустим.
Регрессия проходит всю цепочку policy→HTTP transport; раздельных fixtures
для доказательства применимости реального запроса недостаточно (BUG-012/EV-171).

Разрешён только источник того же repository ID, текущий head указанной ветки
и актуальный `main` в его истории. Допустимые виды:

- `nightly`: точный head текущего `nightly`, содержащий текущий `main`;
- `release/*`: выбранный head уже содержится в текущем `nightly`; исправление
  кандидата должно попасть в `nightly` до интеграции в `main`;
- `hotfix/*`: текущий `main` является предком, а общая история с `nightly`
  уже содержится в `main`. Переименование feature от невыпущенного nightly
  в hotfix не разрешает перенос этой истории в stable. Возврат hotfix в
  `nightly` выполняется после интеграции в `main`.

Таким образом, ссылка `release/*` закрепляет выбранный уже интегрированный
SHA; изменение head требует нового CI/приёмки. Gate не заменяет CI и P09,
не проверяет смысл hotfix и не разрешает публикацию выпуска.

Commit statuses относятся к SHA, а не к отдельному PR. Перед слиянием человек
и агент проверяют свежий `release-source` от GitHub Actions с описанием именно
`PR #N`, соответствие live head/base и успешное завершение текущего workflow.
Успешный статус другого PR с тем же SHA не является подтверждением проверки
новой ссылки. Защита ветки не лишает владельца административной возможности
изменить сами настройки; такое изменение требует явной задачи и сохранения
исходного состояния. Gate не служит границей против злонамеренного администратора.

После принятого CI nightly получает четыре platform gates и становится
trusted default. Это позволяет проверять workflow на принятом integration
коде, включая исправление самого gate через обычный PR nightly. Защита main
с `release-source` включается после реальных positive/negative PR доказательств
на этом доверенном коде; проваленный positive не заменяется ручным статусом.
Правила/возврат настроек сохраняют отдельный снимок в ignored reports,
без переписывания истории. Этот порядок уточнён при BUG-012 до активации.
