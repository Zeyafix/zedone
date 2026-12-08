use std::io::Cursor;

use zedone_core::{
    command::CommandResult,
    error::{CommandError, ErrorCode},
    snapshots::{
        AbortedArchiveUpload, ArchiveUploadStatus, ImportedSpace, MAX_ARCHIVE_BYTES,
        MAX_ARCHIVE_CHANGES, SnapshotStore, SpaceArchive, StagedArchive, WriteArchiveUpload,
    },
};

use super::{SnapshotLimits, export::capture_export};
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
            let snapshot = capture_export(
                self.connection(),
                space.to_owned(),
                created_at_unix_ms,
                LIMITS,
            )?;
            let bytes = snapshot
                .encode(LIMITS)
                .map_err(|_| StorageError::Unavailable)?;
            Ok(SpaceArchive {
                archive: bytes.iter().map(|b| format!("{b:02x}")).collect(),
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
            let bytes = (0..archive.len())
                .step_by(2)
                .map(|i| {
                    u8::from_str_radix(&archive[i..i + 2], 16)
                        .map_err(|_| StorageError::Unavailable)
                })
                .collect::<StorageResult<Vec<_>>>()?;
            let mut cursor = Cursor::new(bytes.as_slice());
            let space =
                self.import_snapshot_stream(&mut cursor, bytes.len() as u64, None, LIMITS)?;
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
