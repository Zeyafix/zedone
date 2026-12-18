use automerge::ChangeHash;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zedone_core::spaces::SpaceSnapshot;

use crate::{StorageError, StorageResult, WriteContext, document::load_compacted_space};

const PREFIX: &str = "\0zedone/internal/space-list/v1/";
const MAX_CACHED_BYTES: usize = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct CachedSummary {
    summary: SpaceSnapshot,
    sum: [u64; 4],
    count: u64,
}

fn cache_key(space: &str) -> Vec<u8> {
    format!("{PREFIX}{space}").into_bytes()
}

pub(crate) fn accumulate_hash(sum: &mut [u64; 4], count: &mut u64, hash: &[u8; 32]) {
    let mut entry = Sha256::new();
    entry.update(b"zedone.space-list.entry.v3");
    entry.update(hash);
    let bytes: [u8; 32] = entry.finalize().into();
    for (slot, chunk) in sum.iter_mut().zip(bytes.as_chunks::<8>().0) {
        *slot = slot.wrapping_add(u64::from_le_bytes(*chunk));
    }
    *count = count.wrapping_add(1);
}

fn finalize_fingerprint(sum: [u64; 4], count: u64) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"zedone.space-list.fingerprint.v3");
    hash.update(count.to_le_bytes());
    for lane in sum {
        hash.update(lane.to_le_bytes());
    }
    hash.finalize().into()
}

fn document_fingerprint_parts(
    connection: &Connection,
    space: &str,
) -> StorageResult<([u64; 4], u64)> {
    let mut sum = [0u64; 4];
    let mut count = 0u64;
    let mut query = connection.prepare("SELECT hash FROM changes WHERE space = ?1")?;
    let mut rows = query.query([space])?;
    while let Some(row) = rows.next()? {
        let change_hash: [u8; 32] = row.get(0)?;
        accumulate_hash(&mut sum, &mut count, &change_hash);
    }
    Ok((sum, count))
}

pub(crate) fn remove(connection: &Connection, space: &str) -> StorageResult<()> {
    connection.execute(
        "DELETE FROM command_results WHERE key = ?1",
        [cache_key(space)],
    )?;
    Ok(())
}

pub(crate) fn store(
    connection: &Connection,
    space: &str,
    summary: &SpaceSnapshot,
    sum: [u64; 4],
    count: u64,
) -> StorageResult<()> {
    if summary.space != space || summary.contents.is_some() {
        return Ok(());
    }
    let cached = CachedSummary {
        summary: summary.clone(),
        sum,
        count,
    };
    let bytes = serde_json::to_vec(&cached).map_err(|_| StorageError::Unavailable)?;
    if bytes.len() <= MAX_CACHED_BYTES {
        let fingerprint = finalize_fingerprint(sum, count);
        connection.execute(
            "INSERT INTO command_results(key, request, result) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET request = excluded.request, result = excluded.result",
            (cache_key(space), fingerprint.as_slice(), bytes),
        )?;
    } else {
        remove(connection, space)?;
    }
    Ok(())
}

pub(crate) fn refresh_after_flush(
    connection: &Connection,
    space: &str,
    summary: Option<&SpaceSnapshot>,
    inserted: &[ChangeHash],
    only_if_existing: bool,
) -> StorageResult<()> {
    let Some(summary) = summary else {
        return remove(connection, space);
    };
    if summary.space != space || summary.contents.is_some() {
        return remove(connection, space);
    }
    let key = cache_key(space);
    let existing: Option<(Vec<u8>, Vec<u8>)> = connection
        .query_row(
            "SELECT request, result FROM command_results
             WHERE key = ?1 AND length(result) <= ?2",
            (&key, MAX_CACHED_BYTES as i64),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (mut sum, mut count) = if let Some((stored_fp, bytes)) = existing.as_ref()
        && let Ok(cached) = serde_json::from_slice::<CachedSummary>(bytes)
        && cached.summary.space == space
        && cached.summary.contents.is_none()
        && finalize_fingerprint(cached.sum, cached.count).as_slice() == stored_fp.as_slice()
    {
        let mut s = cached.sum;
        let mut c = cached.count;
        for hash in inserted {
            accumulate_hash(&mut s, &mut c, &hash.0);
        }
        (s, c)
    } else if only_if_existing {
        if existing.is_some() {
            remove(connection, space)?;
        }
        return Ok(());
    } else {
        document_fingerprint_parts(connection, space)?
    };
    if inserted.is_empty() && count == 0 {
        let (s, c) = document_fingerprint_parts(connection, space)?;
        sum = s;
        count = c;
    }
    store(connection, space, summary, sum, count)
}

fn legacy_document_fingerprint_v2(connection: &Connection, space: &str) -> StorageResult<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"zedone.space-list.fingerprint.v2");
    let mut query = connection
        .prepare("SELECT hash, length(bytes) FROM changes WHERE space = ?1 ORDER BY hash")?;
    let mut rows = query.query([space])?;
    while let Some(row) = rows.next()? {
        hash.update(row.get::<_, [u8; 32]>(0)?);
        let len: i64 = row.get(1)?;
        hash.update(len.to_le_bytes());
    }
    Ok(hash.finalize().into())
}

pub(super) fn read_or_rebuild(
    ctx: &mut WriteContext<'_>,
    space: &str,
) -> StorageResult<Option<SpaceSnapshot>> {
    let connection = ctx.connection();
    let key = cache_key(space);
    let (sum, count) = document_fingerprint_parts(connection, space)?;
    let fingerprint = finalize_fingerprint(sum, count);
    let cached: Option<(Vec<u8>, Vec<u8>)> = connection
        .query_row(
            "SELECT request, result FROM command_results
             WHERE key = ?1 AND length(result) <= ?2",
            (&key, MAX_CACHED_BYTES as i64),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((stored_fp, bytes)) = cached {
        if stored_fp.as_slice() == fingerprint.as_slice()
            && let Ok(entry) = serde_json::from_slice::<CachedSummary>(&bytes)
            && entry.summary.space == space
            && entry.summary.contents.is_none()
            && entry.sum == sum
            && entry.count == count
        {
            return Ok(Some(entry.summary));
        }
        if stored_fp.len() == 32
            && let Ok(summary) = serde_json::from_slice::<SpaceSnapshot>(&bytes)
            && summary.space == space
            && summary.contents.is_none()
        {
            let legacy_fp = legacy_document_fingerprint_v2(connection, space)?;
            if stored_fp.as_slice() == legacy_fp.as_slice() {
                store(connection, space, &summary, sum, count)?;
                return Ok(Some(summary));
            }
        }
    }

    let Some((graph, index)) = load_compacted_space(connection, space)? else {
        let (graph, index) = ctx.read().space(space)?;
        return super::snapshot_summary_indexed(graph, index, space, false);
    };
    let summary = super::snapshot_summary_indexed(&graph, &index, space, false)?;
    if let Some(summary) = &summary {
        store(connection, space, summary, sum, count)?;
    }
    Ok(summary)
}
