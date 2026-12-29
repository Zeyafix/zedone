use automerge::{ActorId, ROOT, ReadDoc, sync::State, transaction::Transactable};
use tempfile::TempDir;

use super::*;

const LIMITS: SnapshotLimits = SnapshotLimits {
    max_bytes: 1024 * 1024,
    max_changes: 1000,
};
const SPACE: &str = "пространство/ё🙂";

#[test]
fn hex_reader_decodes_all_bytes_after_seeks_and_rejects_noncanonical_digits() {
    let bytes: Vec<_> = (0u8..=255).collect();
    let encoded: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut reader = HexReader::new(&encoded);
    let mut pair = [0; 2];
    reader.seek(SeekFrom::End(-2)).unwrap();
    reader.read_exact(&mut pair).unwrap();
    assert_eq!(pair, [254, 255]);
    assert_eq!(reader.read(&mut pair).unwrap(), 0);
    reader.rewind().unwrap();
    let mut decoded = Vec::new();
    reader.read_to_end(&mut decoded).unwrap();
    assert_eq!(decoded, bytes);
    for invalid in ["0A", "A0", "0g", "/0", "0:", "0 ", "ё"] {
        let error = HexReader::new(invalid).read(&mut pair).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }
}

fn commit(doc: &mut Automerge, field: &str, value: &str) -> Change {
    let mut tx = doc.transaction();
    tx.put(ROOT, field, value).unwrap();
    let (hash, _) = tx.commit();
    doc.get_change_by_hash(&hash.unwrap()).unwrap()
}

fn graph(snapshot: &SpaceSnapshot) -> Automerge {
    let mut doc = Automerge::new();
    doc.apply_changes(snapshot.changes().iter().cloned())
        .unwrap();
    doc
}

fn fixture() -> SpaceSnapshot {
    let mut doc = crate::document::new_graph_with_actor(ActorId::from(vec![1])).unwrap();
    let change = commit(&mut doc, "title", "Эталон ё🙂");
    SpaceSnapshot {
        metadata: SnapshotMetadata {
            space: SPACE.into(),
            created_at_unix_ms: 42,
        },
        changes: vec![change],
    }
}

#[test]
fn product_archive_roundtrips_legacy_space_trash_and_restore_history() {
    const CREATION_AND_EDITS: usize = 15_511;
    const ACTIVE_OBJECTS: usize = 4_500 + 10 + 1;
    const CHANGES: usize = CREATION_AND_EDITS + 3 * 2 * ACTIVE_OBJECTS;
    let limits = SnapshotLimits {
        max_bytes: zedone_core::snapshots::MAX_ARCHIVE_BYTES,
        max_changes: zedone_core::snapshots::MAX_ARCHIVE_CHANGES,
    };
    let mut doc = crate::document::new_graph_with_actor(ActorId::from(vec![1])).unwrap();
    for index in 0..CHANGES {
        let mut tx = doc.transaction();
        tx.put(ROOT, "title", index.to_string()).unwrap();
        let (hash, _) = tx.commit();
        assert!(hash.is_some());
    }
    let mut changes = doc.get_changes(&[]);
    changes.sort_by_key(|change| change.hash());
    let snapshot = SpaceSnapshot {
        metadata: SnapshotMetadata {
            space: SPACE.into(),
            created_at_unix_ms: 42,
        },
        changes,
    };
    let archive = snapshot.encode(limits).unwrap();
    let decoded = SpaceSnapshot::decode(&archive, limits).unwrap();
    assert_eq!(decoded.changes().len(), CHANGES);
    assert_eq!(graph(&decoded).get_heads(), doc.get_heads());
    assert_eq!(decoded.encode(limits).unwrap(), archive);
    let previous = SnapshotLimits {
        max_changes: 32_768,
        ..limits
    };
    assert_eq!(snapshot.encode(previous), Err(SnapshotError::LimitExceeded));
    assert_eq!(
        SpaceSnapshot::decode(&archive, previous).unwrap_err(),
        SnapshotError::LimitExceeded
    );
}

fn envelope(metadata: &[u8], records: &[&[u8]]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&(metadata.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(records.len() as u64).to_le_bytes());
    bytes.extend_from_slice(metadata);
    for record in records {
        bytes.extend_from_slice(&(record.len() as u64).to_le_bytes());
        bytes.extend_from_slice(record);
    }
    bytes.extend_from_slice(&[0; DIGEST]);
    reseal(&mut bytes);
    bytes
}

fn reseal(bytes: &mut [u8]) {
    let body = bytes.len() - DIGEST;
    let hash = Sha256::digest(&bytes[..body]);
    bytes[body..].copy_from_slice(&hash);
}

#[tokio::test]
async fn complete_scoped_log_roundtrip_keeps_conflicts_orphans_history_and_reverse() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("device.db");
    let storage = Storage::open(&path).await.unwrap();
    let mut base = crate::document::new_graph_with_actor(ActorId::from(vec![1])).unwrap();
    commit(&mut base, "title", "раньше");
    commit(&mut base, "history", "вся история");
    commit(&mut base, "trash", "удалённая карточка");
    let mut left = crate::document::fork_graph_with_actor(&base, ActorId::from(vec![2])).unwrap();
    let mut right = crate::document::fork_graph_with_actor(&base, ActorId::from(vec![3])).unwrap();
    commit(&mut left, "title", "ПК");
    commit(&mut right, "title", "телефон");
    left.merge(&mut right).unwrap();
    let mut remote = crate::document::fork_graph_with_actor(&base, ActorId::from(vec![4])).unwrap();
    let missing = commit(&mut remote, "late", "dependency");
    let orphan = commit(&mut remote, "late", "ожидает зависимость");
    let orphan_hash = orphan.hash();
    let mut changes = left.get_changes(&[]);
    changes.push(orphan);
    let expected_count = changes.len();
    storage
        .write(
            b"private-receipt".to_vec(),
            b"private-request".to_vec(),
            move |ctx| {
                ctx.create_document(SPACE)?;
                ctx.apply_changes(SPACE, changes)?;
                ctx.set_peer_state(SPACE, b"private-peer", &State::new())?;
                ctx.create_document("other")?;
                ctx.edit("other", |tx| {
                    tx.put(ROOT, "secret", "OTHER-SPACE-SECRET")?;
                    Ok(())
                })?;
                Ok("PRIVATE-RECEIPT-RESULT")
            },
        )
        .await
        .unwrap();
    let before = storage.snapshot(SPACE.into(), 42, LIMITS).await.unwrap();
    let bytes = before.encode(LIMITS).unwrap();
    let decoded = SpaceSnapshot::decode(&bytes, LIMITS).unwrap();
    assert_eq!(decoded.metadata(), before.metadata());
    assert_eq!(decoded.encode(LIMITS).unwrap(), bytes);
    assert_eq!(decoded.changes().len(), expected_count);
    assert!(decoded.changes().iter().any(|c| c.hash() == orphan_hash));
    let mut doc = graph(&decoded);
    assert_eq!(doc.get_all(ROOT, "title").unwrap().len(), 2);
    assert!(doc.get(ROOT, "history").unwrap().is_some());
    assert!(doc.get(ROOT, "trash").unwrap().is_some());
    assert_eq!(doc.get_missing_deps(&[]), vec![missing.hash()]);
    doc.apply_changes([missing]).unwrap();
    assert_eq!(
        doc.get(ROOT, "late").unwrap().unwrap().0.as_str(),
        Some("ожидает зависимость")
    );
    for secret in [
        "OTHER-SPACE-SECRET",
        "private-peer",
        "private-request",
        "PRIVATE-RECEIPT-RESULT",
    ] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    storage
        .write(b"change".to_vec(), vec![], |ctx| {
            ctx.edit(SPACE, |tx| {
                tx.put(ROOT, "done", true)?;
                Ok(())
            })
        })
        .await
        .unwrap();
    storage
        .write(b"reverse".to_vec(), vec![], |ctx| {
            ctx.edit(SPACE, |tx| {
                tx.put(ROOT, "done", false)?;
                Ok(())
            })
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();
    let storage = Storage::open(&path).await.unwrap();
    let after = storage.snapshot(SPACE.into(), 43, LIMITS).await.unwrap();
    assert_eq!(after.changes().len(), expected_count + 2);
    assert_eq!(
        graph(&after)
            .get(ROOT, "done")
            .unwrap()
            .unwrap()
            .0
            .as_bool(),
        Some(false)
    );
    assert!(graph(&decoded).get(ROOT, "done").unwrap().is_none());
    storage
        .read(|ctx| {
            assert!(ctx.recorded(b"private-receipt")?.is_some());
            assert!(ctx.document("other")?.get(ROOT, "secret")?.is_some());
            Ok(())
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();
}

#[test]
fn every_truncation_and_single_byte_corruption_is_rejected_without_touching_source() {
    let original = fixture().encode(LIMITS).unwrap();
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("snapshot.bin");
    std::fs::write(&path, &original).unwrap();
    let file_bytes = std::fs::read(&path).unwrap();
    SpaceSnapshot::decode(&file_bytes, LIMITS).unwrap();
    for len in 0..original.len() {
        assert!(
            SpaceSnapshot::decode(&file_bytes[..len], LIMITS).is_err(),
            "length {len}"
        );
    }
    for offset in 0..original.len() {
        let mut bad = original.clone();
        bad[offset] ^= 1;
        assert!(
            SpaceSnapshot::decode(&bad, LIMITS).is_err(),
            "offset {offset}"
        );
    }
    let mut appended = original.clone();
    appended.push(0);
    assert!(SpaceSnapshot::decode(&appended, LIMITS).is_err());
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn resealed_malformed_lengths_metadata_records_and_order_are_rejected() {
    let snapshot = fixture();
    let good = snapshot.encode(LIMITS).unwrap();
    let metadata = metadata_bytes(snapshot.metadata()).unwrap();
    for offset in [12, 20, HEADER + metadata.len()] {
        let mut bad = good.clone();
        bad[offset..offset + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        reseal(&mut bad);
        assert!(SpaceSnapshot::decode(&bad, LIMITS).is_err());
    }
    for metadata in [
        br#"{}"#.as_slice(),
        br#"{"space":"","created_at_unix_ms":1}"#,
        br#"{"space":"a","space":"b","created_at_unix_ms":1}"#,
        br#"{"space":"a","created_at_unix_ms":-1}"#,
        br#"{"space":"a","created_at_unix_ms":1,"rights":true}"#,
        br#"{"space":"a","created_at_unix_ms":1} {}"#,
    ] {
        assert_eq!(
            SpaceSnapshot::decode(&envelope(metadata, &[]), LIMITS).unwrap_err(),
            SnapshotError::Invalid
        );
    }
    let change = snapshot.changes()[0].raw_bytes();
    for record in [
        &[][..],
        b"not automerge".as_slice(),
        &change[..change.len() - 1],
    ] {
        assert_eq!(
            SpaceSnapshot::decode(&envelope(&metadata, &[record]), LIMITS).unwrap_err(),
            SnapshotError::Invalid
        );
    }
    assert!(SpaceSnapshot::decode(&envelope(&metadata, &[change, change]), LIMITS).is_err());
    let mut other = crate::document::new_graph_with_actor(ActorId::from(vec![2])).unwrap();
    let second = commit(&mut other, "other", "value");
    let mut records = [snapshot.changes()[0].clone(), second];
    records.sort_by_key(|c| std::cmp::Reverse(c.hash()));
    assert!(
        SpaceSnapshot::decode(
            &envelope(&metadata, &[records[0].raw_bytes(), records[1].raw_bytes()]),
            LIMITS
        )
        .is_err()
    );
    let mut trailing = good.clone();
    trailing.insert(trailing.len() - DIGEST, 0);
    reseal(&mut trailing);
    assert!(SpaceSnapshot::decode(&trailing, LIMITS).is_err());
    let mut compressed = change.to_vec();
    compressed[8] = 2;
    assert!(SpaceSnapshot::decode(&envelope(&metadata, &[&compressed]), LIMITS).is_err());
    let mut wrong_checksum = change.to_vec();
    wrong_checksum[4] ^= 1;
    assert!(SpaceSnapshot::decode(&envelope(&metadata, &[&wrong_checksum]), LIMITS).is_err());
    let mut collision = crate::document::new_graph_with_actor(ActorId::from(vec![1])).unwrap();
    let same_sequence = commit(&mut collision, "title", "incompatible actor sequence");
    let mut records = [snapshot.changes()[0].clone(), same_sequence];
    records.sort_by_key(Change::hash);
    assert!(
        SpaceSnapshot::decode(
            &envelope(&metadata, &[records[0].raw_bytes(), records[1].raw_bytes()]),
            LIMITS
        )
        .is_err()
    );
    let mut future = good;
    future[8..12].copy_from_slice(&2_u32.to_le_bytes());
    reseal(&mut future);
    assert_eq!(
        SpaceSnapshot::decode(&future, LIMITS).unwrap_err(),
        SnapshotError::UnsupportedVersion
    );
}

#[test]
fn explicit_budgets_have_exact_boundaries_and_empty_spaces_are_valid() {
    let snapshot = fixture();
    let bytes = snapshot.encode(LIMITS).unwrap();
    let exact = SnapshotLimits {
        max_bytes: bytes.len(),
        max_changes: 1,
    };
    assert_eq!(snapshot.encode(exact).unwrap(), bytes);
    SpaceSnapshot::decode(&bytes, exact).unwrap();
    for limits in [
        SnapshotLimits {
            max_bytes: bytes.len() - 1,
            ..exact
        },
        SnapshotLimits {
            max_changes: 0,
            ..exact
        },
    ] {
        assert_eq!(
            snapshot.encode(limits).unwrap_err(),
            SnapshotError::LimitExceeded
        );
        assert_eq!(
            SpaceSnapshot::decode(&bytes, limits).unwrap_err(),
            SnapshotError::LimitExceeded
        );
    }
    let empty = SpaceSnapshot {
        metadata: snapshot.metadata,
        changes: vec![],
    };
    assert!(
        SpaceSnapshot::decode(&empty.encode(LIMITS).unwrap(), LIMITS)
            .unwrap()
            .changes()
            .is_empty()
    );
}

#[test]
fn initial_v1_fixture_remains_readable_and_byte_identical() {
    let bytes = include_bytes!("../../tests/fixtures/space-v1.bin");
    let snapshot = SpaceSnapshot::decode(bytes, LIMITS).unwrap();
    assert_eq!(snapshot.metadata().space, SPACE);
    assert_eq!(snapshot.metadata().created_at_unix_ms, 42);
    assert_eq!(snapshot.changes().len(), 1);
    assert_eq!(
        graph(&snapshot)
            .get(ROOT, "title")
            .unwrap()
            .unwrap()
            .0
            .as_str(),
        Some("Эталон ё🙂")
    );
    assert_eq!(snapshot.encode(LIMITS).unwrap(), bytes);
    assert_eq!(fixture().encode(LIMITS).unwrap(), bytes);
}

#[tokio::test]
async fn capture_uses_one_sqlite_snapshot_during_another_workers_commit() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("device.db");
    let storage = Storage::open(&path).await.unwrap();
    let initial = fixture();
    storage
        .write(vec![1], vec![], move |ctx| {
            ctx.create_document(SPACE)?;
            ctx.apply_changes(SPACE, initial.changes)?;
            Ok(())
        })
        .await
        .unwrap();
    let mut reader =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let tx = reader.transaction().unwrap();
    let count: i64 = tx
        .query_row("SELECT count(*) FROM changes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
    let other = Storage::open(&path).await.unwrap();
    other
        .write(vec![2], vec![], |ctx| {
            ctx.edit(SPACE, |tx| {
                tx.put(ROOT, "title", "after")?;
                Ok(())
            })
        })
        .await
        .unwrap();
    let snapshot = capture(
        &tx,
        SnapshotMetadata {
            space: SPACE.into(),
            created_at_unix_ms: 42,
        },
        LIMITS,
    )
    .unwrap();
    assert_eq!(snapshot.changes().len(), 1);
    assert_eq!(
        graph(&snapshot)
            .get(ROOT, "title")
            .unwrap()
            .unwrap()
            .0
            .as_str(),
        Some("Эталон ё🙂")
    );
    tx.commit().unwrap();
    assert_eq!(
        storage
            .snapshot(SPACE.into(), 43, LIMITS)
            .await
            .unwrap()
            .changes()
            .len(),
        2
    );
    other.shutdown().await.unwrap();
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn capture_rejects_missing_space_limits_and_corrupt_storage_without_writes() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("device.db");
    let storage = Storage::open(&path).await.unwrap();
    assert!(matches!(
        storage.snapshot("missing".into(), 0, LIMITS).await,
        Err(StorageError::Rejected(zedone_core::error::CommandError {
            code: zedone_core::error::ErrorCode::NotFound
        }))
    ));
    let snapshot = fixture();
    storage
        .write(vec![1], vec![], move |ctx| {
            ctx.create_document(SPACE)?;
            ctx.apply_changes(SPACE, snapshot.changes)?;
            Ok(())
        })
        .await
        .unwrap();
    let limits = SnapshotLimits {
        max_bytes: 1,
        ..LIMITS
    };
    assert!(matches!(
        storage.snapshot(SPACE.into(), 0, limits).await,
        Err(StorageError::Unavailable)
    ));
    storage
        .run(|c| {
            c.execute("UPDATE changes SET hash = zeroblob(32)", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(matches!(
        storage.snapshot(SPACE.into(), 0, LIMITS).await,
        Err(StorageError::InvalidDatabase)
    ));
    storage.shutdown().await.unwrap();
    let original = std::fs::read(&path).unwrap();
    let storage = Storage::open(&path).await.unwrap();
    assert!(matches!(
        storage.snapshot(SPACE.into(), 0, LIMITS).await,
        Err(StorageError::InvalidDatabase)
    ));
    storage.shutdown().await.unwrap();
    assert_eq!(std::fs::read(path).unwrap(), original);
}

fn to_hex(bytes: &[u8]) -> String {
    let mut writer = HexWriter::with_byte_capacity(bytes.len());
    std::io::Write::write_all(&mut writer, bytes).unwrap();
    writer.into_string()
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[test]
fn decode_hex_changes_with_digest_roundtrips_and_enforces_limits_version_and_integrity() {
    let snapshot = fixture();
    let raw = snapshot.encode(LIMITS).unwrap();
    let hex = to_hex(&raw);
    let expected_digest = sha256(&raw);

    let exact = SnapshotLimits {
        max_bytes: raw.len(),
        max_changes: 1,
    };
    let (decoded, digest) = SpaceSnapshot::decode_hex_changes_with_digest(&hex, exact).unwrap();
    assert_eq!(decoded.metadata(), snapshot.metadata());
    assert_eq!(decoded.changes().len(), 1);
    assert_eq!(decoded.changes()[0].hash(), snapshot.changes()[0].hash());
    assert_eq!(digest, expected_digest);

    assert_eq!(
        SpaceSnapshot::decode_hex_changes_with_digest(
            &hex,
            SnapshotLimits {
                max_bytes: raw.len() - 1,
                ..exact
            },
        )
        .unwrap_err(),
        SnapshotError::LimitExceeded
    );
    assert_eq!(
        SpaceSnapshot::decode_hex_changes_with_digest(
            &hex,
            SnapshotLimits {
                max_changes: 0,
                ..exact
            },
        )
        .unwrap_err(),
        SnapshotError::LimitExceeded
    );

    let mut future = raw.clone();
    future[8..12].copy_from_slice(&2_u32.to_le_bytes());
    reseal(&mut future);
    assert_eq!(
        SpaceSnapshot::decode_hex_changes_with_digest(&to_hex(&future), LIMITS).unwrap_err(),
        SnapshotError::UnsupportedVersion
    );

    for invalid_hex in [
        "",
        "0",
        "000",
        &hex.to_ascii_uppercase(),
        &format!("zz{}", &hex[2..]),
    ] {
        assert_eq!(
            SpaceSnapshot::decode_hex_changes_with_digest(invalid_hex, LIMITS).unwrap_err(),
            SnapshotError::Invalid
        );
    }

    let mut corrupted = raw.clone();
    corrupted[raw.len() - 1] ^= 1;
    assert_eq!(
        SpaceSnapshot::decode_hex_changes_with_digest(&to_hex(&corrupted), LIMITS).unwrap_err(),
        SnapshotError::Invalid
    );

    let metadata = metadata_bytes(snapshot.metadata()).unwrap();
    let change = snapshot.changes()[0].raw_bytes();
    let duplicate = envelope(&metadata, &[change, change]);
    assert_eq!(
        SpaceSnapshot::decode_hex_changes_with_digest(&to_hex(&duplicate), LIMITS).unwrap_err(),
        SnapshotError::Invalid
    );
}

#[test]
fn verify_header_and_digest_and_read_verified_hex_enforce_limits_metadata_and_eof() {
    let snapshot = fixture();
    let raw = snapshot.encode(LIMITS).unwrap();
    let file_digest = sha256(&raw);
    let exact = SnapshotLimits {
        max_bytes: raw.len(),
        max_changes: 1,
    };

    let mut cursor = std::io::Cursor::new(raw.clone());
    cursor.seek(SeekFrom::End(-4)).unwrap();
    verify_header_and_digest(
        &mut cursor,
        raw.len() as u64,
        &file_digest,
        SPACE,
        42,
        exact,
    )
    .unwrap();

    cursor.seek(SeekFrom::Start(7)).unwrap();
    let hex = read_verified_hex(
        &mut cursor,
        raw.len() as u64,
        &file_digest,
        SPACE,
        42,
        exact,
    )
    .unwrap();
    assert_eq!(hex, to_hex(&raw));

    for limits in [
        SnapshotLimits {
            max_bytes: raw.len() - 1,
            ..exact
        },
        SnapshotLimits {
            max_changes: 0,
            ..exact
        },
    ] {
        let mut cursor = std::io::Cursor::new(raw.clone());
        assert_eq!(
            verify_header_and_digest(
                &mut cursor,
                raw.len() as u64,
                &file_digest,
                SPACE,
                42,
                limits
            )
            .unwrap_err(),
            SnapshotError::LimitExceeded
        );
        assert_eq!(
            read_verified_hex(
                &mut cursor,
                raw.len() as u64,
                &file_digest,
                SPACE,
                42,
                limits
            )
            .unwrap_err(),
            SnapshotError::LimitExceeded
        );
    }

    let mut future = raw.clone();
    future[8..12].copy_from_slice(&2_u32.to_le_bytes());
    reseal(&mut future);
    let future_digest = sha256(&future);
    let mut future_cursor = std::io::Cursor::new(future.clone());
    assert_eq!(
        verify_header_and_digest(
            &mut future_cursor,
            future.len() as u64,
            &future_digest,
            SPACE,
            42,
            LIMITS,
        )
        .unwrap_err(),
        SnapshotError::UnsupportedVersion
    );

    let mut wrong_digest = file_digest;
    wrong_digest[0] ^= 1;
    let mut cursor = std::io::Cursor::new(raw.clone());
    assert_eq!(
        verify_header_and_digest(
            &mut cursor,
            raw.len() as u64,
            &wrong_digest,
            SPACE,
            42,
            LIMITS
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );
    assert_eq!(
        verify_header_and_digest(
            &mut cursor,
            raw.len() as u64,
            &file_digest,
            "other",
            42,
            LIMITS
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );
    assert_eq!(
        verify_header_and_digest(
            &mut cursor,
            raw.len() as u64,
            &file_digest,
            SPACE,
            43,
            LIMITS
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );

    let mut with_trailing = raw.clone();
    with_trailing.push(0);
    let mut trailing_cursor = std::io::Cursor::new(with_trailing);
    assert_eq!(
        verify_header_and_digest(
            &mut trailing_cursor,
            raw.len() as u64,
            &file_digest,
            SPACE,
            42,
            LIMITS,
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );

    let mut truncated = std::io::Cursor::new(&raw[..raw.len() - 1]);
    assert_eq!(
        verify_header_and_digest(
            &mut truncated,
            raw.len() as u64,
            &file_digest,
            SPACE,
            42,
            LIMITS,
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );
}

#[test]
fn scan_stream_verifies_records_order_limits_and_trailing_bytes() {
    let snapshot = fixture();
    let raw = snapshot.encode(LIMITS).unwrap();
    let file_digest = sha256(&raw);
    let exact = SnapshotLimits {
        max_bytes: raw.len(),
        max_changes: 1,
    };

    let mut cursor = std::io::Cursor::new(raw.clone());
    cursor.seek(SeekFrom::End(-3)).unwrap();
    let metadata =
        verify_archive_stream(&mut cursor, raw.len() as u64, &file_digest, exact).unwrap();
    assert_eq!(&metadata, snapshot.metadata());
    verify_stream(
        &mut cursor,
        raw.len() as u64,
        &file_digest,
        SPACE,
        42,
        exact,
    )
    .unwrap();

    for limits in [
        SnapshotLimits {
            max_bytes: raw.len() - 1,
            ..exact
        },
        SnapshotLimits {
            max_changes: 0,
            ..exact
        },
    ] {
        let mut cursor = std::io::Cursor::new(raw.clone());
        assert_eq!(
            verify_archive_stream(&mut cursor, raw.len() as u64, &file_digest, limits).unwrap_err(),
            SnapshotError::LimitExceeded
        );
    }

    let mut future = raw.clone();
    future[8..12].copy_from_slice(&2_u32.to_le_bytes());
    reseal(&mut future);
    let future_digest = sha256(&future);
    let mut future_cursor = std::io::Cursor::new(future.clone());
    assert_eq!(
        verify_archive_stream(
            &mut future_cursor,
            future.len() as u64,
            &future_digest,
            LIMITS,
        )
        .unwrap_err(),
        SnapshotError::UnsupportedVersion
    );

    let meta = metadata_bytes(snapshot.metadata()).unwrap();
    let first = snapshot.changes()[0].clone();
    let mut other_doc = crate::document::new_graph_with_actor(ActorId::from(vec![2])).unwrap();
    let second = commit(&mut other_doc, "other", "value");
    let mut reversed = [first.clone(), second];
    reversed.sort_by_key(|c| std::cmp::Reverse(c.hash()));

    for bad_archive in [
        envelope(&meta, &[first.raw_bytes(), first.raw_bytes()]),
        envelope(&meta, &[reversed[0].raw_bytes(), reversed[1].raw_bytes()]),
        envelope(&meta, &[b"not-an-automerge-change"]),
        {
            let mut extra_body = raw.clone();
            extra_body.insert(extra_body.len() - DIGEST, 0);
            reseal(&mut extra_body);
            extra_body
        },
    ] {
        let digest = sha256(&bad_archive);
        let mut bad_cursor = std::io::Cursor::new(bad_archive.clone());
        assert_eq!(
            verify_archive_stream(&mut bad_cursor, bad_archive.len() as u64, &digest, LIMITS,)
                .unwrap_err(),
            SnapshotError::Invalid
        );
    }

    let mut with_trailing = raw.clone();
    with_trailing.push(0);
    let mut trailing_cursor = std::io::Cursor::new(with_trailing);
    assert_eq!(
        verify_archive_stream(&mut trailing_cursor, raw.len() as u64, &file_digest, LIMITS)
            .unwrap_err(),
        SnapshotError::Invalid
    );

    let mut cursor = std::io::Cursor::new(raw.clone());
    assert_eq!(
        verify_stream(
            &mut cursor,
            raw.len() as u64,
            &file_digest,
            "other",
            42,
            LIMITS
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );
    assert_eq!(
        verify_stream(
            &mut cursor,
            raw.len() as u64,
            &file_digest,
            SPACE,
            43,
            LIMITS
        )
        .unwrap_err(),
        SnapshotError::Invalid
    );
}

#[tokio::test]
async fn released_v0_1_0_zedspace_fixture_is_immutable_imports_cleanly_and_rejects_tampering() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use zedone_core::{
        access::Clock,
        card_history::{self, ReadCardHistory},
        cards::{self, ListCards},
        columns::{self, ListColumns},
        command::{Command, CommandResult},
        snapshots::{self, ImportSpace},
        spaces::{self, ListSpaces},
        tags::{self, ListTags},
        wire::CommandRequest,
    };

    const V010_SPACE: &[u8] = include_bytes!("../../tests/fixtures/v0.1.0-space-v1.zedspace");
    const V010_SPACE_SHA256: &str =
        "924938ae060cc922494be41dc682ffee45445decb7cb5bb2f168f675333ba11a";

    struct FixedClock(u64);
    impl Clock for FixedClock {
        fn now(&self) -> CommandResult<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_millis(self.0))
        }
    }

    let actual_sha: String = Sha256::digest(V010_SPACE)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(actual_sha, V010_SPACE_SHA256);

    let limits = SnapshotLimits {
        max_bytes: zedone_core::snapshots::MAX_ARCHIVE_BYTES,
        max_changes: zedone_core::snapshots::MAX_ARCHIVE_CHANGES,
    };
    let decoded = SpaceSnapshot::decode(V010_SPACE, limits).unwrap();
    let original_space = format!("{:032x}", 0x10u8);
    assert_eq!(decoded.metadata().space, original_space);
    assert_eq!(decoded.metadata().created_at_unix_ms, 1_766_060_005_000);
    assert_eq!(decoded.encode(limits).unwrap(), V010_SPACE);

    let mut future_version = V010_SPACE.to_vec();
    future_version[8] ^= 0xff;
    assert_eq!(
        SpaceSnapshot::decode(&future_version, limits).unwrap_err(),
        SnapshotError::UnsupportedVersion
    );

    for offset in [0, V010_SPACE.len() / 2, V010_SPACE.len() - 1] {
        let mut tampered = V010_SPACE.to_vec();
        tampered[offset] ^= 0xff;
        assert_eq!(
            SpaceSnapshot::decode(&tampered, limits).unwrap_err(),
            SnapshotError::Invalid
        );
    }

    let archive_hex: String = V010_SPACE.iter().map(|b| format!("{b:02x}")).collect();
    let dir = TempDir::new().unwrap();
    let db = Storage::open(dir.path().join("import-v0.1.0.sqlite"))
        .await
        .unwrap();
    let admin = std::sync::Arc::new(crate::access::PendingAccess::generate().unwrap());
    let owner = admin.clone();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&owner)?;
        let cred = owner.credential();
        let clock = FixedClock(1_766_060_020_000);
        let imported = snapshots::import(
            ctx,
            &cred,
            &clock,
            &CommandRequest {
                id: [0x31; 16],
                operation: ImportSpace::NAME.into(),
                parameters: ImportSpace {
                    archive: Some(archive_hex),
                    upload: None,
                },
            },
        )?
        .result;
        assert_ne!(imported.space, original_space);

        let listed_spaces = spaces::list(
            ctx,
            &cred,
            &clock,
            &CommandRequest {
                id: [0x32; 16],
                operation: ListSpaces::NAME.into(),
                parameters: ListSpaces {
                    include_trashed: false,
                    include_contents: Some(true),
                },
            },
        )?
        .result;
        assert_eq!(listed_spaces.spaces.len(), 1);
        assert_eq!(listed_spaces.spaces[0].space, imported.space);
        assert_eq!(
            listed_spaces.spaces[0].names,
            vec!["ZeDone v0.1.0 Эталон 空間"]
        );

        let listed_cols = columns::list(
            ctx,
            &cred,
            &clock,
            &CommandRequest {
                id: [0x33; 16],
                operation: ListColumns::NAME.into(),
                parameters: ListColumns {
                    space: imported.space.clone(),
                    include_trashed: false,
                },
            },
        )?
        .result;
        assert_eq!(listed_cols.columns.len(), 2);
        assert_eq!(listed_cols.columns[0].names, vec!["To Do — Дела"]);
        assert_eq!(listed_cols.columns[1].names, vec!["Done"]);

        let listed_tags = tags::list(
            ctx,
            &cred,
            &clock,
            &CommandRequest {
                id: [0x34; 16],
                operation: ListTags::NAME.into(),
                parameters: ListTags {
                    space: imported.space.clone(),
                    include_deleted: false,
                },
            },
        )?
        .result;
        assert_eq!(listed_tags.tags.len(), 1);
        assert_eq!(listed_tags.tags[0].names, vec!["release-v0.1.0"]);
        let imported_tag_id = listed_tags.tags[0].tag.clone();

        let listed_cards = cards::list(
            ctx,
            &cred,
            &clock,
            &CommandRequest {
                id: [0x35; 16],
                operation: ListCards::NAME.into(),
                parameters: ListCards {
                    space: imported.space.clone(),
                    include_trashed: false,
                },
            },
        )?
        .result;
        assert_eq!(listed_cards.cards.len(), 2);
        let main_card = listed_cards
            .cards
            .iter()
            .find(|c| {
                c.titles
                    .iter()
                    .any(|t| t == "Карточка v0.1.0 после правки 😀")
            })
            .unwrap();
        assert_eq!(main_card.tags, vec![imported_tag_id]);
        assert!(
            main_card
                .descriptions
                .iter()
                .any(|d| d.contains("[ZeDone](https://example.invalid/zedone)"))
        );
        let done_card = listed_cards
            .cards
            .iter()
            .find(|c| c.titles.iter().any(|t| t == "Готовая задача"))
            .unwrap();
        assert_eq!(done_card.completed, vec![true]);

        let card_hist = card_history::history(
            ctx,
            &cred,
            &clock,
            &CommandRequest {
                id: [0x36; 16],
                operation: ReadCardHistory::NAME.into(),
                parameters: ReadCardHistory {
                    space: imported.space,
                    card: main_card.card.clone(),
                    after: None,
                    limit: 10,
                    expected: None,
                },
            },
        )?
        .result;
        assert_eq!(card_hist.versions.len(), 2);
        assert_eq!(card_hist.versions[0].title, "Первая карточка v0.1.0");
        assert_eq!(
            card_hist.versions[1].title,
            "Карточка v0.1.0 после правки 😀"
        );
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}
