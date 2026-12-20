use crate::{Stage, Storage, StorageError, access::PendingAccess, spaces::snapshot_indexed};
use rusqlite::Connection;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;
use zedone_core::{
    access::{Clock, Credential},
    card_history::{self as core_card_history, ReadCardHistory},
    cards::{self as core_cards, CardStore, CreateCard, EditCard, ListCards, ReadCard, TrashCard},
    cleanup::{self as core_cleanup, InspectTrash, PurgeTrash, TrashSelection},
    columns::{self as core_columns, CreateColumn, ListColumns},
    command::Command,
    error::ErrorCode,
    ordering::{self as core_ordering, MoveCard},
    spaces::{self as core_spaces, CreateSpace, ReadSpace},
    sync::PROTOCOL,
    tags::{self as core_tags, CreateTag, ListTags, SetCardTag},
    wire::CommandRequest,
};

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> zedone_core::command::CommandResult<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(1_700_000_000_000))
    }
}

fn hex(v: u64) -> String {
    format!("{v:032x}")
}

fn req<C: Command>(id: u64, parameters: C) -> CommandRequest<C> {
    let mut raw = [0u8; 16];
    raw[8..16].copy_from_slice(&id.to_be_bytes());
    raw[0] = 0x7c;
    CommandRequest {
        id: raw,
        operation: C::NAME.into(),
        parameters,
    }
}

async fn setup_basic() -> (TempDir, std::path::PathBuf, Storage, Arc<PendingAccess>) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("cache.sqlite");
    let storage = Storage::open(&path).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let secret = admin.credential().0.to_vec();
    let pending = admin.clone();
    storage
        .transact(move |ctx| {
            ctx.bootstrap_access(&pending)?;
            core_spaces::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    1,
                    CreateSpace {
                        space: hex(1),
                        name: "Main".into(),
                    },
                ),
            )?;
            core_columns::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    2,
                    CreateColumn {
                        space: hex(1),
                        column: hex(2),
                        name: "Todo".into(),
                    },
                ),
            )?;
            core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    3,
                    CreateCard {
                        space: hex(1),
                        card: hex(3),
                        column: hex(2),
                        title: "Initial".into(),
                        description: "Body".into(),
                    },
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    (dir, path, storage, admin)
}

#[tokio::test]
async fn cache_invalidates_on_external_sqlite_change() {
    let (_dir, path, storage, admin) = setup_basic().await;
    let secret = admin.credential().0.to_vec();
    let warm = storage
        .transact(move |ctx| {
            Ok(core_cards::read(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    10,
                    ReadCard {
                        space: hex(1),
                        card: hex(3),
                    },
                ),
            )?)
        })
        .await
        .unwrap()
        .result;
    assert_eq!(warm.titles, ["Initial"]);

    let external = Connection::open(&path).unwrap();
    external
        .execute(
            "UPDATE changes SET bytes = X'deadbeef' WHERE space = ?1",
            [hex(1)],
        )
        .unwrap();
    drop(external);

    let err = storage
        .read(move |ctx| {
            ctx.document(&hex(1))?;
            Ok(())
        })
        .await
        .unwrap_err();
    assert_eq!(err, StorageError::InvalidDatabase);
}

#[tokio::test]
async fn cache_invalidates_on_raw_sql_mutation_in_same_connection() {
    let (_dir, _path, storage, admin) = setup_basic().await;
    let secret = admin.credential().0.to_vec();
    storage
        .transact(move |ctx| {
            Ok(core_spaces::read(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    11,
                    ReadSpace {
                        space: hex(1),
                        include_column_contents: None,
                    },
                ),
            )?)
        })
        .await
        .unwrap();

    storage
        .transact(move |ctx| {
            ctx.connection().execute(
                "UPDATE changes SET bytes = X'00' WHERE space = ?1",
                [hex(1)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let err = storage
        .read(move |ctx| {
            ctx.document(&hex(1))?;
            Ok(())
        })
        .await
        .unwrap_err();
    assert_eq!(err, StorageError::InvalidDatabase);
}

#[tokio::test]
async fn cache_never_retains_dirty_state_after_rollback_stale_or_panic() {
    let (_dir, _path, storage, admin) = setup_basic().await;
    let secret = admin.credential().0.to_vec();
    let before = storage
        .transact(move |ctx| {
            Ok(core_cards::read(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    20,
                    ReadCard {
                        space: hex(1),
                        card: hex(3),
                    },
                ),
            )?)
        })
        .await
        .unwrap()
        .result;

    for (idx, checkpoint) in [Stage::AfterWork, Stage::AfterChanges, Stage::BeforeCommit]
        .into_iter()
        .enumerate()
    {
        let secret = admin.credential().0.to_vec();
        let ver = before.version;
        let err = storage
            .transact_checked(
                move |ctx| {
                    Ok(core_cards::edit(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(
                            30 + idx as u64,
                            EditCard {
                                space: hex(1),
                                card: hex(3),
                                title: format!("Rollback {idx}"),
                                description: "Should not persist".into(),
                                expected: ver,
                            },
                        ),
                    )?)
                },
                move |stage| {
                    if stage == checkpoint {
                        Err(StorageError::Unavailable)
                    } else {
                        Ok(())
                    }
                },
            )
            .await
            .unwrap_err();
        assert_eq!(err, StorageError::Unavailable);
    }

    let secret = admin.credential().0.to_vec();
    let ver = before.version;
    let panicked = storage
        .timed_transact(move |ctx, _clock| -> crate::StorageResult<()> {
            let _ = core_cards::edit(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    40,
                    EditCard {
                        space: hex(1),
                        card: hex(3),
                        title: "Panicked".into(),
                        description: "Must roll back".into(),
                        expected: ver,
                    },
                ),
            )?;
            panic!("simulated panic after in-memory edit");
        })
        .await
        .unwrap_err();
    assert_eq!(panicked, StorageError::OutcomeUnknown);

    let secret = admin.credential().0.to_vec();
    let after = storage
        .transact(move |ctx| {
            Ok(core_cards::read(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    50,
                    ReadCard {
                        space: hex(1),
                        card: hex(3),
                    },
                ),
            )?)
        })
        .await
        .unwrap()
        .result;
    assert_eq!(after, before);
}

#[tokio::test]
async fn warm_cache_matches_cold_restart_including_tags_and_multi_actor_conflicts() {
    let dir = TempDir::new().unwrap();
    let path_a = dir.path().join("a.sqlite");
    let path_b = dir.path().join("b.sqlite");
    let storage_a = Storage::open(&path_a).await.unwrap();
    let storage_b = Storage::open(&path_b).await.unwrap();
    let admin_a = Arc::new(PendingAccess::generate().unwrap());
    let admin_b = Arc::new(PendingAccess::generate().unwrap());
    let sec_a = admin_a.credential().0.to_vec();
    let sec_b = admin_b.credential().0.to_vec();
    let pend_a = admin_a.clone();
    let pend_b = admin_b.clone();

    let (card_ver, tag_ver) = storage_a
        .transact(move |ctx| {
            ctx.bootstrap_access(&pend_a)?;
            core_spaces::create(
                ctx,
                &Credential(&sec_a),
                &FixedClock,
                &req(
                    1,
                    CreateSpace {
                        space: hex(1),
                        name: "SyncSpace".into(),
                    },
                ),
            )?;
            core_columns::create(
                ctx,
                &Credential(&sec_a),
                &FixedClock,
                &req(
                    2,
                    CreateColumn {
                        space: hex(1),
                        column: hex(2),
                        name: "Col1".into(),
                    },
                ),
            )?;
            let tag = core_tags::create(
                ctx,
                &Credential(&sec_a),
                &FixedClock,
                &req(
                    3,
                    CreateTag {
                        space: hex(1),
                        tag: hex(10),
                        name: "Urgent".into(),
                    },
                ),
            )?
            .result;
            let card = core_cards::create(
                ctx,
                &Credential(&sec_a),
                &FixedClock,
                &req(
                    4,
                    CreateCard {
                        space: hex(1),
                        card: hex(3),
                        column: hex(2),
                        title: "Base".into(),
                        description: "Desc".into(),
                    },
                ),
            )?
            .result;
            let card = core_tags::set_card_tag(
                ctx,
                &Credential(&sec_a),
                &FixedClock,
                &req(
                    5,
                    SetCardTag {
                        space: hex(1),
                        card: hex(3),
                        tag: hex(10),
                        present: true,
                        expected: card.version,
                        expected_tag: tag.version,
                    },
                ),
            )?
            .result;
            let tag_after = core_tags::read(
                ctx,
                &Credential(&sec_a),
                &FixedClock,
                &req(
                    50,
                    zedone_core::tags::ReadTag {
                        space: hex(1),
                        tag: hex(10),
                    },
                ),
            )?
            .result;
            Ok((card.version, tag_after.version))
        })
        .await
        .unwrap();

    let page_init = storage_a
        .transact(move |ctx| ctx.outgoing_sync_page(&hex(1), &hex(99)))
        .await
        .unwrap();
    assert_eq!(page_init.protocol, PROTOCOL);

    let page_init_ack = zedone_core::sync::SyncPage {
        protocol: page_init.protocol,
        space: page_init.space.clone(),
        base: page_init.base.clone(),
        heads: page_init.heads.clone(),
        changes: Vec::new(),
        complete: true,
    };
    let sec_b_copy = sec_b.clone();
    storage_b
        .transact(move |ctx| {
            ctx.bootstrap_access(&pend_b)?;
            let subject: String = ctx.connection().query_row(
                "SELECT subject FROM access_bootstrap WHERE singleton = 1",
                [],
                |r| r.get(0),
            )?;
            ctx.connection().execute(
                "INSERT INTO sync_selections(space, pairing, selected, revision) VALUES (?1, ?2, 1, 1)",
                (hex(1), hex(99)),
            )?;
            ctx.receive_sync_page(&hex(1), &hex(99), &subject, &page_init)?;
            core_cards::edit(
                ctx,
                &Credential(&sec_b_copy),
                &FixedClock,
                &req(
                    6,
                    EditCard {
                        space: hex(1),
                        card: hex(3),
                        title: "Edited on B".into(),
                        description: "Desc B".into(),
                        expected: card_ver,
                    },
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let sec_a_copy = admin_a.credential().0.to_vec();
    storage_a
        .transact(move |ctx| {
            ctx.acknowledge_sync(&hex(1), &hex(99), &page_init_ack)?;
            core_cards::trash(
                ctx,
                &Credential(&sec_a_copy),
                &FixedClock,
                &req(
                    7,
                    TrashCard {
                        space: hex(1),
                        card: hex(3),
                        expected: card_ver,
                    },
                ),
            )?;
            core_tags::rename(
                ctx,
                &Credential(&sec_a_copy),
                &FixedClock,
                &req(
                    8,
                    zedone_core::tags::RenameTag {
                        space: hex(1),
                        tag: hex(10),
                        name: "Critical".into(),
                        expected: tag_ver,
                    },
                ),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let page_from_b = storage_b
        .transact(move |ctx| ctx.outgoing_sync_page(&hex(1), &hex(99)))
        .await
        .unwrap();

    let warm = storage_a
        .transact(move |ctx| {
            let subject: String = ctx.connection().query_row(
                "SELECT subject FROM access_bootstrap WHERE singleton = 1",
                [],
                |r| r.get(0),
            )?;
            ctx.receive_sync_page(&hex(1), &hex(99), &subject, &page_from_b)?;
            let (graph, index) = ctx.read().space(&hex(1))?;
            let space = snapshot_indexed(graph, index, &hex(1), false)?;
            let hist = ctx.card_history(&hex(1), &hex(3))?;
            Ok((space, hist))
        })
        .await
        .unwrap();

    assert_eq!(
        warm.0.contents.as_ref().unwrap().cards[0].state,
        zedone_core::spaces::SpaceState::Conflicted
    );
    assert!(warm.0.contents.as_ref().unwrap().cards[0].deletion_conflict);

    storage_a.shutdown().await.unwrap();
    storage_b.shutdown().await.unwrap();

    let reopened = Storage::open(&path_a).await.unwrap();
    let cold = reopened
        .transact(move |ctx| {
            let (graph, index) = ctx.read().space(&hex(1))?;
            let space = snapshot_indexed(graph, index, &hex(1), false)?;
            let hist = ctx.card_history(&hex(1), &hex(3))?;
            Ok((space, hist))
        })
        .await
        .unwrap();
    assert_eq!(warm, cold);
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn column_append_state_stays_exact_across_moves_reorders_and_purges() {
    let (_dir, path, storage, admin) = setup_basic().await;
    let secret = admin.credential().0.to_vec();
    let warm_cards = storage
        .transact(move |ctx| {
            core_columns::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    100,
                    CreateColumn {
                        space: hex(1),
                        column: hex(20),
                        name: "Col2".into(),
                    },
                ),
            )?;
            let mut last = None;
            for i in 1..=10u64 {
                let c = core_cards::create(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        100 + i,
                        CreateCard {
                            space: hex(1),
                            card: hex(100 + i),
                            column: hex(2),
                            title: format!("Card {i}"),
                            description: "Body".into(),
                        },
                    ),
                )?
                .result;
                last = Some(c);
            }
            let c10 = last.unwrap();
            let moved = core_ordering::move_card(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    200,
                    MoveCard {
                        space: hex(1),
                        card: c10.card.clone(),
                        column: hex(2),
                        before: Some(hex(3)),
                        expected: c10.version,
                    },
                ),
            )?
            .result;
            let after_reorder = core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    201,
                    CreateCard {
                        space: hex(1),
                        card: hex(201),
                        column: hex(2),
                        title: "After reorder".into(),
                        description: "Body".into(),
                    },
                ),
            )?
            .result;
            assert!(
                after_reorder.positions[0].key(&after_reorder.card)
                    > moved.positions[0].key(&moved.card)
            );
            let trashed = core_cards::trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    202,
                    TrashCard {
                        space: hex(1),
                        card: after_reorder.card.clone(),
                        expected: after_reorder.version,
                    },
                ),
            )?
            .result;
            let preview = core_cleanup::inspect_trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    203,
                    InspectTrash {
                        space: hex(1),
                        selection: TrashSelection::Objects {
                            columns: Vec::new(),
                            cards: vec![trashed.card.clone()],
                        },
                    },
                ),
            )?
            .result;
            core_cleanup::purge_trash(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    211,
                    PurgeTrash {
                        space: hex(1),
                        selection: TrashSelection::Objects {
                            columns: Vec::new(),
                            cards: vec![trashed.card.clone()],
                        },
                        expected: preview.version,
                    },
                ),
            )?;
            let after_purge = core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    204,
                    CreateCard {
                        space: hex(1),
                        card: hex(204),
                        column: hex(2),
                        title: "After purge".into(),
                        description: "Body".into(),
                    },
                ),
            )?
            .result;
            let list = core_cards::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    205,
                    ListCards {
                        space: hex(1),
                        include_trashed: true,
                    },
                ),
            )?
            .result;
            let cols = core_columns::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    206,
                    ListColumns {
                        space: hex(1),
                        include_trashed: true,
                    },
                ),
            )?
            .result;
            let tags = core_tags::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    207,
                    ListTags {
                        space: hex(1),
                        include_deleted: false,
                    },
                ),
            )?
            .result;
            let hist = core_card_history::history(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    208,
                    ReadCardHistory {
                        space: hex(1),
                        card: after_purge.card,
                        limit: 50,
                        after: None,
                        expected: None,
                    },
                ),
            )?
            .result;
            assert_eq!(hist.versions.len(), 1);
            assert!(tags.tags.is_empty());
            assert_eq!(cols.columns.len(), 2);
            Ok(list)
        })
        .await
        .unwrap();

    storage.shutdown().await.unwrap();
    let reopened = Storage::open(&path).await.unwrap();
    let secret = admin.credential().0.to_vec();
    let cold_cards = reopened
        .transact(move |ctx| {
            Ok(core_cards::list(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    209,
                    ListCards {
                        space: hex(1),
                        include_trashed: true,
                    },
                ),
            )?)
        })
        .await
        .unwrap()
        .result;
    assert_eq!(warm_cards, cold_cards);
    assert_eq!(
        warm_cards
            .cards
            .iter()
            .find(|c| c.card == hex(204))
            .unwrap()
            .positions[0]
            .key(&hex(204)),
        warm_cards
            .cards
            .iter()
            .filter(|c| c.columns == [hex(2)])
            .map(|c| c.positions[0].key(&c.card))
            .max()
            .unwrap()
    );
    let err = reopened
        .transact(move |ctx| {
            Ok(core_cards::read(
                ctx,
                &Credential(admin.credential().0),
                &FixedClock,
                &req(
                    210,
                    ReadCard {
                        space: hex(1),
                        card: hex(201),
                    },
                ),
            )?)
        })
        .await
        .unwrap_err();
    assert_eq!(
        err,
        StorageError::Rejected(zedone_core::error::CommandError {
            code: ErrorCode::NotFound,
        })
    );
    reopened.shutdown().await.unwrap();
}

#[test]
fn parse_change_deps_prefix_matches_automerge_deps_across_fanin_sizes() {
    use automerge::{Automerge, ROOT, ReadDoc, transaction::Transactable};
    let mut base = Automerge::new();
    let mut tx = base.transaction();
    tx.put(ROOT, "k", "v0").unwrap();
    let (root_hash, _) = tx.commit();
    let root_change = base.get_change_by_hash(&root_hash.unwrap()).unwrap();
    assert_eq!(
        crate::document::parse_change_deps_prefix(root_change.raw_bytes()),
        Some(root_change.deps().to_vec())
    );

    let mut branches = Vec::new();
    for i in 0..20usize {
        let mut fork = base.fork();
        let mut tx = fork.transaction();
        tx.put(ROOT, format!("b{i}"), "x".repeat(600)).unwrap();
        let (h, _) = tx.commit();
        let change = fork.get_change_by_hash(&h.unwrap()).unwrap();
        let prefix_len = change.raw_bytes().len().min(512);
        assert_eq!(
            crate::document::parse_change_deps_prefix(&change.raw_bytes()[..prefix_len]),
            Some(change.deps().to_vec())
        );
        branches.push(fork);
    }
    for branch in &mut branches {
        base.merge(branch).unwrap();
    }
    let mut tx = base.transaction();
    tx.put(ROOT, "merged", "ok").unwrap();
    let (merge_hash, _) = tx.commit();
    let merge_change = base.get_change_by_hash(&merge_hash.unwrap()).unwrap();
    assert_eq!(merge_change.deps().len(), 21);
    assert!(crate::document::parse_change_deps_prefix(&merge_change.raw_bytes()[..512]).is_none());
    assert_eq!(
        crate::document::parse_change_deps_prefix(merge_change.raw_bytes()),
        Some(merge_change.deps().to_vec())
    );
}

#[tokio::test]
async fn slim_cache_mode_matches_full_mode_across_conflicts_history_search_and_mutations() {
    use automerge::transaction::Transactable;
    let (_dir, path, storage, admin) = setup_basic().await;
    let secret = admin.credential().0.to_vec();
    let long_desc = "Строка описания для проверки slim-кэша.\n".repeat(30);
    let long_desc_2 = "Обновлённое длинное описание с токенами h:fake и r:literal.\n".repeat(25);
    let long_desc_clone = long_desc.clone();
    let long_desc_2_clone = long_desc_2.clone();

    storage
        .transact(move |ctx| {
            core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    300,
                    CreateCard {
                        space: hex(1),
                        card: hex(301),
                        column: hex(2),
                        title: "Long card".into(),
                        description: long_desc_clone.clone(),
                    },
                ),
            )?;
            core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    301,
                    CreateCard {
                        space: hex(1),
                        card: hex(302),
                        column: hex(2),
                        title: "Token edge".into(),
                        description: "h:literal-short".into(),
                    },
                ),
            )?;
            core_cards::create(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    302,
                    CreateCard {
                        space: hex(1),
                        card: hex(303),
                        column: hex(2),
                        title: "Empty".into(),
                        description: String::new(),
                    },
                ),
            )?;
            let before = ctx.card_snapshot(&hex(1), &hex(301))?;
            core_cards::edit(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    303,
                    EditCard {
                        space: hex(1),
                        card: hex(301),
                        title: "Long card v2".into(),
                        description: long_desc_2_clone,
                        expected: before.version,
                    },
                ),
            )?;
            let base = ctx.read().document(&hex(1))?.clone();
            let obj = crate::cards::object(&base, &hex(302))?;
            let mut left = base.fork();
            let mut right = base.fork();
            let mut tx = left.transaction();
            tx.put(&obj, "description", format!("LEFT {long_desc_clone}"))?;
            tx.commit();
            let mut tx = right.transaction();
            tx.put(&obj, "description", format!("RIGHT {long_desc_clone}"))?;
            tx.commit();
            let mut changes = left.get_changes(&base.get_heads());
            changes.extend(right.get_changes(&base.get_heads()));
            ctx.apply_changes(&hex(1), changes)?;
            Ok(())
        })
        .await
        .unwrap();

    let full_space = storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(core_spaces::read(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        310,
                        ReadSpace {
                            space: hex(1),
                            include_column_contents: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    let full_history = storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(core_card_history::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        311,
                        ReadCardHistory {
                            space: hex(1),
                            card: hex(301),
                            after: None,
                            limit: 50,
                            expected: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    let full_search = storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(zedone_core::search::search(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        312,
                        zedone_core::search::SearchCards {
                            query: "r:literal".into(),
                            scope: zedone_core::search::SearchScope::space(hex(1)),
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();

    storage.shutdown().await.unwrap();
    let slim_storage = Storage::open(&path).await.unwrap();
    slim_storage.set_slim_threshold(0).await.unwrap();

    let slim_space = slim_storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(core_spaces::read(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        320,
                        ReadSpace {
                            space: hex(1),
                            include_column_contents: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    assert_eq!(slim_space, full_space);

    let slim_history = slim_storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(core_card_history::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        321,
                        ReadCardHistory {
                            space: hex(1),
                            card: hex(301),
                            after: None,
                            limit: 50,
                            expected: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    assert_eq!(slim_history, full_history);

    let slim_search = slim_storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(zedone_core::search::search(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        322,
                        zedone_core::search::SearchCards {
                            query: "r:literal".into(),
                            scope: zedone_core::search::SearchScope::space(hex(1)),
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    assert_eq!(slim_search, full_search);

    let after_edit = slim_storage
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                let current = ctx.card_snapshot(&hex(1), &hex(301))?;
                let updated = core_cards::edit(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        323,
                        EditCard {
                            space: hex(1),
                            card: hex(301),
                            title: "Long card v3".into(),
                            description: "Третья версия из slim-кэша".into(),
                            expected: current.version,
                        },
                    ),
                )?
                .result;
                let hist = core_card_history::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        324,
                        ReadCardHistory {
                            space: hex(1),
                            card: hex(301),
                            after: None,
                            limit: 50,
                            expected: None,
                        },
                    ),
                )?
                .result;
                assert_eq!(hist.versions.len(), 3);
                assert_eq!(hist.versions[0].description, long_desc);
                assert_eq!(hist.versions[1].description, long_desc_2);
                assert_eq!(hist.versions[2].description, "Третья версия из slim-кэша");
                Ok(updated)
            }
        })
        .await
        .unwrap();

    slim_storage.shutdown().await.unwrap();
    let reopened = Storage::open(&path).await.unwrap();
    let verified = reopened
        .transact({
            let secret = admin.credential().0.to_vec();
            move |ctx| {
                Ok(core_cards::read(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        330,
                        ReadCard {
                            space: hex(1),
                            card: hex(301),
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    assert_eq!(verified, after_edit);
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn parallel_streaming_slim_loader_matches_full_load_across_batch_boundary_and_import() {
    let (_dir, path, storage, admin) = setup_basic().await;
    let secret = admin.credential().0.to_vec();
    storage
        .transact({
            let secret = secret.clone();
            move |ctx| {
                for i in 1u64..=360 {
                    let card_id = hex(1000 + i);
                    let created = core_cards::create(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(
                            1000 + i * 4,
                            CreateCard {
                                space: hex(1),
                                card: card_id.clone(),
                                column: hex(2),
                                title: format!("Batch card {i}"),
                                description: format!("Initial description {i} {}", "a".repeat(256)),
                            },
                        ),
                    )?
                    .result;
                    let edited = core_cards::edit(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(
                            1000 + i * 4 + 1,
                            EditCard {
                                space: hex(1),
                                card: card_id.clone(),
                                title: format!("Batch card {i} v2"),
                                description: format!("Second description {i} {}", "b".repeat(256)),
                                expected: created.version,
                            },
                        ),
                    )?
                    .result;
                    let _ = core_cards::edit(
                        ctx,
                        &Credential(&secret),
                        &FixedClock,
                        &req(
                            1000 + i * 4 + 2,
                            EditCard {
                                space: hex(1),
                                card: card_id,
                                title: format!("Batch card {i} v3"),
                                description: format!("Final description {i} {}", "c".repeat(256)),
                                expected: edited.version,
                            },
                        ),
                    )?;
                }
                Ok(())
            }
        })
        .await
        .unwrap();

    let full_space = storage
        .transact({
            let secret = secret.clone();
            move |ctx| {
                Ok(core_spaces::read(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        9001,
                        ReadSpace {
                            space: hex(1),
                            include_column_contents: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    let full_history = storage
        .transact({
            let secret = secret.clone();
            move |ctx| {
                Ok(core_card_history::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        9002,
                        ReadCardHistory {
                            space: hex(1),
                            card: hex(1150),
                            after: None,
                            limit: 50,
                            expected: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    let limits = crate::snapshot::SnapshotLimits {
        max_bytes: zedone_core::snapshots::MAX_ARCHIVE_BYTES,
        max_changes: 200_000,
    };
    let exported = storage
        .export_snapshot(hex(1), 1_700_000_000_000, limits)
        .await
        .unwrap()
        .encode(limits)
        .unwrap();

    storage.shutdown().await.unwrap();
    let slim_storage = Storage::open(&path).await.unwrap();
    slim_storage.set_slim_threshold(0).await.unwrap();

    let slim_space = slim_storage
        .transact({
            let secret = secret.clone();
            move |ctx| {
                Ok(core_spaces::read(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        9003,
                        ReadSpace {
                            space: hex(1),
                            include_column_contents: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    assert_eq!(slim_space, full_space);

    let slim_history = slim_storage
        .transact({
            let secret = secret.clone();
            move |ctx| {
                Ok(core_card_history::history(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        9004,
                        ReadCardHistory {
                            space: hex(1),
                            card: hex(1150),
                            after: None,
                            limit: 50,
                            expected: None,
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    assert_eq!(slim_history, full_history);

    let imported_id = slim_storage
        .transact({
            let subject = admin.subject().to_owned();
            move |ctx| {
                let prepared =
                    crate::snapshot::import::prepare_import_bytes(exported, None, limits)?;
                let new_space = ctx.persist_prepared_import(prepared)?;
                ctx.connection().execute(
                    "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                    (&subject, &new_space),
                )?;
                Ok(new_space)
            }
        })
        .await
        .unwrap();

    let has_eager_cache: bool = slim_storage
        .read({
            let imported_id = imported_id.clone();
            move |ctx| {
                Ok(ctx.connection().query_row(
                    "SELECT EXISTS(SELECT 1 FROM command_results WHERE key = ?1)",
                    [format!("\0zedone/internal/space-list/v1/{imported_id}").into_bytes()],
                    |r| r.get(0),
                )?)
            }
        })
        .await
        .unwrap();
    assert!(has_eager_cache);

    let listed = slim_storage
        .transact({
            let secret = secret.clone();
            move |ctx| {
                Ok(core_spaces::list(
                    ctx,
                    &Credential(&secret),
                    &FixedClock,
                    &req(
                        9005,
                        zedone_core::spaces::ListSpaces {
                            include_trashed: true,
                            include_contents: Some(false),
                        },
                    ),
                )?
                .result)
            }
        })
        .await
        .unwrap();
    let listed_imported = listed
        .spaces
        .iter()
        .find(|s| s.space == imported_id)
        .unwrap();
    let read_imported = slim_storage
        .transact(move |ctx| {
            Ok(core_spaces::read(
                ctx,
                &Credential(&secret),
                &FixedClock,
                &req(
                    9006,
                    ReadSpace {
                        space: imported_id,
                        include_column_contents: Some(false),
                    },
                ),
            )?
            .result)
        })
        .await
        .unwrap();
    assert_eq!(listed_imported.version, read_imported.version);
    assert_eq!(listed_imported.names, read_imported.names);
    assert_eq!(listed_imported.state, read_imported.state);
    assert_eq!(listed_imported.empty, read_imported.empty);
    slim_storage.shutdown().await.unwrap();
}
