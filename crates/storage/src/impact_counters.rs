use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tempfile::TempDir;
use zedone_core::{
    access::{Clock, Credential},
    cards::{
        self as core_cards, CreateCard, EditCard, ListCards, ReadCard, RestoreCard, TrashCard,
    },
    columns::{self as core_columns, CreateColumn},
    command::Command,
    ordering::{self as core_ordering, MoveCard},
    replay::Execution,
    search::{self as core_search, SearchCards, SearchScope},
    snapshots::{self as core_snapshots, ExportSpace},
    spaces::{self as core_spaces, CreateSpace},
    tags::{self as core_tags, CreateTag, ReadTag, SetCardTag},
    wire::{CommandRequest, CommandResponse},
};

use crate::{Storage, access::PendingAccess, document::set_test_document_actor, sync_engine};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> zedone_core::command::CommandResult<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(1_700_000_000_000))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct MutationCounters {
    sqlite_row_writes: u64,
    changes_added: u64,
    changes_bytes_added: u64,
    receipt_rows_added: u64,
    receipt_bytes_added: u64,
    response_json_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ReadCounters {
    sqlite_row_writes: u64,
    changes_added: u64,
    receipt_rows_added: u64,
    items: usize,
    response_json_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ExportCounters {
    sqlite_row_writes: u64,
    changes_added: u64,
    receipt_rows_added: u64,
    archive_bytes: usize,
    response_json_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct SyncPullCounters {
    changes_in_page: usize,
    complete: bool,
    sync_page_json_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct OperationsCounters {
    space_create: MutationCounters,
    column_create: MutationCounters,
    card_create: MutationCounters,
    tag_create: MutationCounters,
    card_set_tag: MutationCounters,
    card_edit: MutationCounters,
    card_move: MutationCounters,
    card_list: ReadCounters,
    card_search: ReadCounters,
    card_trash: MutationCounters,
    card_restore: MutationCounters,
    space_export: ExportCounters,
    sync_pull_initial: SyncPullCounters,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct WorkloadTotals {
    changes_rows: u64,
    changes_raw_bytes: u64,
    command_results_rows: u64,
    command_results_stored_bytes: u64,
    export_archive_bytes: usize,
    sync_page_json_bytes: usize,
    sqlite_page_size: u64,
    sqlite_pages: u64,
    sqlite_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ScenarioConfig {
    spaces: usize,
    columns: usize,
    cards: usize,
    tags: usize,
    edits: usize,
    moves: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct DeterministicCountersReport {
    schema_version: u32,
    scenario: ScenarioConfig,
    operations: OperationsCounters,
    totals_after_workload: WorkloadTotals,
}

#[derive(Debug, Clone, Serialize)]
struct StorageBenchReport {
    workload_total_ms: f64,
    batch_create_200_cards_ms: f64,
    card_list_200_ms: f64,
    card_search_200_ms: f64,
    space_export_200_ms: f64,
    export_200_archive_bytes: usize,
}

#[derive(Debug, Clone, Copy)]
struct DbSnapshot {
    total_changes: u64,
    changes_rows: u64,
    changes_bytes: u64,
    receipt_rows: u64,
    receipt_bytes: u64,
}

fn hex_id(value: u64) -> String {
    format!("{value:032x}")
}

struct Sequence(u64);

impl Sequence {
    fn next(&mut self) -> [u8; 16] {
        self.0 += 1;
        let mut id = [0u8; 16];
        id[0] = 0x5a;
        id[8..16].copy_from_slice(&self.0.to_be_bytes());
        id
    }

    fn request<C: Command>(&mut self, parameters: C) -> CommandRequest<C> {
        CommandRequest {
            id: self.next(),
            operation: C::NAME.into(),
            parameters,
        }
    }
}

async fn snapshot_db(storage: &Storage) -> DbSnapshot {
    storage
        .transact(|ctx| {
            let conn = ctx.connection();
            let total_changes = conn.total_changes();
            let (changes_rows, changes_bytes): (i64, i64) = conn.query_row(
                "SELECT count(*), coalesce(sum(length(bytes)), 0) FROM changes",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let (receipt_rows, receipt_bytes): (i64, i64) = conn.query_row(
                "SELECT count(*), coalesce(sum(length(request) + length(result)), 0) FROM command_results",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok(DbSnapshot {
                total_changes,
                changes_rows: u64::try_from(changes_rows).unwrap(),
                changes_bytes: u64::try_from(changes_bytes).unwrap(),
                receipt_rows: u64::try_from(receipt_rows).unwrap(),
                receipt_bytes: u64::try_from(receipt_bytes).unwrap(),
            })
        })
        .await
        .unwrap()
}

fn diff_mutation(
    before: DbSnapshot,
    after: DbSnapshot,
    response_json_bytes: usize,
) -> MutationCounters {
    MutationCounters {
        sqlite_row_writes: after.total_changes - before.total_changes,
        changes_added: after.changes_rows - before.changes_rows,
        changes_bytes_added: after.changes_bytes - before.changes_bytes,
        receipt_rows_added: after.receipt_rows - before.receipt_rows,
        receipt_bytes_added: after.receipt_bytes - before.receipt_bytes,
        response_json_bytes,
    }
}

async fn run_cmd<T, F>(storage: &Storage, f: F) -> (Execution<T>, usize)
where
    T: Serialize + Send + 'static,
    F: FnOnce(&mut crate::WriteContext<'_>) -> Execution<T> + Send + 'static,
{
    storage
        .transact(move |ctx| {
            let value = f(ctx);
            let wire = CommandResponse::from(Ok(Execution {
                result: &value.result,
                replayed: value.replayed,
            }));
            let bytes = serde_json::to_vec(&wire).unwrap().len();
            Ok((value, bytes))
        })
        .await
        .unwrap()
}

async fn measure_deterministic_counters() -> DeterministicCountersReport {
    let dir = TempDir::new().unwrap();
    let storage = Storage::open(dir.path().join("impact.sqlite"))
        .await
        .unwrap();
    let key = [0x42u8; 32];
    let access =
        Arc::new(PendingAccess::restore("11111111111111111111111111111111".into(), key).unwrap());
    let bootstrap_access = access.clone();
    storage
        .transact(move |ctx| {
            set_test_document_actor(Some([
                0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d,
                0x1e, 0x1f,
            ]));
            ctx.bootstrap_access(&bootstrap_access)
        })
        .await
        .unwrap();

    let mut seq = Sequence(0);
    let space = hex_id(0x1001);
    let cols = [hex_id(0x2001), hex_id(0x2002), hex_id(0x2003)];
    let tags = [hex_id(0x3001), hex_id(0x3002), hex_id(0x3003)];

    let before = snapshot_db(&storage).await;
    let req = seq.request(CreateSpace {
        space: space.clone(),
        name: "Impact Space".into(),
    });
    let (_, bytes) = run_cmd(&storage, move |ctx| {
        core_spaces::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let space_create = diff_mutation(before, after, bytes);

    let before = snapshot_db(&storage).await;
    let req = seq.request(CreateColumn {
        space: space.clone(),
        column: cols[0].clone(),
        name: "Backlog".into(),
    });
    let (_, bytes) = run_cmd(&storage, move |ctx| {
        core_columns::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let column_create = diff_mutation(before, after, bytes);

    for (idx, name) in [(1usize, "In Progress"), (2usize, "Done")] {
        let req = seq.request(CreateColumn {
            space: space.clone(),
            column: cols[idx].clone(),
            name: name.into(),
        });
        run_cmd(&storage, move |ctx| {
            core_columns::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
        })
        .await;
    }

    let before = snapshot_db(&storage).await;
    let first_card = hex_id(0x4001);
    let req =
        seq.request(CreateCard {
            space: space.clone(),
            card: first_card.clone(),
            column: cols[0].clone(),
            title: "Card 01".into(),
            description:
                "Baseline markdown description for impact tracking.\n\n- item alpha\n- item beta"
                    .into(),
        });
    let (_, bytes) = run_cmd(&storage, move |ctx| {
        core_cards::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_create = diff_mutation(before, after, bytes);

    for i in 2..=20u64 {
        let card_id = hex_id(0x4000 + i);
        let col = cols[((i - 1) % 3) as usize].clone();
        let req = seq.request(CreateCard {
            space: space.clone(),
            card: card_id,
            column: col,
            title: format!("Card {i:02}"),
            description: format!(
                "Structured note {i:02} with searchable marker impact-needle-{i:02}."
            ),
        });
        run_cmd(&storage, move |ctx| {
            core_cards::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
        })
        .await;
    }

    let before = snapshot_db(&storage).await;
    let req = seq.request(CreateTag {
        space: space.clone(),
        tag: tags[0].clone(),
        name: "Core".into(),
    });
    let (_, bytes) = run_cmd(&storage, move |ctx| {
        core_tags::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let tag_create = diff_mutation(before, after, bytes);

    for (idx, name) in [(1usize, "Sync"), (2usize, "UI")] {
        let req = seq.request(CreateTag {
            space: space.clone(),
            tag: tags[idx].clone(),
            name: name.into(),
        });
        run_cmd(&storage, move |ctx| {
            core_tags::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
        })
        .await;
    }

    let req = seq.request(ReadCard {
        space: space.clone(),
        card: first_card.clone(),
    });
    let (card1_read, _) = run_cmd(&storage, move |ctx| {
        core_cards::read(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let req = seq.request(ReadTag {
        space: space.clone(),
        tag: tags[0].clone(),
    });
    let (tag1_read, _) = run_cmd(&storage, move |ctx| {
        core_tags::read(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;

    let before = snapshot_db(&storage).await;
    let req = seq.request(SetCardTag {
        space: space.clone(),
        card: first_card.clone(),
        tag: tags[0].clone(),
        present: true,
        expected: card1_read.result.version,
        expected_tag: tag1_read.result.version,
    });
    let (exec, bytes) = run_cmd(&storage, move |ctx| {
        core_tags::set_card_tag(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_set_tag = diff_mutation(before, after, bytes);
    let mut card1_version = exec.result.version;

    let before = snapshot_db(&storage).await;
    let req = seq.request(EditCard {
        space: space.clone(),
        card: first_card.clone(),
        title: "Card 01 Updated".into(),
        description: "Updated markdown description with impact-needle-01 and history entry.".into(),
        expected: card1_version,
    });
    let (exec, bytes) = run_cmd(&storage, move |ctx| {
        core_cards::edit(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_edit = diff_mutation(before, after, bytes);
    card1_version = exec.result.version;

    let before = snapshot_db(&storage).await;
    let req = seq.request(MoveCard {
        space: space.clone(),
        card: first_card.clone(),
        column: cols[1].clone(),
        before: None,
        expected: card1_version,
    });
    let (_, bytes) = run_cmd(&storage, move |ctx| {
        core_ordering::move_card(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_move = diff_mutation(before, after, bytes);

    let before = snapshot_db(&storage).await;
    let req = seq.request(ListCards {
        space: space.clone(),
        include_trashed: false,
    });
    let (list_exec, bytes) = run_cmd(&storage, move |ctx| {
        core_cards::list(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_list = ReadCounters {
        sqlite_row_writes: after.total_changes - before.total_changes,
        changes_added: after.changes_rows - before.changes_rows,
        receipt_rows_added: after.receipt_rows - before.receipt_rows,
        items: list_exec.result.cards.len(),
        response_json_bytes: bytes,
    };

    let before = snapshot_db(&storage).await;
    let req = seq.request(SearchCards {
        query: "impact-needle-".into(),
        scope: SearchScope::space(space.clone()),
    });
    let (search_exec, bytes) = run_cmd(&storage, move |ctx| {
        core_search::search(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let matched: usize = search_exec
        .result
        .spaces
        .iter()
        .map(|entry| entry.hits.len())
        .sum();
    let card_search = ReadCounters {
        sqlite_row_writes: after.total_changes - before.total_changes,
        changes_added: after.changes_rows - before.changes_rows,
        receipt_rows_added: after.receipt_rows - before.receipt_rows,
        items: matched,
        response_json_bytes: bytes,
    };

    let second_card = hex_id(0x4002);
    let req = seq.request(ReadCard {
        space: space.clone(),
        card: second_card.clone(),
    });
    let (card2_read, _) = run_cmd(&storage, move |ctx| {
        core_cards::read(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let before = snapshot_db(&storage).await;
    let req = seq.request(TrashCard {
        space: space.clone(),
        card: second_card.clone(),
        expected: card2_read.result.version,
    });
    let (trash_exec, bytes) = run_cmd(&storage, move |ctx| {
        core_cards::trash(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_trash = diff_mutation(before, after, bytes);

    let before = snapshot_db(&storage).await;
    let req = seq.request(RestoreCard {
        space: space.clone(),
        card: second_card,
        expected: trash_exec.result.version,
        column: None,
        expected_column: None,
    });
    let (_, bytes) = run_cmd(&storage, move |ctx| {
        core_cards::restore(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let card_restore = diff_mutation(before, after, bytes);

    let before = snapshot_db(&storage).await;
    let req = seq.request(ExportSpace {
        space: space.clone(),
    });
    let (export_exec, bytes) = run_cmd(&storage, move |ctx| {
        core_snapshots::export(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let after = snapshot_db(&storage).await;
    let archive_bytes = export_exec.result.archive.len() / 2;
    let space_export = ExportCounters {
        sqlite_row_writes: after.total_changes - before.total_changes,
        changes_added: after.changes_rows - before.changes_rows,
        receipt_rows_added: after.receipt_rows - before.receipt_rows,
        archive_bytes,
        response_json_bytes: bytes,
    };

    let space_for_sync = space.clone();
    let sync_pull_initial = storage
        .transact(move |ctx| {
            let graph = ctx.read().document(&space_for_sync)?;
            let page = sync_engine::page(graph, &space_for_sync, &Vec::new())?;
            let json_bytes = serde_json::to_vec(&page).unwrap().len();
            Ok(SyncPullCounters {
                changes_in_page: page.changes.len(),
                complete: page.complete,
                sync_page_json_bytes: json_bytes,
            })
        })
        .await
        .unwrap();

    let final_snap = snapshot_db(&storage).await;
    let (sqlite_page_size, sqlite_pages) = storage
        .transact(|ctx| {
            let conn = ctx.connection();
            let page_size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
            let page_count: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
            set_test_document_actor(None);
            Ok((
                u64::try_from(page_size).unwrap(),
                u64::try_from(page_count).unwrap(),
            ))
        })
        .await
        .unwrap();

    storage.shutdown().await.unwrap();

    DeterministicCountersReport {
        schema_version: 1,
        scenario: ScenarioConfig {
            spaces: 1,
            columns: 3,
            cards: 20,
            tags: 3,
            edits: 1,
            moves: 1,
        },
        operations: OperationsCounters {
            space_create,
            column_create,
            card_create,
            tag_create,
            card_set_tag,
            card_edit,
            card_move,
            card_list,
            card_search,
            card_trash,
            card_restore,
            space_export,
            sync_pull_initial: sync_pull_initial.clone(),
        },
        totals_after_workload: WorkloadTotals {
            changes_rows: final_snap.changes_rows,
            changes_raw_bytes: final_snap.changes_bytes,
            command_results_rows: final_snap.receipt_rows,
            command_results_stored_bytes: final_snap.receipt_bytes,
            export_archive_bytes: archive_bytes,
            sync_page_json_bytes: sync_pull_initial.sync_page_json_bytes,
            sqlite_page_size,
            sqlite_pages,
            sqlite_bytes: sqlite_page_size * sqlite_pages,
        },
    }
}

#[tokio::test]
async fn impact_counters_are_bit_for_bit_deterministic() {
    let first = measure_deterministic_counters().await;
    let second = measure_deterministic_counters().await;
    assert_eq!(first, second);
    assert_eq!(first.operations.card_list.sqlite_row_writes, 0);
    assert_eq!(first.operations.card_list.receipt_rows_added, 0);
    assert_eq!(first.operations.card_search.sqlite_row_writes, 0);
    assert_eq!(first.operations.card_search.receipt_rows_added, 0);
    assert_eq!(first.operations.space_export.sqlite_row_writes, 0);
    assert_eq!(first.operations.space_export.receipt_rows_added, 0);
}

#[tokio::test]
#[ignore = "invoked by scripts/impact.mjs"]
async fn emit_impact_counters_json() {
    let report = measure_deterministic_counters().await;
    println!(
        "ZEDONE_IMPACT_COUNTERS_JSON:{}",
        serde_json::to_string(&report).unwrap()
    );
}

#[tokio::test]
#[ignore = "invoked by scripts/impact.mjs --bench"]
async fn emit_impact_bench_json() {
    let total_start = Instant::now();
    let _ = measure_deterministic_counters().await;
    let workload_total_ms = total_start.elapsed().as_secs_f64() * 1000.0;

    let dir = TempDir::new().unwrap();
    let storage = Storage::open(dir.path().join("bench.sqlite"))
        .await
        .unwrap();
    let key = [0x24u8; 32];
    let access =
        Arc::new(PendingAccess::restore("22222222222222222222222222222222".into(), key).unwrap());
    let bootstrap_access = access.clone();
    storage
        .transact(move |ctx| ctx.bootstrap_access(&bootstrap_access))
        .await
        .unwrap();
    let mut seq = Sequence(10_000);
    let space = hex_id(0x9001);
    let col = hex_id(0x9002);
    let req = seq.request(CreateSpace {
        space: space.clone(),
        name: "Bench Space".into(),
    });
    run_cmd(&storage, move |ctx| {
        core_spaces::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let req = seq.request(CreateColumn {
        space: space.clone(),
        column: col.clone(),
        name: "Bench Column".into(),
    });
    run_cmd(&storage, move |ctx| {
        core_columns::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;

    let create_start = Instant::now();
    for i in 1..=200u64 {
        let req = seq.request(CreateCard {
            space: space.clone(),
            card: hex_id(0xa000 + i),
            column: col.clone(),
            title: format!("Bench Card {i:03}"),
            description: format!("Benchmark payload {i:03} with marker bench-target-{i:03}."),
        });
        run_cmd(&storage, move |ctx| {
            core_cards::create(ctx, &Credential(&key), &FixedClock, &req).unwrap()
        })
        .await;
    }
    let batch_create_200_cards_ms = create_start.elapsed().as_secs_f64() * 1000.0;

    let list_start = Instant::now();
    let req = seq.request(ListCards {
        space: space.clone(),
        include_trashed: false,
    });
    run_cmd(&storage, move |ctx| {
        core_cards::list(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let card_list_200_ms = list_start.elapsed().as_secs_f64() * 1000.0;

    let search_start = Instant::now();
    let req = seq.request(SearchCards {
        query: "bench-target-".into(),
        scope: SearchScope::space(space.clone()),
    });
    run_cmd(&storage, move |ctx| {
        core_search::search(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let card_search_200_ms = search_start.elapsed().as_secs_f64() * 1000.0;

    let export_start = Instant::now();
    let req = seq.request(ExportSpace {
        space: space.clone(),
    });
    let (exported, _) = run_cmd(&storage, move |ctx| {
        core_snapshots::export(ctx, &Credential(&key), &FixedClock, &req).unwrap()
    })
    .await;
    let space_export_200_ms = export_start.elapsed().as_secs_f64() * 1000.0;
    storage.shutdown().await.unwrap();

    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    let bench = StorageBenchReport {
        workload_total_ms: round2(workload_total_ms),
        batch_create_200_cards_ms: round2(batch_create_200_cards_ms),
        card_list_200_ms: round2(card_list_200_ms),
        card_search_200_ms: round2(card_search_200_ms),
        space_export_200_ms: round2(space_export_200_ms),
        export_200_archive_bytes: exported.result.archive.len() / 2,
    };
    println!(
        "ZEDONE_IMPACT_BENCH_JSON:{}",
        serde_json::to_string(&bench).unwrap()
    );
}
