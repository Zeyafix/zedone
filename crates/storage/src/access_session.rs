use std::{fs, io::Write, path::Path};
use subtle::ConstantTimeEq;
use zedone_core::error::{CommandError, ErrorCode};

use crate::{
    StorageError, StorageResult, access::PendingAccess, backup_io, emergency::LocalSession,
};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPublication {
    Created,
    Identical,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Prepared,
    Published,
    Durable,
}

fn io(_: std::io::Error) -> StorageError {
    StorageError::Unavailable
}

fn path(directory: &Path) -> StorageResult<std::path::PathBuf> {
    if !directory.is_absolute()
        || directory
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(StorageError::InvalidDatabase);
    }
    backup_io::directory(directory)?;
    Ok(fs::canonicalize(directory)
        .map_err(io)?
        .join("local-session.json"))
}

fn read(path: &Path) -> StorageResult<Option<LocalSession>> {
    if !backup_io::exists(path)? {
        return Ok(None);
    }
    let session: LocalSession = serde_json::from_slice(&backup_io::read(path, 4096)?)
        .map_err(|_| StorageError::InvalidDatabase)?;
    session
        .restore_access()
        .map_err(|_| StorageError::InvalidDatabase)?;
    Ok(Some(session))
}

impl LocalSession {
    pub fn from_access(pending: &PendingAccess) -> Self {
        Self {
            subject: pending.subject().to_owned(),
            key: pending
                .credential()
                .0
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        }
    }

    pub fn restore_access(&self) -> StorageResult<PendingAccess> {
        if self.key.len() != 64
            || !self
                .key
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(StorageError::Rejected(CommandError {
                code: ErrorCode::InvalidRequest,
            }));
        }
        let mut key = [0; 32];
        for (index, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&self.key[index * 2..index * 2 + 2], 16)
                .map_err(|_| StorageError::InvalidDatabase)?;
        }
        PendingAccess::restore(self.subject.clone(), key)
    }

    pub fn read_application(directory: &Path) -> StorageResult<Option<Self>> {
        read(&path(directory)?)
    }

    pub fn publish_application(&self, directory: &Path) -> StorageResult<SessionPublication> {
        self.publish_checked(directory, |_| Ok(()))
    }

    fn require_identical(&self, path: &Path) -> StorageResult<()> {
        let saved = read(path)?.ok_or(StorageError::OutcomeUnknown)?;
        if saved.subject != self.subject
            || !bool::from(saved.key.as_bytes().ct_eq(self.key.as_bytes()))
        {
            return Err(StorageError::Rejected(CommandError {
                code: ErrorCode::Conflict,
            }));
        }
        Ok(())
    }

    fn publish_checked(
        &self,
        directory: &Path,
        mut checkpoint: impl FnMut(Stage) -> StorageResult<()>,
    ) -> StorageResult<SessionPublication> {
        self.restore_access()?;
        let target = path(directory)?;
        let parent = target.parent().ok_or(StorageError::Unavailable)?;
        let publication = if backup_io::exists(&target)? {
            self.require_identical(&target)?;
            SessionPublication::Identical
        } else {
            let bytes = serde_json::to_vec(self).map_err(|_| StorageError::Unavailable)?;
            let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
            temporary.write_all(&bytes).map_err(io)?;
            temporary.as_file().sync_all().map_err(io)?;
            checkpoint(Stage::Prepared)?;
            match temporary.persist_noclobber(&target) {
                Ok(_) => SessionPublication::Created,
                Err(_) => {
                    self.require_identical(&target)?;
                    SessionPublication::Identical
                }
            }
        };
        checkpoint(Stage::Published).map_err(|_| StorageError::OutcomeUnknown)?;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&target)
            .and_then(|file| file.sync_all())
            .map_err(|_| StorageError::OutcomeUnknown)?;
        backup_io::sync(parent).map_err(|_| StorageError::OutcomeUnknown)?;
        checkpoint(Stage::Durable).map_err(|_| StorageError::OutcomeUnknown)?;
        Ok(publication)
    }
}
