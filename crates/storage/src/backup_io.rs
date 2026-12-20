use crate::{StorageError, StorageResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Mutex},
};

pub(crate) const STREAM_CHUNK_BYTES: usize = 512 * 1024;
const MEASURE_BUF_BYTES: usize = 256 * 1024;
const MAX_BASE64_CHUNK_BYTES: usize = 699_052;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub directory: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TreeRequest {
    pub root: String,
    pub path: Vec<String>,
    pub operation: String,
    pub bytes: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
    pub limit: usize,
    pub offset: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct TreeReply {
    pub entries: Vec<Entry>,
    pub bytes: Vec<u8>,
    #[serde(default)]
    pub data: Option<String>,
    #[serde(default)]
    pub stream: Option<String>,
    pub exists: bool,
}

pub trait TreeBackend: Send + Sync {
    fn execute(&self, request: TreeRequest) -> StorageResult<TreeReply>;
}

static TREE: Mutex<Option<Arc<dyn TreeBackend>>> = Mutex::new(None);

#[cfg(test)]
pub(crate) static TREE_TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn register_tree_backend(backend: Arc<dyn TreeBackend>) -> StorageResult<()> {
    *TREE.lock().map_err(|_| StorageError::Unavailable)? = Some(backend);
    Ok(())
}

fn backend() -> StorageResult<Arc<dyn TreeBackend>> {
    TREE.lock()
        .map_err(|_| StorageError::Unavailable)?
        .clone()
        .ok_or(StorageError::Unavailable)
}

const B64_ENCODE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const B64_DECODE: [u8; 256] = {
    let mut table = [0xffu8; 256];
    let mut i = 0;
    while i < 64 {
        table[B64_ENCODE[i] as usize] = i as u8;
        i += 1;
    }
    table
};

pub(crate) fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let v = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(B64_ENCODE[((v >> 18) & 63) as usize] as char);
        out.push(B64_ENCODE[((v >> 12) & 63) as usize] as char);
        out.push(B64_ENCODE[((v >> 6) & 63) as usize] as char);
        out.push(B64_ENCODE[(v & 63) as usize] as char);
    }
    if rem.len() == 1 {
        let v = (rem[0] as u32) << 16;
        out.push(B64_ENCODE[((v >> 18) & 63) as usize] as char);
        out.push(B64_ENCODE[((v >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem.len() == 2 {
        let v = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
        out.push(B64_ENCODE[((v >> 18) & 63) as usize] as char);
        out.push(B64_ENCODE[((v >> 12) & 63) as usize] as char);
        out.push(B64_ENCODE[((v >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

pub(crate) fn decode_base64(input: &str) -> StorageResult<Vec<u8>> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) || bytes.len() > MAX_BASE64_CHUNK_BYTES {
        return Err(StorageError::InvalidDatabase);
    }
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let pad = if bytes[bytes.len() - 1] == b'=' {
        if bytes[bytes.len() - 2] == b'=' { 2 } else { 1 }
    } else {
        0
    };
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3 - pad);
    let (chunks, _) = bytes.as_chunks::<4>();
    let quads = chunks.len();
    for (idx, q) in chunks.iter().enumerate() {
        let last = idx + 1 == quads;
        let a = B64_DECODE[q[0] as usize];
        let b = B64_DECODE[q[1] as usize];
        if (a | b) == 0xff {
            return Err(StorageError::InvalidDatabase);
        }
        if last && q[2] == b'=' && q[3] == b'=' {
            if (b & 0x0f) != 0 {
                return Err(StorageError::InvalidDatabase);
            }
            out.push((a << 2) | (b >> 4));
        } else if last && q[3] == b'=' {
            let c = B64_DECODE[q[2] as usize];
            if c == 0xff || (c & 0x03) != 0 {
                return Err(StorageError::InvalidDatabase);
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = B64_DECODE[q[2] as usize];
            let d = B64_DECODE[q[3] as usize];
            if (c | d) == 0xff {
                return Err(StorageError::InvalidDatabase);
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

fn valid_stream_token(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_saf(path: &Path) -> bool {
    path.to_str().is_some_and(|text| text.starts_with("saf-"))
}

fn parse_saf_parts(path: &Path) -> Option<StorageResult<(String, Vec<String>)>> {
    let text = path.to_str()?;
    #[cfg(windows)]
    let (root, rest) = text.split_once(['/', '\\']).unwrap_or((text, ""));
    #[cfg(not(windows))]
    let (root, rest) = text.split_once('/').unwrap_or((text, ""));
    let root = root.strip_prefix("saf-")?;
    Some((|| {
        if root.is_empty() || !root.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(StorageError::InvalidDatabase);
        }
        #[cfg(windows)]
        let parts: Vec<String> = rest
            .split(['/', '\\'])
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        #[cfg(not(windows))]
        let parts: Vec<String> = rest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if parts.iter().any(|s| !valid_name(s)) {
            return Err(StorageError::InvalidDatabase);
        }
        Ok((root.into(), parts))
    })())
}

fn external_request(
    path: &Path,
    operation: &str,
    bytes: Option<&[u8]>,
    limit: usize,
    offset: u64,
    write_mode: Option<&str>,
    max_bytes: Option<u64>,
) -> Option<StorageResult<TreeReply>> {
    let parsed = parse_saf_parts(path)?;
    Some((|| {
        let (root, parts) = parsed?;
        backend()?.execute(TreeRequest {
            root,
            path: parts,
            operation: operation.into(),
            bytes: bytes.map(Vec::from),
            data: None,
            stream: None,
            write_mode: write_mode.map(str::to_owned),
            sync: None,
            max_bytes,
            limit,
            offset,
        })
    })())
}

fn external_with_offset(
    path: &Path,
    operation: &str,
    bytes: Option<&[u8]>,
    limit: usize,
    offset: u64,
) -> Option<StorageResult<TreeReply>> {
    external_request(path, operation, bytes, limit, offset, None, None)
}

fn stream_call(
    operation: &str,
    token: &str,
    data: Option<String>,
    sync: Option<bool>,
    limit: usize,
    offset: u64,
) -> StorageResult<TreeReply> {
    backend()?.execute(TreeRequest {
        root: String::new(),
        path: Vec::new(),
        operation: operation.into(),
        bytes: None,
        data,
        stream: Some(token.into()),
        write_mode: None,
        sync,
        max_bytes: None,
        limit,
        offset,
    })
}

pub fn label(path: &Path) -> StorageResult<String> {
    if let Some(reply) = external(path, "label", None, 4096) {
        let bytes = reply?.bytes;
        if bytes.len() > 4096 {
            return Err(StorageError::Unavailable);
        }
        return String::from_utf8(bytes).map_err(|_| StorageError::InvalidDatabase);
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or(StorageError::Unavailable)
}

fn io<T>(r: std::io::Result<T>) -> StorageResult<T> {
    r.map_err(|_| StorageError::Unavailable)
}

fn external(
    path: &Path,
    operation: &str,
    bytes: Option<&[u8]>,
    limit: usize,
) -> Option<StorageResult<TreeReply>> {
    external_with_offset(path, operation, bytes, limit, 0)
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
        && name != "."
        && name != ".."
}

pub fn directory(path: &Path) -> StorageResult<()> {
    if let Some(r) = external(path, "directory", None, 0) {
        return r.map(|_| ());
    }
    if io(fs::symlink_metadata(path))?.file_type().is_dir() {
        Ok(())
    } else {
        Err(StorageError::InvalidDatabase)
    }
}

pub fn exists(path: &Path) -> StorageResult<bool> {
    if let Some(r) = external(path, "exists", None, 0) {
        return r.map(|v| v.exists);
    }
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(StorageError::Unavailable),
    }
}

pub fn list(path: &Path) -> StorageResult<Vec<Entry>> {
    if let Some(r) = external(path, "list", None, 0) {
        return r.map(|v| v.entries);
    }
    directory(path)?;
    let mut entries = Vec::new();
    for entry in io(fs::read_dir(path))? {
        if entries.len() >= 10000 {
            return Err(StorageError::Unavailable);
        }
        let entry = io(entry)?;
        let kind = io(entry.file_type())?;
        entries.push(Entry {
            name: entry.file_name().to_string_lossy().into(),
            directory: kind.is_dir(),
        });
    }
    Ok(entries)
}

pub fn measure(path: &Path, limit: usize) -> StorageResult<(usize, [u8; 32])> {
    if limit == 0 {
        return Err(StorageError::InvalidDatabase);
    }
    if let Some(reply) = external_request(path, "measure", None, 0, 0, None, Some(limit as u64)) {
        let reply = reply?;
        if reply.bytes.len() != 40 {
            return Err(StorageError::InvalidDatabase);
        }
        let size = u64::from_le_bytes(reply.bytes[..8].try_into().unwrap());
        if size > limit as u64 {
            return Err(StorageError::InvalidDatabase);
        }
        let size = usize::try_from(size).map_err(|_| StorageError::InvalidDatabase)?;
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&reply.bytes[8..40]);
        return Ok((size, digest));
    }
    let meta = io(fs::symlink_metadata(path))?;
    if !meta.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    if meta.len() > limit as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    let mut file = io(fs::File::open(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; MEASURE_BUF_BYTES];
    let mut total = 0usize;
    loop {
        let n = io(file.read(&mut buf))?;
        if n == 0 {
            break;
        }
        if n > limit - total {
            return Err(StorageError::InvalidDatabase);
        }
        hasher.update(&buf[..n]);
        total += n;
    }
    Ok((total, hasher.finalize().into()))
}

pub fn read(path: &Path, limit: usize) -> StorageResult<Vec<u8>> {
    if limit > 65536 && is_saf(path) {
        let (mut reader, len) = open_reader_any(path)?;
        if len > limit as u64 {
            return Err(StorageError::InvalidDatabase);
        }
        let expected = usize::try_from(len).map_err(|_| StorageError::InvalidDatabase)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve(expected)
            .map_err(|_| StorageError::Unavailable)?;
        let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
        loop {
            let n = io(reader.read(&mut buf))?;
            if n == 0 {
                return Ok(bytes);
            }
            if n > limit - bytes.len() {
                return Err(StorageError::InvalidDatabase);
            }
            bytes
                .try_reserve(n)
                .map_err(|_| StorageError::Unavailable)?;
            bytes.extend_from_slice(&buf[..n]);
        }
    }
    if let Some(r) = external(path, "read", None, limit) {
        return r.and_then(|v| {
            if v.bytes.len() <= limit {
                Ok(v.bytes)
            } else {
                Err(StorageError::InvalidDatabase)
            }
        });
    }
    if !io(fs::symlink_metadata(path))?.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    let mut bytes = Vec::new();
    io(io(fs::File::open(path))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes))?;
    if bytes.len() > limit {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(bytes)
}

pub(crate) fn read_hex_with_digest(path: &Path, limit: usize) -> StorageResult<(String, [u8; 32])> {
    let mut hasher = Sha256::new();
    let (mut reader, len) = open_reader_any(path)?;
    if len > limit as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    let cap = usize::try_from(len).map_err(|_| StorageError::InvalidDatabase)?;
    let mut hex = crate::snapshot::HexWriter::with_byte_capacity(cap);
    let mut buf = vec![
        0u8;
        if is_saf(path) {
            STREAM_CHUNK_BYTES
        } else {
            65536
        }
    ];
    let mut total = 0usize;
    loop {
        let n = io(reader.read(&mut buf))?;
        if n == 0 {
            break;
        }
        if n > limit - total {
            return Err(StorageError::InvalidDatabase);
        }
        hasher.update(&buf[..n]);
        io(hex.write_all(&buf[..n]))?;
        total += n;
    }
    Ok((hex.into_string(), hasher.finalize().into()))
}

pub fn mkdir(path: &Path) -> StorageResult<()> {
    if let Some(r) = external(path, "mkdir", None, 0) {
        return r.map(|_| ());
    }
    io(fs::create_dir(path))?;
    sync(path.parent().ok_or(StorageError::Unavailable)?)
}

#[derive(Clone, Copy)]
enum WriteMode {
    Create,
    Truncate,
    Append,
}

impl WriteMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Truncate => "truncate",
            Self::Append => "append",
        }
    }
}

struct ExternalWriter {
    stream: Option<String>,
    offset: u64,
    buf: Vec<u8>,
}

impl ExternalWriter {
    fn open(path: &Path, mode: WriteMode, offset: u64) -> StorageResult<Self> {
        let reply = external_request(
            path,
            "open_write",
            None,
            0,
            offset,
            Some(mode.as_str()),
            None,
        )
        .ok_or(StorageError::InvalidDatabase)??;
        let token = reply.stream.ok_or(StorageError::InvalidDatabase)?;
        if !valid_stream_token(&token) {
            return Err(StorageError::InvalidDatabase);
        }
        Ok(Self {
            stream: Some(token),
            offset,
            buf: Vec::with_capacity(STREAM_CHUNK_BYTES),
        })
    }

    fn flush_chunk(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let token = self
            .stream
            .as_deref()
            .ok_or_else(|| std::io::Error::other("backup stream closed"))?;
        let len = self.buf.len() as u64;
        let encoded = encode_base64(&self.buf);
        stream_call("stream_write", token, Some(encoded), None, 0, self.offset)
            .map_err(|_| std::io::Error::other("backup stream write failed"))?;
        self.offset = self
            .offset
            .checked_add(len)
            .ok_or_else(|| std::io::Error::other("backup offset overflow"))?;
        self.buf.clear();
        Ok(())
    }

    fn finish(mut self) -> StorageResult<()> {
        io(self.flush_chunk())?;
        let token = self.stream.take().ok_or(StorageError::Unavailable)?;
        stream_call("close_stream", &token, None, Some(true), 0, 0)?;
        Ok(())
    }
}

impl Drop for ExternalWriter {
    fn drop(&mut self) {
        if let Some(token) = self.stream.take() {
            let _ = stream_call("close_stream", &token, None, Some(false), 0, 0);
        }
    }
}

impl Write for ExternalWriter {
    fn write(&mut self, mut input: &[u8]) -> std::io::Result<usize> {
        let total = input.len();
        while !input.is_empty() {
            let space = STREAM_CHUNK_BYTES - self.buf.len();
            let take = input.len().min(space);
            self.buf.extend_from_slice(&input[..take]);
            input = &input[take..];
            if self.buf.len() == STREAM_CHUNK_BYTES {
                self.flush_chunk()?;
            }
        }
        Ok(total)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.flush_chunk()
    }
}

pub fn write(path: &Path, bytes: &[u8], create: bool) -> StorageResult<()> {
    if bytes.len() > 65536 && is_saf(path) {
        let mode = if create {
            WriteMode::Create
        } else {
            WriteMode::Truncate
        };
        let mut writer = ExternalWriter::open(path, mode, 0)?;
        io(writer.write_all(bytes))?;
        return writer.finish();
    }
    if let Some(r) = external(
        path,
        if create { "create" } else { "write" },
        Some(bytes),
        0,
    ) {
        return r.map(|_| ());
    }
    if !create && exists(path)? && !io(fs::symlink_metadata(path))?.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    let mut file = io(fs::OpenOptions::new()
        .write(true)
        .create_new(create)
        .create(!create)
        .truncate(!create)
        .open(path))?;
    io(file.write_all(bytes))?;
    io(file.sync_all())?;
    sync(path.parent().ok_or(StorageError::Unavailable)?)
}

pub(crate) fn write_stream<R>(
    path: &Path,
    create: bool,
    work: impl FnOnce(&mut dyn Write) -> StorageResult<R>,
) -> StorageResult<R> {
    if is_saf(path) {
        let mode = if create {
            WriteMode::Create
        } else {
            WriteMode::Truncate
        };
        let mut writer = ExternalWriter::open(path, mode, 0)?;
        let result = work(&mut writer)?;
        writer.finish()?;
        return Ok(result);
    }
    if !create && exists(path)? && !io(fs::symlink_metadata(path))?.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    let mut file = io(fs::OpenOptions::new()
        .write(true)
        .create_new(create)
        .create(!create)
        .truncate(!create)
        .open(path))?;
    let result = {
        let mut writer = std::io::BufWriter::with_capacity(65536, &mut file);
        let result = work(&mut writer)?;
        io(writer.flush())?;
        result
    };
    io(file.sync_all())?;
    sync(path.parent().ok_or(StorageError::Unavailable)?)?;
    Ok(result)
}

pub(crate) enum BackupReader {
    File(fs::File),
    External {
        stream: Option<String>,
        len: u64,
        pos: u64,
        cached_offset: u64,
        cached: Vec<u8>,
    },
}

impl Drop for BackupReader {
    fn drop(&mut self) {
        if let Self::External { stream, .. } = self
            && let Some(token) = stream.take()
        {
            let _ = stream_call("close_stream", &token, None, Some(false), 0, 0);
        }
    }
}

impl Read for BackupReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::File(file) => file.read(out),
            Self::External {
                stream,
                pos,
                cached_offset,
                cached,
                ..
            } => {
                if out.is_empty() {
                    return Ok(0);
                }
                if *pos < *cached_offset || *pos >= *cached_offset + cached.len() as u64 {
                    let token = stream
                        .as_deref()
                        .ok_or_else(|| std::io::Error::other("backup stream closed"))?;
                    let reply =
                        stream_call("stream_read", token, None, None, STREAM_CHUNK_BYTES, *pos)
                            .map_err(|_| std::io::Error::other("backup stream read failed"))?;
                    let encoded = reply
                        .data
                        .ok_or_else(|| std::io::Error::other("missing stream data"))?;
                    let fetched = decode_base64(&encoded)
                        .map_err(|_| std::io::Error::other("invalid base64 chunk"))?;
                    if fetched.len() > STREAM_CHUNK_BYTES {
                        return Err(std::io::Error::other("oversized stream chunk"));
                    }
                    *cached_offset = *pos;
                    *cached = fetched;
                    if cached.is_empty() {
                        return Ok(0);
                    }
                }
                let start = (*pos - *cached_offset) as usize;
                let avail = cached.len() - start;
                let n = out.len().min(avail);
                out[..n].copy_from_slice(&cached[start..start + n]);
                *pos += n as u64;
                Ok(n)
            }
        }
    }
}

impl Seek for BackupReader {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        match self {
            Self::File(file) => file.seek(from),
            Self::External { len, pos, .. } => {
                let target = match from {
                    SeekFrom::Start(offset) => offset as i128,
                    SeekFrom::End(delta) => *len as i128 + delta as i128,
                    SeekFrom::Current(delta) => *pos as i128 + delta as i128,
                };
                if target < 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "negative seek",
                    ));
                }
                *pos = target as u64;
                Ok(*pos)
            }
        }
    }
}

pub(crate) fn open_reader_any(path: &Path) -> StorageResult<(BackupReader, u64)> {
    if is_saf(path) {
        let reply = external_with_offset(path, "open_read", None, 0, 0)
            .ok_or(StorageError::InvalidDatabase)??;
        let token = reply.stream.ok_or(StorageError::InvalidDatabase)?;
        if !valid_stream_token(&token) || reply.bytes.len() != 8 {
            if valid_stream_token(&token) {
                let _ = stream_call("close_stream", &token, None, Some(false), 0, 0);
            }
            return Err(StorageError::InvalidDatabase);
        }
        let len = u64::from_le_bytes(reply.bytes.try_into().unwrap());
        return Ok((
            BackupReader::External {
                stream: Some(token),
                len,
                pos: 0,
                cached_offset: 0,
                cached: Vec::new(),
            },
            len,
        ));
    }
    let meta = io(fs::symlink_metadata(path))?;
    if !meta.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    let len = meta.len();
    Ok((BackupReader::File(io(fs::File::open(path))?), len))
}

pub(crate) fn open_reader(path: &Path, expected_len: usize) -> StorageResult<BackupReader> {
    let (reader, len) = open_reader_any(path)?;
    if len != expected_len as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(reader)
}

pub(crate) fn verify_prefix_and_offset(source: &Path, target: &Path) -> StorageResult<u64> {
    let (mut target_reader, target_len) = open_reader_any(target)?;
    if target_len == 0 {
        return Ok(0);
    }
    let (mut source_reader, source_len) = open_reader_any(source)?;
    if target_len > source_len {
        return Err(StorageError::InvalidDatabase);
    }
    let mut target_buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut source_buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut offset = 0u64;
    while offset < target_len {
        let want = ((target_len - offset) as usize).min(STREAM_CHUNK_BYTES);
        let n = io(target_reader.read(&mut target_buf[..want]))?;
        if n == 0 {
            return Err(StorageError::InvalidDatabase);
        }
        io(source_reader.read_exact(&mut source_buf[..n]))?;
        if target_buf[..n] != source_buf[..n] {
            return Err(StorageError::InvalidDatabase);
        }
        offset += n as u64;
    }
    Ok(offset)
}

pub(crate) fn copy_file_range(
    source: &Path,
    target: &Path,
    offset: u64,
    create: bool,
) -> StorageResult<()> {
    let (mut reader, source_len) = open_reader_any(source)?;
    if offset > source_len {
        return Err(StorageError::InvalidDatabase);
    }
    if offset > 0 {
        io(reader.seek(SeekFrom::Start(offset)))?;
    }
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    if is_saf(target) {
        let mode = if create {
            WriteMode::Create
        } else {
            WriteMode::Append
        };
        let mut writer = ExternalWriter::open(target, mode, offset)?;
        loop {
            let n = io(reader.read(&mut buf))?;
            if n == 0 {
                break;
            }
            io(writer.write_all(&buf[..n]))?;
        }
        return writer.finish();
    }
    let mut file = if create {
        io(fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target))?
    } else {
        if !io(fs::symlink_metadata(target))?.file_type().is_file() {
            return Err(StorageError::InvalidDatabase);
        }
        let f = io(fs::OpenOptions::new().append(true).open(target))?;
        if io(f.metadata())?.len() != offset {
            return Err(StorageError::InvalidDatabase);
        }
        f
    };
    loop {
        let n = io(reader.read(&mut buf))?;
        if n == 0 {
            break;
        }
        io(file.write_all(&buf[..n]))?;
    }
    io(file.sync_all())?;
    sync(target.parent().ok_or(StorageError::Unavailable)?)
}

pub fn remove_file(path: &Path) -> StorageResult<()> {
    if !exists(path)? {
        return Ok(());
    }
    if let Some(r) = external(path, "remove_file", None, 0) {
        return r.map(|_| ());
    }
    if !io(fs::symlink_metadata(path))?.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    io(fs::remove_file(path))?;
    sync(path.parent().ok_or(StorageError::Unavailable)?)
}

pub(crate) fn rename_file(path: &Path, target: &str) -> StorageResult<()> {
    if !valid_name(target) {
        return Err(StorageError::InvalidDatabase);
    }
    external(path, "rename_file", Some(target.as_bytes()), 0)
        .ok_or(StorageError::InvalidDatabase)?
        .map(|_| ())
}

pub(crate) fn cleanup_capable(path: &Path) -> StorageResult<()> {
    external(path, "cleanup_capable", None, 0)
        .transpose()
        .map(|_| ())
}

pub(crate) fn remove_checked(path: &Path, bytes: u64, digest: [u8; 32]) -> StorageResult<()> {
    external_request(
        path,
        "remove_checked",
        Some(&digest),
        0,
        0,
        None,
        Some(bytes),
    )
    .ok_or(StorageError::InvalidDatabase)?
    .map(|_| ())
}

pub fn remove_dir(path: &Path) -> StorageResult<()> {
    if !exists(path)? {
        return Ok(());
    }
    if let Some(r) = external(path, "remove_dir", None, 0) {
        return r.map(|_| ());
    }
    directory(path)?;
    io(fs::remove_dir(path))?;
    sync(path.parent().ok_or(StorageError::Unavailable)?)
}

pub fn sync(path: &Path) -> StorageResult<()> {
    if let Some(r) = external(path, "sync", None, 0) {
        return r.map(|_| ());
    }
    crate::restore_backup::sync_directory(path)
}

pub fn random_id() -> StorageResult<String> {
    let mut id = [0; 16];
    getrandom::fill(&mut id).map_err(|_| StorageError::Unavailable)?;
    Ok(id.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn chunk(path: &Path, offset: u64) -> StorageResult<Vec<u8>> {
    if let Some(reply) = external_chunk(path, "read_chunk", None, offset) {
        return reply.map(|r| r.bytes);
    }
    if !io(fs::symlink_metadata(path))?.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    let mut file = io(fs::File::open(path))?;
    io(file.seek(SeekFrom::Start(offset)))?;
    let mut bytes = Vec::new();
    io(file.take(65536).read_to_end(&mut bytes))?;
    Ok(bytes)
}

pub fn append(path: &Path, offset: u64, bytes: &[u8]) -> StorageResult<()> {
    if bytes.len() > 65536 {
        return Err(StorageError::InvalidDatabase);
    }
    if let Some(reply) = external_chunk(path, "append", Some(bytes), offset) {
        return reply.map(|_| ());
    }
    if !io(fs::symlink_metadata(path))?.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    let mut file = io(fs::OpenOptions::new().append(true).open(path))?;
    if io(file.metadata())?.len() != offset {
        return Err(StorageError::InvalidDatabase);
    }
    io(file.write_all(bytes))?;
    io(file.sync_all())
}

fn external_chunk(
    path: &Path,
    operation: &str,
    bytes: Option<&[u8]>,
    offset: u64,
) -> Option<StorageResult<TreeReply>> {
    let parsed = parse_saf_parts(path)?;
    Some((|| {
        let (root, parts) = parsed?;
        if parts.is_empty() {
            return Err(StorageError::InvalidDatabase);
        }
        let result = backend()?.execute(TreeRequest {
            root,
            path: parts,
            operation: operation.into(),
            bytes: bytes.map(Vec::from),
            data: None,
            stream: None,
            write_mode: None,
            sync: None,
            max_bytes: None,
            limit: 65536,
            offset,
        })?;
        if result.bytes.len() > 65536 {
            return Err(StorageError::InvalidDatabase);
        }
        Ok(result)
    })())
}

#[cfg(test)]
mod tests;
