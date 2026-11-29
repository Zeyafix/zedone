#![cfg(not(target_os = "android"))]
#![forbid(unsafe_code)]
use zedone_shell::installation::{arguments, check_http_port, data_directory, parse_package};

#[test]
fn channels_have_disjoint_data_and_origins_and_reject_overrides() {
    let root = tempfile::tempdir().unwrap();
    let nightly = parse_package("nightly", "0.1.0.1").unwrap().unwrap();
    let stable = parse_package("stable", "0.1.0.1").unwrap().unwrap();
    assert_ne!(nightly.identity.app_id, stable.identity.app_id);
    assert_ne!(nightly.identity.http_port, stable.identity.http_port);
    let nightly_path = data_directory(root.path(), &nightly).unwrap();
    let stable_path = data_directory(root.path(), &stable).unwrap();
    assert_ne!(nightly_path, stable_path);
    assert!(data_directory(std::path::Path::new("relative"), &nightly).is_err());
    assert!(
        arguments(
            &["--data-directory".into(), stable_path.into()],
            &nightly,
            root.path()
        )
        .is_err()
    );
    assert!(arguments(&["--control".into(), "stop".into()], &nightly, root.path()).is_ok());
    assert!(
        arguments(
            &["--control".into(), "invalid".into()],
            &nightly,
            root.path()
        )
        .is_err()
    );
    assert!(arguments(&[], &nightly, root.path()).is_ok());
    check_http_port(&nightly_path, &nightly).unwrap();
    let bytes = std::fs::read(nightly_path.join("zedone.http.json")).unwrap();
    check_http_port(&nightly_path, &nightly).unwrap();
    assert_eq!(
        std::fs::read(nightly_path.join("zedone.http.json")).unwrap(),
        bytes
    );
    assert!(check_http_port(&nightly_path, &stable).is_err());
    assert!(!nightly_path.join("zedone.sqlite").exists());
    assert_eq!(
        std::fs::read(nightly_path.join("zedone.http.json")).unwrap(),
        bytes
    );
}

#[test]
fn incomplete_unknown_or_ambiguous_package_versions_refuse_to_start() {
    assert!(parse_package("", "").unwrap().is_none());
    for (channel, version) in [
        ("", "0.1.0.1"),
        ("nightly", ""),
        ("other", "0.1.0.1"),
        ("nightly", "0.1.0"),
        ("stable", "0.1.0.65536"),
        ("stable", "0.01.0.1"),
        ("stable", "0.1.0.+1"),
    ] {
        assert!(parse_package(channel, version).is_err());
    }
}

#[cfg(windows)]
#[test]
fn update_exclusive_handle_prevents_all_hosts_and_is_reacquired_after_drop() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    use zedone_shell::instance::Instance;
    let root = tempfile::tempdir().unwrap();
    let instance = Instance::acquire(root.path()).unwrap();
    let path = root.path().join("zedone.update.lock");
    assert!(
        OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .is_err()
    );
    drop(instance);
    let installer = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(Instance::acquire(root.path()).is_err());
    assert!(!root.path().join("zedone.sqlite").exists());
    drop(installer);
    assert!(Instance::acquire(root.path()).is_ok());
}
