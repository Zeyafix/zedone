use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde::{Serialize, de::DeserializeOwned};

use crate::{StorageError, StorageResult};

pub(crate) const NAMESPACE_PREFIX: &[u8] = b"\0";

pub(crate) const ARCHIVE_UPLOAD_PREFIX: &str = "\0zedone/internal/archive-upload/v1/";
pub(crate) const BACKUP_LOCATION: &[u8] = b"\0zedone/internal/backup-location/v1";
pub(crate) const BACKUP_FOLDER_PREFIX: &str = "\0zedone/internal/backup-folder/v1/";
pub(crate) const BACKUP_RECOVERY_HOLD: &[u8] = b"\0zedone/internal/backup-recovery-hold/v1";
pub(crate) const DAILY_BACKUPS_GLOBAL: &[u8] = b"\0zedone/internal/daily-backups/global/v1";
pub(crate) const DAILY_BACKUPS_SPACE_PREFIX: &str = "\0zedone/internal/daily-backups/space/v1/";
pub(crate) const INITIAL_ACCESS: &[u8] = b"\0zedone/internal/initial-access/v1";
pub(crate) const MIGRATION_BACKUP: &[u8] = b"\0zedone/internal/migration-backup/v1";
pub(crate) const RECOVERY_EPOCH: &[u8] = b"\0zedone/internal/recovery-epoch/v1";
pub(crate) const RESTORE_BACKUP_PREFIX: &str = "\0zedone/internal/restore-backup/v1/";
pub(crate) const SPACE_LIST_PREFIX: &str = "\0zedone/internal/space-list/v1/";
pub(crate) const UPDATE_CHECKS: &[u8] = b"\0zedone/internal/update-checks/v1";

pub(crate) const PRE_BOOTSTRAP_ALLOWLIST: &[&[u8]] =
    &[BACKUP_LOCATION, DAILY_BACKUPS_GLOBAL, UPDATE_CHECKS];

pub(crate) fn is_reserved_key(key: &[u8]) -> bool {
    key.starts_with(NAMESPACE_PREFIX)
}

pub(crate) fn prefixed_key(prefix: &str, suffix: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(prefix.len() + suffix.len());
    key.extend_from_slice(prefix.as_bytes());
    key.extend_from_slice(suffix.as_bytes());
    key
}

fn prefix_upper_bound(prefix: &str) -> Vec<u8> {
    let mut upper = Vec::with_capacity(prefix.len() + 1);
    upper.extend_from_slice(prefix.as_bytes());
    upper.push(u8::MAX);
    upper
}

fn bounded_limit(max_bytes: usize) -> StorageResult<i64> {
    max_bytes
        .checked_add(1)
        .and_then(|limit| i64::try_from(limit).ok())
        .ok_or(StorageError::Unavailable)
}

pub(crate) fn exists(connection: &Connection, key: &[u8]) -> StorageResult<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM command_results WHERE key = ?1)",
        [key],
        |row| row.get(0),
    )?)
}

pub(crate) fn delete(connection: &Connection, key: &[u8]) -> StorageResult<()> {
    connection.execute("DELETE FROM command_results WHERE key = ?1", [key])?;
    Ok(())
}

pub(crate) fn delete_prefix(connection: &Connection, prefix: &str) -> StorageResult<()> {
    let upper = prefix_upper_bound(prefix);
    connection.execute(
        "DELETE FROM command_results WHERE key >= ?1 AND key < ?2",
        (prefix.as_bytes(), upper.as_slice()),
    )?;
    Ok(())
}

pub(crate) fn load_json<T: DeserializeOwned>(
    connection: &Connection,
    key: &[u8],
    expected_request: &[u8],
    max_bytes: usize,
) -> StorageResult<Option<T>> {
    let request_limit = bounded_limit(expected_request.len())?;
    let result_limit = bounded_limit(max_bytes)?;
    let row: Option<(Vec<u8>, Vec<u8>)> = connection
        .query_row(
            "SELECT substr(request, 1, ?2), substr(result, 1, ?3)
             FROM command_results WHERE key = ?1",
            (key, request_limit, result_limit),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    row.map(|(request, result)| {
        if request != expected_request || result.len() > max_bytes {
            return Err(StorageError::InvalidDatabase);
        }
        serde_json::from_slice(&result).map_err(|_| StorageError::InvalidDatabase)
    })
    .transpose()
}

pub(crate) fn save_json(
    connection: &Connection,
    key: &[u8],
    request: &[u8],
    value: &impl Serialize,
    max_bytes: usize,
) -> StorageResult<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| StorageError::Unavailable)?;
    if bytes.len() > max_bytes {
        return Err(StorageError::Unavailable);
    }
    save_raw(connection, key, request, &bytes)
}

pub(crate) fn load_raw_if_bounded(
    connection: &Connection,
    key: &[u8],
    max_bytes: usize,
) -> StorageResult<Option<(Vec<u8>, Vec<u8>)>> {
    let max_len = i64::try_from(max_bytes).map_err(|_| StorageError::Unavailable)?;
    Ok(connection
        .query_row(
            "SELECT request, result FROM command_results
             WHERE key = ?1 AND length(result) <= ?2",
            (key, max_len),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

pub(crate) fn save_raw(
    connection: &Connection,
    key: &[u8],
    request: &[u8],
    result: &[u8],
) -> StorageResult<()> {
    connection.execute(
        "INSERT INTO command_results(key, request, result) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET request = excluded.request, result = excluded.result",
        (key, request, result),
    )?;
    Ok(())
}

pub(crate) fn list_keys_by_prefix(
    connection: &Connection,
    prefix: &str,
    max_keys: Option<usize>,
) -> StorageResult<Vec<Vec<u8>>> {
    let upper = prefix_upper_bound(prefix);
    match max_keys {
        Some(limit) => {
            let query_limit = bounded_limit(limit)?;
            let mut stmt = connection.prepare(
                "SELECT key FROM command_results
                 WHERE key >= ?1 AND key < ?2 ORDER BY key LIMIT ?3",
            )?;
            let keys = stmt
                .query_map((prefix.as_bytes(), upper.as_slice(), query_limit), |row| {
                    row.get::<_, Vec<u8>>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if keys.len() > limit {
                return Err(StorageError::Unavailable);
            }
            Ok(keys)
        }
        None => {
            let mut stmt = connection.prepare(
                "SELECT key FROM command_results
                 WHERE key >= ?1 AND key < ?2 ORDER BY key",
            )?;
            let keys = stmt
                .query_map((prefix.as_bytes(), upper.as_slice()), |row| {
                    row.get::<_, Vec<u8>>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(keys)
        }
    }
}

pub(crate) fn list_json_by_prefix<T: DeserializeOwned>(
    connection: &Connection,
    prefix: &str,
    expected_request: &[u8],
    max_bytes: usize,
) -> StorageResult<Vec<(String, T)>> {
    let upper = prefix_upper_bound(prefix);
    let request_limit = bounded_limit(expected_request.len())?;
    let result_limit = bounded_limit(max_bytes)?;
    let mut stmt = connection.prepare(
        "SELECT key, substr(request, 1, ?3), substr(result, 1, ?4)
         FROM command_results WHERE key >= ?1 AND key < ?2 ORDER BY key",
    )?;
    let rows = stmt
        .query_map(
            (
                prefix.as_bytes(),
                upper.as_slice(),
                request_limit,
                result_limit,
            ),
            |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let mut entries = Vec::with_capacity(rows.len());
    for (raw_key, request, result) in rows {
        let suffix_bytes = raw_key
            .strip_prefix(prefix.as_bytes())
            .ok_or(StorageError::InvalidDatabase)?;
        let suffix =
            std::str::from_utf8(suffix_bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if request != expected_request || result.len() > max_bytes {
            return Err(StorageError::InvalidDatabase);
        }
        let value = serde_json::from_slice(&result).map_err(|_| StorageError::InvalidDatabase)?;
        entries.push((suffix.to_owned(), value));
    }
    Ok(entries)
}

pub(crate) fn has_non_bootstrap_entries(connection: &Connection) -> StorageResult<bool> {
    let placeholders = (1..=PRE_BOOTSTRAP_ALLOWLIST.len())
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql =
        format!("SELECT EXISTS(SELECT 1 FROM command_results WHERE key NOT IN ({placeholders}))");
    Ok(connection.query_row(
        &sql,
        params_from_iter(PRE_BOOTSTRAP_ALLOWLIST.iter().copied()),
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use tempfile::TempDir;
    use zedone_core::replay::{RecordedCommand, canonical_json};

    use super::*;
    use crate::Storage;

    #[test]
    fn all_internal_keys_and_prefixes_live_in_reserved_namespace_without_collisions() {
        let keys: &[&[u8]] = &[
            BACKUP_LOCATION,
            BACKUP_RECOVERY_HOLD,
            DAILY_BACKUPS_GLOBAL,
            INITIAL_ACCESS,
            MIGRATION_BACKUP,
            RECOVERY_EPOCH,
            UPDATE_CHECKS,
        ];
        let prefixes: &[&str] = &[
            ARCHIVE_UPLOAD_PREFIX,
            BACKUP_FOLDER_PREFIX,
            DAILY_BACKUPS_SPACE_PREFIX,
            RESTORE_BACKUP_PREFIX,
            SPACE_LIST_PREFIX,
        ];

        let mut seen = BTreeSet::new();
        for &key in keys {
            assert!(is_reserved_key(key));
            assert!(seen.insert(key.to_vec()));
        }
        for &prefix in prefixes {
            assert!(is_reserved_key(prefix.as_bytes()));
            assert!(prefix.ends_with('/'));
            assert!(seen.insert(prefix.as_bytes().to_vec()));
        }
        for &key in keys {
            for &prefix in prefixes {
                assert!(!key.starts_with(prefix.as_bytes()));
            }
        }
        for &allowed in PRE_BOOTSTRAP_ALLOWLIST {
            assert!(is_reserved_key(allowed));
            assert!(keys.contains(&allowed));
        }

        let user_key = canonical_json(&("zedone.command.v1", "subject", [1u8; 16])).unwrap();
        assert!(!is_reserved_key(&user_key));
        assert!(!is_reserved_key(b""));
        assert!(!is_reserved_key(b"zedone/internal/backup-location/v1"));
    }

    #[tokio::test]
    async fn storage_write_and_context_record_reject_reserved_null_prefix_keys() {
        let dir = TempDir::new().unwrap();
        let storage = Storage::open(dir.path().join("db")).await.unwrap();
        for forbidden in [
            Vec::new(),
            b"\0".to_vec(),
            b"\0custom".to_vec(),
            BACKUP_LOCATION.to_vec(),
            INITIAL_ACCESS.to_vec(),
            prefixed_key(RESTORE_BACKUP_PREFIX, "11111111111111111111111111111111"),
        ] {
            let result = storage
                .write(
                    forbidden.clone(),
                    b"req".to_vec(),
                    |_| -> StorageResult<()> {
                        panic!("reserved key must not execute write closure");
                    },
                )
                .await;
            assert_eq!(result, Err(StorageError::Unavailable));

            let key_for_tx = forbidden.clone();
            let tx_result = storage
                .transact(move |ctx| {
                    let rejected = ctx.record(
                        &key_for_tx,
                        &RecordedCommand {
                            request: b"req".to_vec(),
                            result: b"res".to_vec(),
                        },
                    );
                    assert_eq!(rejected, Err(StorageError::Unavailable));
                    Ok(())
                })
                .await;
            assert_eq!(tx_result, Err(StorageError::Unavailable));
        }

        storage
            .read(|ctx| {
                let count: i64 = ctx.connection().query_row(
                    "SELECT count(*) FROM command_results",
                    [],
                    |row| row.get(0),
                )?;
                assert_eq!(count, 0);
                Ok(())
            })
            .await
            .unwrap();

        storage
            .transact(|ctx| {
                assert_eq!(
                    ctx.record_internal(
                        b"non-internal",
                        &RecordedCommand {
                            request: vec![1],
                            result: vec![2],
                        },
                    ),
                    Err(StorageError::Unavailable)
                );
                Ok(())
            })
            .await
            .unwrap_err();

        storage
            .transact(|ctx| {
                ctx.record_internal(
                    INITIAL_ACCESS,
                    &RecordedCommand {
                        request: vec![1],
                        result: vec![2],
                    },
                )?;
                Ok(())
            })
            .await
            .unwrap();

        storage.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn bounded_json_and_prefix_helpers_enforce_tags_sizes_and_key_limits() {
        let dir = TempDir::new().unwrap();
        let storage = Storage::open(dir.path().join("db")).await.unwrap();
        storage
            .transact(|ctx| {
                let c = ctx.connection();
                save_json(c, BACKUP_RECOVERY_HOLD, b"tag.v1", &true, 16)?;
                assert_eq!(
                    load_json::<bool>(c, BACKUP_RECOVERY_HOLD, b"tag.v1", 16)?,
                    Some(true)
                );
                assert_eq!(
                    load_json::<bool>(c, BACKUP_RECOVERY_HOLD, b"other.v1", 16),
                    Err(StorageError::InvalidDatabase)
                );
                assert_eq!(
                    load_json::<bool>(c, BACKUP_RECOVERY_HOLD, b"tag.v1", 3),
                    Err(StorageError::InvalidDatabase)
                );
                assert_eq!(
                    save_json(c, BACKUP_RECOVERY_HOLD, b"tag.v1", &"oversized", 4),
                    Err(StorageError::Unavailable)
                );
                assert!(exists(c, BACKUP_RECOVERY_HOLD)?);
                delete(c, BACKUP_RECOVERY_HOLD)?;
                assert!(!exists(c, BACKUP_RECOVERY_HOLD)?);

                for suffix in ["a", "b", "c"] {
                    save_json(
                        c,
                        &prefixed_key(ARCHIVE_UPLOAD_PREFIX, suffix),
                        b"upload.v1",
                        &suffix.to_owned(),
                        64,
                    )?;
                }
                assert_eq!(
                    list_keys_by_prefix(c, ARCHIVE_UPLOAD_PREFIX, Some(3))?.len(),
                    3
                );
                assert_eq!(
                    list_keys_by_prefix(c, ARCHIVE_UPLOAD_PREFIX, Some(2)),
                    Err(StorageError::Unavailable)
                );
                let items: Vec<(String, String)> =
                    list_json_by_prefix(c, ARCHIVE_UPLOAD_PREFIX, b"upload.v1", 64)?;
                assert_eq!(
                    items,
                    vec![
                        ("a".into(), "a".into()),
                        ("b".into(), "b".into()),
                        ("c".into(), "c".into()),
                    ]
                );
                assert!(has_non_bootstrap_entries(c)?);
                delete_prefix(c, ARCHIVE_UPLOAD_PREFIX)?;
                assert!(list_keys_by_prefix(c, ARCHIVE_UPLOAD_PREFIX, None)?.is_empty());
                assert!(!has_non_bootstrap_entries(c)?);

                save_json(c, BACKUP_LOCATION, BACKUP_LOCATION, &1u32, 64)?;
                save_json(c, DAILY_BACKUPS_GLOBAL, b"daily", &2u32, 64)?;
                save_json(c, UPDATE_CHECKS, UPDATE_CHECKS, &3u32, 64)?;
                assert!(!has_non_bootstrap_entries(c)?);
                Ok(())
            })
            .await
            .unwrap();
        storage.shutdown().await.unwrap();
    }
}
