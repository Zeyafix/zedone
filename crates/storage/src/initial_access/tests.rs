use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tempfile::TempDir;
use zedone_core::{
    access::{Clock, GrantScope},
    command::CommandResult,
};

use super::*;
use crate::{Stage, Storage, access::AccessKey};

const OWNER: &str = "11111111111111111111111111111111";
struct Now;
impl Clock for Now {
    fn now(&self) -> CommandResult<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_secs(100))
    }
}

async fn setup() -> (TempDir, Storage, Arc<PendingAccess>) {
    let directory = TempDir::new().unwrap();
    let storage = Storage::open(directory.path().join("db")).await.unwrap();
    (
        directory,
        storage,
        Arc::new(PendingAccess::generate().unwrap()),
    )
}

async fn initialize(
    storage: &Storage,
    pending: Arc<PendingAccess>,
) -> StorageResult<Execution<String>> {
    storage
        .timed_transact(move |ctx, clock| ctx.initialize_access(OWNER, [1; 16], &pending, clock))
        .await
}

async fn counts(storage: &Storage) -> [i64; 4] {
    storage
        .read(|ctx| {
            Ok([
                ctx.connection()
                    .query_row("SELECT count(*) FROM access_principals", [], |r| r.get(0))?,
                ctx.connection()
                    .query_row("SELECT count(*) FROM access_keys", [], |r| r.get(0))?,
                ctx.connection()
                    .query_row("SELECT count(*) FROM access_bootstrap", [], |r| r.get(0))?,
                ctx.connection().query_row(
                    "SELECT count(*) FROM command_results WHERE key=?1",
                    [KEY],
                    |r| r.get(0),
                )?,
            ])
        })
        .await
        .unwrap()
}

fn denied<T>(result: StorageResult<T>) {
    assert!(matches!(
        result,
        Err(StorageError::Rejected(CommandError {
            code: ErrorCode::AccessDenied
        }))
    ));
}

#[tokio::test]
async fn clean_startup_settings_survive_initialization_without_space_permissions_or_secret_receipts()
 {
    let (directory, storage, pending) = setup().await;
    storage
        .configure_backup_default(directory.path().join("backups"))
        .await
        .unwrap();
    storage.initialize_daily_backups().await.unwrap();
    storage.update_tick().await.unwrap();
    let metadata = |ctx: &mut ReadContext<'_>| -> StorageResult<Vec<(Vec<u8>, Vec<u8>)>> {
        Ok(ctx
            .connection()
            .prepare("SELECT key,result FROM command_results WHERE key!=?1 ORDER BY key")?
            .query_map([KEY], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?)
    };
    let before = storage.read(metadata).await.unwrap();
    assert!(
        storage
            .read(|ctx| ctx.initial_access_available())
            .await
            .unwrap()
    );
    let result = initialize(&storage, pending.clone()).await.unwrap();
    assert_eq!(
        result,
        Execution {
            result: pending.subject().into(),
            replayed: false
        }
    );
    assert_eq!(counts(&storage).await, [1, 1, 1, 1]);
    assert_eq!(storage.read(metadata).await.unwrap(), before);
    let p = pending.clone();
    storage
        .transact(move |ctx| {
            let grant = ctx
                .inspect_access(&p.credential(), &Now, p.subject())?
                .unwrap();
            assert!(matches!(grant.scope, GrantScope::Administration));
            assert!(!grant.revoked && grant.expires_at.is_none());
            assert!(!ctx.read().initial_access_available()?);
            let receipt = ctx.read().recorded(KEY)?.unwrap();
            assert!(!receipt.request.windows(32).any(|b| b == p.credential().0));
            assert!(!receipt.result.windows(32).any(|b| b == p.credential().0));
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn existing_documents_invitations_receipts_and_bootstrap_cannot_be_claimed() {
    for fixture in 0..5 {
        let (_directory, storage, pending) = setup().await;
        storage
            .transact(move |ctx| {
                match fixture {
                    0 => ctx.create_document("legacy")?,
                    1 => {
                        ctx.connection().execute(
                            "INSERT INTO pairing_invitations VALUES (?1,?2,100,600100,0,0)",
                            (OWNER, [1u8; 32].as_slice()),
                        )?;
                    }
                    2 => ctx.record(
                        b"old-user-command",
                        &RecordedCommand {
                            request: vec![1],
                            result: vec![2],
                        },
                    )?,
                    3 => ctx.record_internal(
                        b"\0zedone/internal/unknown/v1",
                        &RecordedCommand {
                            request: vec![1],
                            result: vec![2],
                        },
                    )?,
                    _ => ctx.bootstrap_access(&PendingAccess::generate()?)?,
                }
                Ok(())
            })
            .await
            .unwrap();
        let before = counts(&storage).await;
        assert!(
            !storage
                .read(|ctx| ctx.initial_access_available())
                .await
                .unwrap()
        );
        denied(initialize(&storage, pending).await);
        assert_eq!(counts(&storage).await, before);
        storage.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn failures_at_each_insert_poison_even_caught_errors_and_rollback_the_whole_grant() {
    for table in [
        "access_principals",
        "access_keys",
        "access_bootstrap",
        "command_results",
    ] {
        let (_directory, storage, pending) = setup().await;
        assert!(storage.transact(move |ctx| {
            ctx.connection().execute_batch(&format!("CREATE TEMP TRIGGER fail_setup BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT,'test failure'); END"))?;
            assert!(ctx.initialize_access(OWNER, [1;16], &pending, &Now).is_err());
            Ok(())
        }).await.is_err());
        assert_eq!(counts(&storage).await, [0, 0, 0, 0]);
        assert!(
            storage
                .read(|ctx| ctx.initial_access_available())
                .await
                .unwrap()
        );
    }
}

#[tokio::test]
async fn precommit_faults_rollback_and_unknown_commit_replays_after_reopen() {
    for stage in [
        Stage::AfterWork,
        Stage::AfterChanges,
        Stage::AfterResult,
        Stage::BeforeCommit,
        Stage::AfterCommit,
    ] {
        let (directory, storage, pending) = setup().await;
        let p = pending.clone();
        let result = storage
            .transact_checked(
                move |ctx| ctx.initialize_access(OWNER, [1; 16], &p, &Now),
                move |at| {
                    if at == stage {
                        Err(StorageError::Unavailable)
                    } else {
                        Ok(())
                    }
                },
            )
            .await;
        assert!(result.is_err());
        storage.shutdown().await.unwrap();
        let storage = Storage::open(directory.path().join("db")).await.unwrap();
        let committed = stage == Stage::AfterCommit;
        assert_eq!(
            counts(&storage).await,
            if committed {
                [1, 1, 1, 1]
            } else {
                [0, 0, 0, 0]
            }
        );
        if committed {
            assert_eq!(result, Err(StorageError::OutcomeUnknown));
        }
        assert_eq!(
            initialize(&storage, pending.clone()).await.unwrap(),
            Execution {
                result: pending.subject().into(),
                replayed: committed
            }
        );
        assert_eq!(counts(&storage).await, [1, 1, 1, 1]);
    }
}

#[tokio::test]
async fn concurrent_attempts_have_one_winner_and_changed_owner_or_id_cannot_borrow_a_receipt() {
    let (_directory, storage, first) = setup().await;
    let second = Arc::new(PendingAccess::generate().unwrap());
    let (a, b) = tokio::join!(
        initialize(&storage, first.clone()),
        initialize(&storage, second.clone())
    );
    let winner = match (a, b) {
        (Ok(_), denied_result) => {
            denied(denied_result);
            first
        }
        (denied_result, Ok(_)) => {
            denied(denied_result);
            second
        }
        _ => panic!("Expected exactly one initial administrator"),
    };
    assert_eq!(counts(&storage).await, [1, 1, 1, 1]);
    for (owner, id) in [
        ("22222222222222222222222222222222", [1; 16]),
        (OWNER, [2; 16]),
    ] {
        let p = winner.clone();
        assert_eq!(
            storage
                .transact(move |ctx| ctx.initialize_access(owner, id, &p, &Now))
                .await,
            Err(rejected(ErrorCode::CommandMismatch))
        );
    }
    assert!(initialize(&storage, winner).await.unwrap().replayed);
}

#[tokio::test]
async fn transfer_revoke_and_replace_never_restore_the_initial_key_or_reopen_bootstrap() {
    for replace in [false, true] {
        let (directory, storage, original) = setup().await;
        initialize(&storage, original.clone()).await.unwrap();
        let other = Arc::new(PendingAccess::generate().unwrap());
        let (a, b) = (original.clone(), other.clone());
        storage
            .transact(move |ctx| {
                ctx.issue_access(&a.credential(), &Now, &b, &GrantScope::Administration, None)?;
                if replace {
                    ctx.replace_access(
                        &b.credential(),
                        &Now,
                        a.subject(),
                        &AccessKey::generate()?,
                        &GrantScope::Administration,
                        None,
                    )
                } else {
                    ctx.revoke_access(&b.credential(), &Now, a.subject())
                }
            })
            .await
            .unwrap();
        storage.shutdown().await.unwrap();
        let storage = Storage::open(directory.path().join("db")).await.unwrap();
        let before = counts(&storage).await;
        denied(initialize(&storage, original.clone()).await);
        assert_eq!(
            initialize(&storage, other).await,
            Err(rejected(ErrorCode::CommandMismatch))
        );
        denied(
            storage
                .transact(|ctx| ctx.bootstrap_access(&PendingAccess::generate()?))
                .await,
        );
        assert_eq!(counts(&storage).await, before);
    }
}

#[tokio::test]
async fn invalid_binding_and_unavailable_clock_do_not_create_access() {
    let (_directory, storage, pending) = setup().await;
    for (owner, id) in [
        ("bad", [1; 16]),
        ("00000000000000000000000000000000", [1; 16]),
        (OWNER, [0; 16]),
    ] {
        let p = pending.clone();
        assert_eq!(
            storage
                .transact(move |ctx| ctx.initialize_access(owner, id, &p, &Now))
                .await,
            Err(rejected(ErrorCode::InvalidRequest))
        );
    }
    struct Unavailable;
    impl Clock for Unavailable {
        fn now(&self) -> CommandResult<SystemTime> {
            Err(CommandError {
                code: ErrorCode::Unavailable,
            })
        }
    }
    assert_eq!(
        storage
            .transact(move |ctx| ctx.initialize_access(OWNER, [1; 16], &pending, &Unavailable))
            .await,
        Err(rejected(ErrorCode::Unavailable))
    );
    assert_eq!(counts(&storage).await, [0, 0, 0, 0]);
}
