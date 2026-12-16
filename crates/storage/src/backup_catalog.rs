use crate::{
    Storage, StorageError, StorageResult, WriteContext, backup_io as io,
    snapshot::{SnapshotLimits, SpaceSnapshot},
};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};
use zedone_core::{
    access::{Credential, RequiredAccess, with_authorized},
    backup_catalog::*,
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, StateVersion, require_current},
    snapshots::{MAX_ARCHIVE_BYTES, MAX_ARCHIVE_CHANGES, SpaceArchive},
    wire::CommandRequest,
};

mod migration;
pub(crate) const KEY: &[u8] = b"\0zedone/internal/backup-location/v1";
const CAP: &str = "\0zedone/internal/backup-folder/v1/";
const RECOVERY_HOLD: &[u8] = b"\0zedone/internal/backup-recovery-hold/v1";
const MAX_CATALOG_BYTES: usize = 1024 * 1024;
const LIMITS: SnapshotLimits = SnapshotLimits {
    max_bytes: MAX_ARCHIVE_BYTES,
    max_changes: MAX_ARCHIVE_CHANGES,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Capability {
    subject: String,
    id: String,
    root: String,
    label: String,
    writable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRecord {
    name: String,
    size: usize,
    digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyRecord {
    id: String,
    files: Vec<FileRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Transfer {
    source: String,
    target: String,
    copies: Vec<CopyRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Deletion {
    root: String,
    copy: CopyRecord,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    #[serde(default)]
    default_root: Option<String>,
    #[serde(deserialize_with = "required_option")]
    current: Option<String>,
    generation: u64,
    #[serde(deserialize_with = "required_option")]
    pending: Option<Transfer>,
    deletions: Vec<Deletion>,
}

fn required_option<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

fn unavailable() -> StorageError {
    StorageError::Unavailable
}
fn rejected(code: ErrorCode) -> StorageError {
    CommandError { code }.into()
}
fn load<T: DeserializeOwned>(c: &Connection, key: &[u8]) -> StorageResult<Option<T>> {
    let row: Option<(Vec<u8>,Vec<u8>)> = c
        .query_row(
            "SELECT substr(request,1,128),substr(result,1,4194305) FROM command_results WHERE key=?1",
            [key],
            |r| Ok((r.get(0)?,r.get(1)?)),
        )
        .optional()?;
    row.map(|(request, bytes)| {
        if request != KEY || bytes.len() > 4194304 {
            return Err(StorageError::InvalidDatabase);
        }
        serde_json::from_slice(&bytes).map_err(|_| StorageError::InvalidDatabase)
    })
    .transpose()
}
fn save(c: &Connection, key: &[u8], value: &impl Serialize) -> StorageResult<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| unavailable())?;
    if bytes.len() > 4194304 {
        return Err(unavailable());
    }
    c.execute("INSERT INTO command_results VALUES (?1,?2,?3) ON CONFLICT(key) DO UPDATE SET request=excluded.request,result=excluded.result", (key, KEY, bytes))?;
    Ok(())
}
fn location(c: &Connection) -> StorageResult<Location> {
    let loc: Location = load(c, KEY)?.unwrap_or_default();
    if let Some(root) = &loc.default_root {
        valid_root(Path::new(root))?;
    }
    if let Some(root) = &loc.current {
        valid_root(Path::new(root))?;
    }
    if loc.deletions.len() > 64 {
        return Err(StorageError::InvalidDatabase);
    }
    for deletion in &loc.deletions {
        valid_root(Path::new(&deletion.root))?;
        valid_record(&deletion.copy)?;
    }
    if let Some(pending) = &loc.pending {
        valid_root(Path::new(&pending.source))?;
        valid_root(Path::new(&pending.target))?;
        let active = loc
            .current
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or(default_folder(c)?);
        if loc.generation == 0
            || pending.copies.len() > 10000
            || Path::new(&pending.target) != active
            || pending.source == pending.target
        {
            return Err(StorageError::InvalidDatabase);
        }
        let mut ids = std::collections::BTreeSet::new();
        for copy in &pending.copies {
            valid_record(copy)?;
            if !ids.insert(&copy.id) {
                return Err(StorageError::InvalidDatabase);
            }
        }
    }
    Ok(loc)
}

fn valid_root(root: &Path) -> StorageResult<()> {
    let text = root.to_str().ok_or(StorageError::InvalidDatabase)?;
    let valid = if let Some(hex) = text.strip_prefix("saf-") {
        !hex.is_empty()
            && hex.len() <= 16384
            && hex.len().is_multiple_of(2)
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else {
        root.is_absolute()
            && !text.contains('\0')
            && !root
                .components()
                .any(|p| matches!(p, std::path::Component::ParentDir))
    };
    if !valid {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(())
}
fn valid_record(record: &CopyRecord) -> StorageResult<()> {
    if !recognized(&record.id) || record.files.is_empty() || record.files.len() > 10002 {
        return Err(StorageError::InvalidDatabase);
    }
    let mut names = std::collections::BTreeSet::new();
    for file in &record.files {
        let permitted = if record.id == migration::INDEX {
            file.name == migration::INDEX
        } else if migration::name(&record.id) {
            matches!(file.name.as_str(), "database.sqlite" | "manifest.json")
                || migration::snapshot_name(&file.name)
        } else {
            matches!(file.name.as_str(), "space.bin" | "commit.json")
        };
        if !permitted || !io::valid_name(&file.name) || file.size == 0 || !names.insert(&file.name)
        {
            return Err(StorageError::InvalidDatabase);
        }
    }
    Ok(())
}
pub(crate) fn default_folder(c: &Connection) -> StorageResult<PathBuf> {
    if let Some(root) = load::<Location>(c, KEY)?.and_then(|loc| loc.default_root) {
        valid_root(Path::new(&root))?;
        return Ok(PathBuf::from(root));
    }
    let db = std::fs::canonicalize(c.path().ok_or_else(unavailable)?).map_err(|_| unavailable())?;
    let name = db.file_name().ok_or_else(unavailable)?.to_string_lossy();
    Ok(db.with_file_name(format!("{name}.backups")))
}
pub(crate) fn folder(c: &Connection) -> StorageResult<PathBuf> {
    Ok(location(c)?
        .current
        .map(PathBuf::from)
        .unwrap_or(default_folder(c)?))
}
pub(crate) fn writable(c: &Connection) -> StorageResult<()> {
    if location(c)?.pending.is_some() || load::<bool>(c, RECOVERY_HOLD)?.unwrap_or(false) {
        return Err(unavailable());
    }
    Ok(())
}

pub(crate) fn cleanup_roots(c: &Connection) -> StorageResult<Vec<PathBuf>> {
    let loc = location(c)?;
    let mut roots = std::collections::BTreeSet::from([default_folder(c)?, folder(c)?]);
    if let Some(pending) = loc.pending {
        roots.insert(PathBuf::from(pending.source));
        roots.insert(PathBuf::from(pending.target));
    }
    for deletion in loc.deletions {
        roots.insert(PathBuf::from(deletion.root));
    }
    let mut upper = CAP.as_bytes().to_vec();
    upper.push(255);
    let mut q = c.prepare(
        "SELECT key FROM command_results WHERE key>=?1 AND key<?2 ORDER BY key LIMIT 10001",
    )?;
    let keys = q
        .query_map((CAP.as_bytes(), upper), |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if keys.len() > 10000 {
        return Err(unavailable());
    }
    for key in keys {
        let cap: Capability = load(c, &key)?.ok_or(StorageError::InvalidDatabase)?;
        valid_root(Path::new(&cap.root))?;
        if cap.writable {
            roots.insert(PathBuf::from(cap.root));
            if roots.len() > 128 {
                return Err(unavailable());
            }
        }
    }
    if roots.len() > 128 {
        return Err(unavailable());
    }
    Ok(roots.into_iter().collect())
}

pub(crate) fn forget_for_cleanup(
    c: &Connection,
    names: &std::collections::BTreeSet<String>,
) -> StorageResult<()> {
    let mut loc = location(c)?;
    loc.deletions.retain(|d| !names.contains(&d.copy.id));
    if let Some(pending) = &mut loc.pending {
        pending.copies.retain(|copy| !names.contains(&copy.id));
        if pending.copies.is_empty() {
            loc.pending = None;
        }
    }
    save(c, KEY, &loc)
}
pub(crate) fn detach_after_recovery(c: &Connection) -> StorageResult<()> {
    save(c, KEY, &Location::default())?;
    let mut upper = CAP.as_bytes().to_vec();
    upper.push(255);
    c.execute(
        "DELETE FROM command_results WHERE key>=?1 AND key<?2",
        (CAP.as_bytes(), upper),
    )?;
    save(c, RECOVERY_HOLD, &true)
}
fn root_text(root: &Path) -> StorageResult<String> {
    root.to_str().map(str::to_owned).ok_or_else(unavailable)
}
fn cap_key(id: &str) -> Vec<u8> {
    format!("{CAP}{id}").into_bytes()
}
fn capability(c: &Connection, subject: &str, id: &str, write: bool) -> StorageResult<Capability> {
    if !crate::columns::valid_id(id) {
        return Err(rejected(ErrorCode::AccessDenied));
    }
    let cap: Capability = load(c, &cap_key(id))?.ok_or(rejected(ErrorCode::AccessDenied))?;
    valid_root(Path::new(&cap.root))?;
    if cap.id != id || cap.subject != subject || (write && !cap.writable) {
        return Err(rejected(ErrorCode::AccessDenied));
    }
    Ok(cap)
}
fn capabilities(c: &Connection, subject: &str) -> StorageResult<Vec<Capability>> {
    let mut upper = CAP.as_bytes().to_vec();
    upper.push(255);
    let mut q =
        c.prepare("SELECT key FROM command_results WHERE key>=?1 AND key<?2 ORDER BY key")?;
    let keys = q
        .query_map((CAP.as_bytes(), upper), |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = Vec::new();
    for key in keys {
        let cap: Capability = load(c, &key)?.ok_or(StorageError::InvalidDatabase)?;
        if cap.subject == subject {
            result.push(cap);
        }
    }
    Ok(result)
}
fn location_view(c: &Connection, subject: &str) -> StorageResult<BackupLocation> {
    let loc = location(c)?;
    let root = root_text(&folder(c)?)?;
    let label = capabilities(c, subject)?
        .into_iter()
        .find(|cap| cap.root == root)
        .map(|cap| cap.label)
        .unwrap_or_else(|| "Папка копий этой установки".into());
    Ok(BackupLocation {
        folder: label,
        version: version(&loc)?,
        is_default: loc.current.is_none(),
        cleanup_pending: loc.pending.is_some() || !loc.deletions.is_empty(),
    })
}
fn version(loc: &Location) -> StorageResult<StateVersion> {
    Ok(StateVersion(
        Sha256::digest(
            serde_json::to_vec(&(loc.current.as_ref(), loc.generation))
                .map_err(|_| unavailable())?,
        )
        .into(),
    ))
}

pub(crate) fn recognized(name: &str) -> bool {
    io::valid_name(name)
        && (name.starts_with("zedone-daily-")
            || name.starts_with("zedone-restore-candidate-")
            || migration::name(name)
            || name == migration::INDEX)
}
fn file_records(path: &Path) -> StorageResult<Vec<FileRecord>> {
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| migration::name(n) || n == migration::INDEX)
    {
        return migration::records(path);
    }
    let mut entries = io::list(path)?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if entries.is_empty()
        || entries.len() > 2
        || entries
            .iter()
            .any(|e| e.directory || !matches!(e.name.as_str(), "space.bin" | "commit.json"))
    {
        return Err(StorageError::InvalidDatabase);
    }
    entries
        .into_iter()
        .map(|e| {
            let limit = if e.name == "space.bin" {
                MAX_ARCHIVE_BYTES
            } else {
                4096
            };
            let (size, digest) = io::measure(&path.join(&e.name), limit)?;
            Ok(FileRecord {
                name: e.name,
                size,
                digest,
            })
        })
        .collect()
}
fn validate_daily_commit(
    commit_bytes: &[u8],
    id: &str,
    space: &str,
    created_at_unix_ms: u64,
    space_size: usize,
    space_digest: &[u8; 32],
) -> StorageResult<()> {
    let marker: serde_json::Value =
        serde_json::from_slice(commit_bytes).map_err(|_| StorageError::InvalidDatabase)?;
    if marker["id"] != id
        || marker["space"] != space
        || marker["created_at_unix_ms"] != created_at_unix_ms
        || marker["bytes"] != space_size
        || marker["digest"] != serde_json::json!(space_digest)
    {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(())
}
fn validate_copy_for_transfer(root: &Path, id: &str) -> StorageResult<CopyRecord> {
    if !recognized(id) || migration::name(id) || id == migration::INDEX {
        return Err(rejected(ErrorCode::InvalidRequest));
    }
    let path = root.join(id);
    let files = file_records(&path)?;
    let space_file = files
        .iter()
        .find(|f| f.name == "space.bin")
        .ok_or(StorageError::InvalidDatabase)?;
    let mut reader = io::open_reader(&path.join("space.bin"), space_file.size)?;
    let metadata = crate::snapshot::verify_archive_stream(
        &mut reader,
        space_file.size as u64,
        &space_file.digest,
        LIMITS,
    )
    .map_err(|_| StorageError::InvalidDatabase)?;
    if metadata.created_at_unix_ms > zedone_core::access_commands::MAX_EXPIRY_UNIX_MS as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    if id.starts_with("zedone-daily-") {
        if !files.iter().any(|f| f.name == "commit.json") {
            return Err(StorageError::InvalidDatabase);
        }
        let commit_bytes = io::read(&path.join("commit.json"), 4096)?;
        validate_daily_commit(
            &commit_bytes,
            id,
            &metadata.space,
            metadata.created_at_unix_ms,
            space_file.size,
            &space_file.digest,
        )?;
    }
    Ok(CopyRecord {
        id: id.into(),
        files,
    })
}
fn inspect_copy(root: &Path, id: &str) -> StorageResult<(CatalogCopy, CopyRecord)> {
    if let Some((group, file)) = id.split_once('@') {
        if !migration::name(group) || !migration::snapshot_name(file) {
            return Err(rejected(ErrorCode::InvalidRequest));
        }
        let (copies, record) = migration::copies(root, group)?;
        return Ok((
            copies
                .into_iter()
                .find(|c| c.id == id)
                .ok_or(rejected(ErrorCode::NotFound))?,
            record,
        ));
    }
    if !recognized(id) {
        return Err(rejected(ErrorCode::InvalidRequest));
    }
    let path = root.join(id);
    let mut entries = io::list(&path)?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if entries.is_empty()
        || entries.len() > 2
        || entries
            .iter()
            .any(|e| e.directory || !matches!(e.name.as_str(), "space.bin" | "commit.json"))
    {
        return Err(StorageError::InvalidDatabase);
    }
    let has_commit = entries.iter().any(|e| e.name == "commit.json");
    if !entries.iter().any(|e| e.name == "space.bin")
        || (id.starts_with("zedone-daily-") && !has_commit)
    {
        return Err(StorageError::InvalidDatabase);
    }
    let commit_bytes = if has_commit {
        Some(io::read(&path.join("commit.json"), 4096)?)
    } else {
        None
    };
    let bytes = io::read(&path.join("space.bin"), MAX_ARCHIVE_BYTES)?;
    let space_digest: [u8; 32] = Sha256::digest(&bytes).into();
    let (metadata, names) = SpaceSnapshot::decode_with_names(&bytes, LIMITS)
        .map_err(|_| StorageError::InvalidDatabase)?;
    if metadata.created_at_unix_ms > zedone_core::access_commands::MAX_EXPIRY_UNIX_MS as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    if let Some(commit) = commit_bytes.as_deref()
        && id.starts_with("zedone-daily-")
    {
        validate_daily_commit(
            commit,
            id,
            &metadata.space,
            metadata.created_at_unix_ms,
            bytes.len(),
            &space_digest,
        )?;
    }
    let mut files = Vec::with_capacity(entries.len());
    if let Some(commit) = commit_bytes {
        files.push(FileRecord {
            name: "commit.json".into(),
            size: commit.len(),
            digest: Sha256::digest(&commit).into(),
        });
    }
    files.push(FileRecord {
        name: "space.bin".into(),
        size: bytes.len(),
        digest: space_digest,
    });
    Ok((
        CatalogCopy {
            id: id.into(),
            space: metadata.space,
            names,
            kind: if id.starts_with("zedone-daily-") {
                "daily"
            } else {
                "recovery"
            }
            .into(),
            created_at_unix_ms: metadata.created_at_unix_ms,
            digest: StateVersion(space_digest),
        },
        CopyRecord {
            id: id.into(),
            files,
        },
    ))
}
fn push_catalog(
    result: &mut BackupCatalog,
    used: &mut usize,
    copy: CatalogCopy,
) -> StorageResult<()> {
    *used = used
        .checked_add(serde_json::to_vec(&copy).map_err(|_| unavailable())?.len())
        .ok_or_else(unavailable)?;
    if *used > MAX_CATALOG_BYTES {
        return Err(unavailable());
    }
    result.copies.push(copy);
    Ok(())
}
fn catalog(c: &Connection, root: &Path) -> StorageResult<BackupCatalog> {
    let mut used = 0;
    let deleted = location(c)?.deletions;
    let mut result = BackupCatalog {
        copies: vec![],
        unreadable: 0,
    };
    for entry in io::list(root)? {
        if !entry.directory
            || !recognized(&entry.name)
            || deleted
                .iter()
                .any(|d| Path::new(&d.root) == root && d.copy.id == entry.name)
        {
            continue;
        }
        if migration::name(&entry.name) {
            match migration::copies(root, &entry.name) {
                Ok((copies, _)) => {
                    for copy in copies {
                        push_catalog(&mut result, &mut used, copy)?;
                    }
                }
                Err(_) => result.unreadable += 1,
            }
            continue;
        }
        match inspect_copy(root, &entry.name) {
            Ok((copy, _)) => push_catalog(&mut result, &mut used, copy)?,
            Err(_) => result.unreadable += 1,
        }
    }
    if serde_json::to_vec(&result)
        .map_err(|_| unavailable())?
        .len()
        > MAX_CATALOG_BYTES
    {
        return Err(unavailable());
    }
    result.copies.sort_by(|a, b| {
        a.space
            .cmp(&b.space)
            .then(b.created_at_unix_ms.cmp(&a.created_at_unix_ms))
            .then(a.id.cmp(&b.id))
    });
    Ok(result)
}
fn check_record(root: &Path, record: &CopyRecord) -> StorageResult<()> {
    valid_root(root)?;
    valid_record(record)?;
    let actual = file_records(&root.join(&record.id))?;
    if actual != record.files {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(())
}
fn remove_record(root: &Path, record: &CopyRecord) -> StorageResult<()> {
    valid_root(root)?;
    valid_record(record)?;
    let dir = root.join(&record.id);
    if record.id == migration::INDEX {
        if io::exists(&dir)? {
            let actual = migration::measure(&dir)?;
            let expected = &record.files[0];
            if actual.size != expected.size || actual.digest != expected.digest {
                return Err(StorageError::InvalidDatabase);
            }
            io::remove_file(&dir)?;
        }
        return Ok(());
    }
    if !io::exists(&dir)? {
        return Ok(());
    }
    for entry in io::list(&dir)? {
        let original = record
            .files
            .iter()
            .find(|f| f.name == entry.name)
            .ok_or(StorageError::InvalidDatabase)?;
        if entry.directory {
            return Err(StorageError::InvalidDatabase);
        }
        let actual = migration::measure(&dir.join(&entry.name))?;
        if actual.size != original.size || actual.digest != original.digest {
            return Err(StorageError::InvalidDatabase);
        }
    }
    for file in &record.files {
        io::remove_file(&dir.join(&file.name))?;
    }
    io::remove_dir(&dir)
}
fn cleanup_files(pending: Option<&Transfer>, deletions: &[Deletion]) -> StorageResult<()> {
    if let Some(pending) = pending {
        for record in &pending.copies {
            check_record(Path::new(&pending.target), record)?;
        }
        for record in &pending.copies {
            remove_record(Path::new(&pending.source), record)?;
        }
    }
    for deletion in deletions {
        remove_record(Path::new(&deletion.root), &deletion.copy)?;
    }
    Ok(())
}

fn cleanup(c: &Connection) -> StorageResult<()> {
    let mut loc = location(c)?;
    cleanup_files(loc.pending.as_ref(), &loc.deletions)?;
    loc.pending = None;
    loc.deletions.clear();
    save(c, KEY, &loc)
}

fn collect_transfer_record(source: &Path, entry: &io::Entry) -> StorageResult<CopyRecord> {
    if migration::name(&entry.name) {
        if !entry.directory {
            return Err(StorageError::InvalidDatabase);
        }
        migration::validate_for_transfer(source, &entry.name)
    } else if entry.name == migration::INDEX {
        Ok(CopyRecord {
            id: entry.name.clone(),
            files: migration::records(&source.join(&entry.name))?,
        })
    } else {
        if !entry.directory {
            return Err(StorageError::InvalidDatabase);
        }
        validate_copy_for_transfer(source, &entry.name)
    }
}

fn sorted_source_entries(source: &Path) -> StorageResult<Vec<io::Entry>> {
    let mut entries = io::list(source)?;
    entries.sort_by(|a, b| {
        (a.name == migration::INDEX)
            .cmp(&(b.name == migration::INDEX))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

fn prepare_transfer_records(source: &Path, target: &Path) -> StorageResult<Vec<CopyRecord>> {
    io::directory(source)?;
    io::directory(target)?;
    let mut copies = Vec::new();
    for entry in sorted_source_entries(source)? {
        if !recognized(&entry.name) {
            continue;
        }
        let record = collect_transfer_record(source, &entry)?;
        migration::transfer_record(source, target, &record)?;
        copies.push(record);
    }
    io::sync(target)?;
    Ok(copies)
}

fn source_matches_prepared(source: &Path, copies: &[CopyRecord]) -> StorageResult<bool> {
    let current: Vec<String> = sorted_source_entries(source)?
        .into_iter()
        .filter(|entry| recognized(&entry.name))
        .map(|entry| entry.name)
        .collect();
    if current.len() != copies.len() {
        return Ok(false);
    }
    for (name, record) in current.iter().zip(copies.iter()) {
        if name != &record.id {
            return Ok(false);
        }
        if name == migration::INDEX {
            let actual = migration::measure(&source.join(name))?;
            if record.files.len() != 1 || record.files[0] != actual {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn preflight_subject(
    connection: &Connection,
    clock_anchor: &std::sync::Mutex<Option<(Instant, i64)>>,
    credential: &[u8; 32],
    command_id: [u8; 16],
) -> Option<String> {
    let (subject, expires_ms) = connection
        .query_row(
            "SELECT p.subject, p.expires_ms FROM access_keys k JOIN access_principals p ON p.subject = k.subject
             WHERE k.verifier = ?1 AND k.active = 1 AND p.revoked = 0",
            [crate::access::verifier(credential).as_slice()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
        )
        .optional()
        .ok()??;
    let (calendar_ms, effective_ms) = connection
        .query_row(
            "SELECT calendar_ms, effective_ms FROM access_clock WHERE singleton = 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .ok()?;
    let wall_ms = crate::clock::millis(SystemTime::now()).ok()?;
    if wall_ms < calendar_ms {
        return None;
    }
    let projected = match clock_anchor.lock().ok().and_then(|g| *g) {
        Some((start, anchor)) => Instant::now()
            .checked_duration_since(start)
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .and_then(|e| anchor.checked_add(e))
            .unwrap_or(i64::MAX),
        None => wall_ms,
    };
    let now_ms = wall_ms.max(projected).max(effective_ms);
    if expires_ms.is_some_and(|exp| now_ms >= exp) {
        return None;
    }
    let key = replay::canonical_json(&("zedone.command.v1", subject.as_str(), command_id)).ok()?;
    let recorded = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM command_results WHERE key = ?1)",
            [key.as_slice()],
            |r| r.get::<_, bool>(0),
        )
        .ok()?;
    if recorded {
        return None;
    }
    Some(subject)
}

impl Storage {
    pub async fn configure_backup_default(&self, root: PathBuf) -> StorageResult<()> {
        valid_root(&root)?;
        if !root.is_absolute() {
            return Err(StorageError::InvalidDatabase);
        }
        self.transact(move |ctx| {
            let c = ctx.connection();
            let previous = default_folder(c)?;
            if previous == root {
                return Ok(());
            }
            let mut loc = location(c)?;
            if loc.current.is_none()
                && (loc.default_root.is_some()
                    || crate::daily_backup::has_policy(c)?
                    || loc.pending.is_some()
                    || io::exists(&previous).unwrap_or(true))
            {
                loc.current = Some(root_text(&previous)?);
            }
            loc.default_root = Some(root_text(&root)?);
            loc.generation = loc.generation.checked_add(1).ok_or_else(unavailable)?;
            save(c, KEY, &loc)
        })
        .await
    }

    pub async fn select_backup_folder(
        &self,
        secret: Vec<u8>,
        root: Option<String>,
        writable: bool,
    ) -> StorageResult<BackupFolder> {
        self.timed_transact(move |ctx, clock| {
            let result = with_authorized(
                ctx,
                &Credential(&secret),
                &[RequiredAccess::ActiveGrant],
                clock,
                |ctx, subject| {
                    let result = (|| {
                        let path = match root {
                            Some(root) if root.starts_with("saf-") => PathBuf::from(root),
                            Some(root) => std::fs::canonicalize(root).map_err(|_| unavailable())?,
                            None => {
                                let root = default_folder(ctx.connection())?;
                                if writable && !io::exists(&root)? {
                                    io::mkdir(&root)?;
                                }
                                root
                            }
                        };
                        io::directory(&path)?;
                        let current = folder(ctx.connection())?;
                        if writable
                            && current == default_folder(ctx.connection())?
                            && !io::exists(&current)?
                        {
                            io::mkdir(&current)?;
                        }
                        let mut roots = vec![path];
                        if writable && !roots.contains(&current) {
                            roots.push(current);
                        }
                        let mut selected = None;
                        let mut existing = capabilities(ctx.connection(), subject)?;
                        for root in roots {
                            if let Some(cap) = existing.iter().find(|cap| {
                                Path::new(&cap.root) == root && cap.writable == writable
                            }) {
                                if selected.is_none() {
                                    selected = Some(BackupFolder {
                                        id: cap.id.clone(),
                                        label: cap.label.clone(),
                                        writable: cap.writable,
                                    });
                                }
                                continue;
                            }
                            if existing.len() >= 64 {
                                return Err(unavailable());
                            }
                            let id = io::random_id()?;
                            let label = if root == default_folder(ctx.connection())? {
                                "Папка по умолчанию".into()
                            } else if root.to_string_lossy().starts_with("saf-") {
                                io::label(&root)?
                            } else {
                                root_text(&root)?
                            };
                            let cap = Capability {
                                subject: subject.into(),
                                id: id.clone(),
                                root: root_text(&root)?,
                                label: label.clone(),
                                writable,
                            };
                            save(ctx.connection(), &cap_key(&id), &cap)?;
                            existing.push(cap);
                            if selected.is_none() {
                                selected = Some(BackupFolder {
                                    id,
                                    label,
                                    writable,
                                });
                            }
                        }
                        if writable {
                            ctx.connection().execute(
                                "DELETE FROM command_results WHERE key=?1",
                                [RECOVERY_HOLD],
                            )?;
                        }
                        selected.ok_or_else(unavailable)
                    })();
                    Ok(ctx.checked(result)?)
                },
            );
            Ok(result?)
        })
        .await
    }
    pub async fn execute_backup_location_change(
        &self,
        credential: [u8; 32],
        request: CommandRequest<ChangeBackupLocation>,
    ) -> StorageResult<Execution<BackupLocation>> {
        if request.operation != ChangeBackupLocation::NAME || request.id == [0; 16] {
            return Err(rejected(ErrorCode::InvalidRequest));
        }
        let _guard = self.backup_transfer_lock.lock().await;
        for _ in 0..3 {
            let folder_id = request.parameters.folder.clone();
            let expected = request.parameters.expected;
            let command_id = request.id;
            let clock_anchor = self.clock_anchor.clone();
            let preflight = self
                .read(move |ctx| {
                    let c = ctx.connection();
                    let Some(subject) =
                        preflight_subject(c, &clock_anchor, &credential, command_id)
                    else {
                        return Ok(None);
                    };
                    let Ok(cap) = capability(c, &subject, &folder_id, true) else {
                        return Ok(None);
                    };
                    let Ok(source) = folder(c) else {
                        return Ok(None);
                    };
                    let target = PathBuf::from(&cap.root);
                    let Ok(loc) = location(c) else {
                        return Ok(None);
                    };
                    if version(&loc)? != expected
                        || !capabilities(c, &subject)?
                            .iter()
                            .any(|c| c.writable && Path::new(&c.root) == source)
                        || loc.pending.is_some()
                        || !loc.deletions.is_empty()
                        || source == target
                        || target.starts_with(&source)
                        || source.starts_with(&target)
                    {
                        return Ok(None);
                    }
                    Ok(Some((source, target)))
                })
                .await?;
            let Some((source, target)) = preflight else {
                return self
                    .timed_transact(move |ctx, clock| {
                        Ok(zedone_core::backup_catalog::change(
                            ctx,
                            &Credential(&credential),
                            clock,
                            &request,
                        )?)
                    })
                    .await;
            };
            let source_work = source.clone();
            let target_work = target.clone();
            let copies = tokio::task::spawn_blocking(move || {
                prepare_transfer_records(&source_work, &target_work)
            })
            .await
            .map_err(|_| unavailable())??;
            let req = CommandRequest {
                id: request.id,
                operation: request.operation.clone(),
                parameters: request.parameters.clone(),
            };
            let attempt = self
                .timed_transact(move |ctx, clock| {
                    enum Attempt {
                        Done(Execution<BackupLocation>),
                        Retry,
                    }
                    let out = with_authorized(
                        ctx,
                        &Credential(&credential),
                        &[RequiredAccess::ActiveGrant],
                        clock,
                        |ctx, subject| {
                            ctx.authorize_folder(subject, &req.parameters.folder, true)?;
                            let replay_key =
                                replay::canonical_json(&("zedone.command.v1", subject, req.id))
                                    .map_err(|_| CommandError {
                                        code: ErrorCode::Unavailable,
                                    })?;
                            let recorded = ctx.read().recorded(&replay_key).map(|r| r.is_some());
                            let has_replay = ctx.checked(recorded)?;
                            if has_replay {
                                let execution = replay::execute_as(
                                    ctx,
                                    &Credential(&credential),
                                    clock,
                                    &[RequiredAccess::ActiveGrant],
                                    req.id,
                                    &req.parameters,
                                    |ctx, subject| ctx.backup_change(subject, &req.parameters),
                                )?;
                                return Ok(Attempt::Done(execution));
                            }
                            let verified = (|| -> StorageResult<bool> {
                                let cap = capability(
                                    ctx.connection(),
                                    subject,
                                    &req.parameters.folder,
                                    true,
                                )?;
                                let current_source = folder(ctx.connection())?;
                                let current_target = PathBuf::from(&cap.root);
                                let loc = location(ctx.connection())?;
                                require_current(req.parameters.expected, version(&loc)?)?;
                                if !capabilities(ctx.connection(), subject)?
                                    .iter()
                                    .any(|c| c.writable && Path::new(&c.root) == current_source)
                                {
                                    return Err(rejected(ErrorCode::AccessDenied));
                                }
                                if loc.pending.is_some() || !loc.deletions.is_empty() {
                                    return Err(unavailable());
                                }
                                if current_source != source || current_target != target {
                                    return Ok(false);
                                }
                                source_matches_prepared(&source, &copies)
                            })();
                            if !ctx.checked(verified)? {
                                return Ok(Attempt::Retry);
                            }
                            let mut prepared = Some(copies);
                            let execution = replay::execute_as(
                                ctx,
                                &Credential(&credential),
                                clock,
                                &[RequiredAccess::ActiveGrant],
                                req.id,
                                &req.parameters,
                                |ctx, subject| {
                                    let result = (|| {
                                        let cap = capability(
                                            ctx.connection(),
                                            subject,
                                            &req.parameters.folder,
                                            true,
                                        )?;
                                        let current_source = folder(ctx.connection())?;
                                        let current_target = PathBuf::from(&cap.root);
                                        let mut loc = location(ctx.connection())?;
                                        require_current(req.parameters.expected, version(&loc)?)?;
                                        let records = prepared.take().ok_or_else(unavailable)?;
                                        loc.current = if current_target
                                            == default_folder(ctx.connection())?
                                        {
                                            None
                                        } else {
                                            Some(cap.root.clone())
                                        };
                                        loc.generation = loc
                                            .generation
                                            .checked_add(1)
                                            .ok_or_else(unavailable)?;
                                        loc.pending = Some(Transfer {
                                            source: root_text(&current_source)?,
                                            target: cap.root,
                                            copies: records,
                                        });
                                        save(ctx.connection(), KEY, &loc)?;
                                        location_view(ctx.connection(), subject)
                                    })();
                                    Ok(ctx.checked(result)?)
                                },
                            )?;
                            Ok(Attempt::Done(execution))
                        },
                    );
                    match out {
                        Ok(Attempt::Done(execution)) => Ok(Some(execution)),
                        Ok(Attempt::Retry) => Ok(None),
                        Err(error) => Err(error.into()),
                    }
                })
                .await?;
            if let Some(execution) = attempt {
                return Ok(execution);
            }
        }
        self.timed_transact(move |ctx, clock| {
            Ok(zedone_core::backup_catalog::change(
                ctx,
                &Credential(&credential),
                clock,
                &request,
            )?)
        })
        .await
    }

    pub async fn execute_backup_location_cleanup(
        &self,
        credential: [u8; 32],
        request: CommandRequest<CleanupBackupLocation>,
    ) -> StorageResult<Execution<BackupLocation>> {
        if request.operation != CleanupBackupLocation::NAME || request.id == [0; 16] {
            return Err(rejected(ErrorCode::InvalidRequest));
        }
        let _guard = self.backup_transfer_lock.lock().await;
        let expected = request.parameters.expected;
        let command_id = request.id;
        let clock_anchor = self.clock_anchor.clone();
        let preflight = self
            .read(move |ctx| {
                let c = ctx.connection();
                let Some(subject) = preflight_subject(c, &clock_anchor, &credential, command_id)
                else {
                    return Ok(None);
                };
                let Ok(loc) = location(c) else {
                    return Ok(None);
                };
                let Ok(root) = folder(c) else {
                    return Ok(None);
                };
                if version(&loc)? != expected
                    || !capabilities(c, &subject)?
                        .iter()
                        .any(|c| c.writable && Path::new(&c.root) == root)
                    || (loc.pending.is_none() && loc.deletions.is_empty())
                {
                    return Ok(None);
                }
                Ok(Some((loc.generation, loc.pending, loc.deletions)))
            })
            .await?;
        let Some((generation, pending, deletions)) = preflight else {
            return self
                .timed_transact(move |ctx, clock| {
                    Ok(zedone_core::backup_catalog::cleanup(
                        ctx,
                        &Credential(&credential),
                        clock,
                        &request,
                    )?)
                })
                .await;
        };
        let pending_work = pending.clone();
        let deletions_work = deletions.clone();
        tokio::task::spawn_blocking(move || cleanup_files(pending_work.as_ref(), &deletions_work))
            .await
            .map_err(|_| unavailable())??;
        self.timed_transact(move |ctx, clock| {
            let result = with_authorized(
                ctx,
                &Credential(&credential),
                &[RequiredAccess::ActiveGrant],
                clock,
                |ctx, _subject| {
                    replay::execute_as(
                        ctx,
                        &Credential(&credential),
                        clock,
                        &[RequiredAccess::ActiveGrant],
                        request.id,
                        &request.parameters,
                        |ctx, subject| {
                            let result = (|| {
                                let mut loc = location(ctx.connection())?;
                                require_current(request.parameters.expected, version(&loc)?)?;
                                let root = folder(ctx.connection())?;
                                if !capabilities(ctx.connection(), subject)?
                                    .iter()
                                    .any(|cap| cap.writable && Path::new(&cap.root) == root)
                                {
                                    return Err(rejected(ErrorCode::AccessDenied));
                                }
                                if loc.generation == generation
                                    && loc.pending == pending
                                    && loc.deletions == deletions
                                {
                                    loc.pending = None;
                                    loc.deletions.clear();
                                    save(ctx.connection(), KEY, &loc)?;
                                } else {
                                    cleanup(ctx.connection())?;
                                }
                                location_view(ctx.connection(), subject)
                            })();
                            Ok(ctx.checked(result)?)
                        },
                    )
                },
            );
            Ok(result?)
        })
        .await
    }

    pub async fn cleanup_backup_location(&self) -> StorageResult<()> {
        let _guard = self.backup_transfer_lock.lock().await;
        let (generation, pending, deletions) = self
            .background_read(|ctx| {
                let loc = location(ctx.connection())?;
                Ok((loc.generation, loc.pending, loc.deletions))
            })
            .await?;
        if pending.is_none() && deletions.is_empty() {
            return Ok(());
        }
        let pending_work = pending.clone();
        let deletions_work = deletions.clone();
        tokio::task::spawn_blocking(move || cleanup_files(pending_work.as_ref(), &deletions_work))
            .await
            .map_err(|_| unavailable())??;
        self.background_transact(move |ctx| {
            let mut loc = location(ctx.connection())?;
            if loc.generation == generation && loc.pending == pending && loc.deletions == deletions
            {
                loc.pending = None;
                loc.deletions.clear();
                return save(ctx.connection(), KEY, &loc);
            }
            cleanup(ctx.connection())
        })
        .await
    }
}

impl CatalogStore for WriteContext<'_> {
    fn backup_forget(
        &mut self,
        subject: &str,
        p: &ForgetBackupFolder,
    ) -> CommandResult<BackupFolders> {
        let result = (|| {
            capability(self.connection(), subject, &p.folder, false)?;
            self.connection().execute(
                "DELETE FROM command_results WHERE key=?1",
                [cap_key(&p.folder)],
            )?;
            Ok(())
        })();
        self.checked(result)?;
        self.backup_folders(subject, &InspectBackupFolders {})
    }
    fn authorize_folder(&mut self, subject: &str, id: &str, write: bool) -> CommandResult<()> {
        self.checked(capability(self.connection(), subject, id, write))?;
        Ok(())
    }

    fn backup_folders(
        &mut self,
        subject: &str,
        _: &InspectBackupFolders,
    ) -> CommandResult<BackupFolders> {
        let result = capabilities(self.connection(), subject).map(|caps| BackupFolders {
            folders: caps
                .into_iter()
                .map(|cap| BackupFolder {
                    id: cap.id,
                    label: cap.label,
                    writable: cap.writable,
                })
                .collect(),
        });
        Ok(self.checked(result)?)
    }
    fn backup_location(
        &mut self,
        subject: &str,
        _: &InspectBackupLocation,
    ) -> CommandResult<BackupLocation> {
        Ok(self.checked(location_view(self.connection(), subject))?)
    }
    fn backup_catalog(&mut self, subject: &str, p: &CatalogFolder) -> CommandResult<BackupCatalog> {
        let result = (|| {
            let cap = capability(self.connection(), subject, &p.folder, false)?;
            catalog(self.connection(), Path::new(&cap.root))
        })();
        Ok(self.checked(result)?)
    }
    fn backup_read(&mut self, subject: &str, p: &CatalogRead) -> CommandResult<SpaceArchive> {
        let result = (|| {
            let cap = capability(self.connection(), subject, &p.folder, false)?;
            let (copy, _) = inspect_copy(Path::new(&cap.root), &p.copy)?;
            require_current(p.expected, copy.digest)?;
            let path = if let Some((group, file)) = p.copy.split_once('@') {
                Path::new(&cap.root).join(group).join(file)
            } else {
                Path::new(&cap.root).join(&p.copy).join("space.bin")
            };
            let (archive, digest) = io::read_hex_with_digest(&path, MAX_ARCHIVE_BYTES)?;
            if digest != p.expected.0 {
                return Err(rejected(ErrorCode::StaleState));
            }
            Ok(SpaceArchive { archive })
        })();
        Ok(self.checked(result)?)
    }
    fn backup_delete(&mut self, subject: &str, p: &CatalogDelete) -> CommandResult<BackupDeleted> {
        let result = (|| {
            let cap = capability(self.connection(), subject, &p.folder, true)?;
            let root = Path::new(&cap.root);
            let (copy, record) = inspect_copy(root, &p.copy)?;
            require_current(p.expected, copy.digest)?;
            if copy.kind == "migration" {
                return Err(rejected(ErrorCode::AccessDenied));
            }
            let mut loc = location(self.connection())?;
            if loc.pending.is_some() || loc.deletions.len() >= 64 {
                return Err(unavailable());
            }
            if root == folder(self.connection())? {
                crate::daily_backup::forget_copy(self.connection(), &copy.space, &copy.id)?;
                crate::recovery::forget_copy(self.connection(), &copy.space, &copy.id)?;
            }
            loc.deletions.push(Deletion {
                root: cap.root,
                copy: record,
            });
            save(self.connection(), KEY, &loc)?;
            Ok(BackupDeleted {
                deleted: true,
                cleanup_pending: true,
            })
        })();
        Ok(self.checked(result)?)
    }
    fn backup_change(
        &mut self,
        subject: &str,
        p: &ChangeBackupLocation,
    ) -> CommandResult<BackupLocation> {
        let result = (|| {
            let cap = capability(self.connection(), subject, &p.folder, true)?;
            let source = folder(self.connection())?;
            let target = PathBuf::from(&cap.root);
            let mut loc = location(self.connection())?;
            require_current(p.expected, version(&loc)?)?;
            if !capabilities(self.connection(), subject)?
                .iter()
                .any(|cap| cap.writable && Path::new(&cap.root) == source)
            {
                return Err(rejected(ErrorCode::AccessDenied));
            }
            if loc.pending.is_some() || !loc.deletions.is_empty() {
                return Err(unavailable());
            }
            if source == target {
                return location_view(self.connection(), subject);
            }
            if target.starts_with(&source) || source.starts_with(&target) {
                return Err(rejected(ErrorCode::InvalidRequest));
            }
            let copies = prepare_transfer_records(&source, &target)?;
            loc.current = if target == default_folder(self.connection())? {
                None
            } else {
                Some(cap.root.clone())
            };
            loc.generation = loc.generation.checked_add(1).ok_or_else(unavailable)?;
            loc.pending = Some(Transfer {
                source: root_text(&source)?,
                target: cap.root,
                copies,
            });
            save(self.connection(), KEY, &loc)?;
            location_view(self.connection(), subject)
        })();
        Ok(self.checked(result)?)
    }
    fn backup_cleanup(
        &mut self,
        subject: &str,
        p: &CleanupBackupLocation,
    ) -> CommandResult<BackupLocation> {
        let result = (|| {
            let loc = location(self.connection())?;
            require_current(p.expected, version(&loc)?)?;
            let root = folder(self.connection())?;
            if !capabilities(self.connection(), subject)?
                .iter()
                .any(|cap| cap.writable && Path::new(&cap.root) == root)
            {
                return Err(rejected(ErrorCode::AccessDenied));
            }
            cleanup(self.connection())?;
            location_view(self.connection(), subject)
        })();
        Ok(self.checked(result)?)
    }
}

#[cfg(test)]
mod tests;
