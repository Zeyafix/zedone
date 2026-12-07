use crate::{
    Storage, StorageError,
    access::PendingAccess,
    cards::{self as storage_cards, append_version},
    columns as storage_columns, ordering, spaces as storage_spaces,
};
use automerge::{ObjType, ROOT, transaction::Transactable};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;
use zedone_core::{
    access::{Clock, Credential},
    cards::{
        self as core_cards, CreateCard, EditCard, ListCards, ReadCardHistory, RestoreCard,
        TrashCard,
    },
    cleanup::{self as core_cleanup, InspectTrash, PurgeTrash, TrashSelection},
    columns::{self as core_columns, CreateColumn, ListColumns},
    command::Command,
    error::ErrorCode,
    ordering::Rank,
    replay::StateVersion,
    spaces::{self as core_spaces, CreateSpace, ListSpaces, ReadSpace, SpaceState},
    tags::{self as core_tags, CreateTag, ListTags, TagState},
    wire::CommandRequest,
};

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> zedone_core::command::CommandResult<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(1_700_000_000_000))
    }
}

static NEXT_CMD_ID: AtomicU64 = AtomicU64::new(1);

fn fresh_id() -> [u8; 16] {
    let n = NEXT_CMD_ID.fetch_add(1, Ordering::Relaxed);
    let mut id = [0u8; 16];
    id[8..16].copy_from_slice(&n.to_be_bytes());
    id[0] = 0x5a;
    id
}

fn req<C: Command>(parameters: C) -> CommandRequest<C> {
    CommandRequest {
        id: fresh_id(),
        operation: C::NAME.into(),
        parameters,
    }
}

fn hex_id(v: u64) -> String {
    format!("{v:032x}")
}

fn k1_description(index: usize) -> String {
    let lines = if index.is_multiple_of(10) { 200 } else { 20 };
    (0..lines)
        .map(|line| {
            format!(
                "{:03} Контрольная заметка P09.01: мысли, задачи и точный исходный текст {:05}.",
                line + 1,
                index
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn k1_title(index: usize) -> String {
    format!("Карточка {:05} P09 k1", index)
}

async fn append_k1_cards(
    storage: &Storage,
    space: &str,
    columns: &[String],
    subject: &str,
    range: std::ops::Range<usize>,
) {
    let space = space.to_owned();
    let columns = columns.to_vec();
    let subject = subject.to_owned();
    storage
        .transact(move |ctx| {
            for i in range {
                let card = hex_id(0x10_000 + i as u64);
                let col = &columns[i % 10];
                let rank = Rank::Legacy((i / 10) as u64);
                let title = k1_title(i);
                let description = k1_description(i);
                let create_ver = format!("{subject}:{}", hex_id(0x100_000 + i as u64));
                ctx.edit(&space, |doc| {
                    let obj = doc.put_object(ROOT, format!("card:{card}"), ObjType::Map)?;
                    doc.put(&obj, "format", "zedone.card.v1")?;
                    doc.put(&obj, "title", title.as_str())?;
                    doc.put(&obj, "description", description.as_str())?;
                    doc.put(&obj, "column", col.as_str())?;
                    ordering::put_rank(doc, &obj, &rank)?;
                    doc.put(&obj, "completed", false)?;
                    doc.put_object(&obj, "tags", ObjType::Map)?;
                    doc.put(&obj, "lifecycle", "active")?;
                    let history = doc.put_object(&obj, "history", ObjType::Map)?;
                    append_version(doc, &history, &create_ver, 0, &title, &description)
                })?;
                if (i / 10).is_multiple_of(5) {
                    for edit in 1..=10u64 {
                        let new_title = format!("{title} · {edit}");
                        let ver_id =
                            format!("{subject}:{}", hex_id(0x1_000_000 + (i as u64) * 16 + edit));
                        let card_obj = storage_cards::object(ctx.read().document(&space)?, &card)?;
                        let hist_obj =
                            storage_cards::map(ctx.read().document(&space)?, &card_obj, "history")?;
                        ctx.edit(&space, |doc| {
                            doc.put(&card_obj, "title", new_title.as_str())?;
                            doc.put(&card_obj, "description", description.as_str())?;
                            append_version(doc, &hist_obj, &ver_id, edit, &new_title, &description)
                        })?;
                    }
                }
                if i % 10 == 9 {
                    let group = format!(
                        "trash:{}:{}",
                        hex_id(0x2_000_000 + i as u64),
                        hex_id(0x3_000_000 + i as u64)
                    );
                    let card_obj = storage_cards::object(ctx.read().document(&space)?, &card)?;
                    ctx.edit(&space, |doc| {
                        doc.put(&card_obj, "lifecycle", group.as_str())?;
                        Ok(())
                    })?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
}

async fn run_five_read_batch(
    storage: &Storage,
    admin: &Arc<PendingAccess>,
    space: &str,
) -> serde_json::Value {
    let start = Instant::now();
    let s1 = storage.clone();
    let a1 = admin.clone();
    let f1 = tokio::spawn(async move {
        let t = Instant::now();
        let secret = a1.credential().0.to_vec();
        let res = s1
            .transact(move |ctx| {
                Ok(core_spaces::list(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ListSpaces {
                        include_trashed: true,
                    }),
                )?)
            })
            .await
            .unwrap();
        let bytes = serde_json::to_vec(&res.result).unwrap().len();
        (
            t.elapsed().as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0,
            bytes,
        )
    });

    let s2 = storage.clone();
    let a2 = admin.clone();
    let sp2 = space.to_owned();
    let f2 = tokio::spawn(async move {
        let t = Instant::now();
        let secret = a2.credential().0.to_vec();
        let res = s2
            .transact(move |ctx| {
                Ok(core_spaces::read(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ReadSpace { space: sp2 }),
                )?)
            })
            .await
            .unwrap();
        let bytes = serde_json::to_vec(&res.result).unwrap().len();
        (
            t.elapsed().as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0,
            bytes,
        )
    });

    let s3 = storage.clone();
    let a3 = admin.clone();
    let sp3 = space.to_owned();
    let f3 = tokio::spawn(async move {
        let t = Instant::now();
        let secret = a3.credential().0.to_vec();
        let res = s3
            .transact(move |ctx| {
                Ok(core_columns::list(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ListColumns {
                        space: sp3,
                        include_trashed: true,
                    }),
                )?)
            })
            .await
            .unwrap();
        let bytes = serde_json::to_vec(&res.result).unwrap().len();
        (
            t.elapsed().as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0,
            bytes,
        )
    });

    let s4 = storage.clone();
    let a4 = admin.clone();
    let sp4 = space.to_owned();
    let f4 = tokio::spawn(async move {
        let t = Instant::now();
        let secret = a4.credential().0.to_vec();
        let res = s4
            .transact(move |ctx| {
                Ok(core_cards::list(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ListCards {
                        space: sp4,
                        include_trashed: true,
                    }),
                )?)
            })
            .await
            .unwrap();
        let bytes = serde_json::to_vec(&res.result).unwrap().len();
        (
            t.elapsed().as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0,
            bytes,
        )
    });

    let s5 = storage.clone();
    let a5 = admin.clone();
    let sp5 = space.to_owned();
    let f5 = tokio::spawn(async move {
        let t = Instant::now();
        let secret = a5.credential().0.to_vec();
        let res = s5
            .transact(move |ctx| {
                Ok(core_tags::list(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ListTags {
                        space: sp5,
                        include_deleted: false,
                    }),
                )?)
            })
            .await
            .unwrap();
        let bytes = serde_json::to_vec(&res.result).unwrap().len();
        (
            t.elapsed().as_secs_f64() * 1000.0,
            start.elapsed().as_secs_f64() * 1000.0,
            bytes,
        )
    });

    let (r1, r2, r3, r4, r5) = tokio::join!(f1, f2, f3, f4, f5);
    let r1 = r1.unwrap();
    let r2 = r2.unwrap();
    let r3 = r3.unwrap();
    let r4 = r4.unwrap();
    let r5 = r5.unwrap();
    let total_ms = start.elapsed().as_secs_f64() * 1000.0;
    json!({
        "space.list": { "elapsed_ms": r1.0, "finish_at_ms": r1.1, "result_bytes": r1.2 },
        "space.read": { "elapsed_ms": r2.0, "finish_at_ms": r2.1, "result_bytes": r2.2 },
        "column.list": { "elapsed_ms": r3.0, "finish_at_ms": r3.1, "result_bytes": r3.2 },
        "card.list": { "elapsed_ms": r4.0, "finish_at_ms": r4.1, "result_bytes": r4.2 },
        "tag.list": { "elapsed_ms": r5.0, "finish_at_ms": r5.1, "result_bytes": r5.2 },
        "total_batch_ms": total_ms
    })
}

#[tokio::test]
#[ignore = "Reproducible BUG-028 baseline comparison artifact for #172"]
async fn bug_028_k1_baseline_comparison() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("profile-k1.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let space = hex_id(1);
    let columns: Vec<String> = (0..10).map(|c| hex_id(2 + c as u64)).collect();

    let a = admin.clone();
    let sp = space.clone();
    let cols = columns.clone();
    let subject = storage
        .transact(move |ctx| {
            ctx.bootstrap_access(&a)?;
            core_spaces::create(
                ctx,
                &a.credential(),
                &FixedClock,
                &req(CreateSpace {
                    space: sp.clone(),
                    name: "P09 k1 1".into(),
                }),
            )?;
            for (idx, col) in cols.iter().enumerate() {
                core_columns::create(
                    ctx,
                    &a.credential(),
                    &FixedClock,
                    &req(CreateColumn {
                        space: sp.clone(),
                        column: col.clone(),
                        name: format!("Колонка {}", idx + 1),
                    }),
                )?;
            }
            let subj: String = ctx.connection().query_row(
                "SELECT subject FROM access_bootstrap WHERE singleton = 1",
                [],
                |r| r.get(0),
            )?;
            Ok(subj)
        })
        .await
        .unwrap();

    let mut checkpoints = Vec::new();
    let mut built = 0usize;
    for target in [50usize, 100, 250, 500, 999] {
        append_k1_cards(&storage, &space, &columns, &subject, built..target).await;
        built = target;

        let probe_card = hex_id(0x900_000 + target as u64);
        let probe_title = format!("Карточка probe {target}");
        let probe_desc = k1_description(1);
        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        let col = columns[0].clone();
        let pc = probe_card.clone();
        let pt = probe_title.clone();
        let pd = probe_desc.clone();
        let t0 = Instant::now();
        let created = storage
            .transact(move |ctx| {
                Ok(core_cards::create(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(CreateCard {
                        space: sp,
                        card: pc,
                        column: col,
                        title: pt,
                        description: pd,
                    }),
                )?)
            })
            .await
            .unwrap();
        let create_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        let pc = probe_card.clone();
        let pt = format!("{probe_title} · 1");
        let pd = probe_desc.clone();
        let ver = created.result.version;
        let t0 = Instant::now();
        let edited = storage
            .transact(move |ctx| {
                Ok(core_cards::edit(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(EditCard {
                        space: sp,
                        card: pc,
                        title: pt,
                        description: pd,
                        expected: ver,
                    }),
                )?)
            })
            .await
            .unwrap();
        let edit_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        let pc = probe_card.clone();
        let ver = edited.result.version;
        let t0 = Instant::now();
        storage
            .transact(move |ctx| {
                Ok(core_cards::trash(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(TrashCard {
                        space: sp,
                        card: pc,
                        expected: ver,
                    }),
                )?)
            })
            .await
            .unwrap();
        let trash_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        let pc = probe_card.clone();
        let t0 = Instant::now();
        let hist2 = storage
            .transact(move |ctx| {
                Ok(core_cards::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ReadCardHistory {
                        space: sp,
                        card: pc,
                        limit: 50,
                        after: None,
                        expected: None,
                    }),
                )?)
            })
            .await
            .unwrap();
        let history_2v_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(hist2.result.versions.len(), 2);

        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        let card_11v = hex_id(0x10_000);
        let t0 = Instant::now();
        let hist11 = storage
            .transact(move |ctx| {
                Ok(core_cards::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ReadCardHistory {
                        space: sp,
                        card: card_11v,
                        limit: 50,
                        after: None,
                        expected: None,
                    }),
                )?)
            })
            .await
            .unwrap();
        let history_11v_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(hist11.result.versions.len(), 11);

        checkpoints.push(json!({
            "cards_before_probe": target,
            "create_ms": create_ms,
            "edit_ms": edit_ms,
            "trash_ms": trash_ms,
            "history_2v_ms": history_2v_ms,
            "history_11v_ms": history_11v_ms
        }));
    }

    let sp = space.clone();
    let stages = storage
        .read(move |ctx| {
            let t0 = Instant::now();
            let (graph, index) = ctx.space(&sp)?;
            let cache_hit_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let t0 = Instant::now();
            let cards = storage_cards::snapshots(graph, index, &sp)?;
            let cards_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let t0 = Instant::now();
            let cols = storage_columns::snapshots(graph, index, &sp)?;
            let cols_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let t0 = Instant::now();
            let snap = storage_spaces::snapshot_indexed(graph, index, &sp, false)?;
            let space_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let active = cards
                .iter()
                .filter(|c| c.state == SpaceState::Active)
                .count();
            let trashed = cards
                .iter()
                .filter(|c| c.state == SpaceState::Trashed)
                .count();
            Ok(json!({
                "total_cards": cards.len(),
                "active_cards": active,
                "trashed_cards": trashed,
                "columns_count": cols.len(),
                "cache_hit_space_ms": cache_hit_ms,
                "cards_snapshots_1x_ms": cards_ms,
                "columns_snapshots_1x_ms": cols_ms,
                "space_snapshot_1x_ms": space_ms,
                "space_contents_cards": snap.contents.as_ref().unwrap().cards.len()
            }))
        })
        .await
        .unwrap();

    storage.shutdown().await.unwrap();
    let t_open = Instant::now();
    let reopened = Storage::open(&db_path).await.unwrap();
    let cold_open_ms = t_open.elapsed().as_secs_f64() * 1000.0;

    let cold_batch = run_five_read_batch(&reopened, &admin, &space).await;
    let warm_batch = run_five_read_batch(&reopened, &admin, &space).await;
    reopened.shutdown().await.unwrap();

    let report = json!({
        "artifact": "BUG-028-k1-comparison",
        "cold_open_ms": cold_open_ms,
        "scaling_checkpoints": checkpoints,
        "stages_at_1000_cards": stages,
        "ui_five_read_batch_cold": cold_batch,
        "ui_five_read_batch_warm": warm_batch
    });
    println!(
        "BUG_028_K1_JSON={}",
        serde_json::to_string_pretty(&report).unwrap()
    );

    let last = checkpoints.last().unwrap();
    assert!(last["create_ms"].as_f64().unwrap() < 100.0);
    assert!(last["edit_ms"].as_f64().unwrap() < 100.0);
    assert!(last["trash_ms"].as_f64().unwrap() < 100.0);
    assert!(last["history_11v_ms"].as_f64().unwrap() < 100.0);
    assert!(cold_batch["total_batch_ms"].as_f64().unwrap() < 2_000.0);
    assert!(warm_batch["total_batch_ms"].as_f64().unwrap() < 1_000.0);
}

fn compact_description(index: usize) -> String {
    let lines = if index.is_multiple_of(10) { 200 } else { 20 };
    (0..lines)
        .map(|line| {
            format!(
                "{:03} Контрольная заметка P09.01: мысли, задачи и точный исходный текст {:05}.",
                line + 1,
                index
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn run_scaling_profile(
    profile_name: &str,
    space_count: usize,
    cards_per_space: usize,
    extra_edit_cards_per_space: usize,
    edits_per_edited_card: usize,
    trashed_per_space: usize,
) -> serde_json::Value {
    let wall_start = Instant::now();
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join(format!("{profile_name}.sqlite"));
    let storage = Storage::open(&db_path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let pending = admin.clone();
    storage
        .transact(move |ctx| ctx.bootstrap_access(&pending))
        .await
        .unwrap();

    let mut spaces = Vec::with_capacity(space_count);
    let mut columns_by_space = Vec::with_capacity(space_count);
    let mut expected_titles: HashMap<(String, String), String> = HashMap::new();
    let mut expected_versions: HashMap<(String, String), usize> = HashMap::new();
    let mut expected_trashed: HashMap<(String, String), bool> = HashMap::new();
    let mut create_samples = Vec::new();
    let mut edit_samples = Vec::new();
    let mut trash_samples = Vec::new();
    let mut last_card_meta: Option<(String, String, StateVersion, String)> = None;

    let prep_start = Instant::now();
    for s_idx in 0..space_count {
        let space = hex_id(0x100 + s_idx as u64);
        let space_name = format!("Space {profile_name} {}", s_idx + 1);
        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        storage
            .transact(move |ctx| {
                Ok(core_spaces::create(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(CreateSpace {
                        space: sp,
                        name: space_name,
                    }),
                )?)
            })
            .await
            .unwrap();
        let mut cols = Vec::with_capacity(10);
        for c_idx in 0..10 {
            let col = hex_id(0x1_000 + (s_idx as u64) * 16 + c_idx as u64);
            let secret = admin.credential().0.to_vec();
            let sp = space.clone();
            let col_c = col.clone();
            storage
                .transact(move |ctx| {
                    Ok(core_columns::create(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(CreateColumn {
                            space: sp,
                            column: col_c,
                            name: format!("Колонка {}", c_idx + 1),
                        }),
                    )?)
                })
                .await
                .unwrap();
            cols.push(col);
        }

        for i in 0..cards_per_space {
            let card = hex_id(0x100_000 + (s_idx as u64) * 100_000 + i as u64);
            let col = cols[i % 10].clone();
            let base_title = format!("Карточка {s_idx}-{i:05}");
            let desc = compact_description(i);
            let secret = admin.credential().0.to_vec();
            let sp = space.clone();
            let cc = card.clone();
            let ct = base_title.clone();
            let cd = desc.clone();
            let t0 = Instant::now();
            let created = storage
                .transact(move |ctx| {
                    Ok(core_cards::create(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(CreateCard {
                            space: sp,
                            card: cc,
                            column: col,
                            title: ct,
                            description: cd,
                        }),
                    )?)
                })
                .await
                .unwrap();
            let dt = t0.elapsed().as_secs_f64() * 1000.0;
            if i == 0 || i == cards_per_space / 2 || i + 1 == cards_per_space {
                create_samples.push(dt);
            }
            let mut ver = created.result.version;
            let mut cur_title = base_title.clone();
            let mut ver_count = 1usize;

            if i < extra_edit_cards_per_space {
                for edit_idx in 1..=edits_per_edited_card {
                    let next_title = format!("{base_title} · {edit_idx}");
                    let secret = admin.credential().0.to_vec();
                    let sp = space.clone();
                    let cc = card.clone();
                    let nt = next_title.clone();
                    let nd = desc.clone();
                    let t0 = Instant::now();
                    let edited = storage
                        .transact(move |ctx| {
                            Ok(core_cards::edit(
                                ctx,
                                &Credential(&secret),
                                &FixedClock,
                                &req(EditCard {
                                    space: sp,
                                    card: cc,
                                    title: nt,
                                    description: nd,
                                    expected: ver,
                                }),
                            )?)
                        })
                        .await
                        .unwrap();
                    let dt = t0.elapsed().as_secs_f64() * 1000.0;
                    if (i == 0 || i + 1 == extra_edit_cards_per_space)
                        && edit_idx == edits_per_edited_card
                    {
                        edit_samples.push(dt);
                    }
                    ver = edited.result.version;
                    cur_title = next_title;
                    ver_count += 1;
                }
            }

            let is_trashed = i < trashed_per_space;
            if is_trashed {
                let secret = admin.credential().0.to_vec();
                let sp = space.clone();
                let cc = card.clone();
                let t0 = Instant::now();
                let trashed = storage
                    .transact(move |ctx| {
                        Ok(core_cards::trash(
                            ctx,
                            &Credential(&secret),
                            &FixedClock,
                            &req(TrashCard {
                                space: sp,
                                card: cc,
                                expected: ver,
                            }),
                        )?)
                    })
                    .await
                    .unwrap();
                let dt = t0.elapsed().as_secs_f64() * 1000.0;
                if i == 0 || i + 1 == trashed_per_space {
                    trash_samples.push(dt);
                }
                ver = trashed.result.version;
            }

            expected_titles.insert((space.clone(), card.clone()), cur_title.clone());
            expected_versions.insert((space.clone(), card.clone()), ver_count);
            expected_trashed.insert((space.clone(), card.clone()), is_trashed);
            if !is_trashed {
                last_card_meta = Some((space.clone(), card, ver, cur_title));
            }
        }
        spaces.push(space);
        columns_by_space.push(cols);
    }
    let prep_ms = prep_start.elapsed().as_secs_f64() * 1000.0;

    let verify_start = Instant::now();
    let (sample_space, sample_card, sample_ver, sample_title) = last_card_meta.unwrap();
    let secret = admin.credential().0.to_vec();
    let sp = sample_space.clone();
    let sc = sample_card.clone();
    let trash_id = fresh_id();
    let trash_req = CommandRequest {
        id: trash_id,
        operation: TrashCard::NAME.into(),
        parameters: TrashCard {
            space: sp.clone(),
            card: sc.clone(),
            expected: sample_ver,
        },
    };
    let trash_req_replay = CommandRequest {
        id: trash_id,
        operation: TrashCard::NAME.into(),
        parameters: TrashCard {
            space: sp.clone(),
            card: sc.clone(),
            expected: sample_ver,
        },
    };
    let trashed = storage
        .transact(move |ctx| {
            Ok(core_cards::trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &trash_req,
            )?)
        })
        .await
        .unwrap();
    assert!(!trashed.replayed);

    let secret = admin.credential().0.to_vec();
    let replayed = storage
        .transact(move |ctx| {
            Ok(core_cards::trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &trash_req_replay,
            )?)
        })
        .await
        .unwrap();
    assert!(replayed.replayed);
    assert_eq!(replayed.result, trashed.result);

    let secret = admin.credential().0.to_vec();
    let mismatch_req = CommandRequest {
        id: trash_id,
        operation: TrashCard::NAME.into(),
        parameters: TrashCard {
            space: sp.clone(),
            card: hex_id(0x999_999),
            expected: sample_ver,
        },
    };
    let mismatch = storage
        .transact(move |ctx| {
            Ok(core_cards::trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &mismatch_req,
            )?)
        })
        .await
        .unwrap_err();
    assert_eq!(
        mismatch,
        StorageError::Rejected(zedone_core::error::CommandError {
            code: ErrorCode::CommandMismatch,
        })
    );

    let secret = admin.credential().0.to_vec();
    let stale_err = storage
        .transact(move |ctx| {
            Ok(core_cards::edit(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(EditCard {
                    space: sp.clone(),
                    card: sc.clone(),
                    title: "Stale".into(),
                    description: "Stale".into(),
                    expected: sample_ver,
                }),
            )?)
        })
        .await
        .unwrap_err();
    assert_eq!(
        stale_err,
        StorageError::Rejected(zedone_core::error::CommandError {
            code: ErrorCode::StaleState,
        })
    );

    let secret = admin.credential().0.to_vec();
    let sp_r = sample_space.clone();
    let sc_r = sample_card.clone();
    let restored = storage
        .transact(move |ctx| {
            Ok(core_cards::restore(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(RestoreCard {
                    space: sp_r,
                    card: sc_r,
                    column: None,
                    expected: trashed.result.version,
                    expected_column: None,
                }),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(restored.result.state, SpaceState::Active);
    assert_eq!(restored.result.titles, [sample_title]);

    storage.shutdown().await.unwrap();
    let t_reopen = Instant::now();
    let reopened = Storage::open(&db_path).await.unwrap();
    let cold_open_ms = t_reopen.elapsed().as_secs_f64() * 1000.0;

    let first_space_batch = run_five_read_batch(&reopened, &admin, &spaces[0]).await;

    let mut total_verified_cards = 0usize;
    let mut total_verified_versions = 0usize;
    for space in &spaces {
        let secret = admin.credential().0.to_vec();
        let sp = space.clone();
        let listed = reopened
            .transact(move |ctx| {
                Ok(core_cards::list(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(ListCards {
                        space: sp,
                        include_trashed: true,
                    }),
                )?)
            })
            .await
            .unwrap()
            .result;
        assert_eq!(listed.cards.len(), cards_per_space);
        for card in &listed.cards {
            let key = (space.clone(), card.card.clone());
            assert_eq!(card.titles, [expected_titles[&key].as_str()]);
            let want_state = if expected_trashed[&key] {
                SpaceState::Trashed
            } else {
                SpaceState::Active
            };
            assert_eq!(card.state, want_state);

            let secret = admin.credential().0.to_vec();
            let sp = space.clone();
            let cid = card.card.clone();
            let hist = reopened
                .transact(move |ctx| {
                    Ok(core_cards::history(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(ReadCardHistory {
                            space: sp,
                            card: cid,
                            limit: 50,
                            after: None,
                            expected: None,
                        }),
                    )?)
                })
                .await
                .unwrap()
                .result;
            assert_eq!(hist.versions.len(), expected_versions[&key]);
            total_verified_versions += hist.versions.len();
            total_verified_cards += 1;
        }
    }

    let verify_ms = verify_start.elapsed().as_secs_f64() * 1000.0;
    let total_wall_ms = wall_start.elapsed().as_secs_f64() * 1000.0;
    let db_bytes = std::fs::metadata(&db_path).unwrap().len();
    reopened.shutdown().await.unwrap();

    json!({
        "profile": profile_name,
        "spaces": space_count,
        "cards_per_space": cards_per_space,
        "total_verified_cards": total_verified_cards,
        "total_verified_versions": total_verified_versions,
        "prep_ms": prep_ms,
        "verify_ms": verify_ms,
        "cold_open_ms": cold_open_ms,
        "total_wall_ms": total_wall_ms,
        "budget_ms": 600_000.0,
        "db_file_bytes": db_bytes,
        "create_samples_ms": create_samples,
        "edit_samples_ms": edit_samples,
        "trash_samples_ms": trash_samples,
        "first_space_cold_five_read_ms": first_space_batch["total_batch_ms"]
    })
}

#[tokio::test]
#[ignore = "Reproducible BUG-028 600s end-to-end scaling artifact for #172"]
async fn bug_028_end_to_end_scaling_budget() {
    let k1 = run_scaling_profile("k1", 1, 1_000, 200, 10, 100).await;
    let k5_single = run_scaling_profile("k5-single", 1, 5_000, 200, 10, 500).await;
    let k5_multi = run_scaling_profile("k5-multi", 5, 1_000, 40, 10, 100).await;

    let report = json!({
        "artifact": "BUG-028-end-to-end-scaling-budget",
        "profiles": [&k1, &k5_single, &k5_multi]
    });
    println!(
        "BUG_028_SCALING_JSON={}",
        serde_json::to_string_pretty(&report).unwrap()
    );

    for profile in [&k1, &k5_single, &k5_multi] {
        assert!(
            profile["total_wall_ms"].as_f64().unwrap() <= 600_000.0,
            "profile {} exceeded 600s budget: {}",
            profile["profile"],
            profile["total_wall_ms"]
        );
    }
}

#[tokio::test]
#[ignore = "Reproducible BUG-027 post-restart board refresh artifact for #171"]
async fn bug_027_k1_post_restart_board_refresh_within_10s() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("bug-027-k1.sqlite");
    let storage = Storage::open(&db_path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let space = hex_id(1);
    let columns: Vec<String> = (0..10).map(|c| hex_id(2 + c as u64)).collect();

    let a = admin.clone();
    let sp = space.clone();
    let cols = columns.clone();
    let subject = storage
        .transact(move |ctx| {
            ctx.bootstrap_access(&a)?;
            core_spaces::create(
                ctx,
                &a.credential(),
                &FixedClock,
                &req(CreateSpace {
                    space: sp.clone(),
                    name: "P09 k1 board".into(),
                }),
            )?;
            for (idx, col) in cols.iter().enumerate() {
                core_columns::create(
                    ctx,
                    &a.credential(),
                    &FixedClock,
                    &req(CreateColumn {
                        space: sp.clone(),
                        column: col.clone(),
                        name: format!("Колонка {}", idx + 1),
                    }),
                )?;
            }
            for t in 0..5u64 {
                core_tags::create(
                    ctx,
                    &a.credential(),
                    &FixedClock,
                    &req(CreateTag {
                        space: sp.clone(),
                        tag: hex_id(0x500 + t),
                        name: format!("Тег {}", t + 1),
                    }),
                )?;
            }
            let subj: String = ctx.connection().query_row(
                "SELECT subject FROM access_bootstrap WHERE singleton = 1",
                [],
                |r| r.get(0),
            )?;
            Ok(subj)
        })
        .await
        .unwrap();

    append_k1_cards(&storage, &space, &columns, &subject, 0..1_000).await;
    storage.shutdown().await.unwrap();

    let t_open_1 = Instant::now();
    let reopened = Storage::open(&db_path).await.unwrap();
    let cold_open_1_ms = t_open_1.elapsed().as_secs_f64() * 1000.0;

    let receipts_before: i64 = reopened
        .read(|ctx| {
            Ok(ctx
                .connection()
                .query_row("SELECT count(*) FROM command_results", [], |r| r.get(0))?)
        })
        .await
        .unwrap();

    let secret = admin.credential().0.to_vec();
    let sp = space.clone();
    let t_single_read = Instant::now();
    let board = reopened
        .transact(move |ctx| {
            Ok(core_spaces::read(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(ReadSpace { space: sp }),
            )?)
        })
        .await
        .unwrap();
    let cold_single_space_read_ms = t_single_read.elapsed().as_secs_f64() * 1000.0;
    assert!(!board.replayed);
    let contents = board.result.contents.as_ref().unwrap();
    assert_eq!(contents.columns.len(), 10);
    assert_eq!(contents.cards.len(), 1_000);
    assert_eq!(
        contents
            .cards
            .iter()
            .filter(|c| c.state == SpaceState::Trashed)
            .count(),
        100
    );
    assert_eq!(contents.tags.len(), 5);

    let secret = admin.credential().0.to_vec();
    let sp = space.clone();
    let (col_list, card_list, tag_list) = reopened
        .transact(move |ctx| {
            let cols = core_columns::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(ListColumns {
                    space: sp.clone(),
                    include_trashed: true,
                }),
            )?
            .result;
            let cards = core_cards::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(ListCards {
                    space: sp.clone(),
                    include_trashed: true,
                }),
            )?
            .result;
            let tags = core_tags::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(ListTags {
                    space: sp,
                    include_deleted: false,
                }),
            )?
            .result;
            Ok((cols, cards, tags))
        })
        .await
        .unwrap();
    assert_eq!(contents.columns, col_list.columns);
    assert_eq!(contents.cards, card_list.cards);
    let active_tags: Vec<_> = contents
        .tags
        .iter()
        .filter(|t| t.state != TagState::Deleted)
        .cloned()
        .collect();
    assert_eq!(active_tags, tag_list.tags);

    reopened.shutdown().await.unwrap();
    let t_open_2 = Instant::now();
    let reopened2 = Storage::open(&db_path).await.unwrap();
    let cold_open_2_ms = t_open_2.elapsed().as_secs_f64() * 1000.0;

    let cold_five_read = run_five_read_batch(&reopened2, &admin, &space).await;
    let warm_five_read = run_five_read_batch(&reopened2, &admin, &space).await;

    let receipts_after_reads: i64 = reopened2
        .read(|ctx| {
            Ok(ctx
                .connection()
                .query_row("SELECT count(*) FROM command_results", [], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(receipts_after_reads, receipts_before);

    let probe_card = hex_id(0x888_888);
    let secret = admin.credential().0.to_vec();
    let sp = space.clone();
    let col0 = columns[0].clone();
    let pc = probe_card.clone();
    let t_roundtrip = Instant::now();
    reopened2
        .transact(move |ctx| {
            let created = core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(CreateCard {
                    space: sp.clone(),
                    card: pc.clone(),
                    column: col0,
                    title: "Board action".into(),
                    description: "Created on opened 1000-card board".into(),
                }),
            )?
            .result;
            let edited = core_cards::edit(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(EditCard {
                    space: sp.clone(),
                    card: pc.clone(),
                    title: "Board action edited".into(),
                    description: "Updated".into(),
                    expected: created.version,
                }),
            )?
            .result;
            let trashed = core_cards::trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(TrashCard {
                    space: sp.clone(),
                    card: pc.clone(),
                    expected: edited.version,
                }),
            )?
            .result;
            let restored = core_cards::restore(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(RestoreCard {
                    space: sp.clone(),
                    card: pc.clone(),
                    column: None,
                    expected: trashed.version,
                    expected_column: None,
                }),
            )?
            .result;
            let trashed_again = core_cards::trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(TrashCard {
                    space: sp.clone(),
                    card: pc.clone(),
                    expected: restored.version,
                }),
            )?
            .result;
            let preview = core_cleanup::inspect_trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(InspectTrash {
                    space: sp.clone(),
                    selection: TrashSelection::Objects {
                        columns: Vec::new(),
                        cards: vec![trashed_again.card.clone()],
                    },
                }),
            )?
            .result;
            core_cleanup::purge_trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(PurgeTrash {
                    space: sp,
                    selection: TrashSelection::Objects {
                        columns: Vec::new(),
                        cards: vec![trashed_again.card],
                    },
                    expected: preview.version,
                }),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let core_and_inverse_roundtrip_ms = t_roundtrip.elapsed().as_secs_f64() * 1000.0;
    let db_bytes = std::fs::metadata(&db_path).unwrap().len();
    reopened2.shutdown().await.unwrap();

    let report = json!({
        "artifact": "BUG-027-k1-post-restart-board-refresh",
        "deadline_ms": 10_000.0,
        "db_file_bytes": db_bytes,
        "cold_open_1_ms": cold_open_1_ms,
        "cold_single_space_read_ms": cold_single_space_read_ms,
        "cold_open_2_ms": cold_open_2_ms,
        "ui_five_read_batch_cold": cold_five_read,
        "ui_five_read_batch_warm": warm_five_read,
        "read_receipts_added": receipts_after_reads - receipts_before,
        "core_and_inverse_roundtrip_ms": core_and_inverse_roundtrip_ms
    });
    println!(
        "BUG_027_BOARD_REFRESH_JSON={}",
        serde_json::to_string_pretty(&report).unwrap()
    );

    assert!(cold_single_space_read_ms < 10_000.0);
    assert!(cold_five_read["total_batch_ms"].as_f64().unwrap() < 10_000.0);
    assert!(warm_five_read["total_batch_ms"].as_f64().unwrap() < 10_000.0);
}
