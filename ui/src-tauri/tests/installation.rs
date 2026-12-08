#![cfg(not(target_os = "android"))]
#![forbid(unsafe_code)]
use zedone_shell::installation::{
    arguments, check_http_port, data_directory, installation_root, parse_package,
};

#[test]
fn backup_default_is_next_to_the_executable_and_disjoint_between_channels() {
    let root = tempfile::tempdir().unwrap();
    let nightly = root.path().join("Nightly");
    let stable = root.path().join("Stable");
    std::fs::create_dir(&nightly).unwrap();
    std::fs::create_dir(&stable).unwrap();
    let next_to = |folder: &std::path::Path| {
        zedone_shell::installation::backup_directory(&folder.join("zedone-desktop.exe")).unwrap()
    };
    assert_eq!(
        next_to(&nightly),
        std::fs::canonicalize(&nightly).unwrap().join("Backups")
    );
    assert_ne!(next_to(&nightly), next_to(&stable));
    assert!(
        zedone_shell::installation::backup_directory(std::path::Path::new("zedone-desktop.exe"))
            .is_err()
    );
}

#[test]
fn channels_have_disjoint_data_and_origins_and_reject_overrides() {
    let root = tempfile::tempdir().unwrap();
    let nightly = parse_package("nightly", "0.1.0.1").unwrap().unwrap();
    let stable = parse_package("stable", "0.1.0.1").unwrap().unwrap();
    assert_ne!(nightly.identity.app_id, stable.identity.app_id);
    assert_ne!(nightly.identity.http_port, stable.identity.http_port);
    let nightly_root = root.path().join("Personal boards");
    let stable_root = root.path().join("Work boards");
    std::fs::create_dir(&nightly_root).unwrap();
    std::fs::create_dir(&stable_root).unwrap();
    std::fs::write(
        nightly_root.join("installation.ini"),
        "[Package]\r\nChannel=nightly\r\nVersion=0.1.0.1\r\n",
    )
    .unwrap();
    let exe = nightly_root.join("zedone-desktop.exe");
    assert_eq!(
        installation_root(&exe, &nightly).unwrap(),
        std::fs::canonicalize(&nightly_root).unwrap()
    );
    assert!(installation_root(&exe, &stable).is_err());
    assert!(installation_root(&stable_root.join("zedone-desktop.exe"), &stable).is_err());
    let nightly_path = data_directory(&nightly_root).unwrap();
    let stable_path = data_directory(&stable_root).unwrap();
    assert_eq!(nightly_path, nightly_root.join("Data"));
    assert_ne!(nightly_path, stable_path);
    assert!(data_directory(std::path::Path::new("relative")).is_err());
    assert!(
        arguments(
            &["--data-directory".into(), stable_path.into()],
            &nightly_root
        )
        .is_err()
    );
    assert!(arguments(&["--control".into(), "stop".into()], &nightly_root).is_ok());
    assert!(arguments(&["--control".into(), "invalid".into()], &nightly_root).is_err());
    assert!(arguments(&[], &nightly_root).is_ok());
    assert!(arguments(&["--no-browser".into()], &nightly_root).is_ok());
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
