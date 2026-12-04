use super::*;
use std::sync::{Arc, Barrier};
use tempfile::TempDir;
use zedone_core::access::GrantScope;

fn session() -> LocalSession {
    LocalSession::from_access(&PendingAccess::generate().unwrap())
}

#[test]
fn roundtrip_preserves_the_original_subject_key_and_verifier_without_file_changes() {
    let directory = TempDir::new().unwrap();
    let pending = PendingAccess::generate().unwrap();
    let original = LocalSession::from_access(&pending);
    assert!(
        LocalSession::read_application(directory.path())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        original.publish_application(directory.path()).unwrap(),
        SessionPublication::Created
    );
    let loaded = LocalSession::read_application(directory.path())
        .unwrap()
        .unwrap();
    let restored = loaded.restore_access().unwrap();
    assert_eq!(restored.subject(), pending.subject());
    assert!(restored.credential().0 == pending.credential().0);
    assert!(restored.registration_verifier() == pending.registration_verifier());
    let before = fs::read(path(directory.path()).unwrap()).unwrap();
    assert_eq!(
        loaded.publish_application(directory.path()).unwrap(),
        SessionPublication::Identical
    );
    assert!(fs::read(path(directory.path()).unwrap()).unwrap() == before);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = fs::metadata(path(directory.path()).unwrap())
            .unwrap()
            .permissions();
        assert_eq!(permissions.mode() & 0o077, 0);
    }
}

#[test]
fn existing_other_subject_or_key_is_never_replaced_and_identical_json_is_preserved() {
    let directory = TempDir::new().unwrap();
    let original = session();
    let target = path(directory.path()).unwrap();
    let bytes = serde_json::to_vec_pretty(&original).unwrap();
    fs::write(&target, &bytes).unwrap();
    assert_eq!(
        original.publish_application(directory.path()).unwrap(),
        SessionPublication::Identical
    );
    for changed in [
        LocalSession {
            subject: session().subject,
            key: original.key.clone(),
        },
        LocalSession {
            subject: original.subject.clone(),
            key: session().key,
        },
    ] {
        assert_eq!(
            changed.publish_application(directory.path()),
            Err(StorageError::Rejected(CommandError {
                code: ErrorCode::Conflict
            }))
        );
        assert!(fs::read(&target).unwrap() == bytes);
    }
}

#[test]
fn corrupt_unknown_and_oversized_existing_sessions_remain_unchanged() {
    let original = session();
    let mut unknown = serde_json::to_value(&original).unwrap();
    unknown["unexpected"] = true.into();
    let mut invalid = serde_json::to_value(&original).unwrap();
    invalid["key"] = "bad".into();
    for bytes in [
        b"{".to_vec(),
        serde_json::to_vec(&unknown).unwrap(),
        serde_json::to_vec(&invalid).unwrap(),
        vec![b' '; 4097],
    ] {
        let directory = TempDir::new().unwrap();
        let target = path(directory.path()).unwrap();
        fs::write(&target, &bytes).unwrap();
        assert!(matches!(
            LocalSession::read_application(directory.path()),
            Err(StorageError::InvalidDatabase)
        ));
        assert_eq!(
            original.publish_application(directory.path()),
            Err(StorageError::InvalidDatabase)
        );
        assert!(fs::read(&target).unwrap() == bytes);
    }
    let directory = TempDir::new().unwrap();
    let target = path(directory.path()).unwrap();
    fs::create_dir(&target).unwrap();
    assert_eq!(
        original.publish_application(directory.path()),
        Err(StorageError::InvalidDatabase)
    );
    assert!(target.is_dir());
}

#[test]
fn invalid_session_or_untrusted_root_does_not_create_a_file() {
    let directory = TempDir::new().unwrap();
    let original = session();
    for (subject, key) in [
        ("bad".to_owned(), original.key.clone()),
        ("0".repeat(32), original.key.clone()),
        ("F".repeat(32), original.key.clone()),
        (original.subject.clone(), "f".repeat(63)),
        (original.subject.clone(), "F".repeat(64)),
        (original.subject.clone(), "é".repeat(32)),
    ] {
        let invalid = LocalSession { subject, key };
        assert!(invalid.restore_access().is_err());
        assert!(invalid.publish_application(directory.path()).is_err());
        assert!(!path(directory.path()).unwrap().exists());
    }
    assert_eq!(
        original.publish_application(Path::new(".")),
        Err(StorageError::InvalidDatabase)
    );
    assert_eq!(
        original.publish_application(&directory.path().join("..")),
        Err(StorageError::InvalidDatabase)
    );
    assert!(
        original
            .publish_application(&directory.path().join("missing"))
            .is_err()
    );
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn racing_different_sessions_have_one_winner_and_identical_deliveries_share_it() {
    for identical in [false, true] {
        let directory = TempDir::new().unwrap();
        let first = session();
        let second = if identical { first.clone() } else { session() };
        let barrier = Arc::new(Barrier::new(2));
        let left = directory.path().to_owned();
        let right = left.clone();
        let left_barrier = barrier.clone();
        let a = std::thread::spawn(move || {
            left_barrier.wait();
            first.publish_application(&left)
        });
        let b = std::thread::spawn(move || {
            barrier.wait();
            second.publish_application(&right)
        });
        let results = [a.join().unwrap(), b.join().unwrap()];
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == Ok(SessionPublication::Created))
                .count(),
            1
        );
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == Ok(SessionPublication::Identical))
                .count(),
            usize::from(identical)
        );
        assert_eq!(
            results
                .iter()
                .filter(|result| **result
                    == Err(StorageError::Rejected(CommandError {
                        code: ErrorCode::Conflict
                    })))
                .count(),
            usize::from(!identical)
        );
        assert!(
            LocalSession::read_application(directory.path())
                .unwrap()
                .is_some()
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}

#[test]
fn failures_before_and_after_publication_recover_the_same_session_without_partial_files() {
    for stage in [Stage::Prepared, Stage::Published, Stage::Durable] {
        let directory = TempDir::new().unwrap();
        let original = session();
        let result = original.publish_checked(directory.path(), |at| {
            if at == stage {
                Err(StorageError::Unavailable)
            } else {
                Ok(())
            }
        });
        let published = stage != Stage::Prepared;
        assert_eq!(
            result,
            Err(if published {
                StorageError::OutcomeUnknown
            } else {
                StorageError::Unavailable
            })
        );
        assert_eq!(
            LocalSession::read_application(directory.path())
                .unwrap()
                .is_some(),
            published
        );
        assert_eq!(
            fs::read_dir(directory.path()).unwrap().count(),
            usize::from(published)
        );
        assert_eq!(
            original.publish_application(directory.path()).unwrap(),
            if published {
                SessionPublication::Identical
            } else {
                SessionPublication::Created
            }
        );
        let restored = LocalSession::read_application(directory.path())
            .unwrap()
            .unwrap();
        assert!(restored.key == original.key && restored.subject == original.subject);
    }
}

#[tokio::test]
async fn a_restored_session_replays_the_original_grant_but_never_revives_a_revoked_key() {
    let directory = TempDir::new().unwrap();
    let database = directory.path().join("db");
    let storage = crate::Storage::open(database.clone()).await.unwrap();
    let original = Arc::new(PendingAccess::generate().unwrap());
    let owner = "11111111111111111111111111111111";
    let pending = original.clone();
    storage
        .timed_transact(move |ctx, clock| ctx.initialize_access(owner, [1; 16], &pending, clock))
        .await
        .unwrap();
    LocalSession::from_access(&original)
        .publish_application(directory.path())
        .unwrap();
    storage.shutdown().await.unwrap();
    let storage = crate::Storage::open(database.clone()).await.unwrap();
    let restored = Arc::new(
        LocalSession::read_application(directory.path())
            .unwrap()
            .unwrap()
            .restore_access()
            .unwrap(),
    );
    let pending = restored.clone();
    assert!(storage.timed_transact(move |ctx, clock| ctx.initialize_access(owner, [1;16], &pending, clock)).await.unwrap().replayed);
    let pending = restored.clone();
    storage
        .timed_transact(move |ctx, clock| {
            let other = PendingAccess::generate()?;
            ctx.issue_access(
                &pending.credential(),
                clock,
                &other,
                &GrantScope::Administration,
                None,
            )?;
            ctx.revoke_access(&other.credential(), clock, pending.subject())
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();
    let storage = crate::Storage::open(database).await.unwrap();
    assert!(matches!(
        storage
            .timed_transact(
                move |ctx, clock| ctx.initialize_access(owner, [1; 16], &restored, clock)
            )
            .await,
        Err(StorageError::Rejected(CommandError {
            code: ErrorCode::AccessDenied
        }))
    ));
    assert!(
        !storage
            .read(|ctx| ctx.initial_access_available())
            .await
            .unwrap()
    );
    storage.shutdown().await.unwrap();
}

#[cfg(unix)]
#[test]
fn symbolic_session_and_root_paths_are_rejected_without_touching_the_target() {
    use std::os::unix::fs::symlink;
    let directory = TempDir::new().unwrap();
    let target = directory.path().join("original");
    let original = session();
    let bytes = serde_json::to_vec(&original).unwrap();
    fs::write(&target, &bytes).unwrap();
    symlink(&target, path(directory.path()).unwrap()).unwrap();
    assert!(LocalSession::read_application(directory.path()).is_err());
    assert_eq!(
        original.publish_application(directory.path()),
        Err(StorageError::InvalidDatabase)
    );
    assert!(fs::read(&target).unwrap() == bytes);
    let alias = directory.path().join("alias");
    symlink(directory.path(), &alias).unwrap();
    assert_eq!(
        original.publish_application(&alias),
        Err(StorageError::InvalidDatabase)
    );
}
