use automerge::{Automerge, Change, ChangeHash};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{BufReader, Read, Seek, SeekFrom},
};

use crate::{Storage, StorageError, StorageResult};

pub(crate) mod export;
pub(crate) mod import;

pub(crate) const MAGIC: &[u8; 8] = b"ZEDSPACE";
pub(crate) const VERSION: u32 = 1;
pub(crate) const HEADER: usize = 28;
pub(crate) const DIGEST: usize = 32;
const STREAM_BUF_BYTES: usize = 64 * 1024;

pub(crate) struct ScannedEntry {
    pub(crate) offset: u64,
    pub(crate) len: u32,
    pub(crate) deps: Vec<ChangeHash>,
}

pub(crate) struct ScannedSnapshot {
    pub(crate) metadata: SnapshotMetadata,
    pub(crate) entries: Vec<ScannedEntry>,
    pub(crate) by_hash: HashMap<ChangeHash, usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct SnapshotLimits {
    pub max_bytes: usize,
    pub max_changes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotMetadata {
    pub space: String,
    pub created_at_unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    Invalid,
    UnsupportedVersion,
    LimitExceeded,
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SnapshotError {}

#[derive(Debug)]
pub struct SpaceSnapshot {
    metadata: SnapshotMetadata,
    changes: Vec<Change>,
}

impl SpaceSnapshot {
    pub fn metadata(&self) -> &SnapshotMetadata {
        &self.metadata
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn encode(&self, limits: SnapshotLimits) -> Result<Vec<u8>, SnapshotError> {
        let metadata = metadata_bytes(&self.metadata)?;
        let size = archive_size(metadata.len(), &self.changes)?;
        check_limits(size, self.changes.len(), limits)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| SnapshotError::LimitExceeded)?;
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&(metadata.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&(self.changes.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&metadata);
        for change in &self.changes {
            bytes.extend_from_slice(&(change.raw_bytes().len() as u64).to_le_bytes());
            bytes.extend_from_slice(change.raw_bytes());
        }
        let digest = Sha256::digest(&bytes);
        bytes.extend_from_slice(&digest);
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8], limits: SnapshotLimits) -> Result<Self, SnapshotError> {
        check_limits(bytes.len(), 0, limits)?;
        if bytes.len() < HEADER + DIGEST || &bytes[..8] != MAGIC {
            return Err(SnapshotError::Invalid);
        }
        if bytes[8..12] != VERSION.to_le_bytes() {
            return Err(SnapshotError::UnsupportedVersion);
        }
        let (body, digest) = bytes.split_at(bytes.len() - DIGEST);
        if Sha256::digest(body).as_slice() != digest {
            return Err(SnapshotError::Invalid);
        }
        let mut input = &body[12..];
        let metadata_len = length(&mut input)?;
        let count = length(&mut input)?;
        check_limits(bytes.len(), count, limits)?;
        let metadata: SnapshotMetadata = serde_json::from_slice(take(&mut input, metadata_len)?)
            .map_err(|_| SnapshotError::Invalid)?;
        metadata_bytes(&metadata)?;
        if count > input.len() / 9 {
            return Err(SnapshotError::Invalid);
        }
        let mut changes = Vec::new();
        for _ in 0..count {
            let len = length(&mut input)?;
            let change = parse_change(take(&mut input, len)?)?;
            if changes
                .last()
                .is_some_and(|previous: &Change| previous.hash() >= change.hash())
            {
                return Err(SnapshotError::Invalid);
            }
            changes.push(change);
        }
        if !input.is_empty() {
            return Err(SnapshotError::Invalid);
        }
        validate_graph(&changes)?;
        Ok(Self { metadata, changes })
    }
}

pub(crate) fn metadata_bytes(metadata: &SnapshotMetadata) -> Result<Vec<u8>, SnapshotError> {
    if metadata.space.is_empty() {
        return Err(SnapshotError::Invalid);
    }
    serde_json::to_vec(metadata).map_err(|_| SnapshotError::Invalid)
}

pub(crate) fn scan_stream<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_file_sha256: Option<&[u8; 32]>,
    limits: SnapshotLimits,
) -> Result<ScannedSnapshot, SnapshotError> {
    let total_usize = usize::try_from(total_len).map_err(|_| SnapshotError::LimitExceeded)?;
    check_limits(total_usize, 0, limits)?;
    if total_usize < HEADER + DIGEST {
        return Err(SnapshotError::Invalid);
    }
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|_| SnapshotError::Invalid)?;
    let mut buffered = BufReader::with_capacity(STREAM_BUF_BYTES, reader);
    let mut hasher = Sha256::new();
    let mut header = [0u8; HEADER];
    buffered
        .read_exact(&mut header)
        .map_err(|_| SnapshotError::Invalid)?;
    if &header[..8] != MAGIC {
        return Err(SnapshotError::Invalid);
    }
    if header[8..12] != VERSION.to_le_bytes() {
        return Err(SnapshotError::UnsupportedVersion);
    }
    hasher.update(header);
    let metadata_len = usize::try_from(u64::from_le_bytes(header[12..20].try_into().unwrap()))
        .map_err(|_| SnapshotError::Invalid)?;
    let count = usize::try_from(u64::from_le_bytes(header[20..28].try_into().unwrap()))
        .map_err(|_| SnapshotError::Invalid)?;
    check_limits(total_usize, count, limits)?;
    let body_end = total_usize - DIGEST;
    let mut pos = HEADER;
    if metadata_len > body_end.saturating_sub(pos) {
        return Err(SnapshotError::Invalid);
    }
    let mut meta_buf = vec![0u8; metadata_len];
    buffered
        .read_exact(&mut meta_buf)
        .map_err(|_| SnapshotError::Invalid)?;
    hasher.update(&meta_buf);
    pos += metadata_len;
    let metadata: SnapshotMetadata =
        serde_json::from_slice(&meta_buf).map_err(|_| SnapshotError::Invalid)?;
    metadata_bytes(&metadata)?;
    drop(meta_buf);
    if count > body_end.saturating_sub(pos) / 9 {
        return Err(SnapshotError::Invalid);
    }
    let mut entries = Vec::with_capacity(count);
    let mut by_hash = HashMap::with_capacity(count);
    let mut previous_hash: Option<ChangeHash> = None;
    let mut buf = Vec::new();
    for index in 0..count {
        if body_end.saturating_sub(pos) < 8 {
            return Err(SnapshotError::Invalid);
        }
        let mut len_bytes = [0u8; 8];
        buffered
            .read_exact(&mut len_bytes)
            .map_err(|_| SnapshotError::Invalid)?;
        hasher.update(len_bytes);
        pos += 8;
        let len =
            usize::try_from(u64::from_le_bytes(len_bytes)).map_err(|_| SnapshotError::Invalid)?;
        if len > body_end.saturating_sub(pos) {
            return Err(SnapshotError::Invalid);
        }
        let record_offset = pos as u64;
        buf.resize(len, 0);
        buffered
            .read_exact(&mut buf)
            .map_err(|_| SnapshotError::Invalid)?;
        hasher.update(&buf);
        pos += len;
        let change = parse_change(&buf)?;
        let hash = change.hash();
        if previous_hash.is_some_and(|prev| prev >= hash) {
            return Err(SnapshotError::Invalid);
        }
        previous_hash = Some(hash);
        let len_u32 = u32::try_from(len).map_err(|_| SnapshotError::LimitExceeded)?;
        by_hash.insert(hash, index);
        entries.push(ScannedEntry {
            offset: record_offset,
            len: len_u32,
            deps: change.deps().to_vec(),
        });
    }
    if pos != body_end {
        return Err(SnapshotError::Invalid);
    }
    let mut digest = [0u8; DIGEST];
    buffered
        .read_exact(&mut digest)
        .map_err(|_| SnapshotError::Invalid)?;
    let body_digest = hasher.clone().finalize();
    if body_digest.as_slice() != digest {
        return Err(SnapshotError::Invalid);
    }
    if let Some(expected) = expected_file_sha256 {
        hasher.update(digest);
        if hasher.finalize().as_slice() != expected {
            return Err(SnapshotError::Invalid);
        }
    }
    Ok(ScannedSnapshot {
        metadata,
        entries,
        by_hash,
    })
}

fn archive_size(metadata_len: usize, changes: &[Change]) -> Result<usize, SnapshotError> {
    changes
        .iter()
        .try_fold(HEADER + DIGEST + metadata_len, |size, change| {
            size.checked_add(8)
                .and_then(|s| s.checked_add(change.raw_bytes().len()))
                .ok_or(SnapshotError::LimitExceeded)
        })
}

fn check_limits(bytes: usize, changes: usize, limits: SnapshotLimits) -> Result<(), SnapshotError> {
    if bytes > limits.max_bytes || changes > limits.max_changes {
        Err(SnapshotError::LimitExceeded)
    } else {
        Ok(())
    }
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], SnapshotError> {
    let (value, rest) = input.split_at_checked(len).ok_or(SnapshotError::Invalid)?;
    *input = rest;
    Ok(value)
}

fn length(input: &mut &[u8]) -> Result<usize, SnapshotError> {
    usize::try_from(u64::from_le_bytes(take(input, 8)?.try_into().unwrap()))
        .map_err(|_| SnapshotError::Invalid)
}

pub(crate) fn parse_change(bytes: &[u8]) -> Result<Change, SnapshotError> {
    if bytes.get(8) != Some(&1) {
        return Err(SnapshotError::Invalid);
    }
    let change = Change::try_from(bytes).map_err(|_| SnapshotError::Invalid)?;
    if change.raw_bytes() != bytes || bytes[4..8] != change.hash().as_ref()[..4] {
        return Err(SnapshotError::Invalid);
    }
    Ok(change)
}

fn validate_graph(changes: &[Change]) -> Result<(), SnapshotError> {
    let mut graph = Automerge::new();
    crate::document::apply_changes_batched(&mut graph, changes).map_err(|_| SnapshotError::Invalid)
}

pub(crate) fn verify_stream<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_sha256: &[u8; 32],
    expected_space: &str,
    expected_created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> Result<(), SnapshotError> {
    let scanned = scan_stream(reader, total_len, Some(expected_sha256), limits)?;
    if scanned.metadata.space != expected_space
        || scanned.metadata.created_at_unix_ms != expected_created_at_unix_ms
    {
        return Err(SnapshotError::Invalid);
    }
    Ok(())
}

impl Storage {
    pub async fn snapshot(
        &self,
        space: String,
        created_at_unix_ms: u64,
        limits: SnapshotLimits,
    ) -> StorageResult<SpaceSnapshot> {
        let registry = self.registry;
        self.run(move |connection| {
            let tx = connection.transaction()?;
            registry.check_version(&tx)?;
            let snapshot = capture(
                &tx,
                SnapshotMetadata {
                    space,
                    created_at_unix_ms,
                },
                limits,
            )?;
            tx.commit()?;
            Ok(snapshot)
        })
        .await
    }
}

pub(crate) fn capture(
    connection: &Connection,
    metadata: SnapshotMetadata,
    limits: SnapshotLimits,
) -> StorageResult<SpaceSnapshot> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM documents WHERE space = ?1)",
        [&metadata.space],
        |r| r.get(0),
    )?;
    if !exists {
        return Err(zedone_core::error::CommandError {
            code: zedone_core::error::ErrorCode::NotFound,
        }
        .into());
    }
    let metadata_len = metadata_bytes(&metadata)
        .map_err(|_| StorageError::InvalidDatabase)?
        .len();
    let (count, raw_size): (i64, i64) = connection.query_row(
        "SELECT count(*), coalesce(sum(length(bytes)), 0) FROM changes WHERE space = ?1",
        [&metadata.space],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let count = usize::try_from(count).map_err(|_| StorageError::Unavailable)?;
    let raw_size = usize::try_from(raw_size).map_err(|_| StorageError::Unavailable)?;
    let size = count
        .checked_mul(8)
        .and_then(|s| s.checked_add(raw_size))
        .and_then(|s| s.checked_add(metadata_len))
        .and_then(|s| s.checked_add(HEADER + DIGEST))
        .ok_or(StorageError::Unavailable)?;
    check_limits(size, count, limits).map_err(|_| StorageError::Unavailable)?;
    let mut statement =
        connection.prepare("SELECT hash, bytes FROM changes WHERE space = ?1 ORDER BY hash")?;
    let rows = statement.query_map([&metadata.space], |r| {
        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
    })?;
    let mut changes = Vec::new();
    for row in rows {
        let (hash, bytes) = row?;
        let change = parse_change(&bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash().as_ref() != hash {
            return Err(StorageError::InvalidDatabase);
        }
        changes.push(change);
    }
    validate_graph(&changes).map_err(|_| StorageError::InvalidDatabase)?;
    Ok(SpaceSnapshot { metadata, changes })
}

mod commands;
#[cfg(test)]
mod tests;
