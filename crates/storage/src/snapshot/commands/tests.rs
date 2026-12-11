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
async fn public_import_receipt_and_access_share_every_commit_boundary_and_unknown_replays() {
    for stage in [
        Stage::AfterWork,
        Stage::AfterChanges,
        Stage::AfterResult,
        Stage::BeforeCommit,
        Stage::AfterCommit,
    ] {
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
    for stage in [
        Stage::AfterWork,
        Stage::AfterChanges,
        Stage::AfterResult,
        Stage::BeforeCommit,
        Stage::AfterCommit,
    ] {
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
            let mut fork_a = doc.fork().with_actor(ActorId::from(vec![31]));
            let mut fork_b = doc.fork().with_actor(ActorId::from(vec![32]));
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
