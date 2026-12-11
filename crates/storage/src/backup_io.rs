use crate::{StorageError, StorageResult};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::{Arc, Mutex},
};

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
    pub limit: usize,
    pub offset: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct TreeReply {
    pub entries: Vec<Entry>,
    pub bytes: Vec<u8>,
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
    let text = path.to_str()?;
    let (root, rest) = text.split_once('/').unwrap_or((text, ""));
    let root = root.strip_prefix("saf-")?;
    Some((|| {
        if root.is_empty() || !root.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(StorageError::InvalidDatabase);
        }
        let path: Vec<String> = rest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if path.iter().any(|s| !valid_name(s)) {
            return Err(StorageError::InvalidDatabase);
        }
        backend()?.execute(TreeRequest {
            root: root.into(),
            path,
            operation: operation.into(),
            bytes: bytes.map(Vec::from),
            limit,
            offset: 0,
        })
    })())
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

pub fn read(path: &Path, limit: usize) -> StorageResult<Vec<u8>> {
    if limit > 65536 && path.to_str().is_some_and(|text| text.starts_with("saf-")) {
        let mut bytes = Vec::new();
        loop {
            let part = chunk(path, bytes.len() as u64)?;
            if part.len() > limit - bytes.len() {
                return Err(StorageError::InvalidDatabase);
            }
            bytes
                .try_reserve(part.len())
                .map_err(|_| StorageError::Unavailable)?;
            bytes.extend_from_slice(&part);
            if part.len() < 65536 {
                return Ok(bytes);
            }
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
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    if path.to_str().is_some_and(|text| text.starts_with("saf-")) {
        let mut hex = crate::snapshot::HexWriter::with_byte_capacity(0);
        let mut total = 0usize;
        loop {
            let part = chunk(path, total as u64)?;
            if part.len() > limit - total {
                return Err(StorageError::InvalidDatabase);
            }
            hasher.update(&part);
            io(hex.write_all(&part))?;
            total += part.len();
            if part.len() < 65536 {
                return Ok((hex.into_string(), hasher.finalize().into()));
            }
        }
    }
    let meta = io(fs::symlink_metadata(path))?;
    if !meta.file_type().is_file() {
        return Err(StorageError::InvalidDatabase);
    }
    if meta.len() > limit as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    let mut hex = crate::snapshot::HexWriter::with_byte_capacity(meta.len() as usize);
    let mut file = io(fs::File::open(path))?;
    let mut buf = [0u8; 65536];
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

pub fn write(path: &Path, bytes: &[u8], create: bool) -> StorageResult<()> {
    if bytes.len() > 65536
        && let Some(reply) = external(path, if create { "create" } else { "write" }, Some(&[]), 0)
    {
        reply?;
        for (index, part) in bytes.chunks(65536).enumerate() {
            append(path, (index * 65536) as u64, part)?;
        }
        return Ok(());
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

struct ExternalWriter<'a> {
    path: &'a Path,
    offset: u64,
    buf: Vec<u8>,
}

impl<'a> ExternalWriter<'a> {
    fn new(path: &'a Path) -> Self {
        Self {
            path,
            offset: 0,
            buf: Vec::with_capacity(65536),
        }
    }

    fn flush_chunk(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let len = self.buf.len() as u64;
        append(self.path, self.offset, &self.buf)
            .map_err(|_| std::io::Error::other("backup append failed"))?;
        self.offset = self
            .offset
            .checked_add(len)
            .ok_or_else(|| std::io::Error::other("backup offset overflow"))?;
        self.buf.clear();
        Ok(())
    }
}

impl Write for ExternalWriter<'_> {
    fn write(&mut self, mut input: &[u8]) -> std::io::Result<usize> {
        let total = input.len();
        while !input.is_empty() {
            let space = 65536 - self.buf.len();
            let take = input.len().min(space);
            self.buf.extend_from_slice(&input[..take]);
            input = &input[take..];
            if self.buf.len() == 65536 {
                self.flush_chunk()?;
            }
        }
        Ok(total)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.flush_chunk()
    }
}

pub(crate) fn write_stream<R>(
    path: &Path,
    create: bool,
    work: impl FnOnce(&mut dyn Write) -> StorageResult<R>,
) -> StorageResult<R> {
    if let Some(reply) = external(path, if create { "create" } else { "write" }, Some(&[]), 0) {
        reply?;
        let mut writer = ExternalWriter::new(path);
        let result = work(&mut writer)?;
        io(writer.flush())?;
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
        path: std::path::PathBuf,
        len: u64,
        pos: u64,
        cached_offset: u64,
        cached: Vec<u8>,
    },
}

impl Read for BackupReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::File(file) => file.read(out),
            Self::External {
                path,
                pos,
                cached_offset,
                cached,
                ..
            } => {
                if out.is_empty() {
                    return Ok(0);
                }
                if *pos < *cached_offset || *pos >= *cached_offset + cached.len() as u64 {
                    let fetched = chunk(path, *pos)
                        .map_err(|_| std::io::Error::other("backup chunk read failed"))?;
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

impl std::io::Seek for BackupReader {
    fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
        match self {
            Self::File(file) => file.seek(from),
            Self::External { len, pos, .. } => {
                let target = match from {
                    std::io::SeekFrom::Start(offset) => offset as i128,
                    std::io::SeekFrom::End(delta) => *len as i128 + delta as i128,
                    std::io::SeekFrom::Current(delta) => *pos as i128 + delta as i128,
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

pub(crate) fn open_reader(path: &Path, expected_len: usize) -> StorageResult<BackupReader> {
    if path.to_str().is_some_and(|text| text.starts_with("saf-")) {
        if !exists(path)? {
            return Err(StorageError::InvalidDatabase);
        }
        return Ok(BackupReader::External {
            path: path.to_path_buf(),
            len: expected_len as u64,
            pos: 0,
            cached_offset: 0,
            cached: Vec::new(),
        });
    }
    let meta = io(fs::symlink_metadata(path))?;
    if !meta.file_type().is_file() || meta.len() != expected_len as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(BackupReader::File(io(fs::File::open(path))?))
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
    external_chunk(path, "remove_checked", Some(&digest), bytes)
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
    use std::io::{Seek, SeekFrom};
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
    let text = path.to_str()?;
    let (root, rest) = text.split_once('/')?;
    let root = root.strip_prefix("saf-")?;
    Some((|| {
        if root.is_empty() || !root.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(StorageError::InvalidDatabase);
        }
        let parts: Vec<String> = rest.split('/').map(str::to_owned).collect();
        if parts.iter().any(|s| !valid_name(s)) {
            return Err(StorageError::InvalidDatabase);
        }
        let result = backend()?.execute(TreeRequest {
            root: root.into(),
            path: parts,
            operation: operation.into(),
            bytes: bytes.map(Vec::from),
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
