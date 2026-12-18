use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    time::{Duration, Instant, SystemTime},
};
use zedone_core::{
    access::{Credential, RequiredAccess, SpacePermission, with_authorized},
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, CommandId, Execution},
    snapshots::{
        self, AbortedArchiveUpload, ArchiveUploadStatus, ImportSpace, ImportedSpace,
        MAX_ARCHIVE_BYTES, MAX_ARCHIVE_CHANGES, SnapshotStore, SpaceArchive, StagedArchive,
        WriteArchiveUpload,
    },
    wire::CommandRequest,
};

use super::{
    HexWriter, SnapshotLimits,
    export::{prepare_export, prepare_prevalidated_stream, validate_export_graph},
    import::{PreparedImport, prepare_import_bytes, read_exact_bounded},
};
use crate::{Storage, StorageError, StorageResult, WriteContext, archive_stage};

const LIMITS: SnapshotLimits = SnapshotLimits {
    max_bytes: MAX_ARCHIVE_BYTES,
    max_changes: MAX_ARCHIVE_CHANGES,
};

const PRECHECK_MIN_HEX_BYTES: usize = 512 * 1024;
const PRECHECK_MIN_STAGED_BYTES: u64 = 256 * 1024;

#[cfg(test)]
mod tests;

fn invalid_cmd() -> StorageError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
    .into()
}

fn is_lower_hex_fast(value: &str) -> bool {
    let (chunks, tail) = value.as_bytes().as_chunks::<8>();
    let mut bad = 0u8;
    for chunk in chunks {
        bad |= super::HEX_NIBBLES[chunk[0] as usize]
            | super::HEX_NIBBLES[chunk[1] as usize]
            | super::HEX_NIBBLES[chunk[2] as usize]
            | super::HEX_NIBBLES[chunk[3] as usize]
            | super::HEX_NIBBLES[chunk[4] as usize]
            | super::HEX_NIBBLES[chunk[5] as usize]
            | super::HEX_NIBBLES[chunk[6] as usize]
            | super::HEX_NIBBLES[chunk[7] as usize];
    }
    for &b in tail {
        bad |= super::HEX_NIBBLES[b as usize];
    }
    bad <= 15
}

fn valid_sha256_fast(value: &str) -> bool {
    value.len() == 64 && is_lower_hex_fast(value)
}

enum PreflightResult {
    Ready(Option<(File, [u8; 32])>),
    UseDirectPath,
}

enum HexImportPrep {
    Prepared {
        prepared: Box<PreparedImport>,
        fingerprint: (&'static str, String),
        id: CommandId,
    },
    Direct(CommandRequest<ImportSpace>),
}

enum StagedImportPrep {
    Prepared {
        prepared: Box<PreparedImport>,
        request: CommandRequest<ImportSpace>,
    },
    Direct(CommandRequest<ImportSpace>),
}

enum PredecodedImportPrep {
    Prepared(Box<PreparedImport>),
    Direct(Vec<u8>),
}

impl Storage {
    fn preflight_import(
        &self,
        credential: &[u8; 32],
        id: CommandId,
        staged: Option<&StagedArchive>,
    ) -> PreflightResult {
        if id == [0; 16] {
            return PreflightResult::UseDirectPath;
        }
        let Ok(connection) = Connection::open_with_flags(
            self.path.as_ref(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            return PreflightResult::UseDirectPath;
        };
        let _ = connection.busy_timeout(Duration::from_millis(50));
        if self.registry.check_version(&connection).is_err() {
            return PreflightResult::UseDirectPath;
        }
        let Ok(Some((subject, expires_ms))) = connection
            .query_row(
                "SELECT p.subject, p.expires_ms FROM access_keys k JOIN access_principals p ON p.subject = k.subject
                 WHERE k.verifier = ?1 AND k.active = 1 AND p.revoked = 0",
                [crate::access::verifier(credential).as_slice()],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .optional()
        else {
            return PreflightResult::UseDirectPath;
        };
        let Ok((calendar_ms, effective_ms)) = connection.query_row(
            "SELECT calendar_ms, effective_ms FROM access_clock WHERE singleton = 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        ) else {
            return PreflightResult::UseDirectPath;
        };
        let Ok(wall_ms) = crate::clock::millis(SystemTime::now()) else {
            return PreflightResult::UseDirectPath;
        };
        if wall_ms < calendar_ms {
            return PreflightResult::UseDirectPath;
        }
        let projected = match self.clock_anchor.lock().ok().and_then(|g| *g) {
            Some((start, anchor)) => Instant::now()
                .checked_duration_since(start)
                .and_then(|d| i64::try_from(d.as_millis()).ok())
                .and_then(|e| anchor.checked_add(e))
                .unwrap_or(i64::MAX),
            None => wall_ms,
        };
        let now_ms = wall_ms.max(projected).max(effective_ms);
        if expires_ms.is_some_and(|exp| now_ms >= exp) {
            return PreflightResult::UseDirectPath;
        }
        let Ok(key) = replay::canonical_json(&("zedone.command.v1", subject.as_str(), id)) else {
            return PreflightResult::UseDirectPath;
        };
        let Ok(recorded) = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM command_results WHERE key = ?1)",
            [key.as_slice()],
            |r| r.get::<_, bool>(0),
        ) else {
            return PreflightResult::UseDirectPath;
        };
        if recorded {
            return PreflightResult::UseDirectPath;
        }
        if let Some(upload) = staged {
            let Ok(opened) = archive_stage::open_for_import(&connection, upload, &subject) else {
                return PreflightResult::UseDirectPath;
            };
            return PreflightResult::Ready(Some(opened));
        }
        PreflightResult::Ready(None)
    }

    async fn commit_prepared_hex_import(
        &self,
        credential: [u8; 32],
        id: CommandId,
        fingerprint: (&'static str, String),
        prepared: PreparedImport,
    ) -> StorageResult<Execution<ImportedSpace>> {
        self.timed_transact(move |ctx, clock| {
            let placeholder = ImportSpace {
                archive: None,
                upload: None,
            };
            let mut prepared = Some(prepared);
            let execution = replay::execute_as_with_fingerprint(
                ctx,
                &Credential(&credential),
                clock,
                &[RequiredAccess::ActiveGrant],
                id,
                (&placeholder, &fingerprint),
                |tx, subject| {
                    let result = (|| -> StorageResult<_> {
                        let data = prepared.take().ok_or(StorageError::Unavailable)?;
                        let space = tx.persist_prepared_import(data)?;
                        tx.connection().execute(
                            "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                            (subject, &space),
                        )?;
                        Ok(ImportedSpace { space })
                    })();
                    Ok(tx.checked(result)?)
                },
            )?;
            with_authorized(
                ctx,
                &Credential(&credential),
                &[RequiredAccess::Space {
                    id: &execution.result.space,
                    permission: SpacePermission::Read,
                }],
                clock,
                |_, _| Ok(()),
            )?;
            Ok(execution)
        })
        .await
    }

    pub async fn execute_import_command(
        &self,
        credential: [u8; 32],
        request: CommandRequest<ImportSpace>,
    ) -> StorageResult<Execution<ImportedSpace>> {
        if request.operation != ImportSpace::NAME || request.id == [0; 16] {
            return Err(invalid_cmd());
        }
        match (&request.parameters.archive, &request.parameters.upload) {
            (Some(archive), None) => {
                if archive.is_empty()
                    || archive.len() > MAX_ARCHIVE_BYTES * 2
                    || !archive.len().is_multiple_of(2)
                {
                    return Err(invalid_cmd());
                }
                if archive.len() < PRECHECK_MIN_HEX_BYTES {
                    return self
                        .timed_transact(move |ctx, clock| {
                            Ok(snapshots::import(
                                ctx,
                                &Credential(&credential),
                                clock,
                                &request,
                            )?)
                        })
                        .await;
                }
                let storage = self.clone();
                let prep = tokio::task::spawn_blocking(move || {
                    let id = request.id;
                    let archive_ref = request
                        .parameters
                        .archive
                        .as_deref()
                        .ok_or_else(invalid_cmd)?;
                    match storage.preflight_import(&credential, id, None) {
                        PreflightResult::UseDirectPath => {
                            if !is_lower_hex_fast(archive_ref) {
                                return Err(invalid_cmd());
                            }
                            Ok(HexImportPrep::Direct(request))
                        }
                        PreflightResult::Ready(_) => {
                            let (raw, hex_digest) = std::thread::scope(|scope| {
                                let bytes = archive_ref.as_bytes();
                                let sha = scope.spawn(move || {
                                    let digest: [u8; 32] = Sha256::digest(bytes).into();
                                    digest
                                });
                                let decoded = super::decode_hex_bytes(archive_ref, LIMITS);
                                (decoded, sha.join())
                            });
                            let raw = raw.map_err(|_| invalid_cmd())?;
                            let hex_digest = hex_digest.map_err(|_| StorageError::Unavailable)?;
                            drop(request);
                            let prepared = prepare_import_bytes(raw, None, LIMITS)?;
                            Ok(HexImportPrep::Prepared {
                                prepared: Box::new(prepared),
                                fingerprint: ("archive", replay::hex_digest(hex_digest)),
                                id,
                            })
                        }
                    }
                })
                .await
                .map_err(|_| StorageError::Unavailable)??;

                match prep {
                    HexImportPrep::Direct(request) => {
                        self.timed_transact(move |ctx, clock| {
                            Ok(snapshots::import(
                                ctx,
                                &Credential(&credential),
                                clock,
                                &request,
                            )?)
                        })
                        .await
                    }
                    HexImportPrep::Prepared {
                        prepared,
                        fingerprint,
                        id,
                    } => {
                        self.commit_prepared_hex_import(credential, id, fingerprint, *prepared)
                            .await
                    }
                }
            }
            (None, Some(staged)) => {
                if !crate::columns::valid_id(&staged.upload)
                    || staged.bytes == 0
                    || staged.bytes > MAX_ARCHIVE_BYTES as u64
                    || !valid_sha256_fast(&staged.sha256)
                {
                    return Err(invalid_cmd());
                }
                if staged.bytes < PRECHECK_MIN_STAGED_BYTES {
                    return self
                        .timed_transact(move |ctx, clock| {
                            Ok(snapshots::import(
                                ctx,
                                &Credential(&credential),
                                clock,
                                &request,
                            )?)
                        })
                        .await;
                }
                let storage = self.clone();
                let prep =
                    tokio::task::spawn_blocking(move || -> StorageResult<StagedImportPrep> {
                        let id = request.id;
                        let staged_ref =
                            request.parameters.upload.as_ref().ok_or_else(invalid_cmd)?;
                        match storage.preflight_import(&credential, id, Some(staged_ref)) {
                            PreflightResult::Ready(Some((mut file, expected_sha256))) => {
                                let raw = read_exact_bounded(&mut file, staged_ref.bytes, LIMITS)?;
                                drop(file);
                                let prepared =
                                    prepare_import_bytes(raw, Some(&expected_sha256), LIMITS)?;
                                Ok(StagedImportPrep::Prepared {
                                    prepared: Box::new(prepared),
                                    request,
                                })
                            }
                            _ => Ok(StagedImportPrep::Direct(request)),
                        }
                    })
                    .await
                    .map_err(|_| StorageError::Unavailable)??;

                match prep {
                    StagedImportPrep::Direct(request) => {
                        self.timed_transact(move |ctx, clock| {
                            Ok(snapshots::import(
                                ctx,
                                &Credential(&credential),
                                clock,
                                &request,
                            )?)
                        })
                        .await
                    }
                    StagedImportPrep::Prepared { prepared, request } => {
                        self.timed_transact(move |ctx, clock| {
                            let mut prepared = Some(*prepared);
                            let staged =
                                request.parameters.upload.as_ref().ok_or_else(invalid_cmd)?;
                            let execution = replay::execute_as(
                                ctx,
                                &Credential(&credential),
                                clock,
                                &[RequiredAccess::ActiveGrant],
                                request.id,
                                &request.parameters,
                                |tx, subject| {
                                    let result = (|| -> StorageResult<_> {
                                        let (file, _) = archive_stage::open_for_import(
                                            tx.connection(),
                                            staged,
                                            subject,
                                        )?;
                                        drop(file);
                                        let data =
                                            prepared.take().ok_or(StorageError::Unavailable)?;
                                        let space = tx.persist_prepared_import(data)?;
                                        tx.connection().execute(
                                            "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                                            (subject, &space),
                                        )?;
                                        archive_stage::mark_consumed(
                                            tx.connection(),
                                            &staged.upload,
                                            subject,
                                        )?;
                                        tx.mark_cleanup_uploads();
                                        Ok(ImportedSpace { space })
                                    })();
                                    Ok(tx.checked(result)?)
                                },
                            )?;
                            with_authorized(
                                ctx,
                                &Credential(&credential),
                                &[RequiredAccess::Space {
                                    id: &execution.result.space,
                                    permission: SpacePermission::Read,
                                }],
                                clock,
                                |_, _| Ok(()),
                            )?;
                            Ok(execution)
                        })
                        .await
                    }
                }
            }
            _ => Err(invalid_cmd()),
        }
    }

    pub async fn execute_import_predecoded(
        &self,
        credential: [u8; 32],
        id: CommandId,
        raw: Vec<u8>,
        hex_digest: [u8; 32],
    ) -> StorageResult<Execution<ImportedSpace>> {
        if id == [0; 16] || raw.is_empty() || raw.len() > MAX_ARCHIVE_BYTES {
            return Err(invalid_cmd());
        }
        let fingerprint = ("archive", replay::hex_digest(hex_digest));
        let storage = self.clone();
        let prep = tokio::task::spawn_blocking(move || -> StorageResult<PredecodedImportPrep> {
            match storage.preflight_import(&credential, id, None) {
                PreflightResult::Ready(_) => {
                    let prepared = prepare_import_bytes(raw, None, LIMITS)?;
                    Ok(PredecodedImportPrep::Prepared(Box::new(prepared)))
                }
                PreflightResult::UseDirectPath => Ok(PredecodedImportPrep::Direct(raw)),
            }
        })
        .await
        .map_err(|_| StorageError::Unavailable)??;

        match prep {
            PredecodedImportPrep::Prepared(prepared) => {
                self.commit_prepared_hex_import(credential, id, fingerprint, *prepared)
                    .await
            }
            PredecodedImportPrep::Direct(raw) => {
                self.timed_transact(move |ctx, clock| {
                    let compact = replay::canonical_json(&(2, ImportSpace::NAME, &fingerprint))?;
                    let mut raw_slot = Some(raw);
                    let execution = with_authorized(
                        ctx,
                        &Credential(&credential),
                        &[RequiredAccess::ActiveGrant],
                        clock,
                        |tx, subject| {
                            let key = replay::canonical_json(&("zedone.command.v1", subject, id))?;
                            if let Some(recorded) = replay::ReplayTransaction::recorded(tx, &key)? {
                                let matched = if recorded.request == compact {
                                    true
                                } else if recorded.request.starts_with(b"[1,") {
                                    let bytes = raw_slot.take().unwrap_or_default();
                                    let mut hex = HexWriter::with_byte_capacity(bytes.len());
                                    std::io::Write::write_all(&mut hex, &bytes).map_err(|_| {
                                        CommandError {
                                            code: ErrorCode::Unavailable,
                                        }
                                    })?;
                                    let cmd = ImportSpace {
                                        archive: Some(hex.into_string()),
                                        upload: None,
                                    };
                                    replay::canonical_json(&(1, ImportSpace::NAME, &cmd))?
                                        == recorded.request
                                } else {
                                    false
                                };
                                if !matched {
                                    return Err(CommandError {
                                        code: ErrorCode::CommandMismatch,
                                    });
                                }
                                let result: ImportedSpace =
                                    serde_json::from_slice(&recorded.result).map_err(|_| {
                                        CommandError {
                                            code: ErrorCode::Unavailable,
                                        }
                                    })?;
                                return Ok(Execution {
                                    result,
                                    replayed: true,
                                });
                            }
                            let result = (|| -> StorageResult<_> {
                                let bytes = raw_slot.take().ok_or(StorageError::Unavailable)?;
                                let prepared = prepare_import_bytes(bytes, None, LIMITS)?;
                                let space = tx.persist_prepared_import(prepared)?;
                                tx.connection().execute(
                                    "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                                    (subject, &space),
                                )?;
                                Ok(ImportedSpace { space })
                            })();
                            let result = tx.checked(result)?;
                            let encoded =
                                serde_json::to_vec(&result).map_err(|_| CommandError {
                                    code: ErrorCode::Unavailable,
                                })?;
                            replay::ReplayTransaction::record(
                                tx,
                                &key,
                                &replay::RecordedCommand {
                                    request: compact.clone(),
                                    result: encoded,
                                },
                            )?;
                            Ok(Execution {
                                result,
                                replayed: false,
                            })
                        },
                    )?;
                    with_authorized(
                        ctx,
                        &Credential(&credential),
                        &[RequiredAccess::Space {
                            id: &execution.result.space,
                            permission: SpacePermission::Read,
                        }],
                        clock,
                        |_, _| Ok(()),
                    )?;
                    Ok(execution)
                })
                .await
            }
        }
    }
}

impl SnapshotStore for WriteContext<'_> {
    fn export_space(
        &mut self,
        space: &str,
        created_at_unix_ms: u64,
    ) -> CommandResult<SpaceArchive> {
        let result = (|| -> StorageResult<_> {
            self.flush_document(space)?;
            let pending_count: i64 = self.connection().query_row(
                "SELECT count(*) FROM card_editing WHERE space = ?1 AND pending_id IS NOT NULL",
                [space],
                |r| r.get(0),
            )?;
            let prepared = if pending_count == 0 {
                {
                    let reader = self.read();
                    let (graph, index) = reader.space(space)?;
                    if !crate::spaces::has_supported_contents(graph, index)? {
                        return Err(StorageError::InvalidDatabase);
                    }
                    validate_export_graph(graph, index, space)?;
                }
                prepare_prevalidated_stream(
                    self.connection(),
                    space.to_owned(),
                    created_at_unix_ms,
                    LIMITS,
                )?
            } else {
                prepare_export(
                    self.connection(),
                    space.to_owned(),
                    created_at_unix_ms,
                    LIMITS,
                )?
            };
            let mut hex = HexWriter::with_byte_capacity(prepared.estimated_bytes());
            prepared.write(self.connection(), &mut hex)?;
            Ok(SpaceArchive {
                archive: hex.into_string(),
            })
        })();
        Ok(self.checked(result)?)
    }

    fn import_space(&mut self, archive: &str, subject: &str) -> CommandResult<ImportedSpace> {
        let result = (|| -> StorageResult<_> {
            if archive.is_empty()
                || archive.len() > 2 * MAX_ARCHIVE_BYTES
                || !archive.len().is_multiple_of(2)
            {
                return Err(CommandError {
                    code: ErrorCode::InvalidRequest,
                }
                .into());
            }
            let space = self.import_snapshot_hex(archive, LIMITS)?;
            self.connection().execute(
                "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                (subject, &space),
            )?;
            Ok(ImportedSpace { space })
        })();
        Ok(self.checked(result)?)
    }

    fn import_staged_space(
        &mut self,
        upload: &StagedArchive,
        subject: &str,
    ) -> CommandResult<ImportedSpace> {
        let result = (|| -> StorageResult<_> {
            let (mut file, expected_sha256) =
                archive_stage::open_for_import(self.connection(), upload, subject)?;
            let space = self.import_snapshot_stream(
                &mut file,
                upload.bytes,
                Some(&expected_sha256),
                LIMITS,
            )?;
            drop(file);
            self.connection().execute(
                "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                (subject, &space),
            )?;
            archive_stage::mark_consumed(self.connection(), &upload.upload, subject)?;
            self.mark_cleanup_uploads();
            Ok(ImportedSpace { space })
        })();
        Ok(self.checked(result)?)
    }

    fn write_archive_upload(
        &mut self,
        request: &WriteArchiveUpload,
        subject: &str,
    ) -> CommandResult<ArchiveUploadStatus> {
        let result = archive_stage::write_upload(self.connection(), request, subject);
        Ok(self.checked(result)?)
    }

    fn abort_archive_upload(
        &mut self,
        upload: &str,
        subject: &str,
    ) -> CommandResult<AbortedArchiveUpload> {
        let result = archive_stage::abort_upload(self.connection(), upload, subject);
        if let Ok(ref aborted) = result
            && aborted.deleted
        {
            self.mark_cleanup_uploads();
        }
        Ok(self.checked(result)?)
    }
}
