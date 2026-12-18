# EV-199: FIX.26 — большие ответы общего API

```yaml
step: FIX.26
date: 2026-12-06
base_revision: 035ac5547afb0ce710809a78eae0c4458d3b95a1
branch: fix/bug-023-indexeddb
goal: "Устранить оставшийся предел 8 МиБ в Rust network client для данных согласованного профиля."
requirements: [A25, T12, A61]
dependencies_evidence: [EV-193, EV-194, EV-196]
scope: ["бюджет ответов пространства/колонок/карточек/тегов/корзины/истории", "TLS boundary regression", "документация"]
checks: ["валидный SpaceSnapshot9 МиБ через TLS", "отказ такого размера metadata", "прежние request/sync budgets"]
reverse_and_failure: "Контракт ответов, свежие права, ID и replay прежние. Чтение не получает отдельную модель или обход backend."
result: verified_local
next: "Интеграция локальных FIX.21–26, затем production кандидат и EV-193."
```

`space.list` включает содержимое пространств, `card.list` — описания. Полный
согласованный набор может превышать прежние 8 МиБ ответа независимо от
исправления архива. Rust network client теперь допускает для доменных
space/column/card/tag/trash/history тот же bounded JSON budget, что и архив:
256 МиБ + 64 КиБ из общего Rust constant. Остальные metadata/sync responses
сохраняют 8 МиБ; обычные requests64 КиБ и sync.push3 МиБ прежние.

Тест транспортной границы использует настоящий TLS listener и валидный
SpaceSnapshot с9 МиБ имени: data response должен пройти, тот же объём
metadata должен дать отказ. Это синтетическая транспортная проверка,
не замер P09.01 и не изменение продуктовых данных через fixture.

Host TLS9 МиБ positive data/negative metadata control прошёл.
Финальные workspace609 tests/0 failures и Clippy passed; OpenAPI/TypeScript
побайтно согласованы с генерацией. Native Android общая suite607 passed/0 failures (включая probe/парные проверки);
финальная Android сборка x86_64 и test APK прошла.
