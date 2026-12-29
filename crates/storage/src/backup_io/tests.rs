use super::*;
use std::collections::HashMap;

enum MockStream {
    Reader { bytes: Vec<u8>, pos: usize },
    Writer { path: String, buf: Vec<u8> },
}

#[derive(Default)]
struct TreeState {
    files: HashMap<String, Vec<u8>>,
    streams: HashMap<String, MockStream>,
    next_id: u64,
    sync_count: usize,
    stream_writes: Vec<usize>,
    stream_reads: Vec<usize>,
    measure_calls: usize,
    legacy_appends: usize,
    fail_stream_write_after: Option<usize>,
}

#[derive(Default)]
struct Tree {
    state: Mutex<TreeState>,
}

impl Tree {
    fn key(path: &[String]) -> String {
        path.join("/")
    }
}

impl TreeBackend for Tree {
    fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply> {
        let mut state = self.state.lock().unwrap();
        match request.operation.as_str() {
            "stream_read" => {
                assert!(request.bytes.is_none());
                assert!(request.limit >= 1 && request.limit <= STREAM_CHUNK_BYTES);
                let token = request.stream.unwrap();
                let Some(MockStream::Reader { bytes, pos }) = state.streams.get_mut(&token) else {
                    return Err(StorageError::Unavailable);
                };
                let start = usize::try_from(request.offset).unwrap().min(bytes.len());
                let end = bytes.len().min(start + request.limit);
                let slice = bytes[start..end].to_vec();
                *pos = end;
                state.stream_reads.push(slice.len());
                Ok(TreeReply {
                    data: Some(encode_base64(&slice)),
                    ..Default::default()
                })
            }
            "stream_write" => {
                assert!(request.bytes.is_none());
                if let Some(remaining) = state.fail_stream_write_after {
                    if remaining == 0 {
                        return Err(StorageError::Unavailable);
                    }
                    state.fail_stream_write_after = Some(remaining - 1);
                }
                let token = request.stream.unwrap();
                let decoded = decode_base64(&request.data.unwrap())?;
                assert!(!decoded.is_empty() && decoded.len() <= STREAM_CHUNK_BYTES);
                let Some(MockStream::Writer { buf, .. }) = state.streams.get_mut(&token) else {
                    return Err(StorageError::Unavailable);
                };
                assert_eq!(request.offset as usize, buf.len());
                buf.extend_from_slice(&decoded);
                state.stream_writes.push(decoded.len());
                Ok(TreeReply::default())
            }
            "close_stream" => {
                let token = request.stream.unwrap();
                let sync = request.sync.ok_or(StorageError::InvalidDatabase)?;
                let removed = state.streams.remove(&token);
                if sync {
                    let Some(MockStream::Writer { path, buf }) = removed else {
                        return Err(StorageError::Unavailable);
                    };
                    state.files.insert(path, buf);
                    state.sync_count += 1;
                }
                Ok(TreeReply::default())
            }
            other => {
                assert_eq!(request.root, "abcd");
                assert!(
                    request
                        .bytes
                        .as_ref()
                        .is_none_or(|bytes| bytes.len() <= 65536)
                );
                let key = Self::key(&request.path);
                match other {
                    "exists" => Ok(TreeReply {
                        exists: state.files.contains_key(&key),
                        ..Default::default()
                    }),
                    "measure" => {
                        state.measure_calls += 1;
                        let bytes = state.files.get(&key).ok_or(StorageError::Unavailable)?;
                        let max_bytes = request.max_bytes.ok_or(StorageError::InvalidDatabase)?;
                        if bytes.len() as u64 > max_bytes {
                            return Err(StorageError::InvalidDatabase);
                        }
                        let mut out = Vec::with_capacity(40);
                        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                        out.extend_from_slice(&Sha256::digest(bytes));
                        Ok(TreeReply {
                            bytes: out,
                            ..Default::default()
                        })
                    }
                    "open_read" => {
                        let bytes = state
                            .files
                            .get(&key)
                            .ok_or(StorageError::Unavailable)?
                            .clone();
                        let len = bytes.len() as u64;
                        state.next_id += 1;
                        let token = format!("{:032x}", state.next_id);
                        state.streams.insert(
                            token.clone(),
                            MockStream::Reader {
                                bytes,
                                pos: usize::try_from(request.offset).unwrap(),
                            },
                        );
                        Ok(TreeReply {
                            bytes: len.to_le_bytes().to_vec(),
                            stream: Some(token),
                            ..Default::default()
                        })
                    }
                    "open_write" => {
                        let buf = match request.write_mode.as_deref() {
                            Some("create") => {
                                if state.files.contains_key(&key) || request.offset != 0 {
                                    return Err(StorageError::InvalidDatabase);
                                }
                                Vec::new()
                            }
                            Some("truncate") => {
                                if request.offset != 0 {
                                    return Err(StorageError::InvalidDatabase);
                                }
                                Vec::new()
                            }
                            Some("append") => {
                                let existing =
                                    state.files.get(&key).ok_or(StorageError::InvalidDatabase)?;
                                if existing.len() as u64 != request.offset {
                                    return Err(StorageError::InvalidDatabase);
                                }
                                existing.clone()
                            }
                            _ => return Err(StorageError::InvalidDatabase),
                        };
                        state.next_id += 1;
                        let token = format!("{:032x}", state.next_id);
                        state
                            .streams
                            .insert(token.clone(), MockStream::Writer { path: key, buf });
                        Ok(TreeReply {
                            stream: Some(token),
                            ..Default::default()
                        })
                    }
                    "read" => {
                        assert!(request.limit <= 65536);
                        let bytes = state.files.get(&key).ok_or(StorageError::Unavailable)?;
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
                        let bytes = state.files.get(&key).ok_or(StorageError::Unavailable)?;
                        let start = usize::try_from(request.offset).unwrap().min(bytes.len());
                        Ok(TreeReply {
                            bytes: bytes[start..bytes.len().min(start + 65536)].to_vec(),
                            ..Default::default()
                        })
                    }
                    "create" => {
                        if state.files.contains_key(&key) {
                            return Err(StorageError::InvalidDatabase);
                        }
                        state.files.insert(key, request.bytes.unwrap());
                        state.sync_count += 1;
                        Ok(TreeReply::default())
                    }
                    "write" => {
                        state.files.insert(key, request.bytes.unwrap());
                        state.sync_count += 1;
                        Ok(TreeReply::default())
                    }
                    "append" => {
                        state.legacy_appends += 1;
                        let entry = state.files.get_mut(&key).ok_or(StorageError::Unavailable)?;
                        assert_eq!(request.offset as usize, entry.len());
                        entry.extend(request.bytes.unwrap());
                        state.sync_count += 1;
                        Ok(TreeReply::default())
                    }
                    "remove_file" => {
                        state.files.remove(&key);
                        Ok(TreeReply::default())
                    }
                    _ => panic!("Unexpected request: {other}"),
                }
            }
        }
    }
}

#[test]
fn base64_roundtrip_and_strict_rejection() {
    for len in [0usize, 1, 2, 3, 4, 5, 63, 64, 65, STREAM_CHUNK_BYTES] {
        let data: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(37) % 256) as u8).collect();
        let encoded = encode_base64(&data);
        assert_eq!(decode_base64(&encoded).unwrap(), data);
    }
    for bad in [
        "A", "AB", "ABC", "AB=C", "A===", "AB==", "ABC=", "A!AA", "AA\nA",
    ] {
        assert!(decode_base64(bad).is_err(), "accepted {bad:?}");
    }
    assert!(decode_base64(&"A".repeat(MAX_BASE64_CHUNK_BYTES + 4)).is_err());
}

#[test]
fn saf_large_archives_use_streaming_single_sync_and_clean_error_handling() {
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
    for size in [65537, STREAM_CHUNK_BYTES, 2 * 1024 * 1024 + 1] {
        let _ = remove_file(path);
        {
            let mut st = tree.state.lock().unwrap();
            st.sync_count = 0;
            st.stream_writes.clear();
            st.stream_reads.clear();
            st.measure_calls = 0;
            st.legacy_appends = 0;
        }
        let expected: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
        let expected_digest: [u8; 32] = Sha256::digest(&expected).into();
        write(path, &expected, true).unwrap();
        {
            let st = tree.state.lock().unwrap();
            assert_eq!(st.sync_count, 1);
            assert_eq!(st.legacy_appends, 0);
            assert!(st.streams.is_empty());
            assert_eq!(st.stream_writes.iter().sum::<usize>(), size);
            assert!(st.stream_writes.iter().all(|&n| n <= STREAM_CHUNK_BYTES));
        }
        assert_eq!(measure(path, size).unwrap(), (size, expected_digest));
        assert!(measure(path, size - 1).is_err());
        assert_eq!(tree.state.lock().unwrap().measure_calls, 2);
        assert_eq!(read(path, 128 * 1024 * 1024).unwrap(), expected);
        assert_eq!(read(path, size).unwrap(), expected);
        assert!(read(path, size - 1).is_err());
        let (hex, digest) = read_hex_with_digest(path, size).unwrap();
        assert_eq!(digest, expected_digest);
        assert_eq!(hex.len(), size * 2);
        assert!(tree.state.lock().unwrap().streams.is_empty());

        let mut reader = open_reader(path, size).unwrap();
        reader.seek(SeekFrom::End(-17)).unwrap();
        let mut tail = [0u8; 17];
        reader.read_exact(&mut tail).unwrap();
        assert_eq!(tail, expected[size - 17..]);
        drop(reader);
        assert!(tree.state.lock().unwrap().streams.is_empty());

        tree.state.lock().unwrap().sync_count = 0;
        write_stream(path, false, |w| {
            w.write_all(&expected)
                .map_err(|_| StorageError::Unavailable)
        })
        .unwrap();
        assert_eq!(tree.state.lock().unwrap().sync_count, 1);
        assert_eq!(read(path, size).unwrap(), expected);
    }

    let dir = tempfile::tempdir().unwrap();
    let local_src = dir.path().join("src.bin");
    let local_dst = dir.path().join("dst.bin");
    let payload: Vec<u8> = (0..1_200_003).map(|i| (i % 241) as u8).collect();
    fs::write(&local_src, &payload).unwrap();
    let saf_copy = Path::new("saf-abcd/copy.bin");
    copy_file_range(&local_src, saf_copy, 0, true).unwrap();
    assert_eq!(
        measure(saf_copy, payload.len()).unwrap(),
        (payload.len(), Sha256::digest(&payload).into())
    );
    let partial = Path::new("saf-abcd/partial.bin");
    write(partial, &payload[..70_000], true).unwrap();
    assert_eq!(
        verify_prefix_and_offset(&local_src, partial).unwrap(),
        70_000
    );
    copy_file_range(&local_src, partial, 70_000, false).unwrap();
    assert_eq!(
        measure(partial, payload.len()).unwrap(),
        (payload.len(), Sha256::digest(&payload).into())
    );
    let corrupted = Path::new("saf-abcd/corrupted.bin");
    let mut bad_prefix = payload[..70_000].to_vec();
    bad_prefix[123] ^= 0xff;
    write(corrupted, &bad_prefix, true).unwrap();
    assert!(verify_prefix_and_offset(&local_src, corrupted).is_err());
    copy_file_range(saf_copy, &local_dst, 0, true).unwrap();
    assert_eq!(fs::read(&local_dst).unwrap(), payload);

    let failed_target = Path::new("saf-abcd/failed.bin");
    {
        let mut st = tree.state.lock().unwrap();
        st.sync_count = 0;
        st.fail_stream_write_after = Some(1);
    }
    assert!(write(failed_target, &vec![7; STREAM_CHUNK_BYTES + 100], true).is_err());
    {
        let st = tree.state.lock().unwrap();
        assert_eq!(st.sync_count, 0);
        assert!(st.streams.is_empty());
        assert!(!st.files.contains_key("failed.bin"));
    }
    assert!(chunk(Path::new("saf-zz/space.bin"), 0).is_err());
}
