#![cfg(not(target_os = "android"))]
#![forbid(unsafe_code)]
use std::{ffi::OsString, path::Path, sync::Arc};
use zedone_core::spaces::SpaceStore;
use zedone_storage::{Storage, access::PendingAccess};

async fn seed(directory: &Path) {
    std::fs::create_dir_all(directory).unwrap();
    let db = Storage::open(directory.join("zedone.sqlite"))
        .await
        .unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    db.transact(move |ctx| {
        ctx.bootstrap_access(&access)?;
        ctx.create_space(&"1".repeat(32), "До удаления", access.subject())?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    db.shutdown().await.unwrap();
    std::fs::write(directory.join("manual-export.bin"), b"manual").unwrap();
}
fn text(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.starts_with(&[0xff, 0xfe]));
    String::from_utf16(
        &bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect::<Vec<_>>(),
    )
    .unwrap()
}
fn preview(path: &Path, working: &str, copies: &str) -> Vec<OsString> {
    vec![
        "--cleanup-preview".into(),
        working.into(),
        copies.into(),
        "--result".into(),
        path.into(),
    ]
}

#[tokio::test]
async fn installer_preview_cancel_explicit_ack_and_saved_request_replay_use_the_shared_plan() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    seed(&data).await;
    let initial = root.path().join("initial.ini");
    zedone_shell::installation::cleanup::run(&data, &preview(&initial, "1", "0"))
        .await
        .unwrap();
    let review = text(&initial);
    assert!(review.contains("Phase=prepared"));
    assert!(review.contains("Working=1"));
    assert!(review.contains("Copies=0"));
    assert!(data.join("zedone.sqlite").is_file());
    let no_ack = vec![
        "--cleanup-confirm".into(),
        initial.clone().into_os_string(),
        "--result".into(),
        root.path().join("no-ack.ini").into_os_string(),
    ];
    assert!(
        zedone_shell::installation::cleanup::run(&data, &no_ack)
            .await
            .is_err()
    );
    assert!(data.join("zedone.sqlite").is_file());
    let cancelled = root.path().join("cancelled.ini");
    zedone_shell::installation::cleanup::run(
        &data,
        &[
            "--cleanup-cancel".into(),
            initial.clone().into_os_string(),
            "--result".into(),
            cancelled.clone().into_os_string(),
        ],
    )
    .await
    .unwrap();
    assert!(text(&cancelled).contains("Phase=cancelled"));
    let next = root.path().join("next.ini");
    zedone_shell::installation::cleanup::run(&data, &preview(&next, "1", "0"))
        .await
        .unwrap();
    let result = root.path().join("applied.ini");
    let mut args = vec![
        "--cleanup-confirm".into(),
        next.clone().into_os_string(),
        "--acknowledge-final-loss".into(),
        "--result".into(),
        result.clone().into_os_string(),
    ];
    zedone_shell::installation::cleanup::run(&data, &args)
        .await
        .unwrap();
    assert!(text(&result).contains("Phase=completed"));
    assert!(!data.join("zedone.sqlite").exists());
    let cached = std::fs::read(next.with_file_name("next.ini.apply.json")).unwrap();
    args[4] = root.path().join("replayed.ini").into_os_string();
    zedone_shell::installation::cleanup::run(&data, &args)
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(next.with_file_name("next.ini.apply.json")).unwrap(),
        cached
    );
    assert!(!data.join("zedone.sqlite").exists());
    assert_eq!(
        std::fs::read(data.join("manual-export.bin")).unwrap(),
        b"manual"
    );
    let backup_review = root.path().join("backup.ini");
    zedone_shell::installation::cleanup::run(&data, &preview(&backup_review, "0", "1"))
        .await
        .unwrap();
    zedone_shell::installation::cleanup::run(
        &data,
        &[
            "--cleanup-confirm".into(),
            backup_review.into_os_string(),
            "--acknowledge-final-loss".into(),
            "--result".into(),
            root.path().join("backup-result.ini").into_os_string(),
        ],
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_dir(data.join("zedone.sqlite.backups"))
            .unwrap()
            .count(),
        0
    );
}

#[tokio::test]
async fn existing_outputs_invalid_flags_and_changed_review_cannot_overwrite_or_broaden_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    seed(&data).await;
    let output = root.path().join("owned.txt");
    std::fs::write(&output, b"keep").unwrap();
    assert!(
        zedone_shell::installation::cleanup::run(&data, &preview(&output, "1", "1"))
            .await
            .is_err()
    );
    assert_eq!(std::fs::read(&output).unwrap(), b"keep");
    assert!(
        zedone_shell::installation::cleanup::run(
            &data,
            &preview(&root.path().join("none.ini"), "0", "0")
        )
        .await
        .is_err()
    );
    assert!(
        zedone_shell::installation::cleanup::run(
            &data,
            &preview(&root.path().join("bad.ini"), "true", "1")
        )
        .await
        .is_err()
    );
    let review = root.path().join("review.ini");
    zedone_shell::installation::cleanup::run(&data, &preview(&review, "1", "0"))
        .await
        .unwrap();
    let changed = text(&review)
        .replace("Working=1", "Working=0")
        .replace("Copies=0", "Copies=1");
    let mut encoded = vec![0xff, 0xfe];
    for unit in changed.encode_utf16() {
        encoded.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&review, encoded).unwrap();
    zedone_shell::installation::cleanup::run(
        &data,
        &[
            "--cleanup-confirm".into(),
            review.into_os_string(),
            "--acknowledge-final-loss".into(),
            "--result".into(),
            root.path().join("done.ini").into_os_string(),
        ],
    )
    .await
    .unwrap();
    assert!(!data.join("zedone.sqlite").exists());
    assert!(
        std::fs::read_dir(data.join("zedone.sqlite.backups"))
            .unwrap()
            .next()
            .is_some()
    );
    assert_eq!(
        std::fs::read(data.join("manual-export.bin")).unwrap(),
        b"manual"
    );
}

#[test]
fn installed_cleanup_arguments_keep_the_compiled_channel_directory_and_require_explicit_ack() {
    let root = tempfile::tempdir().unwrap();
    let package = zedone_shell::installation::parse_package("nightly", "0.1.0.2")
        .unwrap()
        .unwrap();
    let args = preview(&root.path().join("plan.ini"), "1", "1");
    let wrapped = zedone_shell::installation::arguments(&args, &package, root.path()).unwrap();
    assert_eq!(
        wrapped[1],
        zedone_shell::installation::data_directory(root.path(), &package)
            .unwrap()
            .into_os_string()
    );
    assert!(
        zedone_shell::installation::arguments(
            &[
                "--cleanup-confirm".into(),
                "plan.ini".into(),
                "--result".into(),
                "out.ini".into()
            ],
            &package,
            root.path()
        )
        .is_err()
    );
    assert!(
        zedone_shell::installation::arguments(
            &[
                "--data-directory".into(),
                "foreign".into(),
                "--cleanup-inspect".into(),
                "--result".into(),
                "out.ini".into()
            ],
            &package,
            root.path()
        )
        .is_err()
    );
}
