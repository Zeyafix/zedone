use super::*;

#[derive(Default)]
struct Tree {
    bytes: Mutex<Vec<u8>>,
    fail_append: Mutex<bool>,
}

impl TreeBackend for Tree {
    fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply> {
        assert_eq!(request.root, "abcd");
        assert_eq!(request.path, ["space.bin"]);
        assert!(
            request
                .bytes
                .as_ref()
                .is_none_or(|bytes| bytes.len() <= 65536)
        );
        let mut bytes = self.bytes.lock().unwrap();
        match request.operation.as_str() {
            "read" => {
                assert!(request.limit <= 65536);
                if bytes.len() > request.limit {
                    return Err(StorageError::InvalidDatabase);
                }
                Ok(TreeReply {
                    bytes: bytes.clone(),
                    ..Default::default()
                })
            }
            "read_chunk" => {
                assert_eq!(request.limit, 65536);
                let start = usize::try_from(request.offset).unwrap().min(bytes.len());
                Ok(TreeReply {
                    bytes: bytes[start..bytes.len().min(start + 65536)].to_vec(),
                    ..Default::default()
                })
            }
            "create" | "write" => {
                *bytes = request.bytes.unwrap();
                Ok(TreeReply::default())
            }
            "append" => {
                if *self.fail_append.lock().unwrap() {
                    return Err(StorageError::Unavailable);
                }
                assert_eq!(request.offset as usize, bytes.len());
                bytes.extend(request.bytes.unwrap());
                Ok(TreeReply::default())
            }
            _ => panic!("Unexpected unbounded request: {}", request.operation),
        }
    }
}

#[test]
fn saf_large_archives_use_bounded_bridge_requests_for_read_write_and_failures() {
    let _lock = TREE_TEST_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    struct Restore(Option<Arc<dyn TreeBackend>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            *TREE.lock().unwrap() = self.0.take();
        }
    }
    let _restore = Restore(TREE.lock().unwrap().take());
    let tree = Arc::new(Tree::default());
    register_tree_backend(tree.clone()).unwrap();
    let path = Path::new("saf-abcd/space.bin");
    for size in [65537, 131072, 2 * 1024 * 1024 + 1] {
        let expected: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
        write(path, &expected, true).unwrap();
        assert_eq!(read(path, 128 * 1024 * 1024).unwrap(), expected);
        assert_eq!(read(path, size).unwrap(), expected);
        assert!(read(path, size - 1).is_err());
        write(path, &expected, false).unwrap();
        assert_eq!(read(path, size).unwrap(), expected);
    }
    *tree.fail_append.lock().unwrap() = true;
    assert!(write(path, &vec![7; 65537], true).is_err());
    assert!(chunk(Path::new("saf-zz/space.bin"), 0).is_err());
}
