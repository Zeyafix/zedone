use automerge::{Automerge, Change, ChangeHash, ROOT, ReadDoc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufReader, Read, Seek, SeekFrom};

use crate::{Storage, StorageError, StorageResult};

pub(crate) mod export;
pub(crate) mod import;

pub(crate) const MAGIC: &[u8; 8] = b"ZEDSPACE";
pub(crate) const VERSION: u32 = 1;
pub(crate) const HEADER: usize = 28;
pub(crate) const DIGEST: usize = 32;
const STREAM_BUF_BYTES: usize = 64 * 1024;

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

    pub(crate) fn decode_hex_changes_with_digest(
        hex: &str,
        limits: SnapshotLimits,
    ) -> Result<(Self, [u8; 32]), SnapshotError> {
        if hex.is_empty()
            || !hex.len().is_multiple_of(2)
            || hex.len() / 2 > limits.max_bytes
            || hex.len() / 2 < HEADER + DIGEST
        {
            return Err(SnapshotError::Invalid);
        }
        let total_len = hex.len() / 2;
        check_limits(total_len, 0, limits)?;
        let mut reader = HexReader::new(hex);
        let mut hasher = Sha256::new();
        let mut header = [0u8; HEADER];
        reader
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
        check_limits(total_len, count, limits)?;
        let body_end = total_len - DIGEST;
        let mut pos = HEADER;
        if metadata_len > body_end.saturating_sub(pos) {
            return Err(SnapshotError::Invalid);
        }
        let mut meta_buf = vec![0u8; metadata_len];
        reader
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
        let mut changes = Vec::with_capacity(count);
        let mut buf = Vec::new();
        for _ in 0..count {
            if body_end.saturating_sub(pos) < 8 {
                return Err(SnapshotError::Invalid);
            }
            let mut len_bytes = [0u8; 8];
            reader
                .read_exact(&mut len_bytes)
                .map_err(|_| SnapshotError::Invalid)?;
            hasher.update(len_bytes);
            pos += 8;
            let len = usize::try_from(u64::from_le_bytes(len_bytes))
                .map_err(|_| SnapshotError::Invalid)?;
            if len > body_end.saturating_sub(pos) {
                return Err(SnapshotError::Invalid);
            }
            buf.resize(len, 0);
            reader
                .read_exact(&mut buf)
                .map_err(|_| SnapshotError::Invalid)?;
            hasher.update(&buf);
            pos += len;
            let change = parse_change(&buf)?;
            if changes
                .last()
                .is_some_and(|previous: &Change| previous.hash() >= change.hash())
            {
                return Err(SnapshotError::Invalid);
            }
            changes.push(change);
        }
        if pos != body_end {
            return Err(SnapshotError::Invalid);
        }
        let mut digest = [0u8; DIGEST];
        reader
            .read_exact(&mut digest)
            .map_err(|_| SnapshotError::Invalid)?;
        let body_digest = hasher.clone().finalize();
        if body_digest.as_slice() != digest {
            return Err(SnapshotError::Invalid);
        }
        hasher.update(digest);
        let file_digest: [u8; 32] = hasher.finalize().into();
        Ok((Self { metadata, changes }, file_digest))
    }

    pub fn decode(bytes: &[u8], limits: SnapshotLimits) -> Result<Self, SnapshotError> {
        let (metadata, changes) = decode_parts(bytes, limits)?;
        validate_graph(&changes)?;
        Ok(Self { metadata, changes })
    }

    pub(crate) fn decode_with_names(
        bytes: &[u8],
        limits: SnapshotLimits,
    ) -> Result<(SnapshotMetadata, Vec<String>), SnapshotError> {
        let (metadata, changes) = decode_parts(bytes, limits)?;
        let mut graph = Automerge::new();
        crate::document::apply_changes_batched(&mut graph, &changes)
            .map_err(|_| SnapshotError::Invalid)?;
        let names = graph
            .get_all(ROOT, "name")
            .map_err(|_| SnapshotError::Invalid)?
            .into_iter()
            .filter_map(|(v, _)| v.as_str().map(str::to_owned))
            .collect();
        Ok((metadata, names))
    }
}

fn decode_parts(
    bytes: &[u8],
    limits: SnapshotLimits,
) -> Result<(SnapshotMetadata, Vec<Change>), SnapshotError> {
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
    let mut changes = Vec::with_capacity(count);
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
    Ok((metadata, changes))
}

pub(crate) struct HexReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> HexReader<'a> {
    pub(crate) fn new(hex: &'a str) -> Self {
        Self {
            bytes: hex.as_bytes(),
            pos: 0,
        }
    }
}

pub(crate) const HEX_NIBBLES: [u8; 256] = {
    let mut table = [u8::MAX; 256];
    let digits = b"0123456789abcdef";
    let mut i = 0;
    while i < digits.len() {
        table[digits[i] as usize] = i as u8;
        i += 1;
    }
    table
};

fn decode_hex_slice(src: &[u8], dst: &mut [u8]) -> Result<(), SnapshotError> {
    let mut bad = 0u8;
    for (slot, pair) in dst.iter_mut().zip(src.as_chunks::<2>().0) {
        let hi = HEX_NIBBLES[pair[0] as usize];
        let lo = HEX_NIBBLES[pair[1] as usize];
        bad |= hi | lo;
        *slot = (hi << 4) | lo;
    }
    if bad > 15 {
        return Err(SnapshotError::Invalid);
    }
    Ok(())
}

pub(crate) fn decode_hex_bytes(
    hex: &str,
    limits: SnapshotLimits,
) -> Result<Vec<u8>, SnapshotError> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return Err(SnapshotError::Invalid);
    }
    let raw_len = hex.len() / 2;
    check_limits(raw_len, 0, limits)?;
    let mut out = vec![0u8; raw_len];
    let src = hex.as_bytes();
    let threads = if raw_len >= 256 * 1024 {
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(1)
    } else {
        1
    };
    if threads <= 1 {
        decode_hex_slice(src, &mut out)?;
        return Ok(out);
    }
    let chunk_raw = raw_len.div_ceil(threads);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for (i, dst_chunk) in out.chunks_mut(chunk_raw).enumerate() {
            let start = i * chunk_raw * 2;
            let src_chunk = &src[start..start + dst_chunk.len() * 2];
            handles.push(scope.spawn(move || decode_hex_slice(src_chunk, dst_chunk)));
        }
        for handle in handles {
            handle.join().map_err(|_| SnapshotError::Invalid)??;
        }
        Ok::<(), SnapshotError>(())
    })?;
    Ok(out)
}

impl Read for HexReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let remaining_bytes = (self.bytes.len() - self.pos) / 2;
        let to_read = buf.len().min(remaining_bytes);
        let end = self.pos + to_read * 2;
        for (slot, pair) in buf
            .iter_mut()
            .zip(self.bytes[self.pos..end].as_chunks::<2>().0)
        {
            let hi = HEX_NIBBLES[pair[0] as usize];
            let lo = HEX_NIBBLES[pair[1] as usize];
            if hi | lo > 15 {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            *slot = (hi << 4) | lo;
        }
        self.pos = end;
        Ok(to_read)
    }
}

impl Seek for HexReader<'_> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let len = (self.bytes.len() / 2) as i128;
        let cur = (self.pos / 2) as i128;
        let target = match from {
            SeekFrom::Start(offset) => offset as i128,
            SeekFrom::End(delta) => len + delta as i128,
            SeekFrom::Current(delta) => cur + delta as i128,
        };
        if target < 0 || target > len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid hex seek",
            ));
        }
        self.pos = (target as usize) * 2;
        Ok(target as u64)
    }
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

pub(crate) struct HexWriter {
    out: Vec<u8>,
}

impl HexWriter {
    pub(crate) fn with_byte_capacity(raw_bytes: usize) -> Self {
        Self {
            out: Vec::with_capacity(raw_bytes.saturating_mul(2).saturating_add(64)),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.out.clear();
    }

    pub(crate) fn into_string(self) -> String {
        String::from_utf8(self.out).expect("hex digits are valid UTF-8")
    }
}

impl std::io::Write for HexWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.reserve(buf.len().saturating_mul(2));
        for &byte in buf {
            self.out.push(HEX_DIGITS[(byte >> 4) as usize]);
            self.out.push(HEX_DIGITS[(byte & 0x0f) as usize]);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct TeeHexReader<'a, R: Read + Seek> {
    inner: &'a mut R,
    hex: HexWriter,
}

impl<R: Read + Seek> Read for TeeHexReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            std::io::Write::write_all(&mut self.hex, &buf[..n])?;
        }
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for TeeHexReader<'_, R> {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let pos = self.inner.seek(from)?;
        if pos == 0 {
            self.hex.clear();
        }
        Ok(pos)
    }
}

pub(crate) fn verify_raw_change_hash(
    bytes: &[u8],
    expected_hash: &[u8],
) -> Result<(), SnapshotError> {
    if expected_hash.len() != DIGEST {
        return Err(SnapshotError::Invalid);
    }
    if bytes.len() > 8
        && bytes[0..4] == [0x85, 0x6f, 0x4a, 0x83]
        && bytes[8] == 1
        && bytes[4..8] == expected_hash[..4]
    {
        if Sha256::digest(&bytes[8..]).as_slice() == expected_hash {
            return Ok(());
        }
        return Err(SnapshotError::Invalid);
    }
    let change = parse_change(bytes)?;
    if change.hash().as_ref() != expected_hash {
        return Err(SnapshotError::Invalid);
    }
    Ok(())
}

pub(crate) fn verify_header_and_digest<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_sha256: &[u8; 32],
    expected_space: &str,
    expected_created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> Result<(), SnapshotError> {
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
    if metadata.space != expected_space
        || metadata.created_at_unix_ms != expected_created_at_unix_ms
    {
        return Err(SnapshotError::Invalid);
    }
    drop(meta_buf);
    if count > body_end.saturating_sub(pos) / 9 {
        return Err(SnapshotError::Invalid);
    }
    let mut buf = [0u8; STREAM_BUF_BYTES];
    while pos < body_end {
        let want = (body_end - pos).min(buf.len());
        let n = buffered
            .read(&mut buf[..want])
            .map_err(|_| SnapshotError::Invalid)?;
        if n == 0 {
            return Err(SnapshotError::Invalid);
        }
        hasher.update(&buf[..n]);
        pos += n;
    }
    let mut digest = [0u8; DIGEST];
    buffered
        .read_exact(&mut digest)
        .map_err(|_| SnapshotError::Invalid)?;
    let body_digest = hasher.clone().finalize();
    if body_digest.as_slice() != digest {
        return Err(SnapshotError::Invalid);
    }
    hasher.update(digest);
    if hasher.finalize().as_slice() != expected_sha256 {
        return Err(SnapshotError::Invalid);
    }
    let mut trailing = [0u8; 1];
    if matches!(buffered.read(&mut trailing), Ok(n) if n > 0) {
        return Err(SnapshotError::Invalid);
    }
    Ok(())
}

pub(crate) fn read_verified_hex<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_sha256: &[u8; 32],
    expected_space: &str,
    expected_created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> Result<String, SnapshotError> {
    let cap = usize::try_from(total_len).map_err(|_| SnapshotError::LimitExceeded)?;
    let mut tee = TeeHexReader {
        inner: reader,
        hex: HexWriter::with_byte_capacity(cap),
    };
    verify_header_and_digest(
        &mut tee,
        total_len,
        expected_sha256,
        expected_space,
        expected_created_at_unix_ms,
        limits,
    )?;
    Ok(tee.hex.into_string())
}

pub(crate) fn metadata_bytes(metadata: &SnapshotMetadata) -> Result<Vec<u8>, SnapshotError> {
    if metadata.space.is_empty() {
        return Err(SnapshotError::Invalid);
    }
    serde_json::to_vec(metadata).map_err(|_| SnapshotError::Invalid)
}

fn scan_stream<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_file_sha256: Option<&[u8; 32]>,
    limits: SnapshotLimits,
) -> Result<SnapshotMetadata, SnapshotError> {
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
    let mut previous_hash: Option<ChangeHash> = None;
    let mut buf = Vec::new();
    for _ in 0..count {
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
    let mut trailing = [0u8; 1];
    if matches!(buffered.read(&mut trailing), Ok(n) if n > 0) {
        return Err(SnapshotError::Invalid);
    }
    Ok(metadata)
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

pub(crate) fn verify_archive_stream<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_sha256: &[u8; 32],
    limits: SnapshotLimits,
) -> Result<SnapshotMetadata, SnapshotError> {
    scan_stream(reader, total_len, Some(expected_sha256), limits)
}

pub(crate) fn verify_stream<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    expected_sha256: &[u8; 32],
    expected_space: &str,
    expected_created_at_unix_ms: u64,
    limits: SnapshotLimits,
) -> Result<(), SnapshotError> {
    let metadata = scan_stream(reader, total_len, Some(expected_sha256), limits)?;
    if metadata.space != expected_space
        || metadata.created_at_unix_ms != expected_created_at_unix_ms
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
