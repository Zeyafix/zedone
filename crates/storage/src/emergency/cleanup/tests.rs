use super::*;
use crate::{Storage, access::PendingAccess};
use std::sync::Arc;
use zedone_core::{installation_cleanup::CleanupSelection, spaces::SpaceStore};

mod saf;

struct Fixture {
    root: tempfile::TempDir,
    path: PathBuf,
    admin: String,
    copy: PathBuf,
}
async fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.db");
    let db = Storage::open(&path).await.unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    let admin = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&access)?;
        ctx.create_space(&format!("{:032x}", 1), "Содержимое", access.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    let backups = root.path().join("source.db.backups");
    let copy = fs::read_dir(&backups)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    fs::write(copy.join("foreign.txt"), b"inside but foreign").unwrap();
    fs::write(backups.join("manual-export.bin"), b"manual export").unwrap();
    fs::write(root.path().join("local-session.json"), b"working session").unwrap();
    db.shutdown().await.unwrap();
    Fixture {
        root,
        path,
        admin,
        copy,
    }
}
fn inspect(e: &Emergency, key: &str) -> CleanupView {
    e.check_cleanup(key, [1; 16], &CleanupCommand::Inspect {}, false)
        .unwrap()
        .unwrap()
        .result
}
fn prepare(
    e: &mut Emergency,
    key: &str,
    selection: CleanupSelection,
) -> (CleanupCommand, CleanupView) {
    let command = CleanupCommand::Prepare {
        selection,
        expected: inspect(e, key).version,
    };
    e.begin_cleanup(key, [2; 16], &command).unwrap();
    let result = e.prepare_cleanup(key, [2; 16], &command).unwrap().result;
    (command, result)
}
fn applying(view: &CleanupView) -> CleanupCommand {
    CleanupCommand::Apply {
        plan: view.plan.as_ref().unwrap().id.clone(),
        expected: view.version,
        confirm_final_loss: true,
    }
}
fn apply(e: &mut Emergency, key: &str, command: &CleanupCommand) -> CleanupView {
    let namespace = e.start_cleanup_apply(key, [3; 16], command).unwrap();
    assert!(namespace.is_none());
    e.cleanup_secrets_cleared(key).unwrap();
    e.finish_cleanup(key, [3; 16], command).unwrap().result
}

#[tokio::test]
async fn unrecorded_quarantine_name_is_not_owned_even_when_its_bytes_match() {
    let f = fixture().await;
    let mut e = Emergency::open(f.path.clone()).unwrap();
    let key = e.owner_session().unwrap().key;
    let (_, view) = prepare(
        &mut e,
        &key,
        CleanupSelection {
            working_data: true,
            automatic_copies: false,
        },
    );
    let work = e.load().unwrap().cleanup.plan.unwrap();
    let first = &work.files[0];
    let mut staged = first.relative.clone();
    *staged.last_mut().unwrap() = first.stage.clone();
    let path = crate::installation_cleanup::file_path(Path::new(&first.root), &staged).unwrap();
    let source =
        crate::installation_cleanup::file_path(Path::new(&first.root), &first.relative).unwrap();
    fs::copy(&source, &path).unwrap();
    assert!(
        e.start_cleanup_apply(&key, [3; 16], &applying(&view))
            .is_err()
    );
    assert!(source.exists());
    assert!(path.exists());
}

#[tokio::test]
async fn independent_choices_preserve_unselected_exports_unknown_files_and_no_last_copy_is_forced()
{
    for selection in [
        CleanupSelection {
            working_data: true,
            automatic_copies: false,
        },
        CleanupSelection {
            working_data: false,
            automatic_copies: true,
        },
        CleanupSelection {
            working_data: true,
            automatic_copies: true,
        },
    ] {
        let f = fixture().await;
        let database = fs::read(&f.path).unwrap();
        let archive = fs::read(f.copy.join("space.bin")).unwrap();
        let mut e = Emergency::open(f.path.clone()).unwrap();
        let key = e.owner_session().unwrap().key;
        let (_, view) = prepare(&mut e, &key, selection);
        assert_eq!(view.plan.as_ref().unwrap().phase, CleanupPhase::Prepared);
        assert_eq!(fs::read(&f.path).unwrap(), database);
        assert_eq!(fs::read(f.copy.join("space.bin")).unwrap(), archive);
        assert!(Storage::open(&f.path).await.is_err());
        let command = applying(&view);
        let result = apply(&mut e, &key, &command);
        assert_eq!(result.plan.as_ref().unwrap().phase, CleanupPhase::Completed);
        assert_eq!(f.path.exists(), !selection.working_data);
        assert_eq!(
            f.root.path().join("local-session.json").exists(),
            !selection.working_data
        );
        assert_eq!(
            f.copy.join("space.bin").exists(),
            !selection.automatic_copies
        );
        assert_eq!(
            fs::read(f.copy.join("foreign.txt")).unwrap(),
            b"inside but foreign"
        );
        assert_eq!(
            fs::read(f.root.path().join("source.db.backups/manual-export.bin")).unwrap(),
            b"manual export"
        );
        assert!(e.owner_session().is_ok());
        let replay = e
            .check_cleanup(&key, [3; 16], &command, false)
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        if !selection.working_data {
            let reopened = Storage::open(&f.path).await.unwrap();
            assert_eq!(
                reopened
                    .read(|ctx| Ok(ctx.connection().query_row(
                        "SELECT count(*) FROM documents",
                        [],
                        |r| r.get::<_, i64>(0)
                    )?))
                    .await
                    .unwrap(),
                1
            );
            reopened.daily_tick(true).await.unwrap();
            assert!(!f.copy.join("space.bin").exists());
            reopened.shutdown().await.unwrap();
        }
    }
}

#[tokio::test]
async fn owner_only_no_selection_missing_confirmation_and_cancel_do_not_delete() {
    let f = fixture().await;
    let database = fs::read(&f.path).unwrap();
    let mut e = Emergency::open(f.path.clone()).unwrap();
    let key = e.owner_session().unwrap().key;
    assert_eq!(
        e.check_cleanup(&f.admin, [1; 16], &CleanupCommand::Inspect {}, false)
            .unwrap_err(),
        error(ErrorCode::AccessDenied)
    );
    let empty = CleanupCommand::Prepare {
        selection: Default::default(),
        expected: inspect(&e, &key).version,
    };
    assert_eq!(
        e.begin_cleanup(&key, [2; 16], &empty).unwrap_err(),
        error(ErrorCode::InvalidRequest)
    );
    assert!(!e.cleanup_busy().unwrap());
    let (_, prepared) = prepare(
        &mut e,
        &key,
        CleanupSelection {
            working_data: true,
            automatic_copies: true,
        },
    );
    let denied = CleanupCommand::Apply {
        plan: prepared.plan.as_ref().unwrap().id.clone(),
        expected: prepared.version,
        confirm_final_loss: false,
    };
    assert_eq!(
        e.start_cleanup_apply(&key, [3; 16], &denied).unwrap_err(),
        error(ErrorCode::InvalidRequest)
    );
    assert_eq!(fs::read(&f.path).unwrap(), database);
    let cancel = CleanupCommand::Cancel {
        plan: prepared.plan.as_ref().unwrap().id.clone(),
        expected: prepared.version,
    };
    let result = e.finish_cleanup(&key, [4; 16], &cancel).unwrap();
    assert_eq!(result.result.plan.unwrap().phase, CleanupPhase::Cancelled);
    assert!(!e.cleanup_busy().unwrap());
    assert_eq!(fs::read(&f.path).unwrap(), database);
    assert!(f.copy.join("space.bin").is_file());
    let reopened = Storage::open(&f.path).await.unwrap();
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn changed_same_size_payload_blocks_all_deletion_and_preparation_can_be_cancelled() {
    let f = fixture().await;
    let mut e = Emergency::open(f.path.clone()).unwrap();
    let key = e.owner_session().unwrap().key;
    let (_, prepared) = prepare(
        &mut e,
        &key,
        CleanupSelection {
            working_data: true,
            automatic_copies: true,
        },
    );
    fs::write(f.root.path().join("local-session.json"), b"changed session").unwrap();
    let command = applying(&prepared);
    assert_eq!(
        e.start_cleanup_apply(&key, [3; 16], &command).unwrap_err(),
        error(ErrorCode::StaleState)
    );
    assert!(f.path.exists());
    assert!(f.copy.join("space.bin").exists());
    assert_eq!(
        inspect(&e, &key).plan.unwrap().phase,
        CleanupPhase::Prepared
    );
    let cancel = CleanupCommand::Cancel {
        plan: prepared.plan.unwrap().id,
        expected: prepared.version,
    };
    e.finish_cleanup(&key, [4; 16], &cancel).unwrap();
    assert_eq!(
        fs::read(f.root.path().join("local-session.json")).unwrap(),
        b"changed session"
    );
}

#[tokio::test]
async fn retained_copy_ownership_survives_working_cleanup_without_old_database() {
    let f = fixture().await;
    let mut e = Emergency::open(f.path.clone()).unwrap();
    let key = e.owner_session().unwrap().key;
    let (_, prepared) = prepare(
        &mut e,
        &key,
        CleanupSelection {
            working_data: true,
            automatic_copies: false,
        },
    );
    apply(&mut e, &key, &applying(&prepared));
    drop(e);
    let mut e = Emergency::open(f.path.clone()).unwrap();
    let prepare = CleanupCommand::Prepare {
        selection: CleanupSelection {
            working_data: false,
            automatic_copies: true,
        },
        expected: inspect(&e, &key).version,
    };
    e.begin_cleanup(&key, [5; 16], &prepare).unwrap();
    let prepared = e.prepare_cleanup(&key, [5; 16], &prepare).unwrap().result;
    let command = applying(&prepared);
    e.start_cleanup_apply(&key, [6; 16], &command).unwrap();
    e.cleanup_secrets_cleared(&key).unwrap();
    e.finish_cleanup(&key, [6; 16], &command).unwrap();
    assert!(!f.copy.join("space.bin").exists());
    assert!(f.copy.join("foreign.txt").exists());
    assert!(!f.path.exists());
}

#[tokio::test]
async fn old_receipts_cannot_delete_data_created_after_cleanup_and_old_conditions_remain_stale() {
    let f = fixture().await;
    let mut e = Emergency::open(f.path.clone()).unwrap();
    let key = e.owner_session().unwrap().key;
    let (_, prepared) = prepare(
        &mut e,
        &key,
        CleanupSelection {
            working_data: true,
            automatic_copies: true,
        },
    );
    let command = applying(&prepared);
    apply(&mut e, &key, &command);
    let maintenance = e
        .execute(&key, [8; 16], MaintenanceCommand::Inspect {}, false)
        .unwrap()
        .result;
    let retry = MaintenanceCommand::Retry {
        expected: maintenance.version,
    };
    e.release_for_retry(&key, [9; 16], &retry).unwrap();
    let reopened = Storage::open(&f.path).await.unwrap();
    e.execute(&key, [9; 16], retry, true).unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    reopened
        .transact(move |ctx| {
            ctx.bootstrap_access(&access)?;
            ctx.create_space(&format!("{:032x}", 2), "Новое", access.subject())?;
            Ok(())
        })
        .await
        .unwrap();
    reopened.shutdown().await.unwrap();
    let fresh = fs::read(&f.path).unwrap();
    assert!(
        e.check_cleanup(&key, [3; 16], &command, false)
            .unwrap()
            .unwrap()
            .replayed
    );
    assert_eq!(fs::read(&f.path).unwrap(), fresh);
    assert_eq!(
        e.start_cleanup_apply(&key, [10; 16], &command).unwrap_err(),
        error(ErrorCode::StaleState)
    );
    assert_eq!(fs::read(&f.path).unwrap(), fresh);
}

#[test]
#[ignore]
fn cleanup_crash_child() {
    let Ok(path) = std::env::var("ZEDONE_CLEANUP_TEST_DATABASE") else {
        return;
    };
    let command: CleanupCommand = serde_json::from_slice(
        &fs::read(std::env::var("ZEDONE_CLEANUP_TEST_REQUEST").unwrap()).unwrap(),
    )
    .unwrap();
    let mut e = Emergency::open(PathBuf::from(path)).unwrap();
    let key = e.owner_session().unwrap().key;
    e.start_cleanup_apply(&key, [3; 16], &command).unwrap();
    e.cleanup_secrets_cleared(&key).unwrap();
    e.finish_cleanup(&key, [3; 16], &command).unwrap();
    panic!("Crash checkpoint did not fire");
}

#[tokio::test]
async fn process_exit_after_stage_or_delete_resumes_original_request_and_preserves_new_source() {
    for (checkpoint, exit) in [("after_stage", 75), ("after_file", 76)] {
        let f = fixture().await;
        let mut e = Emergency::open(f.path.clone()).unwrap();
        let key = e.owner_session().unwrap().key;
        let (_, prepared) = prepare(
            &mut e,
            &key,
            CleanupSelection {
                working_data: true,
                automatic_copies: false,
            },
        );
        let command = applying(&prepared);
        let request = f.root.path().join("cleanup-request.json");
        fs::write(&request, serde_json::to_vec(&command).unwrap()).unwrap();
        drop(e);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "emergency::cleanup::tests::cleanup_crash_child",
                "--ignored",
                "--nocapture",
            ])
            .env("ZEDONE_CLEANUP_TEST_DATABASE", &f.path)
            .env("ZEDONE_CLEANUP_TEST_REQUEST", &request)
            .env("ZEDONE_CLEANUP_CRASH", checkpoint)
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(exit),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
        let mut e = Emergency::open(f.path.clone()).unwrap();
        let before = inspect(&e, &key);
        assert_eq!(before.plan.unwrap().phase, CleanupPhase::Applying);
        let staged_target = {
            let state = e.load().unwrap();
            let target = &state.cleanup.plan.as_ref().unwrap().files[0];
            crate::installation_cleanup::file_path(Path::new(&target.root), &target.relative)
                .unwrap()
        };
        fs::write(&staged_target, b"new content outside the old plan").unwrap();
        e.start_cleanup_apply(&key, [3; 16], &command).unwrap();
        e.cleanup_secrets_cleared(&key).unwrap();
        let result = e.finish_cleanup(&key, [3; 16], &command).unwrap();
        assert_eq!(result.result.plan.unwrap().phase, CleanupPhase::Completed);
        assert_eq!(
            fs::read(staged_target).unwrap(),
            b"new content outside the old plan"
        );
        assert!(
            e.check_cleanup(&key, [3; 16], &command, false)
                .unwrap()
                .unwrap()
                .replayed
        );
    }
}
