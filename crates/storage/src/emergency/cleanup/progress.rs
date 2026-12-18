use super::*;
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cursor {
    digest: [u8; 32],
    pub(super) next: usize,
    pub(super) deleting: bool,
    pub(super) moving: bool,
}
fn digest(work: &Work) -> StorageResult<[u8; 32]> {
    let files = work
        .files
        .iter()
        .map(|f| (&f.root, &f.relative, f.bytes, &f.sha256, &f.stage))
        .collect::<Vec<_>>();
    Ok(Sha256::digest(
        serde_json::to_vec(&(&work.public.id, work.public.selection, files))
            .map_err(|_| StorageError::Unavailable)?,
    )
    .into())
}
pub(super) fn restore(work: &mut Work, cursor: &Cursor) {
    for (index, file) in work.files.iter_mut().enumerate() {
        file.progress = if index < cursor.next {
            Progress::Done
        } else if index == cursor.next && cursor.deleting {
            Progress::Deleting
        } else if index == cursor.next && cursor.moving {
            Progress::Moving
        } else {
            Progress::Pending
        };
    }
    work.public.removed_files = cursor.next;
}
impl Emergency {
    pub(super) fn cleanup_progress_path(&self, plan: &str) -> StorageResult<PathBuf> {
        if !valid_id(plan) {
            return Err(StorageError::InvalidDatabase);
        }
        Ok(self.directory.join(format!("cleanup-{plan}.progress.json")))
    }
    pub(super) fn begin_cleanup_progress(&self, work: &Work) -> StorageResult<()> {
        let path = self.cleanup_progress_path(&work.public.id)?;
        if backup_io::exists(&path)? {
            let previous = self.read_cleanup_progress(work)?;
            if previous.next != 0 || previous.deleting || previous.moving {
                return Err(StorageError::InvalidDatabase);
            }
            return Ok(());
        }
        self.save_cleanup_progress(
            &work.public.id,
            &Cursor {
                digest: digest(work)?,
                next: 0,
                deleting: false,
                moving: false,
            },
        )
    }
    pub(super) fn read_cleanup_progress(&self, work: &Work) -> StorageResult<Cursor> {
        let bytes = backup_io::read(&self.cleanup_progress_path(&work.public.id)?, 4096)?;
        let value: Cursor =
            serde_json::from_slice(&bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if value.digest != digest(work)?
            || value.next > work.files.len()
            || (value.deleting || value.moving) && value.next == work.files.len()
            || value.deleting && value.moving
        {
            return Err(StorageError::InvalidDatabase);
        }
        Ok(value)
    }
    pub(super) fn save_cleanup_progress(&self, plan: &str, cursor: &Cursor) -> StorageResult<()> {
        save(&self.cleanup_progress_path(plan)?, cursor)
    }
    pub(super) fn cleanup_view(&self, state: &State, ready: bool) -> StorageResult<CleanupView> {
        let mut result = view(state, ready)?;
        if let Some(work) = state
            .cleanup
            .plan
            .as_ref()
            .filter(|p| p.public.phase == CleanupPhase::Applying)
        {
            result
                .plan
                .as_mut()
                .ok_or(StorageError::InvalidDatabase)?
                .removed_files = self.read_cleanup_progress(work)?.next;
        }
        Ok(result)
    }
}
