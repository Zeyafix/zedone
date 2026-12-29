use super::text_conflicts::{copy, exchange};
use super::*;
use zedone_core::tags::{CreateTag, TagStore};
use zedone_core::{
    columns::{ColumnSnapshot, RestoreColumn},
    replay::StateVersion,
};

macro_rules! column_run {
    ($s:expr, $a:expr, $handler:ident, $r:expr) => {{
        let a = $a.clone();
        let r = $r;
        $s.transact(move |ctx| {
            Ok(zedone_core::columns::$handler(
                ctx,
                &a.credential(),
                &Now,
                &r,
            )?)
        })
        .await
    }};
}
fn trash(id: u8, expected: StateVersion) -> CommandRequest<TrashColumn> {
    req(
        id,
        TrashColumn {
            space: sid(1),
            column: sid(2),
            expected,
        },
    )
}
fn restore(id: u8, expected: StateVersion) -> CommandRequest<RestoreColumn> {
    req(
        id,
        RestoreColumn {
            space: sid(1),
            column: sid(2),
            expected,
        },
    )
}
async fn column(s: &Storage, id: u8) -> ColumnSnapshot {
    s.transact(move |ctx| Ok(ctx.column_snapshot(&sid(1), &sid(id))?))
        .await
        .unwrap()
}

#[tokio::test]
async fn independent_opposite_container_choices_reopen_the_conflict() {
    use zedone_core::columns::ResolveColumnDeletion;
    let (dir, left, admin) = setup().await;
    let card = run!(&left, admin, create, creation(1, 9)).unwrap().result;
    let right = copy(&left, dir.path().join("opposite-peer.db"), &admin).await;
    let version = column(&left, 2).await.version;
    let removed = column_run!(&left, admin, trash, trash(2, version))
        .unwrap()
        .result;
    run!(
        &right,
        admin,
        edit,
        edit_req(
            3,
            9,
            "Survives both decisions",
            &card.descriptions[0],
            card.version
        )
    )
    .unwrap();
    exchange(&left, &right).await;
    let before = column(&left, 2).await;
    for (db, keep) in [(&left, true), (&right, false)] {
        column_run!(
            db,
            admin,
            resolve_deletion,
            req(
                4 + u8::from(keep),
                ResolveColumnDeletion {
                    space: sid(1),
                    column: sid(2),
                    expected: before.version,
                    keep,
                }
            )
        )
        .unwrap();
    }
    exchange(&left, &right).await;
    let again = column(&left, 2).await;
    assert_eq!(again, column(&right, 2).await);
    assert_eq!(again.state, SpaceState::Conflicted);
    assert_eq!(again.deletion_groups, removed.deletion_groups);
    rejected(
        column_run!(
            &left,
            admin,
            resolve_deletion,
            req(
                6,
                ResolveColumnDeletion {
                    space: sid(1),
                    column: sid(2),
                    expected: before.version,
                    keep: true,
                }
            )
        ),
        ErrorCode::StaleState,
    );
    column_run!(
        &right,
        admin,
        resolve_deletion,
        req(
            7,
            ResolveColumnDeletion {
                space: sid(1),
                column: sid(2),
                expected: again.version,
                keep: true,
            }
        )
    )
    .unwrap();
    exchange(&left, &right).await;
    let card = fresh(&left, &admin, 8, 9).await;
    assert_eq!(card.state, SpaceState::Active);
    assert_eq!(card.titles, ["Survives both decisions"]);
}

#[tokio::test]
async fn container_decisions_keep_independent_edits_new_members_and_old_trash() {
    use zedone_core::{
        columns::{self, ResolveColumnDeletion},
        spaces::{ResolveSpaceDeletion, RestoreSpace, TrashSpace},
    };
    for (whole_space, keep) in [(false, false), (false, true), (true, false), (true, true)] {
        let (dir, left, admin) = setup().await;
        let original = run!(&left, admin, create, creation(1, 9)).unwrap().result;
        let old = run!(&left, admin, create, creation(2, 8)).unwrap().result;
        let old = run!(
            &left,
            admin,
            trash,
            req(
                3,
                TrashCard {
                    space: sid(1),
                    card: sid(8),
                    expected: old.version
                }
            )
        )
        .unwrap()
        .result;
        let right = copy(&left, dir.path().join("container-peer.db"), &admin).await;
        let owner = admin.clone();
        let groups = left
            .transact(move |tx| {
                let result = if whole_space {
                    let before = tx.space_snapshot(&sid(1))?;
                    spaces::trash(
                        tx,
                        &owner.credential(),
                        &Now,
                        &req(
                            4,
                            TrashSpace {
                                space: sid(1),
                                expected: before.version,
                            },
                        ),
                    )?
                    .result
                    .deletion_groups
                } else {
                    let before = tx.column_snapshot(&sid(1), &sid(2))?;
                    columns::trash(tx, &owner.credential(), &Now, &trash(4, before.version))?
                        .result
                        .deletion_groups
                };
                Ok(result)
            })
            .await
            .unwrap();
        run!(
            &right,
            admin,
            edit,
            edit_req(
                5,
                9,
                "Independent edit",
                &original.descriptions[0],
                original.version
            )
        )
        .unwrap();
        let new_column = if whole_space { 12 } else { 2 };
        if whole_space {
            let owner = admin.clone();
            right
                .transact(move |tx| {
                    Ok(columns::create(
                        tx,
                        &owner.credential(),
                        &Now,
                        &req(
                            6,
                            CreateColumn {
                                space: sid(1),
                                column: sid(new_column),
                                name: "New column".into(),
                            },
                        ),
                    )?)
                })
                .await
                .unwrap();
        }
        let mut creation = creation(7, 7);
        creation.parameters.column = sid(new_column);
        run!(&right, admin, create, creation).unwrap();
        exchange(&left, &right).await;
        let owner = admin.clone();
        left.transact(move |tx| {
            if whole_space {
                let before = tx.space_snapshot(&sid(1))?;
                assert_eq!(before.state, SpaceState::Conflicted);
                assert_eq!(before.contents.as_ref().unwrap().cards.len(), 3);
                spaces::resolve_deletion(
                    tx,
                    &owner.credential(),
                    &Now,
                    &req(
                        8,
                        ResolveSpaceDeletion {
                            space: sid(1),
                            expected: before.version,
                            keep,
                        },
                    ),
                )?;
            } else {
                let before = tx.column_snapshot(&sid(1), &sid(2))?;
                assert_eq!(before.state, SpaceState::Conflicted);
                assert_eq!(before.contents.as_ref().unwrap().len(), 3);
                columns::resolve_deletion(
                    tx,
                    &owner.credential(),
                    &Now,
                    &req(
                        8,
                        ResolveColumnDeletion {
                            space: sid(1),
                            column: sid(2),
                            expected: before.version,
                            keep,
                        },
                    ),
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
        exchange(&left, &right).await;
        for db in [&left, &right] {
            for id in [7, 9] {
                let card = fresh(db, &admin, 10 + id, id).await;
                assert_eq!(
                    card.state,
                    if keep {
                        SpaceState::Active
                    } else {
                        SpaceState::Trashed
                    }
                );
                assert_eq!(
                    card.deletion_groups,
                    if keep { vec![] } else { groups.clone() }
                );
                if id == 9 {
                    assert_eq!(card.titles, ["Independent edit"]);
                }
            }
            assert_eq!(fresh(db, &admin, 20, 8).await, old);
        }
        if !keep {
            let owner = admin.clone();
            right
                .transact(move |tx| {
                    if whole_space {
                        let after = tx.space_snapshot(&sid(1))?;
                        assert_eq!(after.state, SpaceState::Trashed);
                        spaces::restore(
                            tx,
                            &owner.credential(),
                            &Now,
                            &req(
                                21,
                                RestoreSpace {
                                    space: sid(1),
                                    expected: after.version,
                                },
                            ),
                        )?;
                    } else {
                        let after = tx.column_snapshot(&sid(1), &sid(2))?;
                        assert_eq!(after.state, SpaceState::Trashed);
                        columns::restore(
                            tx,
                            &owner.credential(),
                            &Now,
                            &restore(21, after.version),
                        )?;
                    }
                    Ok(())
                })
                .await
                .unwrap();
            exchange(&left, &right).await;
            assert_eq!(fresh(&left, &admin, 22, 7).await.state, SpaceState::Active);
            assert_eq!(fresh(&left, &admin, 23, 8).await, old);
        }
    }
}

#[tokio::test]
async fn card_restored_to_another_column_stays_there_after_repeated_exchange_and_group_restore() {
    let (dir, left, admin) = setup().await;
    let kept = run!(&left, admin, create, creation(1, 9)).unwrap().result;
    run!(&left, admin, create, creation(2, 8)).unwrap();
    let path = dir.path().join("restore-peer.db");
    let right = copy(&left, path.clone(), &admin).await;
    let source = column(&left, 2).await;
    let trashed = column_run!(&left, admin, trash, trash(3, source.version))
        .unwrap()
        .result;
    exchange(&left, &right).await;

    let deleted = fresh(&right, &admin, 4, 9).await;
    assert_eq!(deleted.deletion_groups, trashed.deletion_groups);
    let destination = column(&right, 3).await;
    let restore_to_destination = |id, expected_column| {
        req(
            id,
            RestoreCard {
                space: sid(1),
                card: sid(9),
                expected: deleted.version,
                column: Some(sid(3)),
                expected_column: Some(expected_column),
            },
        )
    };
    rejected(
        run!(
            &right,
            admin,
            restore,
            restore_to_destination(5, source.version)
        ),
        ErrorCode::StaleState,
    );
    assert_eq!(fresh(&right, &admin, 6, 9).await, deleted);
    let restored = run!(
        &right,
        admin,
        restore,
        restore_to_destination(7, destination.version)
    )
    .unwrap()
    .result;
    assert_eq!(restored.card, kept.card);
    assert_eq!(restored.titles, kept.titles);
    assert_eq!(restored.descriptions, kept.descriptions);
    assert_eq!(restored.columns, [sid(3)]);
    assert!(restored.deletion_groups.is_empty());

    right.shutdown().await.unwrap();
    let right = Storage::open(path).await.unwrap();
    exchange(&right, &left).await;
    let source = column(&left, 2).await;
    assert_eq!(source.state, SpaceState::Trashed);
    assert_eq!(source.deletion_groups, trashed.deletion_groups);
    assert_eq!(fresh(&left, &admin, 8, 9).await, restored);
    column_run!(&left, admin, restore, restore(9, source.version)).unwrap();
    exchange(&left, &right).await;

    for replica in [&left, &right] {
        let extract_ids = |snapshot: ColumnSnapshot| {
            snapshot
                .contents
                .unwrap()
                .into_iter()
                .map(|card| card.card)
                .collect::<Vec<_>>()
        };
        assert_eq!(extract_ids(column(replica, 2).await), [sid(8)]);
        assert_eq!(extract_ids(column(replica, 3).await), [sid(9)]);
        assert_eq!(fresh(replica, &admin, 10, 9).await, restored);
        assert_eq!(
            fresh(replica, &admin, 11, 8).await.state,
            SpaceState::Active
        );
    }
}

#[tokio::test]
async fn column_group_restores_only_its_members_preserves_data_and_replays_after_restart() {
    let (dir, s, a) = setup().await;
    let first = run!(s, a, create, creation(1, 9)).unwrap().result;
    let old = run!(s, a, create, creation(2, 8)).unwrap().result;
    let other = run!(s, a, create, creation(3, 7)).unwrap().result;
    let old = run!(
        s,
        a,
        trash,
        req(
            4,
            TrashCard {
                space: sid(1),
                card: sid(8),
                expected: old.version,
            }
        )
    )
    .unwrap()
    .result;
    let key = a.clone();
    s.transact(move |ctx| {
        zedone_core::ordering::move_card(
            ctx,
            &key.credential(),
            &Now,
            &req(
                5,
                zedone_core::ordering::MoveCard {
                    space: sid(1),
                    card: sid(7),
                    column: sid(3),
                    before: None,
                    expected: other.version,
                },
            ),
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let other = column(&s, 3).await;
    let before = column(&s, 2).await;
    assert_eq!(before.contents.as_ref().unwrap().len(), 2);
    let history = versions(&s, 9).await;
    let trashed = column_run!(s, a, trash, trash(6, before.version))
        .unwrap()
        .result;
    let members = trashed.contents.as_ref().unwrap();
    let one = members.iter().find(|c| c.card == sid(9)).unwrap();
    assert_eq!(one.state, SpaceState::Trashed);
    assert_eq!(one.deletion_groups, trashed.deletion_groups);
    assert_ne!(one.deletion_groups, old.deletion_groups);
    assert_eq!(fresh(&s, &a, 7, 8).await, old);
    assert_eq!(column(&s, 3).await, other);
    assert_eq!(versions(&s, 9).await, history);
    let back = column_run!(s, a, restore, restore(8, trashed.version))
        .unwrap()
        .result;
    let current = fresh(&s, &a, 9, 9).await;
    assert_eq!(current.state, SpaceState::Active);
    assert_eq!(current.titles, first.titles);
    assert_eq!(current.descriptions, first.descriptions);
    assert_eq!(current.tags, first.tags);
    assert_eq!(current.completed, first.completed);
    assert_eq!(current.positions, first.positions);
    assert_eq!(back.positions, before.positions);
    assert_eq!(fresh(&s, &a, 10, 8).await, old);
    assert_eq!(column(&s, 3).await, other);
    s.shutdown().await.unwrap();
    let s = Storage::open(dir.path().join("cards.db")).await.unwrap();
    let replay = column_run!(s, a, trash, trash(6, before.version)).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.result, trashed);
    assert_eq!(column(&s, 2).await, back);
    assert_eq!(fresh(&s, &a, 11, 9).await, current);
    let again = column_run!(s, a, trash, trash(12, back.version))
        .unwrap()
        .result;
    assert_ne!(again.deletion_groups, trashed.deletion_groups);
    assert_eq!(fresh(&s, &a, 13, 8).await, old);
    let repeated_restore = column_run!(s, a, restore, restore(8, trashed.version)).unwrap();
    assert!(repeated_restore.replayed);
    assert_eq!(repeated_restore.result, back);
    assert_eq!(column(&s, 2).await, again);
}

#[tokio::test]
async fn group_failure_rolls_back_every_member_pending_history_and_receipt() {
    use zedone_core::card_history::{AutosaveCard, BeginCardEditing};
    let (_dir, s, a) = setup().await;
    let first = run!(s, a, create, creation(1, 9)).unwrap().result;
    run!(s, a, create, creation(2, 8)).unwrap();
    run!(
        s,
        a,
        begin_editing,
        req(
            3,
            BeginCardEditing {
                space: sid(1),
                card: sid(9),
                expected: first.version,
            }
        )
    )
    .unwrap();
    run!(
        s,
        a,
        autosave,
        req(
            4,
            AutosaveCard {
                space: sid(1),
                card: sid(9),
                session: "03".repeat(16),
                title: "pending".into(),
                description: "last pair".into(),
                expected: first.version,
            }
        )
    )
    .unwrap();
    let before = column(&s, 2).await;
    let history = versions(&s, 9).await;
    assert_eq!(history.len(), 1);
    for checkpoint in [Stage::AfterWork, Stage::BeforeCommit] {
        let key = a.clone();
        let expected = before.version;
        assert_eq!(
            s.transact_checked(
                move |ctx| {
                    Ok(zedone_core::columns::trash(
                        ctx,
                        &key.credential(),
                        &Now,
                        &trash(5, expected),
                    )?)
                },
                move |stage| if stage == checkpoint {
                    Err(StorageError::Unavailable)
                } else {
                    Ok(())
                }
            )
            .await
            .unwrap_err(),
            StorageError::Unavailable
        );
        assert_eq!(column(&s, 2).await, before);
        assert_eq!(versions(&s, 9).await, history);
    }
    s.transact(|ctx| {
        ctx.connection().execute_batch("CREATE TRIGGER fail_group_member BEFORE DELETE ON card_editing BEGIN SELECT RAISE(ABORT, 'injected'); END;")?;
        Ok(())
    }).await.unwrap();
    rejected(
        column_run!(s, a, trash, trash(5, before.version)),
        ErrorCode::Unavailable,
    );
    assert_eq!(column(&s, 2).await, before);
    assert_eq!(versions(&s, 9).await, history);
    s.transact(|ctx| {
        ctx.connection().execute_batch("DROP TRIGGER fail_group_member; CREATE TRIGGER fail_group_receipt BEFORE INSERT ON command_results BEGIN SELECT RAISE(ABORT, 'injected'); END;")?;
        Ok(())
    }).await.unwrap();
    rejected(
        column_run!(s, a, trash, trash(5, before.version)),
        ErrorCode::Unavailable,
    );
    assert_eq!(column(&s, 2).await, before);
    assert_eq!(versions(&s, 9).await, history);
    s.transact(|ctx| {
        ctx.connection()
            .execute_batch("DROP TRIGGER fail_group_receipt")?;
        Ok(())
    })
    .await
    .unwrap();
    let key = a.clone();
    assert_eq!(
        s.transact_checked(
            move |ctx| {
                Ok(zedone_core::columns::trash(
                    ctx,
                    &key.credential(),
                    &Now,
                    &trash(5, before.version),
                )?)
            },
            |stage| if stage == Stage::AfterCommit {
                Err(StorageError::Unavailable)
            } else {
                Ok(())
            }
        )
        .await
        .unwrap_err(),
        StorageError::OutcomeUnknown
    );
    let committed = column(&s, 2).await;
    let history = versions(&s, 9).await;
    assert_eq!(history.len(), 2);
    assert_eq!(
        (&history[1].title, &history[1].description),
        (&"pending".into(), &"last pair".into())
    );
    let replay = column_run!(s, a, trash, trash(5, before.version)).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.result, committed);
    for checkpoint in [Stage::AfterWork, Stage::BeforeCommit] {
        let key = a.clone();
        let expected = committed.version;
        assert_eq!(
            s.transact_checked(
                move |ctx| {
                    Ok(zedone_core::columns::restore(
                        ctx,
                        &key.credential(),
                        &Now,
                        &restore(6, expected),
                    )?)
                },
                move |stage| if stage == checkpoint {
                    Err(StorageError::Unavailable)
                } else {
                    Ok(())
                }
            )
            .await
            .unwrap_err(),
            StorageError::Unavailable
        );
        assert_eq!(column(&s, 2).await, committed);
        assert_eq!(versions(&s, 9).await, history);
    }
    let restored = column_run!(s, a, restore, restore(6, committed.version))
        .unwrap()
        .result;
    assert_eq!(restored.state, SpaceState::Active);
    let current = fresh(&s, &a, 7, 9).await;
    rejected(
        run!(
            s,
            a,
            autosave,
            req(
                8,
                AutosaveCard {
                    space: sid(1),
                    card: sid(9),
                    session: "03".repeat(16),
                    title: "old session".into(),
                    description: "".into(),
                    expected: current.version,
                }
            )
        ),
        ErrorCode::StaleState,
    );
    assert_eq!(versions(&s, 9).await, history);
}

#[tokio::test]
async fn group_freshness_covers_every_member_and_column_field_including_causal_return() {
    for field in [
        "title",
        "description",
        "completed",
        "position",
        "column",
        "tags",
        "lifecycle",
        "name",
        "column_position",
        "tag_name",
    ] {
        let (_dir, s, a) = setup().await;
        run!(s, a, create, creation(1, 9)).unwrap();
        s.transact(|ctx| {
            ctx.create_tag(&CreateTag {
                space: sid(1),
                tag: sid(5),
                name: "Tag".into(),
            })?;
            let card = object(ctx.read().document(&sid(1))?, &sid(9))?;
            let tags = map(ctx.read().document(&sid(1))?, &card, "tags")?;
            ctx.edit(&sid(1), |tx| {
                tx.put(&tags, sid(5), true)?;
                Ok(())
            })
        })
        .await
        .unwrap();
        let before = column(&s, 2).await;
        s.transact(move |ctx| {
            let graph = ctx.read().document(&sid(1))?;
            let card = object(graph, &sid(9))?;
            let col = crate::columns::object(graph, &sid(2))?;
            let tag = graph.get(ROOT, format!("tag:{}", sid(5)))?.unwrap().1;
            let tags = map(graph, &card, "tags")?;
            ctx.edit(&sid(1), |tx| {
                match field {
                    "completed" => {
                        tx.put(&card, field, true)?;
                    }
                    "position" => {
                        tx.put(&card, field, 7_u64)?;
                    }
                    "column" => {
                        tx.put(&card, field, sid(3))?;
                    }
                    "tags" => {
                        tx.put(&tags, sid(5), false)?;
                    }
                    "lifecycle" => {
                        tx.put(&card, field, format!("trash:{}:{}", sid(8), sid(9)))?;
                    }
                    "name" => {
                        tx.put(&col, "name", "renamed")?;
                    }
                    "column_position" => {
                        tx.put(&col, "position", 7_u64)?;
                    }
                    "tag_name" => {
                        tx.put(&tag, "name", "renamed")?;
                    }
                    _ => {
                        tx.put(&card, field, "changed")?;
                    }
                }
                Ok(())
            })
        })
        .await
        .unwrap();
        let after = column(&s, 2).await;
        assert_ne!(after.version, before.version, "{field}");
        rejected(
            column_run!(s, a, trash, trash(2, before.version)),
            ErrorCode::StaleState,
        );
        assert_eq!(column(&s, 2).await, after);
        if field == "tag_name" {
            s.transact(|ctx| Ok(ctx.rename_tag(&sid(1), &sid(5), "Tag")?))
                .await
                .unwrap();
            let back = column(&s, 2).await;
            assert_ne!(back.version, before.version);
            rejected(
                column_run!(s, a, trash, trash(2, before.version)),
                ErrorCode::StaleState,
            );
            let removed = column_run!(s, a, trash, trash(3, back.version))
                .unwrap()
                .result;
            s.transact(|ctx| Ok(ctx.rename_tag(&sid(1), &sid(5), "After deletion")?))
                .await
                .unwrap();
            rejected(
                column_run!(s, a, restore, restore(4, removed.version)),
                ErrorCode::StaleState,
            );
            let current = column(&s, 2).await;
            let restored = column_run!(s, a, restore, restore(5, current.version))
                .unwrap()
                .result;
            assert_eq!(restored.contents.as_ref().unwrap()[0].tags, [sid(5)]);
        }
    }
}

#[tokio::test]
async fn group_restore_refuses_member_conflict_without_restoring_other_members() {
    let (_dir, s, a) = setup().await;
    run!(s, a, create, creation(1, 9)).unwrap();
    run!(s, a, create, creation(2, 8)).unwrap();
    let before = column(&s, 2).await;
    let deleted = column_run!(s, a, trash, trash(3, before.version))
        .unwrap()
        .result;
    s.transact(|ctx| {
        let graph = ctx.read().document(&sid(1))?;
        let card = object(graph, &sid(9))?;
        let mut changes = Vec::new();
        for n in [21, 22] {
            let mut branch = crate::document::fork_graph_with_actor(graph, ActorId::from(vec![n]))?;
            let mut tx = branch.transaction();
            tx.put(&card, "title", format!("variant {n}"))?;
            tx.commit();
            changes.extend(branch.get_changes(&[]));
        }
        ctx.apply_changes(&sid(1), changes)
    })
    .await
    .unwrap();
    let conflicted = column(&s, 2).await;
    rejected(
        column_run!(s, a, restore, restore(4, deleted.version)),
        ErrorCode::StaleState,
    );
    rejected(
        column_run!(s, a, restore, restore(5, conflicted.version)),
        ErrorCode::Conflict,
    );
    assert_eq!(column(&s, 2).await, conflicted);
    assert_eq!(fresh(&s, &a, 6, 8).await.state, SpaceState::Trashed);
    assert_eq!(
        fresh(&s, &a, 7, 9).await.titles,
        ["variant 21", "variant 22"]
    );
}

#[tokio::test]
async fn concurrent_edit_and_group_deletion_serialize_without_losing_text() {
    let (dir, s, a) = setup().await;
    let first = run!(s, a, create, creation(1, 9)).unwrap().result;
    let before = column(&s, 2).await;
    let other = Storage::open(dir.path().join("cards.db")).await.unwrap();
    let (k1, k2) = (a.clone(), a.clone());
    let (deleted, edited) = tokio::join!(
        s.transact(move |ctx| Ok(zedone_core::columns::trash(
            ctx,
            &k1.credential(),
            &Now,
            &trash(2, before.version)
        )?)),
        other.transact(move |ctx| Ok(core::edit(
            ctx,
            &k2.credential(),
            &Now,
            &edit_req(3, 9, "concurrent", "saved", first.version)
        )?))
    );
    assert_ne!(deleted.is_ok(), edited.is_ok());
    if let Ok(deleted) = deleted {
        let edited = if matches!(edited, Err(StorageError::Unavailable)) {
            run!(
                other,
                a,
                edit,
                edit_req(3, 9, "concurrent", "saved", first.version)
            )
        } else {
            edited
        };
        rejected(edited, ErrorCode::StaleState);
        column_run!(s, a, restore, restore(4, deleted.result.version)).unwrap();
        assert_eq!(fresh(&s, &a, 5, 9).await.titles, ["Ёж 空間 😀"]);
    } else {
        let deleted = if matches!(deleted, Err(StorageError::Unavailable)) {
            column_run!(s, a, trash, trash(2, before.version))
        } else {
            deleted
        };
        rejected(deleted, ErrorCode::StaleState);
        assert_eq!(fresh(&s, &a, 5, 9).await.titles, ["concurrent"]);
    }
}

#[tokio::test]
async fn busy_group_commands_retry_original_bytes_without_overwriting_either_winner() {
    fn execute(
        ctx: &mut crate::WriteContext<'_>,
        owner: &PendingAccess,
        deletion: bool,
        original: &[u8],
    ) -> StorageResult<()> {
        if deletion {
            let request = zedone_core::wire::decode_request::<TrashColumn>(original)?;
            zedone_core::columns::trash(ctx, &owner.credential(), &Now, &request)?;
        } else {
            let request = zedone_core::wire::decode_request::<EditCard>(original)?;
            core::edit(ctx, &owner.credential(), &Now, &request)?;
        }
        Ok(())
    }
    for deletion_first in [false, true] {
        let (dir, s, a) = setup().await;
        let first = run!(s, a, create, creation(1, 9)).unwrap().result;
        let before = column(&s, 2).await;
        let originals = [
            serde_json::to_vec(&edit_req(3, 9, "concurrent", "saved", first.version)).unwrap(),
            serde_json::to_vec(&trash(2, before.version)).unwrap(),
        ];
        let other = Storage::open(dir.path().join("cards.db")).await.unwrap();
        other
            .run(|connection| {
                connection.busy_timeout(Duration::ZERO)?;
                Ok(())
            })
            .await
            .unwrap();
        let (started, mut ready) = tokio::sync::mpsc::unbounded_channel();
        let (release, resume) = std::sync::mpsc::channel();
        let winner = s.clone();
        let owner = a.clone();
        let original = originals[usize::from(deletion_first)].clone();
        let winner = tokio::spawn(async move {
            winner
                .transact_checked(
                    move |ctx| execute(ctx, &owner, deletion_first, &original),
                    move |stage| {
                        if stage == Stage::AfterWork {
                            started.send(()).unwrap();
                            resume.recv().unwrap();
                        }
                        Ok(())
                    },
                )
                .await
        });
        ready.recv().await.unwrap();
        let owner = a.clone();
        let original = originals[usize::from(!deletion_first)].clone();
        let refused = other
            .transact(move |ctx| execute(ctx, &owner, !deletion_first, &original))
            .await;
        release.send(()).unwrap();
        winner.await.unwrap().unwrap();
        assert_eq!(refused, Err(StorageError::Unavailable));
        let card_before = fresh(&s, &a, 4, 9).await;
        let column_before = column(&s, 2).await;
        let owner = a.clone();
        let original = originals[usize::from(!deletion_first)].clone();
        rejected(
            other
                .transact(move |ctx| execute(ctx, &owner, !deletion_first, &original))
                .await,
            ErrorCode::StaleState,
        );
        assert_eq!(fresh(&s, &a, 5, 9).await, card_before);
        assert_eq!(column(&s, 2).await, column_before);
        if deletion_first {
            column_run!(s, a, restore, restore(6, column_before.version)).unwrap();
        }
        let current = fresh(&s, &a, 7, 9).await;
        assert_eq!(current.state, SpaceState::Active);
        assert_eq!(
            current.titles,
            [if deletion_first {
                "Ёж 空間 😀"
            } else {
                "concurrent"
            }]
        );
        other.shutdown().await.unwrap();
        s.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn group_token_excludes_history_progress_reads_and_unrelated_column_data() {
    let (_dir, s, a) = setup().await;
    run!(s, a, create, creation(1, 9)).unwrap();
    let mut elsewhere = creation(2, 8);
    elsewhere.parameters.column = sid(3);
    let other = run!(s, a, create, elsewhere).unwrap().result;
    let before = column(&s, 2).await;
    run!(s, a, edit, edit_req(3, 8, "elsewhere", "", other.version)).unwrap();
    fresh(&s, &a, 4, 9).await;
    s.transact(|ctx| {
        let graph = ctx.read().document(&sid(1))?;
        let card = object(graph, &sid(9))?;
        let history = map(graph, &card, "history")?;
        ctx.edit(&sid(1), |tx| {
            append_version(
                tx,
                &history,
                &format!("{}:{}", sid(6), sid(7)),
                1,
                "historical",
                "pair",
            )
        })?;
        ctx.set_peer_state(&sid(1), b"peer", &automerge::sync::State::new())
    })
    .await
    .unwrap();
    assert_eq!(column(&s, 2).await, before);
    let history = versions(&s, 9).await;
    let removed = column_run!(s, a, trash, trash(5, before.version))
        .unwrap()
        .result;
    assert_eq!(removed.state, SpaceState::Trashed);
    assert_eq!(versions(&s, 9).await, history);
}

#[tokio::test]
async fn tag_deletion_against_assignment_blocks_both_group_directions_atomically() {
    for restoring in [false, true] {
        let (_dir, s, a) = setup().await;
        run!(s, a, create, creation(1, 9)).unwrap();
        run!(s, a, create, creation(2, 8)).unwrap();
        s.transact(|ctx| {
            ctx.create_tag(&CreateTag {
                space: sid(1),
                tag: sid(5),
                name: "Tag".into(),
            })?;
            let graph = ctx.read().document(&sid(1))?;
            let card = object(graph, &sid(9))?;
            let tags = map(graph, &card, "tags")?;
            ctx.edit(&sid(1), |tx| {
                tx.put(&tags, sid(5), true)?;
                Ok(())
            })
        })
        .await
        .unwrap();
        if restoring {
            let before = column(&s, 2).await;
            column_run!(s, a, trash, trash(3, before.version)).unwrap();
        }
        s.transact(|ctx| {
            let graph = ctx.read().document(&sid(1))?;
            let tag = graph.get(ROOT, format!("tag:{}", sid(5)))?.unwrap().1;
            let card = object(graph, &sid(9))?;
            let assignments = map(graph, &card, "tags")?;
            let mut deletion =
                crate::document::fork_graph_with_actor(graph, ActorId::from(vec![21]))?;
            let mut tx = deletion.transaction();
            tx.put(&tag, "deleted", true)?;
            tx.commit();
            let mut assignment =
                crate::document::fork_graph_with_actor(graph, ActorId::from(vec![22]))?;
            for value in [false, true] {
                let mut tx = assignment.transaction();
                tx.put(&assignments, sid(5), value)?;
                tx.commit();
            }
            let mut changes = deletion.get_changes(&[]);
            changes.extend(assignment.get_changes(&[]));
            ctx.apply_changes(&sid(1), changes)
        })
        .await
        .unwrap();
        let conflicted = column(&s, 2).await;
        assert!(
            conflicted
                .contents
                .as_ref()
                .unwrap()
                .iter()
                .any(|c| c.state == SpaceState::Conflicted)
        );
        if restoring {
            rejected(
                column_run!(s, a, restore, restore(4, conflicted.version)),
                ErrorCode::Conflict,
            );
        } else {
            rejected(
                column_run!(s, a, trash, trash(4, conflicted.version)),
                ErrorCode::Conflict,
            );
        }
        assert_eq!(column(&s, 2).await, conflicted);
    }
}
