use super::*;
use crate::backup_io::{Entry, TreeBackend, TreeReply, TreeRequest};
use sha2::{Digest, Sha256};

struct Tree(PathBuf);
impl TreeBackend for Tree {
    fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply> {
        assert_eq!(request.root, "c1ea02");
        assert!(request.path.len() <= 2);
        assert!(request.path.iter().all(|p| backup_io::valid_name(p)));
        let path = request.path.iter().fold(self.0.clone(), |p, n| p.join(n));
        let mut reply = TreeReply::default();
        match request.operation.as_str() {
            "exists" => reply.exists = path.exists(),
            "directory" | "sync" => assert!(path.is_dir()),
            "label" => reply.bytes = b"Selected SAF fixture".to_vec(),
            "list" => {
                reply.entries = fs::read_dir(path)
                    .unwrap()
                    .map(|e| {
                        let e = e.unwrap();
                        Entry {
                            name: e.file_name().to_str().unwrap().into(),
                            directory: e.file_type().unwrap().is_dir(),
                        }
                    })
                    .collect();
            }
            "read" | "read_chunk" => {
                let bytes = fs::read(path).map_err(io)?;
                if request.operation == "read" {
                    assert!(bytes.len() <= request.limit);
                    reply.bytes = bytes;
                } else {
                    assert_eq!(request.limit, 65536);
                    reply.bytes = bytes
                        .into_iter()
                        .skip(request.offset as usize)
                        .take(request.limit)
                        .collect();
                }
            }
            "cleanup_capable" => assert!(path.is_file()),
            "rename_file" => {
                let name = String::from_utf8(request.bytes.unwrap()).unwrap();
                assert!(backup_io::valid_name(&name));
                let target = path.with_file_name(name);
                assert!(!target.exists());
                fs::rename(path, target).map_err(io)?;
            }
            "remove_checked" => {
                let bytes = fs::read(&path).map_err(io)?;
                assert_eq!(bytes.len() as u64, request.max_bytes.unwrap());
                assert_eq!(Sha256::digest(bytes).as_slice(), request.bytes.unwrap());
                fs::remove_file(path).map_err(io)?;
            }
            "remove_dir" => fs::remove_dir(path).map_err(io)?,
            other => panic!("Unexpected cleanup operation: {other}"),
        }
        Ok(reply)
    }
}

#[tokio::test]
async fn complete_saf_copy_cleanup_preserves_unknown_members_and_removes_only_empty_directories() {
    let fixtures = [fixture().await, fixture().await];
    let _tree_guard = backup_io::TREE_TEST_LOCK.lock().unwrap();
    for (index, f) in fixtures.into_iter().enumerate() {
        let folder = f.root.path().join("selected-tree");
        fs::create_dir(&folder).unwrap();
        let id = f.copy.file_name().unwrap().to_str().unwrap().to_owned();
        let copy = folder.join(&id);
        if index == 0 {
            fs::remove_file(f.copy.join("foreign.txt")).unwrap();
        }
        fs::rename(&f.copy, &copy).unwrap();
        fs::write(folder.join("manual-export.bin"), b"outside owned copy").unwrap();
        backup_io::register_tree_backend(Arc::new(Tree(folder.clone()))).unwrap();
        let mut e = Emergency::open(f.path.clone()).unwrap();
        let key = e.owner_session().unwrap().key;
        let mut state = e.load().unwrap();
        state.cleanup.owned.push(OwnedBackup {
            root: "saf-c1ea02".into(),
            id,
            kind: CopyKind::Daily,
            fingerprint: None,
        });
        e.store(&state).unwrap();
        let (_, prepared) = prepare(
            &mut e,
            &key,
            CleanupSelection {
                working_data: false,
                automatic_copies: true,
            },
        );
        assert_eq!(prepared.plan.as_ref().unwrap().items[0].files.len(), 2);
        let result = apply(&mut e, &key, &applying(&prepared));
        assert_eq!(result.plan.unwrap().phase, CleanupPhase::Completed);
        assert!(f.path.is_file());
        assert_eq!(
            fs::read(folder.join("manual-export.bin")).unwrap(),
            b"outside owned copy"
        );
        if index == 0 {
            assert!(!copy.exists());
        } else {
            assert_eq!(
                fs::read(copy.join("foreign.txt")).unwrap(),
                b"inside but foreign"
            );
            assert_eq!(fs::read_dir(copy).unwrap().count(), 1);
        }
    }
}
