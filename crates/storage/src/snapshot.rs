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
        if hex.is_empty() || !hex.len().is_multiple_of(2) {
            return Err(SnapshotError::Invalid);
        }
        let total_len = hex.len() / 2;
        let mut archive = ArchiveReader::open(HexReader::new(hex), total_len, limits)?;
        let mut changes = Vec::with_capacity(archive.header().change_count);
        let mut buf = Vec::new();
        while let Some(change) = archive.next_change(&mut buf) {
            let change = change?;
            if changes
                .last()
                .is_some_and(|previous: &Change| previous.hash() >= change.hash())
            {
                return Err(SnapshotError::Invalid);
            }
            changes.push(change);
        }
        let (metadata, file_digest) = archive.finish(None, true)?;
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

struct RawHeader {
    metadata_len: usize,
    change_count: usize,
    body_end: usize,
}

fn parse_raw_header(
    header: &[u8; HEADER],
    total_len: usize,
    limits: SnapshotLimits,
) -> Result<RawHeader, SnapshotError> {
    check_limits(total_len, 0, limits)?;
    if total_len < HEADER + DIGEST || &header[..8] != MAGIC {
        return Err(SnapshotError::Invalid);
    }
    if header[8..12] != VERSION.to_le_bytes() {
        return Err(SnapshotError::UnsupportedVersion);
    }
    let metadata_len = usize::try_from(u64::from_le_bytes(header[12..20].try_into().unwrap()))
        .map_err(|_| SnapshotError::Invalid)?;
    let change_count = usize::try_from(u64::from_le_bytes(header[20..28].try_into().unwrap()))
        .map_err(|_| SnapshotError::Invalid)?;
    check_limits(total_len, change_count, limits)?;
    let body_end = total_len - DIGEST;
    if metadata_len > body_end.saturating_sub(HEADER) {
        return Err(SnapshotError::Invalid);
    }
    Ok(RawHeader {
        metadata_len,
        change_count,
        body_end,
    })
}

fn parse_metadata(meta_bytes: &[u8]) -> Result<SnapshotMetadata, SnapshotError> {
    let metadata: SnapshotMetadata =
        serde_json::from_slice(meta_bytes).map_err(|_| SnapshotError::Invalid)?;
    metadata_bytes(&metadata)?;
    Ok(metadata)
}

pub(crate) struct ArchiveHeader {
    pub(crate) metadata: SnapshotMetadata,
    pub(crate) change_count: usize,
    pub(crate) body_offset: usize,
    pub(crate) body_end: usize,
}

impl ArchiveHeader {
    pub(crate) fn parse_slice(raw: &[u8], limits: SnapshotLimits) -> Result<Self, SnapshotError> {
        check_limits(raw.len(), 0, limits)?;
        if raw.len() < HEADER + DIGEST {
            return Err(SnapshotError::Invalid);
        }
        let raw_header = parse_raw_header(raw[..HEADER].try_into().unwrap(), raw.len(), limits)?;
        let body_offset = HEADER + raw_header.metadata_len;
        let metadata = parse_metadata(&raw[HEADER..body_offset])?;
        if raw_header.change_count > raw_header.body_end.saturating_sub(body_offset) / 9 {
            return Err(SnapshotError::Invalid);
        }
        Ok(Self {
            metadata,
            change_count: raw_header.change_count,
            body_offset,
            body_end: raw_header.body_end,
        })
    }

    pub(crate) fn record_ranges<'a>(&self, raw: &'a [u8]) -> SliceRecordIter<'a> {
        SliceRecordIter {
            raw,
            pos: self.body_offset,
            body_end: self.body_end,
            remaining: self.change_count,
        }
    }
}

pub(crate) struct SliceRecordIter<'a> {
    raw: &'a [u8],
    pos: usize,
    body_end: usize,
    remaining: usize,
}

impl SliceRecordIter<'_> {
    pub(crate) fn finish(self) -> Result<(), SnapshotError> {
        if self.remaining != 0 || self.pos != self.body_end {
            return Err(SnapshotError::Invalid);
        }
        Ok(())
    }
}

impl Iterator for SliceRecordIter<'_> {
    type Item = Result<(usize, usize), SnapshotError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        if self.body_end.saturating_sub(self.pos) < 8 {
            return Some(Err(SnapshotError::Invalid));
        }
        let len = match usize::try_from(u64::from_le_bytes(
            self.raw[self.pos..self.pos + 8].try_into().unwrap(),
        )) {
            Ok(len) => len,
            Err(_) => return Some(Err(SnapshotError::Invalid)),
        };
        self.pos += 8;
        if len > self.body_end.saturating_sub(self.pos) {
            return Some(Err(SnapshotError::Invalid));
        }
        let start = self.pos;
        self.pos += len;
        Some(Ok((start, self.pos)))
    }
}

struct ArchiveReader<R: Read> {
    reader: R,
    hasher: Sha256,
    header: ArchiveHeader,
    pos: usize,
    remaining: usize,
}

impl<R: Read> ArchiveReader<R> {
    fn open(
        mut reader: R,
        total_len: usize,
        limits: SnapshotLimits,
    ) -> Result<Self, SnapshotError> {
        check_limits(total_len, 0, limits)?;
        if total_len < HEADER + DIGEST {
            return Err(SnapshotError::Invalid);
        }
        let mut raw_header_bytes = [0u8; HEADER];
        reader
            .read_exact(&mut raw_header_bytes)
            .map_err(|_| SnapshotError::Invalid)?;
        let raw_header = parse_raw_header(&raw_header_bytes, total_len, limits)?;
        let mut hasher = Sha256::new();
        hasher.update(raw_header_bytes);
        let mut meta_buf = vec![0u8; raw_header.metadata_len];
        reader
            .read_exact(&mut meta_buf)
            .map_err(|_| SnapshotError::Invalid)?;
        hasher.update(&meta_buf);
        let metadata = parse_metadata(&meta_buf)?;
        let body_offset = HEADER + raw_header.metadata_len;
        if raw_header.change_count > raw_header.body_end.saturating_sub(body_offset) / 9 {
            return Err(SnapshotError::Invalid);
        }
        Ok(Self {
            reader,
            hasher,
            header: ArchiveHeader {
                metadata,
                change_count: raw_header.change_count,
                body_offset,
                body_end: raw_header.body_end,
            },
            pos: body_offset,
            remaining: raw_header.change_count,
        })
    }

    fn header(&self) -> &ArchiveHeader {
        &self.header
    }

    fn next_record_into(&mut self, buf: &mut Vec<u8>) -> Option<Result<(), SnapshotError>> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        if self.header.body_end.saturating_sub(self.pos) < 8 {
            return Some(Err(SnapshotError::Invalid));
        }
        let mut len_bytes = [0u8; 8];
        if self.reader.read_exact(&mut len_bytes).is_err() {
            return Some(Err(SnapshotError::Invalid));
        }
        self.hasher.update(len_bytes);
        self.pos += 8;
        let len = match usize::try_from(u64::from_le_bytes(len_bytes)) {
            Ok(len) => len,
            Err(_) => return Some(Err(SnapshotError::Invalid)),
        };
        if len > self.header.body_end.saturating_sub(self.pos) {
            return Some(Err(SnapshotError::Invalid));
        }
        buf.resize(len, 0);
        if self.reader.read_exact(buf).is_err() {
            return Some(Err(SnapshotError::Invalid));
        }
        self.hasher.update(&*buf);
        self.pos += len;
        Some(Ok(()))
    }

    fn next_change(&mut self, buf: &mut Vec<u8>) -> Option<Result<Change, SnapshotError>> {
        match self.next_record_into(buf)? {
            Ok(()) => Some(parse_change(buf)),
            Err(error) => Some(Err(error)),
        }
    }

    fn skip_remaining_body(&mut self) -> Result<(), SnapshotError> {
        let mut buf = [0u8; STREAM_BUF_BYTES];
        while self.pos < self.header.body_end {
            let want = (self.header.body_end - self.pos).min(buf.len());
            let n = self
                .reader
                .read(&mut buf[..want])
                .map_err(|_| SnapshotError::Invalid)?;
            if n == 0 {
                return Err(SnapshotError::Invalid);
            }
            self.hasher.update(&buf[..n]);
            self.pos += n;
        }
        self.remaining = 0;
        Ok(())
    }

    fn finish(
        mut self,
        expected_file_sha256: Option<&[u8; 32]>,
        check_eof: bool,
    ) -> Result<(SnapshotMetadata, [u8; 32]), SnapshotError> {
        if self.remaining != 0 || self.pos != self.header.body_end {
            return Err(SnapshotError::Invalid);
        }
        let mut digest = [0u8; DIGEST];
        self.reader
            .read_exact(&mut digest)
            .map_err(|_| SnapshotError::Invalid)?;
        let body_digest = self.hasher.clone().finalize();
        if body_digest.as_slice() != digest {
            return Err(SnapshotError::Invalid);
        }
        self.hasher.update(digest);
        let file_digest: [u8; 32] = self.hasher.finalize().into();
        if expected_file_sha256.is_some_and(|expected| expected != &file_digest) {
            return Err(SnapshotError::Invalid);
        }
        if check_eof {
            let mut trailing = [0u8; 1];
            if matches!(self.reader.read(&mut trailing), Ok(n) if n > 0) {
                return Err(SnapshotError::Invalid);
            }
        }
        Ok((self.header.metadata, file_digest))
    }
}

fn open_seek_archive<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    limits: SnapshotLimits,
) -> Result<ArchiveReader<BufReader<&mut R>>, SnapshotError> {
    let total_usize = usize::try_from(total_len).map_err(|_| SnapshotError::LimitExceeded)?;
    check_limits(total_usize, 0, limits)?;
    if total_usize < HEADER + DIGEST {
        return Err(SnapshotError::Invalid);
    }
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|_| SnapshotError::Invalid)?;
    ArchiveReader::open(
        BufReader::with_capacity(STREAM_BUF_BYTES, reader),
        total_usize,
        limits,
    )
}

fn decode_parts(
    bytes: &[u8],
    limits: SnapshotLimits,
) -> Result<(SnapshotMetadata, Vec<Change>), SnapshotError> {
    let header = ArchiveHeader::parse_slice(bytes, limits)?;
    let (body, digest) = bytes.split_at(header.body_end);
    if Sha256::digest(body).as_slice() != digest {
        return Err(SnapshotError::Invalid);
    }
    let mut iter = header.record_ranges(bytes);
    let mut changes = Vec::with_capacity(header.change_count);
    for range in &mut iter {
        let (start, end) = range?;
        let change = parse_change(&bytes[start..end])?;
        if changes
            .last()
            .is_some_and(|previous: &Change| previous.hash() >= change.hash())
        {
            return Err(SnapshotError::Invalid);
        }
        changes.push(change);
    }
    iter.finish()?;
    Ok((header.metadata, changes))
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
    if crate::automerge_wire::has_matching_change_checksum(bytes, expected_hash) {
        if crate::automerge_wire::raw_change_sha256_matches(bytes, expected_hash) {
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
    let mut archive = open_seek_archive(reader, total_len, limits)?;
    if archive.header().metadata.space != expected_space
        || archive.header().metadata.created_at_unix_ms != expected_created_at_unix_ms
    {
        return Err(SnapshotError::Invalid);
    }
    archive.skip_remaining_body()?;
    archive.finish(Some(expected_sha256), true)?;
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
    let mut archive = open_seek_archive(reader, total_len, limits)?;
    let mut previous_hash: Option<ChangeHash> = None;
    let mut buf = Vec::new();
    while let Some(change) = archive.next_change(&mut buf) {
        let hash = change?.hash();
        if previous_hash.is_some_and(|prev| prev >= hash) {
            return Err(SnapshotError::Invalid);
        }
        previous_hash = Some(hash);
    }
    let (metadata, _) = archive.finish(expected_file_sha256, true)?;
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

pub(crate) fn parse_change(bytes: &[u8]) -> Result<Change, SnapshotError> {
    if !crate::automerge_wire::has_change_header(bytes) {
        return Err(SnapshotError::Invalid);
    }
    let change = Change::try_from(bytes).map_err(|_| SnapshotError::Invalid)?;
    if change.raw_bytes() != bytes
        || !crate::automerge_wire::has_matching_change_checksum(bytes, change.hash().as_ref())
    {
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
