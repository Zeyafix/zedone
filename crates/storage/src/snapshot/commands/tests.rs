use super::*;
use crate::{Stage, Storage, StorageError, access::PendingAccess};
use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;
use zedone_core::{
    access::{Clock, GrantScope, SpacePermission},
    command::Command,
    snapshots::{
        self, AbortArchiveUpload, ExportSpace, ImportSpace, StagedArchive, WriteArchiveUpload,
    },
    spaces::CreateSpace,
    wire::CommandRequest,
};

const SOURCE: &str = "00000000000000000000000000000001";
struct At(u64);
impl Clock for At {
    fn now(&self) -> CommandResult<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(self.0))
    }
}
fn req<C: Command>(id: u8, parameters: C) -> CommandRequest<C> {
    CommandRequest {
        id: [id; 16],
        operation: C::NAME.into(),
        parameters,
    }
}

async fn fixture() -> (TempDir, Storage, Arc<PendingAccess>, String) {
    let dir = TempDir::new().unwrap();
    let storage = Storage::open(dir.path().join("transfer.db")).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let a = admin.clone();
    let archive = storage
        .transact(move |ctx| {
            ctx.bootstrap_access(&a)?;
            zedone_core::spaces::create(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    1,
                    CreateSpace {
                        space: SOURCE.into(),
                        name: "Original".into(),
                    },
                ),
            )?;
            Ok(snapshots::export(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    2,
                    ExportSpace {
                        space: SOURCE.into(),
                    },
                ),
            )?
            .result
            .archive)
        })
        .await
        .unwrap();
    (dir, storage, admin, archive)
}

async fn counts(storage: &Storage) -> Vec<i64> {
    storage
        .read(|ctx| {
            [
                "documents",
                "changes",
                "access_spaces",
                "command_results",
                "peers",
                "card_editing",
            ]
            .iter()
            .map(|table| {
                ctx.connection()
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                    .map_err(StorageError::from)
            })
            .collect()
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn multi_batch_import_validates_the_tail_before_committing_any_changes() {
    use crate::snapshot::{SnapshotMetadata, SpaceSnapshot};
    use automerge::{Automerge, ROOT, transaction::Transactable};

    let (_dir, storage, _, _) = fixture().await;
    let mut doc = Automerge::new();
    let mut tx = doc.transaction();
    tx.put(ROOT, "format", "zedone.space.v1").unwrap();
    tx.put(ROOT, "lifecycle", "active").unwrap();
    tx.put(ROOT, "name", "First").unwrap();
    tx.commit();
    for index in 1..=128 {
        let mut tx = doc.transaction();
        tx.put(ROOT, "name", index.to_string()).unwrap();
        tx.commit();
    }
    let archive = |doc: &Automerge| {
        let mut changes = doc.get_changes(&[]);
        changes.sort_by_key(|change| change.hash());
        SpaceSnapshot {
            metadata: SnapshotMetadata {
                space: SOURCE.into(),
                created_at_unix_ms: 42,
            },
            changes,
        }
        .encode(LIMITS)
        .unwrap()
    };
    let valid = archive(&doc);
    let mut tx = doc.transaction();
    tx.delete(ROOT, "format").unwrap();
    tx.commit();
    let invalid = archive(&doc);
    let before = counts(&storage).await;
    let error = storage
        .transact(move |ctx| ctx.import_snapshot(&invalid, LIMITS))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );
    assert_eq!(counts(&storage).await, before);
    let imported = storage
        .transact(move |ctx| ctx.import_snapshot(&valid, LIMITS))
        .await
        .unwrap();
    assert_eq!(imported.names, ["128"]);
    let saved = storage.snapshot(imported.space, 43, LIMITS).await.unwrap();
    assert_eq!(saved.changes().len(), 129);
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn public_import_receipt_and_access_share_every_commit_boundary_and_unknown_replays() {
    for stage in [Stage::AfterWork, Stage::BeforeCommit, Stage::AfterCommit] {
        let (dir, storage, admin, archive) = fixture().await;
        let initial = counts(&storage).await;
        let (a, bytes) = (admin.clone(), archive.clone());
        let result = storage
            .transact_checked(
                move |ctx| {
                    Ok(snapshots::import(
                        ctx,
                        &a.credential(),
                        &At(10),
                        &req(
                            3,
                            ImportSpace {
                                archive: Some(bytes),
                                upload: None,
                            },
                        ),
                    )?)
                },
                move |at| {
                    if at == stage {
                        Err(StorageError::Unavailable)
                    } else {
                        Ok(())
                    }
                },
            )
            .await;
        assert_eq!(
            result.unwrap_err(),
            if stage == Stage::AfterCommit {
                StorageError::OutcomeUnknown
            } else {
                StorageError::Unavailable
            }
        );
        storage.shutdown().await.unwrap();
        let storage = Storage::open(dir.path().join("transfer.db")).await.unwrap();
        let after = counts(&storage).await;
        if stage == Stage::AfterCommit {
            assert_eq!(after[0], initial[0] + 1);
            assert_eq!(after[2], initial[2] + 1);
            assert_eq!(after[3], initial[3] + 1);
        } else {
            assert_eq!(after, initial);
        }
        let a = admin.clone();
        let imported = storage
            .transact(move |ctx| {
                Ok(snapshots::import(
                    ctx,
                    &a.credential(),
                    &At(10),
                    &req(
                        3,
                        ImportSpace {
                            archive: Some(archive),
                            upload: None,
                        },
                    ),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(imported.replayed, stage == Stage::AfterCommit);
        let end = counts(&storage).await;
        assert_eq!(end[0], initial[0] + 1);
        assert_eq!(end[2], initial[2] + 1);
        assert_eq!(end[3], initial[3] + 1);
        assert_eq!(&end[4..], &initial[4..]);
        storage.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn failed_grant_or_receipt_rolls_back_the_whole_public_import() {
    for table in ["access_spaces", "command_results"] {
        let (_dir, storage, admin, archive) = fixture().await;
        let initial = counts(&storage).await;
        storage.run(move |connection| {
            connection.execute_batch(&format!("CREATE TRIGGER fail_transfer BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'transfer failure'); END;"))?;
            Ok(())
        }).await.unwrap();
        let a = admin.clone();
        let failed = storage
            .transact(move |ctx| {
                assert!(
                    snapshots::import(
                        ctx,
                        &a.credential(),
                        &At(10),
                        &req(
                            3,
                            ImportSpace {
                                archive: Some(archive),
                                upload: None,
                            },
                        ),
                    )
                    .is_err()
                );
                Ok(())
            })
            .await;
        assert_eq!(failed.unwrap_err(), StorageError::Unavailable);
        assert_eq!(counts(&storage).await, initial);
        storage.shutdown().await.unwrap();
    }
}

struct Expiring(Cell<u64>);
impl Clock for Expiring {
    fn now(&self) -> CommandResult<SystemTime> {
        let value = self.0.get();
        self.0.set(value + 50);
        At(value).now()
    }
}

#[tokio::test]
async fn expiry_during_capture_or_publication_rolls_back_results_and_access() {
    for exporting in [true, false] {
        let (_dir, storage, admin, archive) = fixture().await;
        let member = Arc::new(PendingAccess::generate().unwrap());
        let (a, m) = (admin.clone(), member.clone());
        storage
            .transact(move |ctx| {
                ctx.issue_access(
                    &a.credential(),
                    &At(10),
                    &m,
                    &GrantScope::Spaces(BTreeMap::from([(SOURCE.into(), SpacePermission::Read)])),
                    Some(UNIX_EPOCH + Duration::from_millis(150)),
                )
            })
            .await
            .unwrap();
        let initial = counts(&storage).await;
        let result = storage
            .transact(move |ctx| {
                let clock = Expiring(Cell::new(100));
                if exporting {
                    snapshots::export(
                        ctx,
                        &member.credential(),
                        &clock,
                        &req(
                            3,
                            ExportSpace {
                                space: SOURCE.into(),
                            },
                        ),
                    )?;
                } else {
                    snapshots::import(
                        ctx,
                        &member.credential(),
                        &clock,
                        &req(
                            3,
                            ImportSpace {
                                archive: Some(archive),
                                upload: None,
                            },
                        ),
                    )?;
                }
                Ok(())
            })
            .await;
        assert_eq!(
            result.unwrap_err(),
            StorageError::Rejected(CommandError {
                code: ErrorCode::AccessDenied
            })
        );
        assert_eq!(counts(&storage).await, initial);
        storage.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn export_change_budget_refuses_before_reading_payloads_without_a_partial_receipt_or_source_changes()
 {
    let (_dir, storage, admin, _archive) = fixture().await;
    storage
        .transact(|ctx| {
            let mut insert = ctx
                .connection()
                .prepare("INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, x'01')")?;
            for i in 0..MAX_ARCHIVE_CHANGES {
                let mut hash = [0u8; 32];
                hash[..8].copy_from_slice(&(i as u64).to_le_bytes());
                insert.execute((SOURCE, hash.as_slice()))?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let initial = counts(&storage).await;
    let result = storage
        .transact(move |ctx| {
            Ok(snapshots::export(
                ctx,
                &admin.credential(),
                &At(10),
                &req(
                    3,
                    ExportSpace {
                        space: SOURCE.into(),
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        result.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::Unavailable
        })
    );
    assert_eq!(counts(&storage).await, initial);
    storage.shutdown().await.unwrap();
}

const UPLOAD_A: &str = "10000000000000000000000000000001";
const UPLOAD_B: &str = "10000000000000000000000000000002";
const UPLOAD_C: &str = "10000000000000000000000000000003";

async fn stage_hex(
    storage: &Storage,
    actor: &Arc<PendingAccess>,
    upload: &str,
    hex: &str,
    chunk_hex_len: usize,
    empty_final: bool,
) -> StagedArchive {
    let mut offset = 0usize;
    let mut seq = 10u8;
    let mut last_status = None;
    while offset < hex.len() {
        let end = (offset + chunk_hex_len).min(hex.len());
        let is_last = end == hex.len() && !empty_final;
        let part = hex[offset..end].to_owned();
        let a = actor.clone();
        let id = upload.to_owned();
        let byte_offset = (offset / 2) as u64;
        let status = storage
            .transact(move |ctx| {
                Ok(snapshots::write_upload(
                    ctx,
                    &a.credential(),
                    &At(10),
                    &req(
                        seq,
                        WriteArchiveUpload {
                            upload: id,
                            offset: byte_offset,
                            chunk: part,
                            finish: is_last,
                        },
                    ),
                )?
                .result)
            })
            .await
            .unwrap();
        last_status = Some(status);
        offset = end;
        seq = seq.wrapping_add(1).max(1);
    }
    if empty_final {
        let a = actor.clone();
        let id = upload.to_owned();
        let byte_offset = (hex.len() / 2) as u64;
        let status = storage
            .transact(move |ctx| {
                Ok(snapshots::write_upload(
                    ctx,
                    &a.credential(),
                    &At(10),
                    &req(
                        seq,
                        WriteArchiveUpload {
                            upload: id,
                            offset: byte_offset,
                            chunk: String::new(),
                            finish: true,
                        },
                    ),
                )?
                .result)
            })
            .await
            .unwrap();
        last_status = Some(status);
    }
    let done = last_status.unwrap();
    assert!(done.finalized);
    StagedArchive {
        upload: done.upload,
        bytes: done.bytes,
        sha256: done.sha256.unwrap(),
    }
}

#[tokio::test]
async fn staged_upload_supports_chunking_empty_final_abort_isolation_and_validation() {
    let (dir, storage, admin, archive) = fixture().await;
    let other = Arc::new(PendingAccess::generate().unwrap());
    let (a, o) = (admin.clone(), other.clone());
    storage
        .transact(move |ctx| {
            ctx.issue_access(
                &a.credential(),
                &At(10),
                &o,
                &GrantScope::Spaces(BTreeMap::from([(SOURCE.into(), SpacePermission::Read)])),
                None,
            )
        })
        .await
        .unwrap();

    let a = admin.clone();
    let empty_initial = storage
        .transact(move |ctx| {
            Ok(snapshots::write_upload(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    4,
                    WriteArchiveUpload {
                        upload: UPLOAD_A.into(),
                        offset: 0,
                        chunk: String::new(),
                        finish: true,
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        empty_initial.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );

    let staged = stage_hex(&storage, &admin, UPLOAD_A, &archive, 64, true).await;
    let uploads_dir = dir.path().join("transfer.db.uploads");
    assert!(uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());

    let o = other.clone();
    let s = staged.clone();
    let cross_import = storage
        .transact(move |ctx| {
            Ok(snapshots::import(
                ctx,
                &o.credential(),
                &At(10),
                &req(
                    5,
                    ImportSpace {
                        archive: None,
                        upload: Some(s),
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        cross_import.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::AccessDenied
        })
    );

    let o = other.clone();
    let cross_abort = storage
        .transact(move |ctx| {
            Ok(snapshots::abort_upload(
                ctx,
                &o.credential(),
                &At(10),
                &req(
                    6,
                    AbortArchiveUpload {
                        upload: UPLOAD_A.into(),
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        cross_abort.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::AccessDenied
        })
    );

    let a = admin.clone();
    let bad_hash = StagedArchive {
        sha256: "0".repeat(64),
        ..staged.clone()
    };
    let hash_err = storage
        .transact(move |ctx| {
            Ok(snapshots::import(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    7,
                    ImportSpace {
                        archive: None,
                        upload: Some(bad_hash),
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        hash_err.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );

    let a = admin.clone();
    let aborted = storage
        .transact(move |ctx| {
            Ok(snapshots::abort_upload(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    8,
                    AbortArchiveUpload {
                        upload: UPLOAD_A.into(),
                    },
                ),
            )?)
        })
        .await
        .unwrap();
    assert!(aborted.result.deleted);
    assert!(!uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());

    let a = admin.clone();
    let aborted_again = storage
        .transact(move |ctx| {
            Ok(snapshots::abort_upload(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    9,
                    AbortArchiveUpload {
                        upload: UPLOAD_A.into(),
                    },
                ),
            )?)
        })
        .await
        .unwrap();
    assert!(!aborted_again.result.deleted);

    let a = admin.clone();
    let after_abort = storage
        .transact(move |ctx| {
            Ok(snapshots::import(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    10,
                    ImportSpace {
                        archive: None,
                        upload: Some(staged),
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        after_abort.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );

    let staged_b = stage_hex(&storage, &admin, UPLOAD_B, &archive, 128, false).await;
    let a = admin.clone();
    let imported = storage
        .transact(move |ctx| {
            Ok(snapshots::import(
                ctx,
                &a.credential(),
                &At(10),
                &req(
                    11,
                    ImportSpace {
                        archive: None,
                        upload: Some(staged_b),
                    },
                ),
            )?)
        })
        .await
        .unwrap();
    assert!(!imported.replayed);
    assert_ne!(imported.result.space, SOURCE);
    assert!(!uploads_dir.join(format!("{UPLOAD_B}.bin")).exists());
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn staged_import_replays_across_every_commit_boundary_and_startup_cleans_unfinalized_and_orphans()
 {
    for stage in [Stage::AfterWork, Stage::BeforeCommit, Stage::AfterCommit] {
        let (dir, storage, admin, archive) = fixture().await;
        let uploads_dir = dir.path().join("transfer.db.uploads");
        let staged = stage_hex(&storage, &admin, UPLOAD_A, &archive, 96, false).await;
        let a = admin.clone();
        let partial_hex = archive[..16].to_owned();
        storage
            .transact(move |ctx| {
                Ok(snapshots::write_upload(
                    ctx,
                    &a.credential(),
                    &At(10),
                    &req(
                        50,
                        WriteArchiveUpload {
                            upload: UPLOAD_C.into(),
                            offset: 0,
                            chunk: partial_hex,
                            finish: false,
                        },
                    ),
                )?)
            })
            .await
            .unwrap();
        std::fs::write(uploads_dir.join("orphan.bin"), b"junk").unwrap();
        let initial = counts(&storage).await;
        let (a, s) = (admin.clone(), staged.clone());
        let result = storage
            .transact_checked(
                move |ctx| {
                    Ok(snapshots::import(
                        ctx,
                        &a.credential(),
                        &At(10),
                        &req(
                            3,
                            ImportSpace {
                                archive: None,
                                upload: Some(s),
                            },
                        ),
                    )?)
                },
                move |at| {
                    if at == stage {
                        Err(StorageError::Unavailable)
                    } else {
                        Ok(())
                    }
                },
            )
            .await;
        assert_eq!(
            result.unwrap_err(),
            if stage == Stage::AfterCommit {
                StorageError::OutcomeUnknown
            } else {
                StorageError::Unavailable
            }
        );
        storage.shutdown().await.unwrap();
        let storage = Storage::open(dir.path().join("transfer.db")).await.unwrap();
        assert!(uploads_dir.join(format!("{UPLOAD_C}.bin")).exists());
        assert!(!uploads_dir.join("orphan.bin").exists());
        storage.cleanup_incomplete_uploads().await.unwrap();
        assert!(!uploads_dir.join(format!("{UPLOAD_C}.bin")).exists());
        if stage == Stage::AfterCommit {
            assert!(!uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());
        } else {
            assert!(uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());
        }
        let a = admin.clone();
        let imported = storage
            .transact(move |ctx| {
                Ok(snapshots::import(
                    ctx,
                    &a.credential(),
                    &At(10),
                    &req(
                        3,
                        ImportSpace {
                            archive: None,
                            upload: Some(staged),
                        },
                    ),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(imported.replayed, stage == Stage::AfterCommit);
        assert!(!uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());
        let end = counts(&storage).await;
        assert_eq!(end[0], initial[0] + 1);
        assert_eq!(end[2], initial[2] + 1);
        assert_eq!(end[3], initial[3] - 1);
        storage.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn streaming_import_preserves_long_descriptions_and_rejects_conflicting_long_history_descriptions()
 {
    let (_dir, storage, admin, _) = fixture().await;
    let long_a = "A".repeat(400);
    let long_b = format!("{}B", "A".repeat(399));
    let long_c = format!("{}C", "A".repeat(399));
    let card_id = "00000000000000000000000000000010";
    let col_id = "00000000000000000000000000000020";
    let (a, d_a, d_b, d_c) = (
        admin.clone(),
        long_a.clone(),
        long_b.clone(),
        long_c.clone(),
    );
    let (valid_archive, conflict_archive) = storage
        .transact(move |ctx| {
            use automerge::{ActorId, ReadDoc, transaction::Transactable};
            zedone_core::columns::create(
                ctx,
                &a.credential(),
                &At(11),
                &req(
                    15,
                    zedone_core::columns::CreateColumn {
                        space: SOURCE.into(),
                        column: col_id.into(),
                        name: "Todo".into(),
                    },
                ),
            )?;
            let created = zedone_core::cards::create(
                ctx,
                &a.credential(),
                &At(12),
                &req(
                    16,
                    zedone_core::cards::CreateCard {
                        space: SOURCE.into(),
                        column: col_id.into(),
                        card: card_id.into(),
                        title: "Long".into(),
                        description: d_a.clone(),
                    },
                ),
            )?
            .result;
            zedone_core::cards::edit(
                ctx,
                &a.credential(),
                &At(13),
                &req(
                    17,
                    zedone_core::cards::EditCard {
                        space: SOURCE.into(),
                        card: card_id.into(),
                        title: "Long".into(),
                        description: d_a.clone(),
                        expected: created.version,
                    },
                ),
            )?;
            let valid = snapshots::export(
                ctx,
                &a.credential(),
                &At(20),
                &req(
                    20,
                    ExportSpace {
                        space: SOURCE.into(),
                    },
                ),
            )?
            .result
            .archive;
            let doc = ctx.read().document(SOURCE)?;
            let card_obj = crate::cards::object(doc, card_id)?;
            let history_obj = doc.get(&card_obj, "history")?.unwrap().1;
            let version_key = doc.keys(&history_obj).next().unwrap();
            let mut fork_a = crate::document::fork_graph_with_actor(doc, ActorId::from(vec![31]))?;
            let mut fork_b = crate::document::fork_graph_with_actor(doc, ActorId::from(vec![32]))?;
            for (fork, text) in [(&mut fork_a, d_c.as_str()), (&mut fork_b, d_b.as_str())] {
                let card_obj = crate::cards::object(fork, card_id)?;
                let history_obj = fork.get(&card_obj, "history")?.unwrap().1;
                let version_obj = fork.get(&history_obj, &version_key)?.unwrap().1;
                let mut tx = fork.transaction();
                tx.put(&version_obj, "description", text)?;
                tx.commit();
            }
            let mut changes = fork_a.get_changes(&[]);
            changes.extend(fork_b.get_changes(&[]));
            ctx.apply_changes(SOURCE, changes)?;
            ctx.flush_document(SOURCE)?;
            let raw = crate::snapshot::capture(
                ctx.connection(),
                crate::snapshot::SnapshotMetadata {
                    space: SOURCE.into(),
                    created_at_unix_ms: 30,
                },
                LIMITS,
            )?
            .encode(LIMITS)
            .unwrap();
            let conflict: String = raw.iter().map(|b| format!("{b:02x}")).collect();
            Ok((valid, conflict))
        })
        .await
        .unwrap();

    let staged_ok = stage_hex(&storage, &admin, UPLOAD_A, &valid_archive, 256, false).await;
    let a = admin.clone();
    let imported = storage
        .transact(move |ctx| {
            Ok(snapshots::import(
                ctx,
                &a.credential(),
                &At(40),
                &req(
                    22,
                    ImportSpace {
                        archive: None,
                        upload: Some(staged_ok),
                    },
                ),
            )?)
        })
        .await
        .unwrap()
        .result
        .space;

    let read_back = storage
        .read(move |ctx| {
            let doc = ctx.document(&imported)?;
            let snapshot = crate::spaces::snapshot(doc, &imported, true)?;
            let card = snapshot.contents.unwrap().cards.into_iter().next().unwrap();
            Ok(card.descriptions)
        })
        .await
        .unwrap();
    assert_eq!(read_back, vec![long_a]);

    let staged_bad = stage_hex(&storage, &admin, UPLOAD_B, &conflict_archive, 256, false).await;
    let a = admin.clone();
    let rejected = storage
        .transact(move |ctx| {
            Ok(snapshots::import(
                ctx,
                &a.credential(),
                &At(50),
                &req(
                    23,
                    ImportSpace {
                        archive: None,
                        upload: Some(staged_bad),
                    },
                ),
            )?)
        })
        .await;
    assert_eq!(
        rejected.unwrap_err(),
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn parallel_bulk_import_restores_trigger_and_checkpoint_and_rolls_back_on_tail_error() {
    use crate::snapshot::{SnapshotMetadata, SpaceSnapshot};
    use automerge::{Automerge, ROOT, transaction::Transactable};

    let (dir, storage, admin, _) = fixture().await;
    let db_path = dir.path().join("transfer.db");
    let mut doc = Automerge::new();
    let mut tx = doc.transaction();
    tx.put(ROOT, "format", "zedone.space.v1").unwrap();
    tx.put(ROOT, "lifecycle", "active").unwrap();
    tx.put(ROOT, "name", "Initial").unwrap();
    tx.commit();
    for index in 1..=1100 {
        let mut tx = doc.transaction();
        tx.put(ROOT, "name", index.to_string()).unwrap();
        tx.commit();
    }
    let encode_doc = |doc: &Automerge| {
        let mut changes = doc.get_changes(&[]);
        changes.sort_by_key(|change| change.hash());
        SpaceSnapshot {
            metadata: SnapshotMetadata {
                space: SOURCE.into(),
                created_at_unix_ms: 42,
            },
            changes,
        }
        .encode(LIMITS)
        .unwrap()
    };
    let valid = encode_doc(&doc);
    let mut tx = doc.transaction();
    tx.delete(ROOT, "format").unwrap();
    tx.commit();
    let invalid = encode_doc(&doc);

    let initial_ckpt: i64 = storage
        .read(|ctx| {
            ctx.connection()
                .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
                .map_err(StorageError::from)
        })
        .await
        .unwrap();
    let before = counts(&storage).await;
    let err = storage
        .timed_transact(move |ctx, _| ctx.import_snapshot(&invalid, LIMITS))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );
    assert_eq!(counts(&storage).await, before);

    let (after_err_ckpt, has_trigger): (i64, i64) = storage
        .read(|ctx| {
            let ckpt = ctx
                .connection()
                .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))?;
            let trig = ctx.connection().query_row(
                "SELECT count(*) FROM sqlite_temp_master WHERE type = 'trigger' AND name = '_zedone_dg_ci'",
                [],
                |r| r.get(0),
            )?;
            Ok((ckpt, trig))
        })
        .await
        .unwrap();
    assert_eq!(after_err_ckpt, initial_ckpt);
    assert_eq!(has_trigger, 1);

    let imported = storage
        .timed_transact(move |ctx, _| ctx.import_snapshot(&valid, LIMITS))
        .await
        .unwrap();
    assert_eq!(imported.names, ["1100"]);

    let (after_ok_ckpt, has_trigger_ok): (i64, i64) = storage
        .read(|ctx| {
            let ckpt = ctx
                .connection()
                .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))?;
            let trig = ctx.connection().query_row(
                "SELECT count(*) FROM sqlite_temp_master WHERE type = 'trigger' AND name = '_zedone_dg_ci'",
                [],
                |r| r.get(0),
            )?;
            Ok((ckpt, trig))
        })
        .await
        .unwrap();
    assert_eq!(after_ok_ckpt, initial_ckpt);
    assert_eq!(has_trigger_ok, 1);

    let space_id = imported.space.clone();
    let a = admin.clone();
    let renamed = storage
        .transact(move |ctx| {
            ctx.connection().execute(
                "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                (a.subject(), &space_id),
            )?;
            let current = zedone_core::spaces::read(
                ctx,
                &a.credential(),
                &At(50),
                &req(
                    30,
                    zedone_core::spaces::ReadSpace {
                        space: space_id.clone(),
                        include_column_contents: None,
                    },
                ),
            )?
            .result;
            Ok(zedone_core::spaces::rename(
                ctx,
                &a.credential(),
                &At(51),
                &req(
                    31,
                    zedone_core::spaces::RenameSpace {
                        space: space_id,
                        name: "RenamedAfterBulk".into(),
                        expected: current.version,
                    },
                ),
            )?
            .result)
        })
        .await
        .unwrap();
    assert_eq!(renamed.names, ["RenamedAfterBulk"]);

    storage.shutdown().await.unwrap();
    let reopened = Storage::open(&db_path).await.unwrap();
    let saved = reopened
        .snapshot(imported.space.clone(), 52, LIMITS)
        .await
        .unwrap();
    assert_eq!(saved.changes().len(), 1102);
    let read_name = reopened
        .read(move |ctx| {
            let doc = ctx.document(&imported.space)?;
            Ok(crate::spaces::snapshot(doc, &imported.space, false)?.names)
        })
        .await
        .unwrap();
    assert_eq!(read_name, ["RenamedAfterBulk"]);
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn concurrent_equal_history_descriptions_accepted_and_concurrent_card_map_rejected() {
    let (_dir, storage, admin, _) = fixture().await;
    let long_same = "X".repeat(5000);
    let card_id = "00000000000000000000000000000011";
    let col_id = "00000000000000000000000000000021";
    let dup_card_id = "00000000000000000000000000000012";
    let (a, d_same) = (admin.clone(), long_same.clone());

    let (equal_raw, dup_card_raw) = storage
        .transact(move |ctx| {
            use automerge::{ActorId, ObjType, ROOT, ReadDoc, transaction::Transactable};
            zedone_core::columns::create(
                ctx,
                &a.credential(),
                &At(11),
                &req(
                    40,
                    zedone_core::columns::CreateColumn {
                        space: SOURCE.into(),
                        column: col_id.into(),
                        name: "Todo".into(),
                    },
                ),
            )?;
            let created = zedone_core::cards::create(
                ctx,
                &a.credential(),
                &At(12),
                &req(
                    41,
                    zedone_core::cards::CreateCard {
                        space: SOURCE.into(),
                        column: col_id.into(),
                        card: card_id.into(),
                        title: "Same".into(),
                        description: d_same.clone(),
                    },
                ),
            )?
            .result;
            zedone_core::cards::edit(
                ctx,
                &a.credential(),
                &At(13),
                &req(
                    42,
                    zedone_core::cards::EditCard {
                        space: SOURCE.into(),
                        card: card_id.into(),
                        title: "Same".into(),
                        description: d_same.clone(),
                        expected: created.version,
                    },
                ),
            )?;
            let base_doc = ctx.read().document(SOURCE)?.clone();

            let card_obj = crate::cards::object(&base_doc, card_id)?;
            let history_obj = base_doc.get(&card_obj, "history")?.unwrap().1;
            let version_key = base_doc.keys(&history_obj).next().unwrap();
            let mut fork_a =
                crate::document::fork_graph_with_actor(&base_doc, ActorId::from(vec![41]))?;
            let mut fork_b =
                crate::document::fork_graph_with_actor(&base_doc, ActorId::from(vec![42]))?;
            for fork in [&mut fork_a, &mut fork_b] {
                let card_obj = crate::cards::object(fork, card_id)?;
                let history_obj = fork.get(&card_obj, "history")?.unwrap().1;
                let version_obj = fork.get(&history_obj, &version_key)?.unwrap().1;
                let mut tx = fork.transaction();
                tx.put(&version_obj, "description", d_same.as_str())?;
                tx.commit();
            }
            let mut merged_equal = base_doc.clone();
            merged_equal.apply_changes(fork_a.get_changes(&[]))?;
            merged_equal.apply_changes(fork_b.get_changes(&[]))?;
            let mut eq_changes = merged_equal.get_changes(&[]);
            eq_changes.sort_by_key(|c| c.hash());
            let equal_raw = crate::snapshot::SpaceSnapshot {
                metadata: crate::snapshot::SnapshotMetadata {
                    space: SOURCE.into(),
                    created_at_unix_ms: 30,
                },
                changes: eq_changes,
            }
            .encode(LIMITS)
            .unwrap();

            let mut dup_a =
                crate::document::fork_graph_with_actor(&base_doc, ActorId::from(vec![43]))?;
            let mut dup_b =
                crate::document::fork_graph_with_actor(&base_doc, ActorId::from(vec![44]))?;
            let card_key = format!("card:{dup_card_id}");
            for fork in [&mut dup_a, &mut dup_b] {
                let mut tx = fork.transaction();
                let obj = tx.put_object(ROOT, card_key.as_str(), ObjType::Map)?;
                tx.put(&obj, "lifecycle", "active")?;
                tx.put(&obj, "column", col_id)?;
                tx.put(&obj, "title", "Dup")?;
                tx.put(&obj, "description", "")?;
                tx.put(&obj, "completed", false)?;
                tx.commit();
            }
            let mut merged_dup = base_doc;
            merged_dup.apply_changes(dup_a.get_changes(&[]))?;
            merged_dup.apply_changes(dup_b.get_changes(&[]))?;
            let mut dup_changes = merged_dup.get_changes(&[]);
            dup_changes.sort_by_key(|c| c.hash());
            let dup_card_raw = crate::snapshot::SpaceSnapshot {
                metadata: crate::snapshot::SnapshotMetadata {
                    space: SOURCE.into(),
                    created_at_unix_ms: 31,
                },
                changes: dup_changes,
            }
            .encode(LIMITS)
            .unwrap();

            Ok((equal_raw, dup_card_raw))
        })
        .await
        .unwrap();

    let imported = storage
        .transact(move |ctx| ctx.import_snapshot(&equal_raw, LIMITS))
        .await
        .unwrap();
    let card = imported.contents.unwrap().cards.into_iter().next().unwrap();
    assert_eq!(card.descriptions, vec![long_same]);

    let rejected = storage
        .transact(move |ctx| ctx.import_snapshot(&dup_card_raw, LIMITS))
        .await
        .unwrap_err();
    assert_eq!(
        rejected,
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn off_worker_import_command_handles_large_hex_staged_replay_mismatch_and_revocation() {
    let (dir, storage, admin, small_archive) = fixture().await;
    let uploads_dir = dir.path().join("transfer.db.uploads");
    let big_desc = "L".repeat(280 * 1024);
    let col_id = "00000000000000000000000000000031";
    let card_id = "00000000000000000000000000000032";
    let (a, d) = (admin.clone(), big_desc.clone());
    let large_archive = storage
        .transact(move |ctx| {
            zedone_core::columns::create(
                ctx,
                &a.credential(),
                &At(11),
                &req(
                    50,
                    zedone_core::columns::CreateColumn {
                        space: SOURCE.into(),
                        column: col_id.into(),
                        name: "Bulk".into(),
                    },
                ),
            )?;
            zedone_core::cards::create(
                ctx,
                &a.credential(),
                &At(12),
                &req(
                    51,
                    zedone_core::cards::CreateCard {
                        space: SOURCE.into(),
                        column: col_id.into(),
                        card: card_id.into(),
                        title: "Big".into(),
                        description: d,
                    },
                ),
            )?;
            Ok(snapshots::export(
                ctx,
                &a.credential(),
                &At(13),
                &req(
                    52,
                    ExportSpace {
                        space: SOURCE.into(),
                    },
                ),
            )?
            .result
            .archive)
        })
        .await
        .unwrap();
    assert!(large_archive.len() >= PRECHECK_MIN_HEX_BYTES);
    assert!((large_archive.len() / 2) as u64 >= PRECHECK_MIN_STAGED_BYTES);

    let mut cred = [0u8; 32];
    cred.copy_from_slice(admin.credential().0);
    let bad_cred = [0x5au8; 32];

    let invalid_hex_err = storage
        .execute_import_command(
            cred,
            req(
                60,
                ImportSpace {
                    archive: Some("Z".repeat(PRECHECK_MIN_HEX_BYTES + 2)),
                    upload: None,
                },
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(
        invalid_hex_err,
        StorageError::Rejected(CommandError {
            code: ErrorCode::InvalidRequest
        })
    );

    let unauth_corrupt_err = storage
        .execute_import_command(
            bad_cred,
            req(
                61,
                ImportSpace {
                    archive: Some("00".repeat(PRECHECK_MIN_HEX_BYTES / 2 + 16)),
                    upload: None,
                },
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(
        unauth_corrupt_err,
        StorageError::Rejected(CommandError {
            code: ErrorCode::AccessDenied
        })
    );

    let first = storage
        .execute_import_command(
            cred,
            req(
                62,
                ImportSpace {
                    archive: Some(large_archive.clone()),
                    upload: None,
                },
            ),
        )
        .await
        .unwrap();
    assert!(!first.replayed);

    let replayed = storage
        .execute_import_command(
            cred,
            req(
                62,
                ImportSpace {
                    archive: Some(large_archive.clone()),
                    upload: None,
                },
            ),
        )
        .await
        .unwrap();
    assert!(replayed.replayed);
    assert_eq!(replayed.result.space, first.result.space);

    let mismatch = storage
        .execute_import_command(
            cred,
            req(
                62,
                ImportSpace {
                    archive: Some(small_archive.clone()),
                    upload: None,
                },
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(
        mismatch,
        StorageError::Rejected(CommandError {
            code: ErrorCode::CommandMismatch
        })
    );

    let imported_space = first.result.space.clone();
    let desc_check = storage
        .read(move |ctx| {
            let doc = ctx.document(&imported_space)?;
            let snapshot = crate::spaces::snapshot(doc, &imported_space, true)?;
            Ok(snapshot.contents.unwrap().cards[0].descriptions.clone())
        })
        .await
        .unwrap();
    assert_eq!(desc_check, vec![big_desc]);

    let space_for_trash = first.result.space.clone();
    let a = admin.clone();
    storage
        .transact(move |ctx| {
            let cur = zedone_core::spaces::read(
                ctx,
                &a.credential(),
                &At(20),
                &req(
                    63,
                    zedone_core::spaces::ReadSpace {
                        space: space_for_trash.clone(),
                        include_column_contents: None,
                    },
                ),
            )?
            .result;
            let trashed = zedone_core::spaces::trash(
                ctx,
                &a.credential(),
                &At(21),
                &req(
                    64,
                    zedone_core::spaces::TrashSpace {
                        space: space_for_trash.clone(),
                        expected: cur.version,
                    },
                ),
            )?
            .result;
            let restored = zedone_core::spaces::restore(
                ctx,
                &a.credential(),
                &At(22),
                &req(
                    65,
                    zedone_core::spaces::RestoreSpace {
                        space: space_for_trash,
                        expected: trashed.version,
                    },
                ),
            )?
            .result;
            assert_eq!(restored.state, zedone_core::spaces::SpaceState::Active);
            Ok(())
        })
        .await
        .unwrap();

    let staged = stage_hex(&storage, &admin, UPLOAD_A, &large_archive, 64 * 1024, false).await;
    assert!(uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());
    let staged_first = storage
        .execute_import_command(
            cred,
            req(
                70,
                ImportSpace {
                    archive: None,
                    upload: Some(staged.clone()),
                },
            ),
        )
        .await
        .unwrap();
    assert!(!staged_first.replayed);
    assert_ne!(staged_first.result.space, first.result.space);
    assert!(!uploads_dir.join(format!("{UPLOAD_A}.bin")).exists());

    let staged_replay = storage
        .execute_import_command(
            cred,
            req(
                70,
                ImportSpace {
                    archive: None,
                    upload: Some(staged.clone()),
                },
            ),
        )
        .await
        .unwrap();
    assert!(staged_replay.replayed);
    assert_eq!(staged_replay.result.space, staged_first.result.space);

    let staged_mismatch = storage
        .execute_import_command(
            cred,
            req(
                70,
                ImportSpace {
                    archive: None,
                    upload: Some(StagedArchive {
                        upload: UPLOAD_B.into(),
                        bytes: staged.bytes,
                        sha256: staged.sha256,
                    }),
                },
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(
        staged_mismatch,
        StorageError::Rejected(CommandError {
            code: ErrorCode::CommandMismatch
        })
    );
    storage.shutdown().await.unwrap();
}
