use super::*;
use crate::{Storage, access::PendingAccess};
use zedone_core::installation_setup::{SetupCommand, SetupPhase};

#[tokio::test]
async fn delivery_faults_reopen_with_original_identity_and_owner_only_retry() {
    for boundary in [
        DeliveryStage::Pending,
        DeliveryStage::Committed,
        DeliveryStage::Published,
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("zedone.sqlite");
        let db = Storage::open(&path).await.unwrap();
        let mut engine = Emergency::open(path.clone()).unwrap();
        let owner = engine.owner_session().unwrap().key;
        let delegate = random_key().unwrap();
        let version = engine
            .execute(&owner, [10; 16], MaintenanceCommand::Inspect {}, false)
            .unwrap()
            .result
            .version;
        engine
            .execute(
                &owner,
                [11; 16],
                MaintenanceCommand::IssueAccess {
                    label: "Recovery agent".into(),
                    verifier: key_verifier(&delegate).unwrap(),
                    writable: true,
                    expires_ms: None,
                    expected: version,
                },
                false,
            )
            .unwrap();
        let initial = engine
            .execute_setup(Some(&db), &owner, [1; 16], SetupCommand::Inspect {})
            .await
            .unwrap()
            .result;
        assert!(
            engine
                .execute_setup(Some(&db), &delegate, [1; 16], SetupCommand::Inspect {})
                .await
                .is_err()
        );
        let command = SetupCommand::Initialize {
            expected: initial.version,
            confirmed: true,
        };
        assert!(
            engine
                .setup_checked(Some(&db), &owner, [2; 16], command.clone(), move |stage| {
                    if stage == boundary {
                        Err(StorageError::OutcomeUnknown)
                    } else {
                        Ok(())
                    }
                })
                .await
                .is_err()
        );
        let pending = engine
            .execute_setup(Some(&db), &owner, [3; 16], SetupCommand::Inspect {})
            .await
            .unwrap()
            .result;
        assert_eq!(pending.phase, SetupPhase::Pending);
        db.shutdown().await.unwrap();
        drop(engine);
        let db = Storage::open(&path).await.unwrap();
        let engine = Emergency::open(path).unwrap();
        assert!(
            engine
                .execute_setup(Some(&db), &delegate, [2; 16], command.clone())
                .await
                .is_err()
        );
        let finished = engine
            .execute_setup(Some(&db), &owner, [2; 16], command)
            .await
            .unwrap();
        assert_eq!(finished.result.phase, SetupPhase::Initialized);
        assert_eq!(finished.result.subject, pending.subject);
        assert_eq!(finished.replayed, boundary != DeliveryStage::Pending);
        let session = LocalSession::read_application(root.path())
            .unwrap()
            .unwrap();
        assert!(
            !fs::read_to_string(engine.directory.join("state.json"))
                .unwrap()
                .contains(&session.key)
        );
        db.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn damaged_delivery_binding_never_opens_a_new_grant() {
    for damage in 0..8 {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("zedone.sqlite");
        let db = Storage::open(&path).await.unwrap();
        let engine = Emergency::open(path.clone()).unwrap();
        let key = engine.owner_session().unwrap().key;
        let before = engine
            .execute_setup(Some(&db), &key, [1; 16], SetupCommand::Inspect {})
            .await
            .unwrap()
            .result;
        let command = SetupCommand::Initialize {
            expected: before.version,
            confirmed: true,
        };
        assert!(
            engine
                .setup_checked(Some(&db), &key, [2; 16], command.clone(), |_| Err(
                    StorageError::Unavailable
                ))
                .await
                .is_err()
        );
        let mut state = engine.load().unwrap();
        let Some(Journal::Pending { binding, session }) = &mut state.setup else {
            panic!("missing pending");
        };
        let original_session = session.clone();
        match damage {
            0 => binding.owner = "a".repeat(32),
            1 => binding.epoch = Some([7; 32]),
            2 => binding.subject = "b".repeat(32),
            3 => binding.verifier = [8; 32],
            4 => session.key = random_key().unwrap(),
            5 => state.setup = None,
            6 => {
                LocalSession::from_access(&PendingAccess::generate().unwrap())
                    .publish_application(root.path())
                    .unwrap();
            }
            _ => fs::write(root.path().join("local-session.json"), b"broken").unwrap(),
        }
        engine.store(&state).unwrap();
        drop(engine);
        let engine = Emergency::open(path).unwrap();
        let view = engine
            .execute_setup(Some(&db), &key, [3; 16], SetupCommand::Inspect {})
            .await
            .unwrap()
            .result;
        assert_eq!(view.phase, SetupPhase::Blocked, "damage {damage}");
        assert!(
            engine
                .execute_setup(Some(&db), &key, [2; 16], command)
                .await
                .is_err()
        );
        assert!(db.read(|ctx| ctx.initial_access_available()).await.unwrap());
        assert!(
            !serde_json::to_string(&view)
                .unwrap()
                .contains(&original_session.key)
        );
        db.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn revoked_or_replaced_key_is_never_published_by_pending_delivery() {
    use crate::access::AccessKey;
    use zedone_core::access::GrantScope;
    for replace in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("zedone.sqlite");
        let db = Storage::open(&path).await.unwrap();
        let engine = Emergency::open(path).unwrap();
        let key = engine.owner_session().unwrap().key;
        let before = engine
            .execute_setup(Some(&db), &key, [1; 16], SetupCommand::Inspect {})
            .await
            .unwrap()
            .result;
        let command = SetupCommand::Initialize {
            expected: before.version,
            confirmed: true,
        };
        assert!(
            engine
                .setup_checked(Some(&db), &key, [2; 16], command.clone(), |stage| {
                    if stage == DeliveryStage::Committed {
                        Err(StorageError::Unavailable)
                    } else {
                        Ok(())
                    }
                })
                .await
                .is_err()
        );
        let Some(Journal::Pending { session, .. }) = engine.load().unwrap().setup else {
            panic!("missing pending");
        };
        let original = session.restore_access().unwrap();
        let other = PendingAccess::generate().unwrap();
        db.timed_transact(move |ctx, clock| {
            assert!(
                ctx.revoke_access(&original.credential(), clock, original.subject())
                    .is_err()
            );
            Ok(())
        })
        .await
        .unwrap_err();
        let original = session.restore_access().unwrap();
        db.timed_transact(move |ctx, clock| {
            ctx.issue_access(
                &original.credential(),
                clock,
                &other,
                &GrantScope::Administration,
                None,
            )?;
            if replace {
                ctx.replace_access(
                    &other.credential(),
                    clock,
                    original.subject(),
                    &AccessKey::generate()?,
                    &GrantScope::Administration,
                    None,
                )
            } else {
                ctx.revoke_access(&other.credential(), clock, original.subject())
            }
        })
        .await
        .unwrap();
        assert!(
            engine
                .execute_setup(Some(&db), &key, [2; 16], command)
                .await
                .is_err()
        );
        assert!(
            LocalSession::read_application(root.path())
                .unwrap()
                .is_none()
        );
        assert!(!db.read(|ctx| ctx.initial_access_available()).await.unwrap());
        db.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn pending_survives_reopen_and_can_be_cancelled_only_before_commit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zedone.sqlite");
    let db = Storage::open(&path).await.unwrap();
    let engine = Emergency::open(path.clone()).unwrap();
    let key = engine.owner_session().unwrap().key;
    let inspect = SetupCommand::Inspect {};
    let initial = engine
        .execute_setup(Some(&db), &key, [1; 16], inspect.clone())
        .await
        .unwrap()
        .result;
    assert_eq!(initial.phase, SetupPhase::Available);
    assert!(
        engine
            .execute_setup(Some(&db), &"1".repeat(64), [1; 16], inspect.clone())
            .await
            .is_err()
    );

    let mut state = engine.load().unwrap();
    let pending = PendingAccess::generate().unwrap();
    let session = LocalSession::from_access(&pending);
    let binding = Binding {
        owner: state.identity.clone(),
        epoch: state.current_epoch,
        id: [2; 16],
        expected: initial.version,
        subject: session.subject.clone(),
        verifier: pending.registration_verifier().0,
    };
    state.setup = Some(Journal::Pending {
        binding,
        session: session.clone(),
    });
    engine.store(&state).unwrap();
    drop(engine);
    let engine = Emergency::open(path).unwrap();
    let waiting = engine
        .execute_setup(Some(&db), &key, [3; 16], inspect.clone())
        .await
        .unwrap()
        .result;
    assert_eq!(waiting.phase, SetupPhase::Pending);
    let cancel = SetupCommand::Cancel {
        expected: waiting.version,
        initialization: [2; 16],
    };
    assert_eq!(
        engine
            .execute_setup(Some(&db), &key, [4; 16], cancel.clone())
            .await
            .unwrap()
            .result
            .phase,
        SetupPhase::Available
    );
    assert!(
        engine
            .execute_setup(Some(&db), &key, [4; 16], cancel)
            .await
            .unwrap()
            .replayed
    );
    assert!(
        !fs::read_to_string(engine.directory.join("state.json"))
            .unwrap()
            .contains(&session.key)
    );
    let initialize = SetupCommand::Initialize {
        expected: initial.version,
        confirmed: true,
    };
    assert!(
        engine
            .execute_setup(Some(&db), &key, [2; 16], initialize)
            .await
            .is_err()
    );
    let current = engine
        .execute_setup(Some(&db), &key, [5; 16], inspect.clone())
        .await
        .unwrap()
        .result;
    let initialize = SetupCommand::Initialize {
        expected: current.version,
        confirmed: true,
    };
    let first = engine
        .execute_setup(Some(&db), &key, [6; 16], initialize.clone())
        .await
        .unwrap();
    assert!(!first.replayed);
    assert_eq!(first.result.phase, SetupPhase::Initialized);
    let saved = LocalSession::read_application(root.path())
        .unwrap()
        .unwrap();
    assert!(
        !fs::read_to_string(engine.directory.join("state.json"))
            .unwrap()
            .contains(&saved.key)
    );
    assert!(
        engine
            .execute_setup(Some(&db), &key, [6; 16], initialize.clone())
            .await
            .unwrap()
            .replayed
    );
    let cancel = SetupCommand::Cancel {
        expected: first.result.version,
        initialization: [6; 16],
    };
    assert!(
        engine
            .execute_setup(Some(&db), &key, [7; 16], cancel)
            .await
            .is_err()
    );
    fs::remove_file(root.path().join("local-session.json")).unwrap();
    assert!(
        engine
            .execute_setup(Some(&db), &key, [6; 16], initialize)
            .await
            .is_err()
    );
    assert_eq!(
        engine
            .execute_setup(Some(&db), &key, [8; 16], inspect.clone())
            .await
            .unwrap()
            .result
            .phase,
        SetupPhase::Initialized
    );
    let mut state = engine.load().unwrap();
    state.setup = None;
    engine.store(&state).unwrap();
    assert_eq!(
        engine
            .execute_setup(Some(&db), &key, [9; 16], inspect)
            .await
            .unwrap()
            .result
            .phase,
        SetupPhase::Blocked
    );
    db.shutdown().await.unwrap();
}

#[cfg(not(target_os = "android"))]
#[tokio::test]
#[ignore]
async fn setup_child_exits_at_durable_boundary() {
    let Some(root) = std::env::var_os("ZEDONE_SETUP_CHILD_ROOT") else {
        return;
    };
    let boundary = std::env::var("ZEDONE_SETUP_CHILD_BOUNDARY").unwrap();
    let path = PathBuf::from(root).join("zedone.sqlite");
    let db = Storage::open(&path).await.unwrap();
    let engine = Emergency::open(path).unwrap();
    let key = engine.owner_session().unwrap().key;
    let view = engine
        .execute_setup(Some(&db), &key, [1; 16], SetupCommand::Inspect {})
        .await
        .unwrap()
        .result;
    let command = SetupCommand::Initialize {
        expected: view.version,
        confirmed: true,
    };
    engine
        .setup_checked(Some(&db), &key, [2; 16], command, move |stage| {
            if matches!(
                (stage, boundary.as_str()),
                (DeliveryStage::Pending, "pending")
                    | (DeliveryStage::Committed, "committed")
                    | (DeliveryStage::Published, "published")
            ) {
                std::process::exit(75);
            }
            Ok(())
        })
        .await
        .unwrap();
    panic!("exit boundary was not reached");
}

#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn restart_delivers_the_same_administrator_after_each_process_exit() {
    for stage in ["pending", "committed", "published"] {
        let root = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "emergency::setup::tests::setup_child_exits_at_durable_boundary",
            ])
            .env("ZEDONE_SETUP_CHILD_ROOT", root.path())
            .env("ZEDONE_SETUP_CHILD_BOUNDARY", stage)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(75));
        let path = root.path().join("zedone.sqlite");
        let db = Storage::open(&path).await.unwrap();
        let engine = Emergency::open(path).unwrap();
        let key = engine.owner_session().unwrap().key;
        let pending = engine
            .execute_setup(Some(&db), &key, [3; 16], SetupCommand::Inspect {})
            .await
            .unwrap()
            .result;
        assert_eq!(pending.phase, SetupPhase::Pending);
        let id = pending.initialization.unwrap().0;
        let command = SetupCommand::Initialize {
            expected: pending.pending_expected.unwrap(),
            confirmed: true,
        };
        assert!(
            engine
                .execute_setup(Some(&db), &key, [4; 16], command.clone())
                .await
                .is_err()
        );
        if stage != "pending" {
            let cancel = SetupCommand::Cancel {
                expected: pending.version,
                initialization: id,
            };
            assert!(
                engine
                    .execute_setup(Some(&db), &key, [5; 16], cancel)
                    .await
                    .is_err()
            );
        }
        let finished = engine
            .execute_setup(Some(&db), &key, id, command.clone())
            .await
            .unwrap();
        assert_eq!(finished.result.phase, SetupPhase::Initialized);
        assert_eq!(finished.result.subject, pending.subject);
        assert_eq!(finished.replayed, stage != "pending");
        assert!(
            engine
                .execute_setup(Some(&db), &key, id, command)
                .await
                .unwrap()
                .replayed
        );
        db.shutdown().await.unwrap();
    }
}
