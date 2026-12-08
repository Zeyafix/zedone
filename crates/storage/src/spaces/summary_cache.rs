use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use zedone_core::spaces::SpaceSnapshot;

use crate::{StorageError, StorageResult, WriteContext, document::load_compacted_space};

const PREFIX: &str = "\0zedone/internal/space-list/v1/";
const MAX_CACHED_BYTES: usize = 64 * 1024;

pub(super) fn read_or_rebuild(
    ctx: &mut WriteContext<'_>,
    space: &str,
) -> StorageResult<Option<SpaceSnapshot>> {
    let connection = ctx.connection();
    let key = format!("{PREFIX}{space}").into_bytes();
    let fingerprint = document_fingerprint(connection, space)?;
    let cached: Option<Vec<u8>> = connection
        .query_row(
            "SELECT result FROM command_results
             WHERE key = ?1 AND request = ?2 AND length(result) <= ?3",
            (&key, fingerprint.as_slice(), MAX_CACHED_BYTES as i64),
            |row| row.get(0),
        )
        .optional()?;
    if let Some(bytes) = cached
        && let Ok(summary) = serde_json::from_slice::<SpaceSnapshot>(&bytes)
        && summary.space == space
        && summary.contents.is_none()
    {
        return Ok(Some(summary));
    }

    let Some((graph, index)) = load_compacted_space(connection, space)? else {
        let (graph, index) = ctx.read().space(space)?;
        return super::snapshot_summary_indexed(graph, index, space, false);
    };
    let summary = super::snapshot_summary_indexed(&graph, &index, space, false)?;
    if let Some(summary) = &summary {
        let bytes = serde_json::to_vec(summary).map_err(|_| StorageError::Unavailable)?;
        if bytes.len() <= MAX_CACHED_BYTES {
            connection.execute(
                "INSERT INTO command_results(key, request, result) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET request = excluded.request, result = excluded.result",
                (key, fingerprint.as_slice(), bytes),
            )?;
        }
    }
    Ok(summary)
}

fn document_fingerprint(connection: &Connection, space: &str) -> StorageResult<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut query =
        connection.prepare("SELECT hash, bytes FROM changes WHERE space = ?1 ORDER BY hash")?;
    let mut rows = query.query([space])?;
    while let Some(row) = rows.next()? {
        let change = row
            .get_ref(1)?
            .as_blob()
            .map_err(|_| StorageError::InvalidDatabase)?;
        hash.update(row.get::<_, [u8; 32]>(0)?);
        hash.update((change.len() as u64).to_le_bytes());
        hash.update(change);
    }
    Ok(hash.finalize().into())
}
