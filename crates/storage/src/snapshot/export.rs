use automerge::ReadDoc;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::io::Write;

use super::{
    DIGEST, HEADER, MAGIC, SnapshotLimits, SnapshotMetadata, SpaceSnapshot, VERSION, capture,
    metadata_bytes, verify_raw_change_hash,
};
use crate::{Storage, StorageError, StorageResult, cards, space_index::SpaceIndex};

impl Storage {
    pub async fn export_snapshot(
        &self,
        space: String,
        created_at_unix_ms: u64,
        limits: SnapshotLimits,
    ) -> StorageResult<SpaceSnapshot> {
        self.read(move |ctx| capture_export(ctx.connection(), space, created_at_unix_ms, limits))
            .await
    }
}

pub(crate) fn capture_export(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> StorageResult<SpaceSnapshot> {
    Ok(capture_export_encoded(connection, space, created_at_unix_ms, limits)?.0)
}

pub(crate) fn validate_export_graph(
    graph: &automerge::Automerge,
    index: &SpaceIndex,
    space: &str,
) -> StorageResult<()> {
    if !crate::spaces::has_supported_contents(graph, index)? {
        return Err(StorageError::InvalidDatabase);
    }
    crate::spaces::snapshot_summary_indexed(graph, index, space, true)?;
    index.check_memberships_valid()?;
    let tag_map = crate::tags::snapshots(graph, index, space)?;
    for root in graph.keys(automerge::ROOT) {
        if let Some(column) = root.strip_prefix("column:") {
            crate::columns::validate_column(graph, index, column)?;
        } else if let Some(card) = root.strip_prefix("card:") {
            if !crate::columns::valid_id(card) {
                return Err(StorageError::InvalidDatabase);
            }
            match cards::snapshot(graph, index, space, card, &tag_map) {
                Ok(_) => {}
                Err(StorageError::Rejected(zedone_core::error::CommandError {
                    code: zedone_core::error::ErrorCode::NotFound,
                })) => {}
                Err(error) => return Err(error),
            }
            cards::history(graph, &cards::object(graph, card)?)?;
        }
    }
    Ok(())
}

struct DualHashWriter<'a, W: Write + ?Sized> {
    inner: &'a mut W,
    body: Sha256,
    file: Sha256,
    written: usize,
}

impl<'a, W: Write + ?Sized> DualHashWriter<'a, W> {
    fn new(inner: &'a mut W) -> Self {
        Self {
            inner,
            body: Sha256::new(),
            file: Sha256::new(),
            written: 0,
        }
    }

    fn write_body(&mut self, bytes: &[u8]) -> StorageResult<()> {
        self.inner
            .write_all(bytes)
            .map_err(|_| StorageError::Unavailable)?;
        self.body.update(bytes);
        self.file.update(bytes);
        self.written = self
            .written
            .checked_add(bytes.len())
            .ok_or(StorageError::Unavailable)?;
        Ok(())
    }

    fn finish(mut self) -> StorageResult<(usize, [u8; 32])> {
        let trailing = self.body.finalize();
        self.inner
            .write_all(&trailing)
            .map_err(|_| StorageError::Unavailable)?;
        self.file.update(trailing);
        self.written = self
            .written
            .checked_add(trailing.len())
            .ok_or(StorageError::Unavailable)?;
        self.inner.flush().map_err(|_| StorageError::Unavailable)?;
        Ok((self.written, self.file.finalize().into()))
    }
}

pub(crate) enum PreparedExport {
    Unsupported,
    Stream {
        space: String,
        meta_bytes: Vec<u8>,
        change_count: usize,
        estimated_bytes: usize,
    },
    Buffered(Vec<u8>),
}

impl PreparedExport {
    pub(crate) fn estimated_bytes(&self) -> usize {
        match self {
            Self::Unsupported => 0,
            Self::Stream {
                estimated_bytes, ..
            } => *estimated_bytes,
            Self::Buffered(bytes) => bytes.len(),
        }
    }

    pub(crate) fn write(
        self,
        connection: &Connection,
        out: &mut dyn Write,
    ) -> StorageResult<(usize, [u8; 32])> {
        match self {
            Self::Unsupported => Err(StorageError::InvalidDatabase),
            Self::Stream {
                space,
                meta_bytes,
                change_count,
                ..
            } => {
                let mut writer = DualHashWriter::new(out);
                writer.write_body(MAGIC)?;
                writer.write_body(&VERSION.to_le_bytes())?;
                writer.write_body(&(meta_bytes.len() as u64).to_le_bytes())?;
                writer.write_body(&(change_count as u64).to_le_bytes())?;
                writer.write_body(&meta_bytes)?;

                let mut statement = connection
                    .prepare("SELECT hash, bytes FROM changes WHERE space = ?1 ORDER BY hash")?;
                let mut rows = statement.query([&space])?;
                let mut emitted = 0usize;
                while let Some(row) = rows.next()? {
                    let hash: Vec<u8> = row.get(0)?;
                    let bytes: Vec<u8> = row.get(1)?;
                    verify_raw_change_hash(&bytes, &hash)
                        .map_err(|_| StorageError::InvalidDatabase)?;
                    writer.write_body(&(bytes.len() as u64).to_le_bytes())?;
                    writer.write_body(&bytes)?;
                    emitted = emitted.checked_add(1).ok_or(StorageError::Unavailable)?;
                }
                if emitted != change_count {
                    return Err(StorageError::InvalidDatabase);
                }
                writer.finish()
            }
            Self::Buffered(encoded) => {
                out.write_all(&encoded)
                    .map_err(|_| StorageError::Unavailable)?;
                out.flush().map_err(|_| StorageError::Unavailable)?;
                Ok((encoded.len(), Sha256::digest(&encoded).into()))
            }
        }
    }
}

pub(crate) fn prepare_export(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> StorageResult<PreparedExport> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM documents WHERE space = ?1)",
        [&space],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(zedone_core::error::CommandError {
            code: zedone_core::error::ErrorCode::NotFound,
        }
        .into());
    }
    let metadata = SnapshotMetadata {
        space: space.clone(),
        created_at_unix_ms,
    };
    let meta_bytes = metadata_bytes(&metadata).map_err(|_| StorageError::InvalidDatabase)?;
    let (change_count, raw_size): (i64, i64) = connection.query_row(
        "SELECT count(*), coalesce(sum(length(bytes)), 0) FROM changes WHERE space = ?1",
        [&space],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (pending_count, pending_size): (i64, i64) = connection.query_row(
        "SELECT count(*), coalesce(sum(length(CAST(title AS BLOB)) + length(CAST(description AS BLOB))), 0) FROM card_editing WHERE space = ?1 AND pending_id IS NOT NULL",
        [&space],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let change_count = usize::try_from(change_count).map_err(|_| StorageError::Unavailable)?;
    let raw_size = usize::try_from(raw_size).map_err(|_| StorageError::Unavailable)?;
    let pending_count = usize::try_from(pending_count).map_err(|_| StorageError::Unavailable)?;
    let pending_size = usize::try_from(pending_size).map_err(|_| StorageError::Unavailable)?;
    let base_size = change_count
        .checked_mul(8)
        .and_then(|s| s.checked_add(raw_size))
        .and_then(|s| s.checked_add(meta_bytes.len()))
        .and_then(|s| s.checked_add(HEADER + DIGEST))
        .ok_or(StorageError::Unavailable)?;
    if change_count
        .checked_add(pending_count)
        .is_none_or(|n| n > limits.max_changes)
        || base_size > limits.max_bytes
        || pending_size > limits.max_bytes
    {
        return Err(StorageError::Unavailable);
    }

    if pending_count == 0
        && let Some((graph, index)) = crate::document::load_compacted_space(connection, &space)?
    {
        if !crate::spaces::has_supported_contents(&graph, &index)? {
            return Ok(PreparedExport::Unsupported);
        }
        validate_export_graph(&graph, &index, &space)?;
        drop(index);
        drop(graph);
        return Ok(PreparedExport::Stream {
            space,
            meta_bytes,
            change_count,
            estimated_bytes: base_size,
        });
    }

    match capture_export_encoded_checked(connection, space, created_at_unix_ms, limits)? {
        Some((_, encoded)) => Ok(PreparedExport::Buffered(encoded)),
        None => Ok(PreparedExport::Unsupported),
    }
}

pub(crate) fn prepare_prevalidated_stream(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> StorageResult<PreparedExport> {
    let metadata = SnapshotMetadata {
        space: space.clone(),
        created_at_unix_ms,
    };
    let meta_bytes = metadata_bytes(&metadata).map_err(|_| StorageError::InvalidDatabase)?;
    let (change_count, raw_size): (i64, i64) = connection.query_row(
        "SELECT count(*), coalesce(sum(length(bytes)), 0) FROM changes WHERE space = ?1",
        [&space],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let change_count = usize::try_from(change_count).map_err(|_| StorageError::Unavailable)?;
    let raw_size = usize::try_from(raw_size).map_err(|_| StorageError::Unavailable)?;
    let base_size = change_count
        .checked_mul(8)
        .and_then(|s| s.checked_add(raw_size))
        .and_then(|s| s.checked_add(meta_bytes.len()))
        .and_then(|s| s.checked_add(HEADER + DIGEST))
        .ok_or(StorageError::Unavailable)?;
    if change_count > limits.max_changes || base_size > limits.max_bytes {
        return Err(StorageError::Unavailable);
    }
    Ok(PreparedExport::Stream {
        space,
        meta_bytes,
        change_count,
        estimated_bytes: base_size,
    })
}

pub(crate) fn export_prevalidated_stream(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
    out: &mut dyn Write,
) -> StorageResult<(usize, [u8; 32])> {
    prepare_prevalidated_stream(connection, space, created_at_unix_ms, limits)?
        .write(connection, out)
}

pub(crate) fn export_to_writer(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
    out: &mut dyn Write,
) -> StorageResult<(usize, [u8; 32])> {
    prepare_export(connection, space, created_at_unix_ms, limits)?.write(connection, out)
}

pub(crate) fn capture_export_encoded(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> StorageResult<(SpaceSnapshot, Vec<u8>)> {
    capture_export_encoded_checked(connection, space, created_at_unix_ms, limits)?
        .ok_or(StorageError::InvalidDatabase)
}

fn capture_export_encoded_checked(
    connection: &Connection,
    space: String,
    created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> StorageResult<Option<(SpaceSnapshot, Vec<u8>)>> {
    let mut snapshot = capture(
        connection,
        SnapshotMetadata {
            space: space.clone(),
            created_at_unix_ms,
        },
        limits,
    )?;
    let (count, size): (i64, i64) = connection.query_row(
        "SELECT count(*), coalesce(sum(length(CAST(title AS BLOB)) + length(CAST(description AS BLOB))), 0) FROM card_editing WHERE space = ?1 AND pending_id IS NOT NULL",
        [&space],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let count = usize::try_from(count).map_err(|_| StorageError::Unavailable)?;
    let size = usize::try_from(size).map_err(|_| StorageError::Unavailable)?;
    if snapshot
        .changes
        .len()
        .checked_add(count)
        .is_none_or(|n| n > limits.max_changes)
        || size > limits.max_bytes
    {
        return Err(StorageError::Unavailable);
    }
    if count == 0
        && let Some((graph, index)) = crate::document::load_compacted_space(connection, &space)?
    {
        if !crate::spaces::has_supported_contents(&graph, &index)? {
            return Ok(None);
        }
        validate_export_graph(&graph, &index, &space)?;
        drop(index);
        drop(graph);
        let encoded = snapshot.encode(limits).map_err(|error| match error {
            super::SnapshotError::LimitExceeded => StorageError::Unavailable,
            _ => StorageError::InvalidDatabase,
        })?;
        return Ok(Some((snapshot, encoded)));
    }
    let mut graph = automerge::Automerge::new();
    crate::document::apply_changes_batched(&mut graph, &snapshot.changes)?;
    let mut index = SpaceIndex::from_graph(&graph)?;
    if !crate::spaces::has_supported_contents(&graph, &index)? {
        return Ok(None);
    }
    validate_export_graph(&graph, &index, &space)?;
    let mut statement = connection.prepare(
        "SELECT card, pending_id, title, description FROM card_editing WHERE space = ?1 AND pending_id IS NOT NULL ORDER BY card",
    )?;
    let rows = statement.query_map([&space], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (card, id, title, description) = row?;
        let object = cards::object(&graph, &card)?;
        let sequence = cards::next_sequence(&index, &card)?;
        let history = cards::map(&graph, &object, "history")?;
        if !graph.get_all(&history, &id)?.is_empty() {
            return Err(StorageError::InvalidDatabase);
        }
        let mut tx = graph.transaction();
        cards::append_version(&mut tx, &history, &id, sequence, &title, &description)?;
        let (hash, _) = tx.commit();
        index.sync_with_graph(&graph)?;
        let change = graph
            .get_change_by_hash(&hash.ok_or(StorageError::InvalidDatabase)?)
            .ok_or(StorageError::InvalidDatabase)?;
        snapshot.changes.push(change);
    }
    for key in graph.keys(automerge::ROOT) {
        if let Some(card) = key.strip_prefix("card:") {
            cards::history(&graph, &cards::object(&graph, card)?)?;
        }
    }
    snapshot.changes.sort_by_key(|change| change.hash());
    let encoded = snapshot.encode(limits).map_err(|error| match error {
        super::SnapshotError::LimitExceeded => StorageError::Unavailable,
        _ => StorageError::InvalidDatabase,
    })?;
    Ok(Some((snapshot, encoded)))
}
