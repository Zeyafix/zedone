use crate::backup_io as bio;
use crate::restore_backup::ARCHIVE;
use crate::{
    Storage, StorageError, StorageResult, WriteContext,
    snapshot::{SnapshotLimits, SpaceSnapshot},
    state_version,
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use zedone_core::{
    command::CommandResult,
    error::{CommandError, ErrorCode},
    recovery::{RecoveryState, RecoveryStore, RestoreSnapshot, RestoredSnapshot, SafetyBackup},
    snapshots::{MAX_ARCHIVE_BYTES, MAX_ARCHIVE_CHANGES, SpaceArchive},
};
mod graph;
mod missing;
#[cfg(test)]
mod tests;
const LIMITS: SnapshotLimits = SnapshotLimits {
    max_bytes: MAX_ARCHIVE_BYTES,
    max_changes: MAX_ARCHIVE_CHANGES,
};
const REQUEST: &[u8] = b"space-restore-backup.v1";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    name: String,
    space: String,
    date: u64,
    bytes: usize,
    digest: [u8; 32],
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Witness {
    current: Reference,
    previous: Option<Reference>,
}
#[derive(Serialize)]
struct EditingProjection {
    card: String,
    subject: String,
    session: String,
    pending_id: Option<String>,
    title: Option<String>,
    description: Option<String>,
    changed_ms: Option<i64>,
}
fn invalid() -> StorageError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
    .into()
}
fn key(space: &str) -> Vec<u8> {
    format!("\0zedone/internal/restore-backup/v1/{space}").into_bytes()
}
fn folder(connection: &rusqlite::Connection) -> StorageResult<PathBuf> {
    crate::backup_catalog::folder(connection)
}
fn checked(reference: &Reference, space: &str) -> StorageResult<()> {
    if reference.space != space
        || reference.bytes > MAX_ARCHIVE_BYTES
        || reference.bytes == 0
        || !reference
            .name
            .strip_prefix("zedone-restore-candidate-")
            .is_some_and(|name| {
                !name.is_empty()
                    && name.len() <= 64
                    && name.bytes().all(|b| b.is_ascii_alphanumeric())
            })
    {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(())
}
fn witness(connection: &rusqlite::Connection, space: &str) -> StorageResult<Option<Witness>> {
    let row: Option<(Vec<u8>, Vec<u8>)> = connection.query_row("SELECT substr(request,1,4097), substr(result,1,4097) FROM command_results WHERE key = ?1", [key(space)], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    row.map(|(request, result)| {
        if request != REQUEST || result.len() > 4096 {
            return Err(StorageError::InvalidDatabase);
        }
        let value: Witness =
            serde_json::from_slice(&result).map_err(|_| StorageError::InvalidDatabase)?;
        checked(&value.current, space)?;
        if let Some(previous) = &value.previous {
            checked(previous, space)?;
            if previous.name == value.current.name {
                return Err(StorageError::InvalidDatabase);
            }
        }
        Ok(value)
    })
    .transpose()
}
fn verify_reference(connection: &rusqlite::Connection, reference: &Reference) -> StorageResult<()> {
    checked(reference, &reference.space)?;
    let directory = folder(connection)?.join(&reference.name);
    bio::directory(&directory)?;
    let mut reader = bio::open_reader(&directory.join(ARCHIVE), reference.bytes)?;
    crate::snapshot::verify_header_and_digest(
        &mut reader,
        reference.bytes as u64,
        &reference.digest,
        &reference.space,
        reference.date,
        LIMITS,
    )
    .map_err(|_| StorageError::InvalidDatabase)?;
    Ok(())
}
fn read_reference_hex(
    connection: &rusqlite::Connection,
    reference: &Reference,
) -> StorageResult<String> {
    checked(reference, &reference.space)?;
    let directory = folder(connection)?.join(&reference.name);
    bio::directory(&directory)?;
    let mut reader = bio::open_reader(&directory.join(ARCHIVE), reference.bytes)?;
    crate::snapshot::read_verified_hex(
        &mut reader,
        reference.bytes as u64,
        &reference.digest,
        &reference.space,
        reference.date,
        LIMITS,
    )
    .map_err(|_| StorageError::InvalidDatabase)
}
fn save_witness(
    connection: &rusqlite::Connection,
    space: &str,
    value: &Witness,
) -> StorageResult<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| StorageError::Unavailable)?;
    connection.execute("INSERT INTO command_results VALUES (?1, ?2, ?3) ON CONFLICT(key) DO UPDATE SET request=excluded.request, result=excluded.result", (key(space), REQUEST, bytes))?;
    Ok(())
}
fn cleanup(connection: &rusqlite::Connection, space: &str) -> StorageResult<()> {
    if let Some(mut value) = witness(connection, space)?
        && let Some(previous) = value.previous.as_ref()
    {
        verify_reference(connection, &value.current)?;
        let path = folder(connection)?.join(&previous.name);
        if bio::exists(&path)? {
            let entries = bio::list(&path)?;
            if entries.iter().any(|e| e.directory || e.name != ARCHIVE) {
                return Err(StorageError::InvalidDatabase);
            }
            bio::remove_file(&path.join(ARCHIVE))?;
            bio::remove_dir(&path)?;
        }
        value.previous = None;
        save_witness(connection, space, &value)?;
    }
    Ok(())
}
impl Storage {
    pub async fn cleanup_restore_backup(&self, space: String) -> StorageResult<()> {
        self.transact(move |ctx| cleanup(ctx.connection(), &space))
            .await
    }
}
impl RecoveryStore for WriteContext<'_> {
    fn set_recovery_pause(
        &mut self,
        request: &zedone_core::recovery::RecoveryPause,
    ) -> CommandResult<RecoveryState> {
        let result = (|| {
            self.set_space_sync_paused(&request.space, request.paused, request.expected)?;
            Ok(self.recovery_state(&request.space)?)
        })();
        Ok(self.checked(result)?)
    }
    fn recovery_state(&mut self, space: &str) -> CommandResult<RecoveryState> {
        let result = (|| {
            self.flush_document(space)?;
            let (graph, index) = self.read().space(space)?;
            crate::spaces::snapshot_summary_indexed(graph, index, space, true)?;
            let mut hashes: Vec<Vec<u8>> = self
                .connection()
                .prepare("SELECT hash FROM changes WHERE space = ?1 ORDER BY hash")?
                .query_map([space], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            hashes.sort();
            let pending: Vec<EditingProjection> = self.connection().prepare("SELECT card, subject, session, pending_id, title, description, changed_ms FROM card_editing WHERE space = ?1 ORDER BY card")?.query_map([space], |r| Ok(EditingProjection { card: r.get(0)?, subject: r.get(1)?, session: r.get(2)?, pending_id: r.get(3)?, title: r.get(4)?, description: r.get(5)?, changed_ms: r.get(6)? }))?.collect::<Result<_, _>>()?;
            let policy = self.read().space_sync_control(space)?;
            let saved = witness(self.connection(), space)?;
            let backup = saved.as_ref().map(|w| SafetyBackup {
                id: w.current.name.clone(),
                created_at_unix_ms: w.current.date,
            });
            Ok(RecoveryState {
                space: space.into(),
                version: state_version(
                    &("space-recovery.v1", space),
                    &(
                        hashes,
                        pending,
                        policy.version,
                        &backup.as_ref().map(|b| &b.id),
                    ),
                )?,
                paused: policy.paused,
                pause_version: policy.version,
                backup,
                cleanup_pending: saved.is_some_and(|w| w.previous.is_some()),
            })
        })();
        Ok(self.checked(result)?)
    }
    fn restore_snapshot(
        &mut self,
        request: &RestoreSnapshot,
        date: u64,
    ) -> CommandResult<RestoredSnapshot> {
        let result = (|| {
            let (snapshot, _) =
                SpaceSnapshot::decode_hex_changes_with_digest(&request.archive, LIMITS)
                    .map_err(|_| invalid())?;
            if snapshot.metadata().space != request.space {
                return Err(invalid());
            }
            self.flush_document(&request.space)?;
            self.read().evict_space(&request.space);
            let pending_count: i64 = self.connection().query_row(
                "SELECT count(*) FROM card_editing WHERE space = ?1 AND pending_id IS NOT NULL",
                [&request.space],
                |r| r.get(0),
            )?;
            let (changes, prevalidated_export) = graph::plan_existing(
                self.connection(),
                &request.space,
                &snapshot,
                pending_count == 0,
            )?;
            drop(snapshot);
            cleanup(self.connection(), &request.space)?;
            let previous = witness(self.connection(), &request.space)?.map(|w| w.current);
            let folder = folder(self.connection())?;
            crate::backup_catalog::writable(self.connection())?;
            if !bio::exists(&folder)?
                && previous.is_none()
                && folder == crate::backup_catalog::default_folder(self.connection())?
            {
                bio::mkdir(&folder)?;
            }
            let name = format!("zedone-restore-candidate-{}", bio::random_id()?);
            let path = folder.join(&name);
            bio::mkdir(&path)?;
            let connection = self.connection();
            let space_name = request.space.clone();
            let (bytes_len, digest) = bio::write_stream(&path.join(ARCHIVE), true, |writer| {
                if prevalidated_export {
                    crate::snapshot::export::export_prevalidated_stream(
                        connection,
                        space_name.clone(),
                        date,
                        LIMITS,
                        writer,
                    )
                } else {
                    crate::snapshot::export::export_to_writer(
                        connection,
                        space_name.clone(),
                        date,
                        LIMITS,
                        writer,
                    )
                }
            })?;
            let reference = Reference {
                name,
                space: request.space.clone(),
                date,
                bytes: bytes_len,
                digest,
            };
            verify_reference(self.connection(), &reference)?;
            let mut inserted_bumps = 0i64;
            {
                let mut insert = self.connection().prepare(
                    "INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, ?3) ON CONFLICT(space, hash) DO NOTHING",
                )?;
                for change in &changes {
                    let count = insert.execute((
                        &request.space,
                        change.hash().as_ref(),
                        change.raw_bytes(),
                    ))?;
                    inserted_bumps = inserted_bumps
                        .checked_add(count as i64)
                        .ok_or(StorageError::Unavailable)?;
                }
            }
            self.record_direct_space_write(&request.space, inserted_bumps)?;
            self.connection().execute(
                "DELETE FROM card_editing WHERE space = ?1",
                [&request.space],
            )?;
            let policy = self.read().space_sync_control(&request.space)?;
            self.set_space_sync_paused(&request.space, true, policy.version)?;
            save_witness(
                self.connection(),
                &request.space,
                &Witness {
                    current: reference.clone(),
                    previous,
                },
            )?;
            Ok(RestoredSnapshot {
                space: request.space.clone(),
                safety: reference.name,
            })
        })();
        Ok(self.checked(result)?)
    }
    fn read_safety_backup(&mut self, space: &str, safety: &str) -> CommandResult<SpaceArchive> {
        let result = (|| {
            let saved = witness(self.connection(), space)?.ok_or(CommandError {
                code: ErrorCode::NotFound,
            })?;
            if saved.current.name != safety {
                return Err(CommandError {
                    code: ErrorCode::StaleState,
                }
                .into());
            }
            Ok(SpaceArchive {
                archive: read_reference_hex(self.connection(), &saved.current)?,
            })
        })();
        Ok(self.checked(result)?)
    }
}

pub(crate) fn forget_copy(c: &rusqlite::Connection, space: &str, id: &str) -> StorageResult<()> {
    if let Some(mut value) = witness(c, space)? {
        if value.current.name == id {
            c.execute("DELETE FROM command_results WHERE key=?1", [key(space)])?;
        } else if value.previous.as_ref().is_some_and(|p| p.name == id) {
            value.previous = None;
            save_witness(c, space, &value)?;
        }
    }
    Ok(())
}

pub(crate) fn cleanup_ownership(c: &rusqlite::Connection) -> StorageResult<Vec<String>> {
    let prefix = b"\0zedone/internal/restore-backup/v1/";
    let mut upper = prefix.to_vec();
    upper.push(255);
    let mut q = c.prepare(
        "SELECT key FROM command_results WHERE key>=?1 AND key<?2 ORDER BY key LIMIT 10001",
    )?;
    let keys = q
        .query_map((prefix.as_slice(), upper), |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if keys.len() > 10000 {
        return Err(StorageError::Unavailable);
    }
    let mut names = std::collections::BTreeSet::new();
    for key in keys {
        let space =
            std::str::from_utf8(&key[prefix.len()..]).map_err(|_| StorageError::InvalidDatabase)?;
        if !crate::columns::valid_id(space) {
            return Err(StorageError::InvalidDatabase);
        }
        if let Some(value) = witness(c, space)? {
            names.insert(value.current.name);
            if let Some(previous) = value.previous {
                names.insert(previous.name);
            }
            if names.len() > 10000 {
                return Err(StorageError::Unavailable);
            }
        }
    }
    Ok(names.into_iter().collect())
}

pub(crate) fn forget_for_cleanup(
    c: &rusqlite::Connection,
    names: &std::collections::BTreeSet<String>,
) -> StorageResult<()> {
    let prefix = b"\0zedone/internal/restore-backup/v1/";
    let mut upper = prefix.to_vec();
    upper.push(255);
    let mut q = c.prepare(
        "SELECT key FROM command_results WHERE key>=?1 AND key<?2 ORDER BY key LIMIT 10001",
    )?;
    let keys = q
        .query_map((prefix.as_slice(), upper), |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if keys.len() > 10000 {
        return Err(StorageError::Unavailable);
    }
    for key in keys {
        let space =
            std::str::from_utf8(&key[prefix.len()..]).map_err(|_| StorageError::InvalidDatabase)?;
        if !crate::columns::valid_id(space) {
            return Err(StorageError::InvalidDatabase);
        }
        if let Some(mut value) = witness(c, space)? {
            if names.contains(&value.current.name) {
                c.execute("DELETE FROM command_results WHERE key=?1", [&key])?;
            } else if value
                .previous
                .as_ref()
                .is_some_and(|r| names.contains(&r.name))
            {
                value.previous = None;
                save_witness(c, space, &value)?;
            }
        }
    }
    Ok(())
}
