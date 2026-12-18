# EV-198: FIX.25 — большие резервные копии через SAF

```yaml
step: FIX.25
date: 2026-12-06
base_revision: 035ac5547afb0ce710809a78eae0c4458d3b95a1
branch: fix/bug-023-indexeddb
goal: "Согласовать Android SAF backup IO с большим архивным бюджетом без полного Java byte-array JSON."
requirements: [A25, A26, A61]
dependencies_evidence: [EV-194, EV-196]
scope: ["backup_io SAF read/write через существующие chunks", "границы/ошибки/bytes", "документация"]
checks: ["limit128 МиБ при маленьком и большом файле", "ограниченные сообщения", "точный roundtrip/превышение/отказ записи", "нативный SAF"]
reverse_and_failure: "Кандидаты, публикация и очистка принадлежат прежним вызывающим сценариям; права/receipts/атомарность не меняются. Отказ chunk не объявляется успешной записью."
result: verified_local
next: "Интеграция локальных FIX.21–26, затем production кандидат и EV-193."
```

Обнаружено при аудите FIX.23: `BackupTrees.read` допускает limit не выше
64 МиБ, но FIX.21 передаёт 128 МиБ. Поэтому отказал бы даже маленький
space.bin с большим разрешённым лимитом. Большие write также передавали
полный JSONArray bytes. Rust IO теперь использует существующие read_chunk
и append по 65536 bytes; сообщения Java ограничены независимо от размера
полного архива. Локальный файловый IO и формат копий прежние.


Проверки: Rust fake TreeBackend запрещает сообщения bytes>64 КиБ и read
с большим limit, проверяет2 МиБ+1/точную границу, чтение с budget128 МиБ,
создание/перезапись, превышение на байт, неверный root и отказ append.
Host suite609 passed/0 failures и Clippy passed.

Native Android API33/x86_64: отдельная пустая папка выбрана через
Device/SAF с grant read/write; смена рабочей папки не подтверждалась.
Штатная BackupFolder instrumentation проверила существование/offset,
read/append, rename/remove_checked, неверные пути и неравные хеши.
Добавленный roundtrip2 МиБ+17 выполнил33 ограниченных append/read_chunk
и сравнил SHA-256. В конце файлы удалены, папка снова пуста, её URI permission
отозван и отказ дальнейшему доступу подтверждён. Оба instrumentation markers
passed/released, code-1. Это проверка нативных chunk primitives; связка Rust
с общим limit128 МиБ проверена отдельным host regression. Полная SAF-копия
архива128 МиБ и память всего APK не измерены.

Финальная native Android suite607 passed/0 failures, включая отдельный
1000-card search probe и парные проверки. Сборка x86_64 APK и test APK
прошла. Host609 passed/0 failures, Clippy, OpenAPI/types и UI build passed.
