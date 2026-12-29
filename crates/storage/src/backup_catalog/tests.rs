use super::*;
use crate::access::PendingAccess;
use std::{sync::Arc, time::Instant};
use zedone_core::spaces::SpaceStore;
const SPACE: &str = "00000000000000000000000000000001";

#[tokio::test]
async fn configured_default_survives_relocation_before_the_first_backup() {
    let directory = tempfile::tempdir().unwrap();
    let original = directory.path().join("Original/Backups");
    let db = Storage::open_with_backup_default(
        directory.path().join("fresh.db"),
        Some(original.clone()),
    )
    .await
    .unwrap();
    assert!(!original.exists());
    let replacement = directory.path().join("Replacement/Backups");
    db.configure_backup_default(replacement.clone())
        .await
        .unwrap();
    db.read(move |ctx| {
        assert_eq!(folder(ctx.connection())?, original);
        assert_eq!(default_folder(ctx.connection())?, replacement);
        assert!(!crate::daily_backup::has_policy(ctx.connection())?);
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn installation_default_survives_restart_and_unavailable_folder_never_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Backups");
    let db = Storage::open_with_backup_default(dir.path().join("fresh.db"), Some(root.clone()))
        .await
        .unwrap();
    let a = Arc::new(PendingAccess::generate().unwrap());
    let boot = a.clone();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&boot)?;
        ctx.create_space(SPACE, "Новая установка", boot.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    assert!(!dir.path().join("fresh.db.backups").exists());
    db.shutdown().await.unwrap();
    let db = Storage::open(dir.path().join("fresh.db")).await.unwrap();
    let expected = root.clone();
    db.read(move |ctx| {
        assert_eq!(default_folder(ctx.connection())?, expected);
        assert!(location(ctx.connection())?.current.is_none());
        Ok(())
    })
    .await
    .unwrap();
    let preserved = dir.path().join("preserved");
    std::fs::rename(&root, &preserved).unwrap();
    std::fs::write(&root, b"unavailable directory").unwrap();
    assert!(
        db.select_backup_folder(a.credential().0.to_vec(), None, true)
            .await
            .is_err()
    );
    assert!(!dir.path().join("fresh.db.backups").exists());
    assert_eq!(std::fs::read_dir(&preserved).unwrap().count(), 1);
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn new_installation_default_preserves_legacy_copies_until_authorized_transfer() {
    let (dir, db, a) = setup().await;
    let legacy = dir.path().join("source.db.backups");
    let entry = std::fs::read_dir(&legacy)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let original = std::fs::read(entry.join("space.bin")).unwrap();
    let root = dir.path().join("Backups");
    std::fs::create_dir(&root).unwrap();
    let unavailable = dir.path().join("temporarily-unavailable");
    std::fs::rename(&legacy, &unavailable).unwrap();
    db.configure_backup_default(root.clone()).await.unwrap();
    let previous = std::fs::canonicalize(dir.path())
        .unwrap()
        .join("source.db.backups");
    let expected = root.clone();
    db.read(move |ctx| {
        assert_eq!(folder(ctx.connection())?, previous);
        assert_eq!(default_folder(ctx.connection())?, expected);
        assert!(location(ctx.connection())?.current.is_some());
        Ok(())
    })
    .await
    .unwrap();
    let space = db
        .transact(|ctx| Ok(ctx.space_snapshot(SPACE)?))
        .await
        .unwrap();
    assert_eq!(space.names, ["Архив ё🙂"]);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    let cap = grant(&db, &a, None, true).await;
    let refused_subject = a.subject().to_owned();
    let refused_cap = cap.id.clone();
    let before = db
        .read(|ctx| version(&location(ctx.connection())?))
        .await
        .unwrap();
    let refused = db
        .transact(move |ctx| {
            ctx.backup_change(
                &refused_subject,
                &ChangeBackupLocation {
                    folder: refused_cap,
                    expected: before,
                },
            )?;
            Ok(())
        })
        .await;
    assert!(refused.is_err());
    assert_eq!(
        db.read(|ctx| version(&location(ctx.connection())?))
            .await
            .unwrap(),
        before
    );
    std::fs::rename(&unavailable, &legacy).unwrap();
    assert_eq!(std::fs::read(entry.join("space.bin")).unwrap(), original);
    let subject = a.subject().to_owned();
    db.transact(move |ctx| {
        let before = location_view(ctx.connection(), &subject)?;
        let after = ctx.backup_change(
            &subject,
            &ChangeBackupLocation {
                folder: cap.id,
                expected: before.version,
            },
        )?;
        assert!(after.is_default);
        assert!(after.cleanup_pending);
        Ok(())
    })
    .await
    .unwrap();
    db.cleanup_backup_location().await.unwrap();
    assert_eq!(
        std::fs::read(root.join(entry.file_name().unwrap()).join("space.bin")).unwrap(),
        original
    );
    assert_eq!(std::fs::read_dir(&legacy).unwrap().count(), 0);
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn installation_default_keeps_selected_folder_and_pending_transfer() {
    let (dir, db, a) = setup().await;
    let selected = dir.path().join("selected");
    std::fs::create_dir(&selected).unwrap();
    let cap = grant(&db, &a, Some(selected.to_str().unwrap().into()), true).await;
    let subject = a.subject().to_owned();
    db.transact(move |ctx| {
        let before = location_view(ctx.connection(), &subject)?;
        ctx.backup_change(
            &subject,
            &ChangeBackupLocation {
                folder: cap.id,
                expected: before.version,
            },
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let root = dir.path().join("Backups");
    db.configure_backup_default(root.clone()).await.unwrap();
    db.cleanup_backup_location().await.unwrap();
    let chosen = std::fs::canonicalize(&selected).unwrap();
    db.read(move |ctx| {
        assert_eq!(folder(ctx.connection())?, chosen);
        assert_eq!(default_folder(ctx.connection())?, root);
        assert!(location(ctx.connection())?.pending.is_none());
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(std::fs::read_dir(&selected).unwrap().count(), 1);
    assert!(
        db.configure_backup_default(PathBuf::from("relative"))
            .await
            .is_err()
    );
    db.shutdown().await.unwrap();
}

async fn setup() -> (tempfile::TempDir, Storage, Arc<PendingAccess>) {
    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open(dir.path().join("source.db")).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let a = admin.clone();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&a)?;
        ctx.create_space(SPACE, "Архив ё🙂", a.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    (dir, db, admin)
}
async fn grant(db: &Storage, a: &PendingAccess, path: Option<String>, write: bool) -> BackupFolder {
    db.select_backup_folder(a.credential().0.to_vec(), path, write)
        .await
        .unwrap()
}
#[tokio::test]
async fn catalog_without_old_database_reads_files_and_never_restores_or_changes_location() {
    let (dir, db, _a) = setup().await;
    let root = dir.path().join("source.db.backups");
    let clean = Storage::open(dir.path().join("clean.db")).await.unwrap();
    let b = Arc::new(PendingAccess::generate().unwrap());
    let boot = b.clone();
    clean
        .transact(move |ctx| {
            ctx.bootstrap_access(&boot)?;
            Ok(())
        })
        .await
        .unwrap();
    let cap = grant(&clean, &b, Some(root.to_str().unwrap().into()), false).await;
    let subject = b.subject().to_owned();
    clean
        .transact(move |ctx| {
            let before = location(ctx.connection())?;
            let c = ctx.backup_catalog(
                &subject,
                &CatalogFolder {
                    folder: cap.id.clone(),
                },
            )?;
            assert_eq!(c.copies.len(), 1);
            assert_eq!(c.copies[0].names, ["Архив ё🙂"]);
            assert_eq!(c.copies[0].space, SPACE);
            let archive = ctx.backup_read(
                &subject,
                &CatalogRead {
                    folder: cap.id.clone(),
                    copy: c.copies[0].id.clone(),
                    expected: c.copies[0].digest,
                },
            )?;
            assert!(archive.archive.starts_with("5a45445350414345"));
            assert_eq!(version(&before)?, version(&location(ctx.connection())?)?);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    assert_eq!(
        clean
            .read(|ctx| Ok(ctx.connection().query_row(
                "SELECT count(*) FROM documents",
                [],
                |r| r.get::<_, i64>(0)
            )?))
            .await
            .unwrap(),
        0
    );
    db.shutdown().await.unwrap();
    clean.shutdown().await.unwrap();
}
#[tokio::test]
async fn copy_verify_switch_cleanup_restart_and_return_preserve_contents_and_policy() {
    let (dir, db, a) = setup().await;
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("foreign.txt"), b"keep").unwrap();
    let cap = grant(&db, &a, Some(target.to_str().unwrap().into()), true).await;
    let subject = a.subject().to_owned();
    db.transact(move |ctx| {
        let loc = location_view(ctx.connection(), &subject)?;
        let result = ctx.backup_change(
            &subject,
            &ChangeBackupLocation {
                folder: cap.id,
                expected: loc.version,
            },
        )?;
        assert!(result.cleanup_pending);
        Ok(())
    })
    .await
    .unwrap();
    let source = dir.path().join("source.db.backups");
    assert_eq!(std::fs::read_dir(&source).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 2);
    db.shutdown().await.unwrap();
    let reopened = Storage::open(dir.path().join("source.db")).await.unwrap();
    reopened.cleanup_backup_location().await.unwrap();
    assert_eq!(std::fs::read_dir(&source).unwrap().count(), 0);
    assert_eq!(std::fs::read(target.join("foreign.txt")).unwrap(), b"keep");
    reopened.daily_tick(true).await.unwrap();
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 2);
    let cap = grant(&reopened, &a, None, true).await;
    let subject = a.subject().to_owned();
    reopened
        .transact(move |ctx| {
            let loc = location_view(ctx.connection(), &subject)?;
            ctx.backup_change(
                &subject,
                &ChangeBackupLocation {
                    folder: cap.id,
                    expected: loc.version,
                },
            )?;
            Ok(())
        })
        .await
        .unwrap();
    reopened.cleanup_backup_location().await.unwrap();
    assert_eq!(std::fs::read_dir(&source).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 1);
    reopened.shutdown().await.unwrap();
}
#[tokio::test]
async fn corrupt_destination_refuses_switch_and_original_survives() {
    let (dir, db, a) = setup().await;
    let root = dir.path().join("source.db.backups");
    let name = std::fs::read_dir(&root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::create_dir(target.join(&name)).unwrap();
    std::fs::write(target.join(&name).join("space.bin"), b"broken").unwrap();
    let cap = grant(&db, &a, Some(target.to_str().unwrap().into()), true).await;
    let subject = a.subject().to_owned();
    assert!(
        db.transact(move |ctx| {
            let before = location_view(ctx.connection(), &subject)?;
            ctx.backup_change(
                &subject,
                &ChangeBackupLocation {
                    folder: cap.id,
                    expected: before.version,
                },
            )?;
            Ok(())
        })
        .await
        .is_err()
    );
    assert!(root.join(name).join("space.bin").is_file());
    db.read(|ctx| {
        assert!(location(ctx.connection())?.current.is_none());
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}
#[tokio::test]
async fn explicit_delete_keeps_working_space_and_last_success_quota() {
    let (dir, db, a) = setup().await;
    let cap = grant(&db, &a, None, true).await;
    let subject = a.subject().to_owned();
    db.transact(move |ctx| {
        let copies = ctx.backup_catalog(
            &subject,
            &CatalogFolder {
                folder: cap.id.clone(),
            },
        )?;
        let c = &copies.copies[0];
        ctx.backup_delete(
            &subject,
            &CatalogDelete {
                folder: cap.id,
                copy: c.id.clone(),
                expected: c.digest,
            },
        )?;
        Ok(())
    })
    .await
    .unwrap();
    db.cleanup_backup_location().await.unwrap();
    db.daily_tick(true).await.unwrap();
    assert_eq!(
        std::fs::read_dir(dir.path().join("source.db.backups"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(
        db.read(|ctx| Ok(ctx.connection().query_row(
            "SELECT count(*) FROM documents",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .await
        .unwrap(),
        1
    );
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn restart_at_both_commit_boundaries_keeps_a_verified_copy() {
    for committed in [false, true] {
        let (dir, db, a) = setup().await;
        let target = dir.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let cap = grant(&db, &a, Some(target.to_str().unwrap().into()), true).await;
        let config = serde_json::json!({"subject":a.subject(),"folder":cap.id});
        std::fs::write(
            dir.path().join("crash.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        db.shutdown().await.unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "backup_catalog::tests::transfer_crash_child",
                "--ignored",
                "--nocapture",
            ])
            .env("ZEDONE_CATALOG_CRASH", dir.path())
            .env(
                "ZEDONE_CATALOG_COMMITTED",
                if committed { "1" } else { "0" },
            )
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(77),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let reopened = Storage::open(dir.path().join("source.db")).await.unwrap();
        let old = dir.path().join("source.db.backups");
        assert_eq!(std::fs::read_dir(&old).unwrap().count(), 1);
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 1);
        let t = std::fs::canonicalize(&target).unwrap();
        reopened
            .read(move |ctx| {
                assert_eq!(folder(ctx.connection())? == t, committed);
                Ok(())
            })
            .await
            .unwrap();
        if committed {
            reopened.cleanup_backup_location().await.unwrap();
            assert_eq!(std::fs::read_dir(&old).unwrap().count(), 0);
        } else {
            let subject = a.subject().to_owned();
            let folder_id = config["folder"].as_str().unwrap().to_owned();
            reopened
                .transact(move |ctx| {
                    let loc = location_view(ctx.connection(), &subject)?;
                    ctx.backup_change(
                        &subject,
                        &ChangeBackupLocation {
                            folder: folder_id,
                            expected: loc.version,
                        },
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
            reopened.cleanup_backup_location().await.unwrap();
            assert_eq!(std::fs::read_dir(&old).unwrap().count(), 0);
        }
        reopened.shutdown().await.unwrap();
    }
}

#[tokio::test]
#[ignore]
async fn transfer_crash_child() {
    let Some(raw) = std::env::var_os("ZEDONE_CATALOG_CRASH") else {
        return;
    };
    let dir = PathBuf::from(raw);
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("crash.json")).unwrap()).unwrap();
    let db = Storage::open(dir.join("source.db")).await.unwrap();
    let committed = std::env::var("ZEDONE_CATALOG_COMMITTED").unwrap() == "1";
    db.transact_checked(
        move |ctx| {
            let subject = config["subject"].as_str().unwrap();
            let loc = location_view(ctx.connection(), subject)?;
            ctx.backup_change(
                subject,
                &ChangeBackupLocation {
                    folder: config["folder"].as_str().unwrap().into(),
                    expected: loc.version,
                },
            )?;
            Ok(())
        },
        move |stage| {
            if matches!(
                (stage, committed),
                (crate::Stage::BeforeCommit, false) | (crate::Stage::AfterCommit, true)
            ) {
                std::process::exit(77);
            }
            Ok(())
        },
    )
    .await
    .unwrap();
    panic!("crash checkpoint not reached");
}

#[tokio::test]
async fn migration_package_and_safety_snapshot_move_without_rewriting_their_bytes() {
    use crate::migration_backup::BackupLimits;
    use zedone_core::recovery::{RecoveryStore, RestoreSnapshot};
    let (dir, db, a) = setup().await;
    let root = dir.path().join("source.db.backups");
    db.transact(|ctx| {
        let snapshot =
            crate::snapshot::export::capture_export(ctx.connection(), SPACE.into(), 100, LIMITS)?;
        let bytes = snapshot.encode(LIMITS).unwrap();
        let state = ctx.recovery_state(SPACE)?;
        ctx.restore_snapshot(
            &RestoreSnapshot {
                space: SPACE.into(),
                archive: bytes.iter().map(|b| format!("{b:02x}")).collect(),
                expected: state.version,
            },
            101,
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let limits = BackupLimits {
        max_database_bytes: 16 * 1024 * 1024,
        max_spaces: 10,
        max_total_snapshot_bytes: 10 * 1024 * 1024,
        snapshot: LIMITS,
    };
    db.with_migration_backup(root.clone(), 102, limits, |_| Ok(()), |_| Ok(()))
        .await
        .unwrap();
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let cap = grant(&db, &a, Some(target.to_str().unwrap().into()), true).await;
    let subject = a.subject().to_owned();
    let id = cap.id.clone();
    let index_path = root.join(migration::INDEX);
    let index = std::fs::read(&index_path).unwrap();
    std::fs::write(&index_path, b"foreign file").unwrap();
    let retry_subject = subject.clone();
    let retry_id = id.clone();
    assert!(
        db.transact(move |ctx| {
            let loc = location_view(ctx.connection(), &retry_subject)?;
            ctx.backup_change(
                &retry_subject,
                &ChangeBackupLocation {
                    folder: retry_id,
                    expected: loc.version,
                },
            )?;
            Ok(())
        })
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(&index_path).unwrap(), b"foreign file");
    db.read(|ctx| {
        assert!(location(ctx.connection())?.current.is_none());
        Ok(())
    })
    .await
    .unwrap();
    std::fs::write(index_path, index).unwrap();
    db.transact(move |ctx| {
        let loc = location_view(ctx.connection(), &subject)?;
        ctx.backup_change(
            &subject,
            &ChangeBackupLocation {
                folder: cap.id,
                expected: loc.version,
            },
        )?;
        Ok(())
    })
    .await
    .unwrap();
    db.cleanup_backup_location().await.unwrap();
    let subject = a.subject().to_owned();
    db.transact(move |ctx| {
        let catalog = ctx.backup_catalog(&subject, &CatalogFolder { folder: id.clone() })?;
        assert!(catalog.copies.iter().any(|c| c.kind == "daily"));
        assert!(catalog.copies.iter().any(|c| c.kind == "recovery"));
        let migration = catalog
            .copies
            .iter()
            .find(|c| c.kind == "migration")
            .unwrap();
        let read = ctx.backup_read(
            &subject,
            &CatalogRead {
                folder: id,
                copy: migration.id.clone(),
                expected: migration.digest,
            },
        )?;
        assert!(read.archive.starts_with("5a45445350414345"));
        let state = ctx.recovery_state(SPACE)?;
        assert!(state.backup.is_some());
        Ok(())
    })
    .await
    .unwrap();
    assert!(target.join("migration-current.json").is_file());
    assert!(root.join("migration.lock").is_file());
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn cleanup_failure_keeps_new_location_verified_files_and_retries_without_switching_back() {
    let (dir, db, a) = setup().await;
    let root = dir.path().join("source.db.backups");
    let name = std::fs::read_dir(&root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let cap = grant(&db, &a, Some(target.to_str().unwrap().into()), true).await;
    let subject = a.subject().to_owned();
    db.transact(move |ctx| {
        let loc = location_view(ctx.connection(), &subject)?;
        ctx.backup_change(
            &subject,
            &ChangeBackupLocation {
                folder: cap.id,
                expected: loc.version,
            },
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let foreign = root.join(&name).join("foreign.txt");
    std::fs::write(&foreign, b"do not delete").unwrap();
    assert!(db.cleanup_backup_location().await.is_err());
    let t = std::fs::canonicalize(&target).unwrap();
    db.read(move |ctx| {
        assert_eq!(folder(ctx.connection())?, t);
        assert!(location(ctx.connection())?.pending.is_some());
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(std::fs::read(&foreign).unwrap(), b"do not delete");
    assert_eq!(
        std::fs::read(root.join(&name).join("space.bin")).unwrap(),
        std::fs::read(target.join(&name).join("space.bin")).unwrap()
    );
    std::fs::remove_file(foreign).unwrap();
    db.cleanup_backup_location().await.unwrap();
    assert!(!root.join(&name).exists());
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn interrupted_file_copy_resumes_only_verified_prefixes_and_preserves_foreign_collisions() {
    let (dir, db, _a) = setup().await;
    let root = dir.path().join("source.db.backups");
    let entry = std::fs::read_dir(&root).unwrap().next().unwrap().unwrap();
    let id = entry.file_name().to_str().unwrap().to_owned();
    let (_, record) = inspect_copy(&root, &id).unwrap();
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let destination = target.join(&id);
    std::fs::create_dir(&destination).unwrap();
    std::fs::write(
        destination.join("transfer.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let original = std::fs::read(entry.path().join("space.bin")).unwrap();
    std::fs::write(destination.join("space.bin"), &original[..23]).unwrap();
    migration::transfer_record(&root, &target, &record).unwrap();
    assert_eq!(
        std::fs::read(destination.join("space.bin")).unwrap(),
        original
    );
    assert!(!destination.join("transfer.json").exists());
    let other = dir.path().join("collision");
    std::fs::create_dir(&other).unwrap();
    std::fs::create_dir(other.join(&id)).unwrap();
    std::fs::write(other.join(&id).join("space.bin"), b"foreign").unwrap();
    assert!(migration::transfer_record(&root, &other, &record).is_err());
    assert_eq!(
        std::fs::read(other.join(&id).join("space.bin")).unwrap(),
        b"foreign"
    );
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn corrupt_location_never_falls_back_and_saved_cleanup_cannot_escape_its_root() {
    let (dir, db, _a) = setup().await;
    db.transact(|ctx| {
        save(ctx.connection(), KEY, &Location::default())?;
        ctx.connection().execute(
            "UPDATE command_results SET request=?2 WHERE key=?1",
            (KEY, b"wrong-service"),
        )?;
        assert!(folder(ctx.connection()).is_err());
        save(ctx.connection(), KEY, &Location::default())?;
        let missing = serde_json::json!({"generation":0,"pending":null,"deletions":[]});
        save(ctx.connection(), KEY, &missing)?;
        assert!(folder(ctx.connection()).is_err());
        save(
            ctx.connection(),
            KEY,
            &Location {
                current: Some("relative".into()),
                ..Default::default()
            },
        )?;
        assert!(folder(ctx.connection()).is_err());
        save(ctx.connection(), KEY, &Location::default())?;
        Ok(())
    })
    .await
    .unwrap();
    let root = dir.path().join("source.db.backups");
    let outside = dir.path().join("keep.txt");
    std::fs::write(&outside, b"keep").unwrap();
    let id = "zedone-restore-candidate-fake";
    std::fs::create_dir(root.join(id)).unwrap();
    let forged = CopyRecord {
        id: id.into(),
        files: vec![FileRecord {
            name: "../../keep.txt".into(),
            size: 4,
            digest: Sha256::digest(b"keep").into(),
        }],
    };
    assert!(remove_record(&root, &forged).is_err());
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    db.shutdown().await.unwrap();
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn saf_location_change_streams_without_blocking_foreground_and_roundtrips() {
    use crate::backup_io::{
        Entry, STREAM_CHUNK_BYTES, TREE_TEST_LOCK, TreeBackend, TreeReply, TreeRequest,
        decode_base64, encode_base64, register_tree_backend,
    };
    use std::{
        collections::HashMap,
        io::{Read, Seek, SeekFrom, Write},
        sync::{Condvar, Mutex},
    };
    use zedone_core::{
        cards::{CardStore, CreateCard},
        columns::ColumnStore,
        spaces::SpaceStore,
    };

    enum Handle {
        Reader {
            file: std::fs::File,
            pos: u64,
        },
        Writer {
            file: std::fs::File,
            path: PathBuf,
            pos: u64,
        },
    }

    struct PauseGate {
        armed: bool,
        entered: bool,
        released: bool,
    }

    struct DirSafTree {
        root_dir: PathBuf,
        streams: Mutex<(u64, HashMap<String, Handle>)>,
        space_bin_syncs: Mutex<usize>,
        stream_write_calls: Mutex<usize>,
        legacy_append_calls: Mutex<usize>,
        measure_calls: Mutex<usize>,
        gate: (Mutex<PauseGate>, Condvar),
    }

    impl DirSafTree {
        fn new(root_dir: PathBuf) -> Self {
            Self {
                root_dir,
                streams: Mutex::new((0, HashMap::new())),
                space_bin_syncs: Mutex::new(0),
                stream_write_calls: Mutex::new(0),
                legacy_append_calls: Mutex::new(0),
                measure_calls: Mutex::new(0),
                gate: (
                    Mutex::new(PauseGate {
                        armed: false,
                        entered: false,
                        released: false,
                    }),
                    Condvar::new(),
                ),
            }
        }

        fn arm_pause(&self) {
            let mut g = self.gate.0.lock().unwrap();
            g.armed = true;
            g.entered = false;
            g.released = false;
        }

        fn wait_until_paused(&self) {
            let mut g = self.gate.0.lock().unwrap();
            while !g.entered {
                g = self.gate.1.wait(g).unwrap();
            }
        }

        fn release_pause(&self) {
            let mut g = self.gate.0.lock().unwrap();
            g.released = true;
            self.gate.1.notify_all();
        }
    }

    impl TreeBackend for DirSafTree {
        fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply> {
            match request.operation.as_str() {
                "stream_read" => {
                    let token = request.stream.unwrap();
                    let mut guard = self.streams.lock().unwrap();
                    let Some(Handle::Reader { file, pos }) = guard.1.get_mut(&token) else {
                        return Err(StorageError::Unavailable);
                    };
                    if *pos != request.offset {
                        file.seek(SeekFrom::Start(request.offset))
                            .map_err(|_| StorageError::Unavailable)?;
                        *pos = request.offset;
                    }
                    let mut buf = vec![0u8; request.limit];
                    let mut filled = 0usize;
                    while filled < buf.len() {
                        let n = file
                            .read(&mut buf[filled..])
                            .map_err(|_| StorageError::Unavailable)?;
                        if n == 0 {
                            break;
                        }
                        filled += n;
                    }
                    *pos += filled as u64;
                    Ok(TreeReply {
                        data: Some(encode_base64(&buf[..filled])),
                        ..Default::default()
                    })
                }
                "stream_write" => {
                    assert!(request.bytes.is_none());
                    let decoded = decode_base64(&request.data.unwrap())?;
                    assert!(!decoded.is_empty() && decoded.len() <= STREAM_CHUNK_BYTES);
                    {
                        let mut g = self.gate.0.lock().unwrap();
                        if g.armed && !g.entered {
                            g.entered = true;
                            self.gate.1.notify_all();
                            while !g.released {
                                g = self.gate.1.wait(g).unwrap();
                            }
                        }
                    }
                    let token = request.stream.unwrap();
                    let mut guard = self.streams.lock().unwrap();
                    let Some(Handle::Writer { file, pos, .. }) = guard.1.get_mut(&token) else {
                        return Err(StorageError::Unavailable);
                    };
                    assert_eq!(*pos, request.offset);
                    file.write_all(&decoded)
                        .map_err(|_| StorageError::Unavailable)?;
                    *pos += decoded.len() as u64;
                    *self.stream_write_calls.lock().unwrap() += 1;
                    Ok(TreeReply::default())
                }
                "close_stream" => {
                    let token = request.stream.unwrap();
                    let sync = request.sync.ok_or(StorageError::InvalidDatabase)?;
                    let removed = self.streams.lock().unwrap().1.remove(&token);
                    if sync {
                        let Some(Handle::Writer { file, path, .. }) = removed else {
                            return Err(StorageError::Unavailable);
                        };
                        file.sync_all().map_err(|_| StorageError::Unavailable)?;
                        if path.file_name().is_some_and(|n| n == "space.bin") {
                            *self.space_bin_syncs.lock().unwrap() += 1;
                        }
                    }
                    Ok(TreeReply::default())
                }
                other => {
                    assert_eq!(request.root, "beef01");
                    let path = request
                        .path
                        .iter()
                        .fold(self.root_dir.clone(), |p, part| p.join(part));
                    let mut reply = TreeReply::default();
                    match other {
                        "exists" => reply.exists = path.exists(),
                        "directory" | "sync" => {
                            if !path.is_dir() {
                                return Err(StorageError::InvalidDatabase);
                            }
                        }
                        "label" => reply.bytes = b"SAF Test Folder".to_vec(),
                        "list" => {
                            reply.entries = std::fs::read_dir(&path)
                                .map_err(|_| StorageError::Unavailable)?
                                .map(|entry| {
                                    let entry = entry.unwrap();
                                    Entry {
                                        name: entry.file_name().to_str().unwrap().into(),
                                        directory: entry.file_type().unwrap().is_dir(),
                                    }
                                })
                                .collect();
                        }
                        "mkdir" => {
                            std::fs::create_dir(&path).map_err(|_| StorageError::Unavailable)?
                        }
                        "measure" => {
                            *self.measure_calls.lock().unwrap() += 1;
                            let bytes =
                                std::fs::read(&path).map_err(|_| StorageError::Unavailable)?;
                            let max_bytes =
                                request.max_bytes.ok_or(StorageError::InvalidDatabase)?;
                            if bytes.len() as u64 > max_bytes {
                                return Err(StorageError::InvalidDatabase);
                            }
                            let mut out = Vec::with_capacity(40);
                            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                            out.extend_from_slice(&Sha256::digest(&bytes));
                            reply.bytes = out;
                        }
                        "open_read" => {
                            let file = std::fs::File::open(&path)
                                .map_err(|_| StorageError::Unavailable)?;
                            let len = file
                                .metadata()
                                .map_err(|_| StorageError::Unavailable)?
                                .len();
                            let mut guard = self.streams.lock().unwrap();
                            guard.0 += 1;
                            let token = format!("{:032x}", guard.0);
                            guard
                                .1
                                .insert(token.clone(), Handle::Reader { file, pos: 0 });
                            reply.bytes = len.to_le_bytes().to_vec();
                            reply.stream = Some(token);
                        }
                        "open_write" => {
                            let file = match request.write_mode.as_deref() {
                                Some("create") => std::fs::OpenOptions::new()
                                    .write(true)
                                    .create_new(true)
                                    .open(&path),
                                Some("truncate") => std::fs::OpenOptions::new()
                                    .write(true)
                                    .create(true)
                                    .truncate(true)
                                    .open(&path),
                                Some("append") => {
                                    std::fs::OpenOptions::new().append(true).open(&path)
                                }
                                _ => return Err(StorageError::InvalidDatabase),
                            }
                            .map_err(|_| StorageError::Unavailable)?;
                            let size = file
                                .metadata()
                                .map_err(|_| StorageError::Unavailable)?
                                .len();
                            if size != request.offset {
                                return Err(StorageError::InvalidDatabase);
                            }
                            let mut guard = self.streams.lock().unwrap();
                            guard.0 += 1;
                            let token = format!("{:032x}", guard.0);
                            guard.1.insert(
                                token.clone(),
                                Handle::Writer {
                                    file,
                                    path,
                                    pos: size,
                                },
                            );
                            reply.stream = Some(token);
                        }
                        "create" | "write" => {
                            let mut f = std::fs::OpenOptions::new()
                                .write(true)
                                .create_new(other == "create")
                                .create(other == "write")
                                .truncate(other == "write")
                                .open(&path)
                                .map_err(|_| StorageError::Unavailable)?;
                            f.write_all(&request.bytes.unwrap())
                                .map_err(|_| StorageError::Unavailable)?;
                            f.sync_all().map_err(|_| StorageError::Unavailable)?;
                        }
                        "append" => {
                            *self.legacy_append_calls.lock().unwrap() += 1;
                            let mut f = std::fs::OpenOptions::new()
                                .append(true)
                                .open(&path)
                                .map_err(|_| StorageError::Unavailable)?;
                            f.write_all(&request.bytes.unwrap())
                                .map_err(|_| StorageError::Unavailable)?;
                        }
                        "read" => {
                            let bytes =
                                std::fs::read(&path).map_err(|_| StorageError::Unavailable)?;
                            if bytes.len() > request.limit {
                                return Err(StorageError::InvalidDatabase);
                            }
                            reply.bytes = bytes;
                        }
                        "remove_file" => {
                            std::fs::remove_file(&path).map_err(|_| StorageError::Unavailable)?;
                        }
                        "remove_dir" => {
                            std::fs::remove_dir(&path).map_err(|_| StorageError::Unavailable)?;
                        }
                        _ => panic!("Unexpected SAF op: {other}"),
                    }
                    Ok(reply)
                }
            }
        }
    }

    let _tree_lock = TREE_TEST_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let saf_dir = dir.path().join("saf-backing");
    std::fs::create_dir(&saf_dir).unwrap();
    let tree = Arc::new(DirSafTree::new(saf_dir.clone()));
    register_tree_backend(tree.clone()).unwrap();

    let db = Storage::open(dir.path().join("large.db")).await.unwrap();
    let admin = Arc::new(PendingAccess::generate().unwrap());
    let a = admin.clone();
    let col = "00000000000000000000000000000002";
    db.transact(move |ctx| {
        ctx.bootstrap_access(&a)?;
        ctx.create_space(SPACE, "Большое SAF пространство", a.subject())?;
        ctx.create_column(SPACE, col, "Колонка")?;
        let body: String = (0..18000)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        for idx in 0..45u32 {
            let card_id = format!("{:032x}", idx + 100);
            let cmd_id = format!("{:032x}", idx + 1000);
            let unique = format!("card-{idx}-{body}");
            ctx.create_card(
                &CreateCard {
                    space: SPACE.into(),
                    card: card_id,
                    column: col.into(),
                    title: format!("Карточка {idx}"),
                    description: unique,
                },
                a.subject(),
                &cmd_id,
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    let source = dir.path().join("large.db.backups");
    let copy_entry = std::fs::read_dir(&source).unwrap().next().unwrap().unwrap();
    let orig_bytes = std::fs::read(copy_entry.path().join("space.bin")).unwrap();
    assert!(
        orig_bytes.len() > STREAM_CHUNK_BYTES,
        "expected archive > 512 KiB, got {}",
        orig_bytes.len()
    );

    let saf_cap = grant(&db, &admin, Some("saf-beef01".into()), true).await;
    let subject = admin.subject().to_owned();
    let before = db
        .read(move |ctx| location_view(ctx.connection(), &subject))
        .await
        .unwrap();

    tree.arm_pause();
    let db_change = db.clone();
    let cred: [u8; 32] = admin.credential().0.try_into().unwrap();
    let change_id = [11u8; 16];
    let change_cap = saf_cap.id.clone();
    let change_task = tokio::spawn(async move {
        db_change
            .execute_backup_location_change(
                cred,
                CommandRequest {
                    id: change_id,
                    operation: ChangeBackupLocation::NAME.into(),
                    parameters: ChangeBackupLocation {
                        folder: change_cap,
                        expected: before.version,
                    },
                },
            )
            .await
    });

    let tree_wait = tree.clone();
    tokio::task::spawn_blocking(move || tree_wait.wait_until_paused())
        .await
        .unwrap();

    let fg_subject = admin.subject().to_owned();
    let fg_started = Instant::now();
    let fg_result = db
        .transact(move |ctx| {
            ctx.create_card(
                &CreateCard {
                    space: SPACE.into(),
                    card: "0000000000000000000000000000ffff".into(),
                    column: col.into(),
                    title: "Пока перенос идёт".into(),
                    description: "Не заблокировано".into(),
                },
                &fg_subject,
                "0000000000000000000000000000fffe",
            )?;
            let snapshot = ctx.space_snapshot(SPACE)?;
            Ok(snapshot.names)
        })
        .await
        .unwrap();
    assert!(fg_started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(fg_result, ["Большое SAF пространство"]);

    tree.release_pause();
    let moved = change_task.await.unwrap().unwrap();
    assert!(!moved.replayed);
    assert!(!moved.result.is_default);
    assert!(moved.result.cleanup_pending);
    assert_eq!(*tree.legacy_append_calls.lock().unwrap(), 0);
    assert!(*tree.stream_write_calls.lock().unwrap() >= 2);
    assert_eq!(*tree.space_bin_syncs.lock().unwrap(), 1);
    assert!(*tree.measure_calls.lock().unwrap() >= 1);
    assert!(tree.streams.lock().unwrap().1.is_empty());

    let cleanup_exec = db
        .execute_backup_location_cleanup(
            cred,
            CommandRequest {
                id: [12u8; 16],
                operation: CleanupBackupLocation::NAME.into(),
                parameters: CleanupBackupLocation {
                    expected: moved.result.version,
                },
            },
        )
        .await
        .unwrap();
    assert!(!cleanup_exec.result.cleanup_pending);
    assert_eq!(std::fs::read_dir(&source).unwrap().count(), 0);
    assert_eq!(
        std::fs::read(saf_dir.join(copy_entry.file_name()).join("space.bin")).unwrap(),
        orig_bytes
    );

    let subject_cat = admin.subject().to_owned();
    let saf_cap_id = saf_cap.id.clone();
    let orig_len = orig_bytes.len();
    db.transact(move |ctx| {
        let cat = ctx.backup_catalog(
            &subject_cat,
            &CatalogFolder {
                folder: saf_cap_id.clone(),
            },
        )?;
        assert_eq!(cat.copies.len(), 1);
        assert_eq!(cat.copies[0].names, ["Большое SAF пространство"]);
        let archive = ctx.backup_read(
            &subject_cat,
            &CatalogRead {
                folder: saf_cap_id,
                copy: cat.copies[0].id.clone(),
                expected: cat.copies[0].digest,
            },
        )?;
        assert_eq!(archive.archive.len(), orig_len * 2);
        Ok(())
    })
    .await
    .unwrap();
    assert!(tree.streams.lock().unwrap().1.is_empty());

    let default_cap = grant(&db, &admin, None, true).await;
    let back_req = CommandRequest {
        id: [13u8; 16],
        operation: ChangeBackupLocation::NAME.into(),
        parameters: ChangeBackupLocation {
            folder: default_cap.id.clone(),
            expected: cleanup_exec.result.version,
        },
    };
    let back = db
        .execute_backup_location_change(cred, back_req)
        .await
        .unwrap();
    assert!(back.result.is_default);
    assert!(back.result.cleanup_pending);
    let replayed = db
        .execute_backup_location_change(
            cred,
            CommandRequest {
                id: [13u8; 16],
                operation: ChangeBackupLocation::NAME.into(),
                parameters: ChangeBackupLocation {
                    folder: default_cap.id,
                    expected: cleanup_exec.result.version,
                },
            },
        )
        .await
        .unwrap();
    assert!(replayed.replayed);
    assert_eq!(replayed.result.version, back.result.version);
    db.cleanup_backup_location().await.unwrap();
    assert_eq!(std::fs::read_dir(&saf_dir).unwrap().count(), 0);
    assert_eq!(
        std::fs::read(source.join(copy_entry.file_name()).join("space.bin")).unwrap(),
        orig_bytes
    );
    assert!(tree.streams.lock().unwrap().1.is_empty());
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn off_worker_backup_location_commands_preserve_auth_stale_and_corrupt_refusals() {
    let (dir, db, a) = setup().await;
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let ro_cap = grant(&db, &a, Some(target.to_str().unwrap().into()), false).await;
    let rw_cap = grant(&db, &a, Some(target.to_str().unwrap().into()), true).await;
    let default_cap = grant(&db, &a, None, true).await;
    let subject = a.subject().to_owned();
    let loc = db
        .read(move |ctx| location_view(ctx.connection(), &subject))
        .await
        .unwrap();
    let cred: [u8; 32] = a.credential().0.try_into().unwrap();

    let bad_cred_err = db
        .execute_backup_location_change(
            [0xff; 32],
            CommandRequest {
                id: [21u8; 16],
                operation: ChangeBackupLocation::NAME.into(),
                parameters: ChangeBackupLocation {
                    folder: rw_cap.id.clone(),
                    expected: loc.version,
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        CommandError::from(bad_cred_err).code,
        ErrorCode::AccessDenied
    );

    let ro_err = db
        .execute_backup_location_change(
            cred,
            CommandRequest {
                id: [22u8; 16],
                operation: ChangeBackupLocation::NAME.into(),
                parameters: ChangeBackupLocation {
                    folder: ro_cap.id,
                    expected: loc.version,
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(CommandError::from(ro_err).code, ErrorCode::AccessDenied);

    let stale_err = db
        .execute_backup_location_change(
            cred,
            CommandRequest {
                id: [23u8; 16],
                operation: ChangeBackupLocation::NAME.into(),
                parameters: ChangeBackupLocation {
                    folder: rw_cap.id.clone(),
                    expected: StateVersion([9u8; 32]),
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(CommandError::from(stale_err).code, ErrorCode::StaleState);

    let noop = db
        .execute_backup_location_change(
            cred,
            CommandRequest {
                id: [24u8; 16],
                operation: ChangeBackupLocation::NAME.into(),
                parameters: ChangeBackupLocation {
                    folder: default_cap.id,
                    expected: loc.version,
                },
            },
        )
        .await
        .unwrap();
    assert!(noop.result.is_default);
    assert!(!noop.result.cleanup_pending);

    let source = dir.path().join("source.db.backups");
    let name = std::fs::read_dir(&source)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    std::fs::create_dir(target.join(&name)).unwrap();
    std::fs::write(target.join(&name).join("space.bin"), b"corrupt").unwrap();
    assert!(
        db.execute_backup_location_change(
            cred,
            CommandRequest {
                id: [25u8; 16],
                operation: ChangeBackupLocation::NAME.into(),
                parameters: ChangeBackupLocation {
                    folder: rw_cap.id,
                    expected: loc.version,
                },
            },
        )
        .await
        .is_err()
    );
    assert!(source.join(&name).join("space.bin").is_file());
    db.read(|ctx| {
        assert!(location(ctx.connection())?.current.is_none());
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}
