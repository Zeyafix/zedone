use super::*;

fn paths(names: &[&[&str]]) -> Vec<Vec<String>> {
    names
        .iter()
        .map(|p| p.iter().map(|s| (*s).into()).collect())
        .collect()
}
fn capture(root: &Path, names: &[&[&str]]) -> StorageResult<FileManifest> {
    FileManifest::capture(root, &paths(names), ManifestLimits::default())
}

#[test]
fn exact_files_are_sorted_and_hashed_without_touching_unselected_data() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("state")).unwrap();
    fs::write(root.join("state/database.sqlite"), b"local state").unwrap();
    fs::write(root.join("owner.json"), b"local owner").unwrap();
    fs::write(root.join("manual-export.bin"), b"export").unwrap();
    fs::write(root.join("foreign.txt"), b"foreign").unwrap();
    let manifest = capture(root, &[&["state", "database.sqlite"], &["owner.json"]]).unwrap();
    assert_eq!(manifest.files().len(), 2);
    assert_eq!(manifest.files()[0].relative(), ["owner.json"]);
    assert_eq!(manifest.total_bytes(), 22);
    assert_eq!(manifest.files()[0].bytes(), 11);
    assert_eq!(
        manifest.files()[0].sha256(),
        <[u8; 32]>::from(Sha256::digest(b"local owner"))
    );
    manifest.verify().unwrap();
    fs::write(root.join("new-file.txt"), b"new unrelated data").unwrap();
    manifest.verify().unwrap();
    drop(manifest);
    for (name, content) in [
        ("state/database.sqlite", b"local state".as_slice()),
        ("owner.json", b"local owner".as_slice()),
        ("manual-export.bin", b"export".as_slice()),
        ("foreign.txt", b"foreign".as_slice()),
        ("new-file.txt", b"new unrelated data".as_slice()),
    ] {
        assert_eq!(fs::read(root.join(name)).unwrap(), content);
    }
}

#[test]
fn empty_selection_and_zero_length_files_need_no_cleanup_or_hidden_copy() {
    let dir = tempfile::tempdir().unwrap();
    let limits = ManifestLimits {
        max_files: 0,
        max_file_bytes: 0,
        max_total_bytes: 0,
    };
    let empty = FileManifest::capture(dir.path(), &[], limits).unwrap();
    assert!(empty.files().is_empty());
    assert_eq!(empty.total_bytes(), 0);
    empty.verify().unwrap();
    drop(empty);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    fs::write(dir.path().join("empty"), []).unwrap();
    let zero = FileManifest::capture(
        dir.path(),
        &paths(&[&["empty"]]),
        ManifestLimits {
            max_files: 1,
            ..limits
        },
    )
    .unwrap();
    assert_eq!(
        zero.files()[0].sha256(),
        <[u8; 32]>::from(Sha256::digest([]))
    );
    zero.verify().unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn bytes_changed_at_the_same_size_are_stale_and_missing_or_retyped_files_fail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data");
    fs::write(&path, b"old").unwrap();
    let manifest = capture(dir.path(), &[&["data"]]).unwrap();
    fs::write(&path, b"new").unwrap();
    assert_eq!(manifest.verify().unwrap_err(), stale());
    assert_eq!(fs::read(&path).unwrap(), b"new");
    fs::remove_file(&path).unwrap();
    assert!(manifest.verify().is_err());
    assert!(!path.exists());
    fs::create_dir(&path).unwrap();
    assert!(manifest.verify().is_err());
    assert!(path.is_dir());
}

#[test]
fn unsafe_paths_aliases_and_file_directory_overlaps_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("state.json"), b"keep").unwrap();
    for unsafe_names in [
        vec![],
        vec![".."],
        vec!["."],
        vec!["../outside"],
        vec!["/outside"],
        vec!["a\\b"],
        vec!["C:outside"],
        vec!["a:b"],
        vec!["state.json."],
        vec!["state.json "],
        vec!["NUL.json"],
        vec!["com1"],
        vec!["lPt9.bin"],
        vec!["CON"],
        vec!["a\0b"],
        vec!["x"; 17],
    ] {
        let selected = vec![unsafe_names.iter().map(|s| (*s).into()).collect()];
        assert!(FileManifest::capture(dir.path(), &selected, ManifestLimits::default()).is_err());
    }
    for selected in [
        vec![vec!["x".repeat(181)]],
        paths(&[&["state.json"], &["state.json"]]),
        paths(&[&["state.json"], &["STATE.JSON"]]),
        paths(&[&["state.json"], &["STATE.JSON", "child"]]),
    ] {
        assert!(FileManifest::capture(dir.path(), &selected, ManifestLimits::default()).is_err());
    }
    assert_eq!(fs::read(dir.path().join("state.json")).unwrap(), b"keep");
}

#[test]
fn relative_and_parent_roots_and_malformed_tree_capabilities_fail() {
    for root in [
        ".",
        "relative",
        "saf-",
        "saf-a",
        "saf-zz",
        "saf-aa/sub",
        "saf-aa\\sub",
    ] {
        assert!(FileManifest::capture(Path::new(root), &[], ManifestLimits::default()).is_err());
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(capture(&dir.path().join(".."), &[]).is_err());
    assert!(capture(&dir.path().join("missing"), &[]).is_err());
    fs::write(dir.path().join("file"), b"file").unwrap();
    assert!(capture(&dir.path().join("file"), &[]).is_err());
    assert!(capture(dir.path(), &[&["file", "child"]]).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn limits_reject_overflow_without_mutation_and_allow_exact_byte_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let contents = vec![0x73; 65537];
    fs::write(dir.path().join("large"), &contents).unwrap();
    fs::write(dir.path().join("small"), b"s").unwrap();
    let both = paths(&[&["large"], &["small"]]);
    let limits = ManifestLimits {
        max_files: 2,
        max_file_bytes: 65537,
        max_total_bytes: 65538,
    };
    let exact = FileManifest::capture(dir.path(), &both, limits).unwrap();
    assert_eq!(exact.total_bytes(), 65538);
    exact.verify().unwrap();
    for denied in [
        ManifestLimits {
            max_files: 1,
            ..limits
        },
        ManifestLimits {
            max_file_bytes: 65536,
            ..limits
        },
        ManifestLimits {
            max_total_bytes: 65537,
            ..limits
        },
        ManifestLimits {
            max_files: usize::MAX,
            ..limits
        },
        ManifestLimits {
            max_file_bytes: u64::MAX,
            ..limits
        },
        ManifestLimits {
            max_total_bytes: u64::MAX,
            ..limits
        },
    ] {
        assert_eq!(
            FileManifest::capture(dir.path(), &both, denied).unwrap_err(),
            StorageError::Unavailable
        );
    }
    assert_eq!(fs::read(dir.path().join("large")).unwrap(), contents);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn a_missing_later_file_returns_no_partial_manifest_or_side_effects() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a"), b"keep").unwrap();
    assert!(capture(dir.path(), &[&["a"], &["z-missing"]]).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(fs::read(dir.path().join("a")).unwrap(), b"keep");
    let root = dir.path().join("Копии ё🙂");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("data"), b"unicode root").unwrap();
    capture(&root, &[&["data"]]).unwrap().verify().unwrap();
}

#[cfg(unix)]
#[test]
fn symlink_roots_intermediate_directories_and_files_are_never_followed() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    fs::write(foreign.path().join("data"), b"foreign").unwrap();
    symlink(foreign.path(), dir.path().join("link")).unwrap();
    symlink(foreign.path().join("data"), dir.path().join("data")).unwrap();
    assert!(capture(&dir.path().join("link"), &[&["data"]]).is_err());
    assert!(capture(dir.path(), &[&["link", "data"]]).is_err());
    assert!(capture(dir.path(), &[&["data"]]).is_err());
    fs::remove_file(dir.path().join("data")).unwrap();
    fs::write(dir.path().join("data"), b"foreign").unwrap();
    let manifest = capture(dir.path(), &[&["data"]]).unwrap();
    fs::remove_file(dir.path().join("data")).unwrap();
    symlink(foreign.path().join("data"), dir.path().join("data")).unwrap();
    assert!(manifest.verify().is_err());
    assert_eq!(fs::read(foreign.path().join("data")).unwrap(), b"foreign");
}

#[cfg(windows)]
#[test]
fn windows_junction_roots_and_replaced_directories_are_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let original = dir.path().join("files");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("data"), b"same").unwrap();
    fs::write(foreign.path().join("data"), b"same").unwrap();
    let manifest = capture(dir.path(), &[&["files", "data"]]).unwrap();
    let saved = dir.path().join("saved");
    fs::rename(&original, &saved).unwrap();
    let result = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "New-Item -ItemType Junction -Path $env:ZEDONE_CLEANUP_TEST_LINK -Target $env:ZEDONE_CLEANUP_TEST_TARGET -ErrorAction Stop | Out-Null"])
        .env("ZEDONE_CLEANUP_TEST_LINK", &original)
        .env("ZEDONE_CLEANUP_TEST_TARGET", foreign.path())
        .output().unwrap();
    assert!(
        result.status.success(),
        "Could not create the test junction"
    );
    let root_denied = capture(&original, &[&["data"]]).is_err();
    let parent_denied = capture(dir.path(), &[&["files", "data"]]).is_err();
    let replacement_denied = manifest.verify().is_err();
    fs::remove_dir(&original).unwrap();
    fs::rename(&saved, &original).unwrap();
    assert!(root_denied && parent_denied && replacement_denied);
    manifest.verify().unwrap();
    assert_eq!(fs::read(foreign.path().join("data")).unwrap(), b"same");
}

#[test]
fn saf_uses_only_bounded_reads_and_rechecks_changed_bytes() {
    let _tree_guard = backup_io::TREE_TEST_LOCK.lock().unwrap();
    use crate::backup_io::{TreeBackend, TreeReply, TreeRequest};
    use std::sync::{Arc, Mutex};
    struct Tree {
        bytes: Mutex<Vec<u8>>,
        calls: Mutex<Vec<(String, u64)>>,
    }
    impl TreeBackend for Tree {
        fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply> {
            assert_eq!(request.root, "c1ea00");
            assert!(request.bytes.is_none());
            self.calls
                .lock()
                .unwrap()
                .push((request.operation.clone(), request.offset));
            if request.operation == "directory" && request.path.is_empty() {
                return Ok(TreeReply::default());
            }
            if request.operation != "read_chunk" {
                panic!("Unexpected operation in a read-only manifest");
            }
            assert_eq!(request.limit, 65536);
            let bytes = match request.path.as_slice() {
                [name] if name == "data" => self.bytes.lock().unwrap().clone(),
                [name] if name == "oversized" => {
                    return Ok(TreeReply {
                        bytes: vec![0; 65537],
                        ..TreeReply::default()
                    });
                }
                [name] if name == "endless" => {
                    return Ok(TreeReply {
                        bytes: vec![0; 65536],
                        ..TreeReply::default()
                    });
                }
                _ => return Err(StorageError::Unavailable),
            };
            Ok(TreeReply {
                bytes: bytes
                    .into_iter()
                    .skip(request.offset as usize)
                    .take(request.limit)
                    .collect(),
                ..TreeReply::default()
            })
        }
    }
    let tree = Arc::new(Tree {
        bytes: Mutex::new(vec![0x42; 65537]),
        calls: Mutex::new(vec![]),
    });
    backup_io::register_tree_backend(tree.clone()).unwrap();
    let root = Path::new("saf-c1ea00");
    let manifest = capture(root, &[&["data"]]).unwrap();
    assert_eq!(manifest.total_bytes(), 65537);
    manifest.verify().unwrap();
    tree.bytes.lock().unwrap()[0] = 0x43;
    assert_eq!(manifest.verify().unwrap_err(), stale());
    assert!(capture(root, &[&["missing"]]).is_err());
    assert!(capture(root, &[&["oversized"]]).is_err());
    let limits = ManifestLimits {
        max_files: 1,
        max_file_bytes: 65536,
        max_total_bytes: 65536,
    };
    assert!(FileManifest::capture(root, &paths(&[&["endless"]]), limits).is_err());
    let calls = tree.calls.lock().unwrap();
    assert!(
        calls
            .iter()
            .all(|(op, _)| op == "directory" || op == "read_chunk")
    );
    assert!(
        calls
            .iter()
            .any(|(op, offset)| op == "read_chunk" && *offset == 65536)
    );
    assert_eq!(tree.bytes.lock().unwrap()[0], 0x43);
}
