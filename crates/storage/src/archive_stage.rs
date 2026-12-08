use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zedone_core::{
    error::{CommandError, ErrorCode},
    snapshots::{
        AbortedArchiveUpload, ArchiveUploadStatus, MAX_ARCHIVE_BYTES,
        MAX_ARCHIVE_UPLOAD_CHUNK_BYTES, StagedArchive, WriteArchiveUpload,
    },
};

use crate::{StorageError, StorageResult, columns::valid_id};

const PREFIX: &str = "\0zedone/internal/archive-upload/v1/";
const REQUEST: &[u8] = b"archive-upload.v1";
const MAX_STAGED_UPLOADS: usize = 8;
const STREAM_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StageRecord {
    subject: String,
    bytes: u64,
    finalized: bool,
    sha256: Option<String>,
    consumed: bool,
}

fn invalid() -> StorageError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
    .into()
}

fn denied() -> StorageError {
    CommandError {
        code: ErrorCode::AccessDenied,
    }
    .into()
}

fn key(upload: &str) -> Vec<u8> {
    format!("{PREFIX}{upload}").into_bytes()
}

pub(crate) fn directory_for(db_path: &Path) -> PathBuf {
    let mut name = db_path.as_os_str().to_owned();
    name.push(".uploads");
    PathBuf::from(name)
}

fn db_directory(connection: &Connection) -> StorageResult<PathBuf> {
    let raw = connection.path().ok_or(StorageError::Unavailable)?;
    if raw.is_empty() {
        return Err(StorageError::Unavailable);
    }
    Ok(directory_for(Path::new(raw)))
}

fn file_path(connection: &Connection, upload: &str) -> StorageResult<PathBuf> {
    if !valid_id(upload) {
        return Err(invalid());
    }
    Ok(db_directory(connection)?.join(format!("{upload}.bin")))
}

fn load_record(connection: &Connection, upload: &str) -> StorageResult<Option<StageRecord>> {
    let row: Option<(Vec<u8>, Vec<u8>)> = connection
        .query_row(
            "SELECT substr(request,1,64), substr(result,1,4097) FROM command_results WHERE key = ?1",
            [key(upload)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(request, result)| {
        if request != REQUEST || result.len() > 4096 {
            return Err(StorageError::InvalidDatabase);
        }
        serde_json::from_slice(&result).map_err(|_| StorageError::InvalidDatabase)
    })
    .transpose()
}

fn save_record(connection: &Connection, upload: &str, record: &StageRecord) -> StorageResult<()> {
    let bytes = serde_json::to_vec(record).map_err(|_| StorageError::Unavailable)?;
    connection.execute(
        "INSERT INTO command_results(key, request, result) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET request = excluded.request, result = excluded.result",
        (key(upload), REQUEST, bytes),
    )?;
    Ok(())
}

fn delete_record(connection: &Connection, upload: &str) -> StorageResult<()> {
    connection.execute("DELETE FROM command_results WHERE key = ?1", [key(upload)])?;
    Ok(())
}

fn list_records(connection: &Connection) -> StorageResult<Vec<(String, StageRecord)>> {
    let mut upper = PREFIX.as_bytes().to_vec();
    upper.push(255);
    let mut stmt = connection.prepare(
        "SELECT key, substr(request,1,64), substr(result,1,4097) FROM command_results WHERE key >= ?1 AND key < ?2 ORDER BY key",
    )?;
    let rows = stmt
        .query_map((PREFIX.as_bytes(), upper.as_slice()), |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, Vec<u8>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut entries = Vec::with_capacity(rows.len());
    for (raw_key, request, result) in rows {
        let upload = std::str::from_utf8(&raw_key[PREFIX.len()..])
            .map_err(|_| StorageError::InvalidDatabase)?;
        if !valid_id(upload) || request != REQUEST || result.len() > 4096 {
            return Err(StorageError::InvalidDatabase);
        }
        let record: StageRecord =
            serde_json::from_slice(&result).map_err(|_| StorageError::InvalidDatabase)?;
        entries.push((upload.to_owned(), record));
    }
    Ok(entries)
}

fn decode_hex_chunk(hex: &str) -> StorageResult<Vec<u8>> {
    if hex.len() > MAX_ARCHIVE_UPLOAD_CHUNK_BYTES * 2 || !hex.len().is_multiple_of(2) {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_bytes().as_chunks::<2>().0 {
        let high = hex_nibble(pair[0])?;
        let low = hex_nibble(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> StorageResult<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(invalid()),
    }
}

pub(crate) fn decode_sha256(value: &str) -> StorageResult<[u8; 32]> {
    if value.len() != 64 {
        return Err(invalid());
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(value.as_bytes().as_chunks::<2>().0) {
        *slot = (hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?;
    }
    Ok(out)
}

fn encode_sha256(digest: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(digest.len() * 2);
    for &byte in digest {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

fn hash_file(file: &mut File, expected_bytes: u64) -> StorageResult<String> {
    file.seek(SeekFrom::Start(0))
        .map_err(|_| StorageError::Unavailable)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_BUFFER_BYTES];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buf).map_err(|_| StorageError::Unavailable)?;
        if read == 0 {
            break;
        }
        total = total
            .checked_add(read as u64)
            .ok_or(StorageError::Unavailable)?;
        if total > expected_bytes {
            return Err(StorageError::Unavailable);
        }
        hasher.update(&buf[..read]);
    }
    if total != expected_bytes {
        return Err(StorageError::Unavailable);
    }
    Ok(encode_sha256(&hasher.finalize()))
}

fn remove_file_and_maybe_dir(dir: &Path, path: &Path) {
    let _ = fs::remove_file(path);
    if fs::read_dir(dir)
        .ok()
        .is_some_and(|mut iter| iter.next().is_none())
    {
        let _ = fs::remove_dir(dir);
    }
}

pub(crate) fn write_upload(
    connection: &Connection,
    request: &WriteArchiveUpload,
    subject: &str,
) -> StorageResult<ArchiveUploadStatus> {
    if !valid_id(&request.upload) {
        return Err(invalid());
    }
    let chunk = decode_hex_chunk(&request.chunk)?;
    let chunk_len = chunk.len() as u64;
    if chunk_len == 0 && (!request.finish || request.offset == 0) {
        return Err(invalid());
    }
    let next_bytes = request
        .offset
        .checked_add(chunk_len)
        .filter(|&n| n <= MAX_ARCHIVE_BYTES as u64)
        .ok_or_else(invalid)?;
    let dir = db_directory(connection)?;
    let path = file_path(connection, &request.upload)?;
    let existing = load_record(connection, &request.upload)?;

    if request.offset == 0 {
        if existing.is_some() {
            return Err(invalid());
        }
        let active_count = list_records(connection)?
            .into_iter()
            .filter(|(_, record)| !record.consumed)
            .count();
        if active_count >= MAX_STAGED_UPLOADS {
            return Err(StorageError::Unavailable);
        }
        fs::create_dir_all(&dir).map_err(|_| StorageError::Unavailable)?;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .read(true)
            .open(&path)
            .map_err(|_| StorageError::Unavailable)?;
        let write_result = (|| -> StorageResult<ArchiveUploadStatus> {
            file.write_all(&chunk)
                .map_err(|_| StorageError::Unavailable)?;
            let sha256 = if request.finish {
                file.sync_all().map_err(|_| StorageError::Unavailable)?;
                Some(encode_sha256(&Sha256::digest(&chunk)))
            } else {
                None
            };
            let record = StageRecord {
                subject: subject.to_owned(),
                bytes: next_bytes,
                finalized: request.finish,
                sha256: sha256.clone(),
                consumed: false,
            };
            save_record(connection, &request.upload, &record)?;
            Ok(ArchiveUploadStatus {
                upload: request.upload.clone(),
                bytes: next_bytes,
                finalized: request.finish,
                sha256,
            })
        })();
        if write_result.is_err() {
            drop(file);
            remove_file_and_maybe_dir(&dir, &path);
        }
        return write_result;
    }

    let mut record = existing.ok_or_else(invalid)?;
    if record.subject != subject {
        return Err(denied());
    }
    if record.finalized || record.consumed || record.bytes != request.offset {
        return Err(invalid());
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|_| StorageError::Unavailable)?;
    let current_len = file
        .metadata()
        .map_err(|_| StorageError::Unavailable)?
        .len();
    if current_len < request.offset {
        return Err(StorageError::Unavailable);
    }
    if current_len > request.offset {
        file.set_len(request.offset)
            .map_err(|_| StorageError::Unavailable)?;
    }
    let write_result = (|| -> StorageResult<ArchiveUploadStatus> {
        if !chunk.is_empty() {
            file.seek(SeekFrom::Start(request.offset))
                .map_err(|_| StorageError::Unavailable)?;
            file.write_all(&chunk)
                .map_err(|_| StorageError::Unavailable)?;
        }
        record.bytes = next_bytes;
        if request.finish {
            file.sync_all().map_err(|_| StorageError::Unavailable)?;
            record.sha256 = Some(hash_file(&mut file, next_bytes)?);
            record.finalized = true;
        }
        save_record(connection, &request.upload, &record)?;
        Ok(ArchiveUploadStatus {
            upload: request.upload.clone(),
            bytes: record.bytes,
            finalized: record.finalized,
            sha256: record.sha256,
        })
    })();
    if write_result.is_err() {
        let _ = file.set_len(request.offset);
    }
    write_result
}

pub(crate) fn abort_upload(
    connection: &Connection,
    upload: &str,
    subject: &str,
) -> StorageResult<AbortedArchiveUpload> {
    if !valid_id(upload) {
        return Err(invalid());
    }
    let Some(mut record) = load_record(connection, upload)? else {
        return Ok(AbortedArchiveUpload {
            upload: upload.to_owned(),
            deleted: false,
        });
    };
    if record.subject != subject {
        return Err(denied());
    }
    if record.consumed {
        return Ok(AbortedArchiveUpload {
            upload: upload.to_owned(),
            deleted: false,
        });
    }
    record.consumed = true;
    save_record(connection, upload, &record)?;
    Ok(AbortedArchiveUpload {
        upload: upload.to_owned(),
        deleted: true,
    })
}

pub(crate) fn open_for_import(
    connection: &Connection,
    staged: &StagedArchive,
    subject: &str,
) -> StorageResult<(File, [u8; 32])> {
    if !valid_id(&staged.upload) || staged.bytes == 0 || staged.bytes > MAX_ARCHIVE_BYTES as u64 {
        return Err(invalid());
    }
    let expected_sha256 = decode_sha256(&staged.sha256)?;
    let record = load_record(connection, &staged.upload)?.ok_or_else(invalid)?;
    if record.subject != subject {
        return Err(denied());
    }
    if !record.finalized
        || record.consumed
        || record.bytes != staged.bytes
        || record.sha256.as_deref() != Some(staged.sha256.as_str())
    {
        return Err(invalid());
    }
    let path = file_path(connection, &staged.upload)?;
    let meta = fs::symlink_metadata(&path).map_err(|_| StorageError::Unavailable)?;
    if !meta.is_file() || meta.len() != staged.bytes {
        return Err(StorageError::Unavailable);
    }
    let file = File::open(&path).map_err(|_| StorageError::Unavailable)?;
    Ok((file, expected_sha256))
}

pub(crate) fn mark_consumed(
    connection: &Connection,
    upload: &str,
    subject: &str,
) -> StorageResult<()> {
    let mut record = load_record(connection, upload)?.ok_or_else(invalid)?;
    if record.subject != subject {
        return Err(denied());
    }
    record.consumed = true;
    save_record(connection, upload, &record)
}

pub(crate) fn cleanup_consumed(connection: &Connection) -> StorageResult<()> {
    let Ok(dir) = db_directory(connection) else {
        return Ok(());
    };
    for (upload, record) in list_records(connection)? {
        if record.consumed {
            let path = dir.join(format!("{upload}.bin"));
            remove_file_and_maybe_dir(&dir, &path);
            delete_record(connection, &upload)?;
        }
    }
    Ok(())
}

pub(crate) fn cleanup_on_startup(connection: &Connection) -> StorageResult<()> {
    let Ok(dir) = db_directory(connection) else {
        return Ok(());
    };
    let mut keep = BTreeSet::new();
    for (upload, record) in list_records(connection)? {
        let path = dir.join(format!("{upload}.bin"));
        let intact = fs::symlink_metadata(&path)
            .ok()
            .is_some_and(|meta| meta.is_file() && meta.len() >= record.bytes);
        if record.consumed || (!record.finalized && !intact) {
            let _ = fs::remove_file(&path);
            delete_record(connection, &upload)?;
        } else {
            keep.insert(format!("{upload}.bin"));
        }
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !keep.contains(&name) {
                let _ = fs::remove_file(entry.path());
            }
        }
        if fs::read_dir(&dir)
            .ok()
            .is_some_and(|mut iter| iter.next().is_none())
        {
            let _ = fs::remove_dir(&dir);
        }
    }
    Ok(())
}

pub(crate) fn cleanup_incomplete(connection: &Connection) -> StorageResult<()> {
    let Ok(dir) = db_directory(connection) else {
        return Ok(());
    };
    for (upload, record) in list_records(connection)? {
        if record.consumed || !record.finalized {
            let path = dir.join(format!("{upload}.bin"));
            remove_file_and_maybe_dir(&dir, &path);
            delete_record(connection, &upload)?;
        }
    }
    Ok(())
}

pub(crate) fn cleanup_inventory(db_path: &Path) -> StorageResult<Option<(PathBuf, Vec<String>)>> {
    let dir = directory_for(db_path);
    if !crate::backup_io::exists(&dir)? {
        return Ok(None);
    }
    let entries = crate::backup_io::list(&dir)?;
    let mut names = Vec::new();
    for entry in entries {
        if !entry.directory
            && let Some(stem) = entry.name.strip_suffix(".bin")
            && valid_id(stem)
        {
            names.push(entry.name);
        }
    }
    names.sort();
    Ok(Some((dir, names)))
}
