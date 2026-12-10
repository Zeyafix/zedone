use zedone_core::{
    command::CommandResult,
    error::{CommandError, ErrorCode},
    snapshots::{
        AbortedArchiveUpload, ArchiveUploadStatus, ImportedSpace, MAX_ARCHIVE_BYTES,
        MAX_ARCHIVE_CHANGES, SnapshotStore, SpaceArchive, StagedArchive, WriteArchiveUpload,
    },
};

use super::{
    HexReader, HexWriter, SnapshotLimits,
    export::{prepare_export, prepare_prevalidated_stream, validate_export_graph},
};
use crate::{StorageError, StorageResult, WriteContext, archive_stage};

const LIMITS: SnapshotLimits = SnapshotLimits {
    max_bytes: MAX_ARCHIVE_BYTES,
    max_changes: MAX_ARCHIVE_CHANGES,
};

#[cfg(test)]
mod tests;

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
                || !archive
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(CommandError {
                    code: ErrorCode::InvalidRequest,
                }
                .into());
            }
            let raw_len = (archive.len() / 2) as u64;
            let mut reader = HexReader::new(archive);
            let space = self.import_snapshot_stream(&mut reader, raw_len, None, LIMITS)?;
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
