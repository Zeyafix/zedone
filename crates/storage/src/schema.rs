use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction};

use crate::{StorageError, StorageResult};

const APPLICATION_ID: i64 = 0x5a45444e;

pub(crate) struct Schema {
    pub version: i64,
    pub sql: &'static str,
    pub seed: Option<fn(&Transaction<'_>) -> StorageResult<()>>,
    pub upgrade: Option<fn(&Transaction<'_>) -> StorageResult<()>>,
    pub archive: ArchiveAdapter,
    pub validate: Option<fn(&Connection) -> StorageResult<()>>,
}
#[derive(Clone, Copy)]
pub(crate) struct ArchiveAdapter {
    pub spaces:
        fn(&Connection, crate::migration_backup::BackupLimits) -> StorageResult<Vec<String>>,
    pub capture: fn(
        &Connection,
        crate::snapshot::SnapshotMetadata,
        crate::snapshot::SnapshotLimits,
    ) -> StorageResult<crate::snapshot::SpaceSnapshot>,
}
pub(crate) const V1_ARCHIVE: ArchiveAdapter = ArchiveAdapter {
    spaces: crate::migration_backup::spaces_v1,
    capture: crate::snapshot::capture,
};
const SCHEMAS: &[Schema] = &[Schema {
    version: 1,
    sql: include_str!("schema/v1.sql"),
    seed: Some(crate::clock::seed),
    upgrade: None,
    archive: V1_ARCHIVE,
    validate: Some(crate::clock::validate),
}];
#[derive(Clone, Copy)]
pub(crate) struct Registry(pub &'static [Schema]);
pub(crate) const REGISTRY: Registry = Registry(SCHEMAS);

impl Registry {
    pub fn current(self) -> &'static Schema {
        &self.0[self.0.len() - 1]
    }

    pub fn known(self, connection: &Connection) -> StorageResult<&'static Schema> {
        let (application, version) = identity(connection)?;
        if application != APPLICATION_ID {
            return Err(StorageError::InvalidDatabase);
        }
        self.0
            .iter()
            .find(|schema| schema.version == version)
            .ok_or(StorageError::UnsupportedSchema)
    }

    pub fn check_version(self, connection: &Connection) -> StorageResult<()> {
        if self.known(connection)?.version != self.current().version {
            return Err(StorageError::UnsupportedSchema);
        }
        Ok(())
    }

    pub fn validate(self, connection: &Connection) -> StorageResult<()> {
        check_schema_layout(connection, self.known(connection)?)?;
        check_integrity(connection)
    }

    pub fn target(self, connection: &Connection) -> StorageResult<()> {
        self.check_version(connection)?;
        check_schema_layout(connection, self.current())?;
        check_integrity_with(connection, "PRAGMA integrity_check")
    }

    pub fn admit_current(self, connection: &Connection, path: Option<&Path>) -> StorageResult<()> {
        self.check_version(connection)?;
        check_file_bounds(connection, path)?;
        check_schema_layout(connection, self.current())?;
        check_fast_integrity(connection)
    }

    pub fn migrate(self, tx: &Transaction<'_>) -> StorageResult<()> {
        self.validate(tx)?;
        let source = self.known(tx)?.version;
        for schema in self.0.iter().filter(|s| s.version > source) {
            (schema.upgrade.ok_or(StorageError::UnsupportedSchema)?)(tx)?;
            tx.pragma_update(None, "user_version", schema.version)?;
            check_schema_layout(tx, schema)?;
            check_integrity(tx)?;
        }
        self.target(tx)
    }
}

fn identity(connection: &Connection) -> StorageResult<(i64, i64)> {
    Ok((
        connection.pragma_query_value(None, "application_id", |r| r.get(0))?,
        connection.pragma_query_value(None, "user_version", |r| r.get(0))?,
    ))
}

pub(crate) fn check_version(connection: &Connection) -> StorageResult<()> {
    REGISTRY.check_version(connection)
}

pub(crate) fn empty(connection: &Connection) -> StorageResult<bool> {
    if identity(connection)? != (0, 0) {
        return Ok(false);
    }
    let count: i64 =
        connection.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
    Ok(count == 0)
}

#[cfg(test)]
pub(crate) fn preflight(path: &Path) -> StorageResult<()> {
    preflight_with(path, REGISTRY)
}

pub(crate) fn preflight_with(path: &Path, registry: Registry) -> StorageResult<()> {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(StorageError::Unavailable),
        Ok(_) => {}
    }
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_secs(5))?;
    let tx = connection.transaction()?;
    if !empty(&tx)? {
        let known = registry.known(&tx)?;
        if known.version != registry.current().version {
            registry.validate(&tx)?;
        } else {
            registry.admit_current(&tx, Some(path))?;
            if crate::migration_backup::publication::has_commit_witness(&tx)? {
                registry.validate(&tx)?;
            }
        }
    }
    tx.rollback()?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn initialize(connection: &mut Connection) -> StorageResult<()> {
    crate::startup::initialize(connection, None, REGISTRY, |_| Ok(()))
}

pub(crate) fn create(tx: &Transaction<'_>, registry: Registry) -> StorageResult<()> {
    tx.execute_batch(registry.current().sql)?;
    if let Some(seed) = registry.current().seed {
        seed(tx)?;
    }
    tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    tx.pragma_update(None, "user_version", registry.current().version)?;
    Ok(())
}

pub(crate) fn configure(connection: &Connection) -> StorageResult<()> {
    let mode: String = connection.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if mode != "wal" {
        return Err(StorageError::Unavailable);
    }
    connection.pragma_update(None, "synchronous", "FULL")?;
    Ok(())
}

fn check_integrity(connection: &Connection) -> StorageResult<()> {
    check_integrity_with(connection, "PRAGMA quick_check")
}

fn check_integrity_with(connection: &Connection, pragma: &str) -> StorageResult<()> {
    let results = connection
        .prepare(pragma)?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if results != ["ok"]
        || connection
            .prepare("PRAGMA foreign_key_check")?
            .query([])?
            .next()?
            .is_some()
    {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(())
}

const SQLITE_HEADER_BYTES: usize = 100;
const SQLITE_HEADER_FILE_CHANGE_COUNTER: std::ops::Range<usize> = 24..28;
const SQLITE_HEADER_DATABASE_SIZE_PAGES: std::ops::Range<usize> = 28..32;
const SQLITE_HEADER_VERSION_VALID_FOR: std::ops::Range<usize> = 92..96;

fn read_sqlite_header_u32(
    header: &[u8; SQLITE_HEADER_BYTES],
    range: std::ops::Range<usize>,
) -> u32 {
    u32::from_be_bytes(
        header[range]
            .try_into()
            .expect("4-byte SQLite header field"),
    )
}

fn check_file_bounds(connection: &Connection, path: Option<&Path>) -> StorageResult<()> {
    let page_count: i64 = connection.pragma_query_value(None, "page_count", |r| r.get(0))?;
    let page_size: i64 = connection.pragma_query_value(None, "page_size", |r| r.get(0))?;
    let freelist_count: i64 =
        connection.pragma_query_value(None, "freelist_count", |r| r.get(0))?;
    if page_count <= 0 || page_size <= 0 || freelist_count < 0 || freelist_count >= page_count {
        return Err(StorageError::InvalidDatabase);
    }
    let db_path = path.map(Path::to_path_buf).or_else(|| {
        connection
            .path()
            .filter(|raw| !raw.is_empty())
            .map(PathBuf::from)
    });
    if let Some(db_path) = db_path {
        let expected_bytes = (page_count as u64)
            .checked_mul(page_size as u64)
            .ok_or(StorageError::InvalidDatabase)?;
        let mut wal_name = db_path.as_os_str().to_owned();
        wal_name.push("-wal");
        let wal_len = std::fs::metadata(Path::new(&wal_name))
            .map(|meta| meta.len())
            .unwrap_or(0);
        if wal_len == 0 {
            let main_len = std::fs::metadata(&db_path)
                .map_err(|_| StorageError::Unavailable)?
                .len();
            if main_len < expected_bytes {
                return Err(StorageError::InvalidDatabase);
            }
            if main_len >= SQLITE_HEADER_BYTES as u64 {
                let mut file =
                    std::fs::File::open(&db_path).map_err(|_| StorageError::Unavailable)?;
                let mut header = [0u8; SQLITE_HEADER_BYTES];
                std::io::Read::read_exact(&mut file, &mut header)
                    .map_err(|_| StorageError::Unavailable)?;
                let change_counter =
                    read_sqlite_header_u32(&header, SQLITE_HEADER_FILE_CHANGE_COUNTER);
                let header_pages = u64::from(read_sqlite_header_u32(
                    &header,
                    SQLITE_HEADER_DATABASE_SIZE_PAGES,
                ));
                let valid_for = read_sqlite_header_u32(&header, SQLITE_HEADER_VERSION_VALID_FOR);
                if header_pages > 0 && change_counter == valid_for {
                    let header_bytes = header_pages
                        .checked_mul(page_size as u64)
                        .ok_or(StorageError::InvalidDatabase)?;
                    if main_len < header_bytes {
                        return Err(StorageError::InvalidDatabase);
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_changes_foreign_keys(connection: &Connection) -> StorageResult<()> {
    let mut first = connection.prepare("SELECT space FROM changes ORDER BY space LIMIT 1")?;
    let mut next =
        connection.prepare("SELECT space FROM changes WHERE space > ?1 ORDER BY space LIMIT 1")?;
    let mut exists =
        connection.prepare("SELECT EXISTS(SELECT 1 FROM documents WHERE space = ?1)")?;
    let mut current: Option<String> = first.query_row([], |r| r.get(0)).optional()?;
    while let Some(space) = current {
        let present: bool = exists.query_row([&space], |r| r.get(0))?;
        if !present {
            return Err(StorageError::InvalidDatabase);
        }
        current = next.query_row([&space], |r| r.get(0)).optional()?;
    }
    let _: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM changes ORDER BY space DESC, hash DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(())
}

fn check_sync_incoming_foreign_keys(connection: &Connection) -> StorageResult<()> {
    let mut first = connection
        .prepare("SELECT space, pairing FROM sync_incoming ORDER BY space, pairing LIMIT 1")?;
    let mut next = connection.prepare(
        "SELECT space, pairing FROM sync_incoming
         WHERE (space, pairing) > (?1, ?2)
         ORDER BY space, pairing LIMIT 1",
    )?;
    let mut exists = connection.prepare(
        "SELECT EXISTS(SELECT 1 FROM sync_selections WHERE space = ?1 AND pairing = ?2)",
    )?;
    let mut current: Option<(String, String)> = first
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    while let Some((space, pairing)) = current {
        let present: bool = exists.query_row((&space, &pairing), |r| r.get(0))?;
        if !present {
            return Err(StorageError::InvalidDatabase);
        }
        current = next
            .query_row((&space, &pairing), |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
    }
    let _: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM sync_incoming ORDER BY space DESC, pairing DESC, hash DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(())
}

fn check_command_results_bounds(connection: &Connection) -> StorageResult<()> {
    let _: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM command_results ORDER BY key LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let _: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM command_results ORDER BY key DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(())
}

fn check_fast_integrity(connection: &Connection) -> StorageResult<()> {
    let tables = connection
        .prepare(
            "SELECT name FROM sqlite_schema
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             ORDER BY name",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for table in tables {
        match table.as_str() {
            "changes" => check_changes_foreign_keys(connection)?,
            "sync_incoming" => check_sync_incoming_foreign_keys(connection)?,
            "command_results" => check_command_results_bounds(connection)?,
            _ => {
                let escaped = table.replace('"', "\"\"");
                let quick = connection
                    .prepare(&format!("PRAGMA quick_check(\"{escaped}\")"))?
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                if quick != ["ok"] {
                    return Err(StorageError::InvalidDatabase);
                }
                let mut fk =
                    connection.prepare(&format!("PRAGMA foreign_key_check(\"{escaped}\")"))?;
                if fk.query([])?.next()?.is_some() {
                    return Err(StorageError::InvalidDatabase);
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn check_layout(connection: &Connection) -> StorageResult<()> {
    check_version(connection)?;
    check_known_layout(connection)
}

pub(crate) fn check_known_layout(connection: &Connection) -> StorageResult<()> {
    check_schema_layout(connection, REGISTRY.known(connection)?)
}

pub(crate) fn check_schema_layout(connection: &Connection, schema: &Schema) -> StorageResult<()> {
    let mut actual = connection
        .prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut expected: Vec<_> = schema
        .sql
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    actual.sort();
    expected.sort();
    if actual != expected {
        return Err(StorageError::InvalidDatabase);
    }
    if let Some(validate) = schema.validate {
        validate(connection)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
