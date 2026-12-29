use serde::{Deserialize, Serialize};
use zedone_core::{
    backup_catalog::BackupFolder,
    error::{CommandError, ErrorCode},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FolderSelection {
    pub writable: bool,
    pub default: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FolderSelectionReply {
    Selected { folder: BackupFolder },
    Cancelled,
}

#[cfg(windows)]
pub async fn choose(
    service: &zedone_adapters::Service,
    key: &str,
    selection: FolderSelection,
) -> Result<FolderSelectionReply, CommandError> {
    let root = if selection.default {
        None
    } else {
        let path = select_path().await?;
        let Some(path) = path else {
            return Ok(FolderSelectionReply::Cancelled);
        };
        Some(path)
    };
    let folder = service
        .select_backup_folder(key, root, selection.writable)
        .await?;
    Ok(FolderSelectionReply::Selected { folder })
}

#[cfg(not(windows))]
pub async fn choose(
    _service: &zedone_adapters::Service,
    _key: &str,
    _selection: FolderSelection,
) -> Result<FolderSelectionReply, CommandError> {
    Err(CommandError {
        code: ErrorCode::Unavailable,
    })
}

#[cfg(windows)]
pub async fn select_path() -> Result<Option<String>, CommandError> {
    select_path_for_owner(None).await
}

#[cfg(windows)]
pub async fn select_path_for_owner(owner: Option<isize>) -> Result<Option<String>, CommandError> {
    tokio::task::spawn_blocking(move || {
        crate::windows_host::dialogs::select_folder(owner, "ZeDone: выберите папку резервных копий")
    })
    .await
    .map_err(|_| CommandError {
        code: ErrorCode::Unavailable,
    })?
}

#[cfg(not(windows))]
pub async fn select_path() -> Result<Option<String>, CommandError> {
    Err(CommandError {
        code: ErrorCode::Unavailable,
    })
}
