use super::*;
use zedone_core::{
    recovery::missing::{MissingRecoveryState, MissingRecoveryStore, RestoreMissingSnapshot},
    replay::require_current,
    snapshots::ImportedSpace,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
fn source(archive: &str) -> StorageResult<SpaceSnapshot> {
    Ok(source_with_digest(archive)?.0)
}

fn source_with_digest(archive: &str) -> StorageResult<(SpaceSnapshot, [u8; 32])> {
    let (snapshot, digest) =
        SpaceSnapshot::decode_hex_changes_with_digest(archive, LIMITS).map_err(|_| invalid())?;
    if !crate::columns::valid_id(&snapshot.metadata().space) {
        return Err(invalid());
    }
    Ok((snapshot, digest))
}

fn absent(connection: &rusqlite::Connection, space: &str) -> StorageResult<()> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM documents WHERE space = ?1)",
        [space],
        |r| r.get(0),
    )?;
    if exists {
        return Err(CommandError {
            code: ErrorCode::StaleState,
        }
        .into());
    }
    Ok(())
}

fn state(
    connection: &rusqlite::Connection,
    snapshot: &SpaceSnapshot,
    digest: &[u8; 32],
    source: &graph::CompactSource,
) -> StorageResult<MissingRecoveryState> {
    let space = &snapshot.metadata().space;
    absent(connection, space)?;
    let names = crate::spaces::snapshot_summary_indexed(&source.graph, &source.index, space, true)?
        .ok_or_else(invalid)?
        .names;
    Ok(MissingRecoveryState {
        space: space.clone(),
        names,
        version: state_version(&("space-recovery-missing.v1", space), &digest.as_slice())?,
    })
}

impl MissingRecoveryStore for WriteContext<'_> {
    fn missing_recovery_state(&mut self, archive: &str) -> CommandResult<MissingRecoveryState> {
        let result = (|| {
            let (snapshot, digest) = source_with_digest(archive)?;
            let compact = graph::build_source(&snapshot)?;
            state(self.connection(), &snapshot, &digest, &compact)
        })();
        Ok(self.checked(result)?)
    }

    fn restore_missing_snapshot(
        &mut self,
        request: &RestoreMissingSnapshot,
        subject: &str,
    ) -> CommandResult<ImportedSpace> {
        let result = (|| {
            let (snapshot, digest) = source_with_digest(&request.archive)?;
            if snapshot.metadata().space != request.space {
                return Err(invalid());
            }
            let compact = graph::build_source(&snapshot)?;
            require_current(
                request.expected,
                state(self.connection(), &snapshot, &digest, &compact)?.version,
            )?;
            let changes = graph::plan_missing(compact, &snapshot)?;
            drop(snapshot);
            self.create_document(&request.space)?;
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
                "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                (subject, &request.space),
            )?;
            let policy = self.read().space_sync_control(&request.space)?;
            self.set_space_sync_paused(&request.space, true, policy.version)?;
            Ok(ImportedSpace {
                space: request.space.clone(),
            })
        })();
        Ok(self.checked(result)?)
    }
}
