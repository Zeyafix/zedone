mod backups;
pub mod channel;
pub mod device_control;
pub mod device_host;
mod exchange;
pub mod http;
pub mod ipc;
pub mod maintenance;
pub mod network;
pub mod pairing;
pub mod secrets;
pub mod updates;

use serde_json::Value;
use zedone_core::{
    access::Credential,
    access_commands::{self, InspectAccess, IssueAccess, ListAccess, ReplaceAccess, RevokeAccess},
    card_history::{AutosaveCard, BeginCardEditing, FinishCardEditing, RestoreCardText},
    cards::{
        self, CreateCard, EditCard, ListCards, ReadCard, ReadCardHistory, ResolveCardDeletion,
        ResolveCardText, RestoreCard, SetCardCompleted, TrashCard,
    },
    cleanup::{self, ClearHistory, InspectHistory, InspectTrash, PurgeTrash, ResolvePurge},
    column_positions::{self, InspectColumnPositions, ResolveColumnPosition},
    columns::{
        self, CreateColumn, ListColumns, ReadColumn, RenameColumn, ResolveColumnDeletion,
        ResolveColumnName, RestoreColumn, TrashColumn,
    },
    error::{CommandError, ErrorCode},
    invitations::{self, CancelInvitation, CreateInvitation, InspectInvitation, ListInvitations},
    ordering::{self, MoveCard, MoveColumn},
    pairing::{
        self as pending, CancelPairing, ConfirmPairing, InspectPairing, ListPairings,
        RejectPairing, UnlinkPairing,
    },
    placements::{self, InspectCardPlacements, ResolveCardPlacement},
    replay::Execution,
    search::{self, SearchCards},
    snapshots::{self, AbortArchiveUpload, ExportSpace, ImportSpace, WriteArchiveUpload},
    spaces::{
        self, CreateSpace, ListSpaces, ReadSpace, RenameSpace, ResolveSpaceDeletion,
        ResolveSpaceName, RestoreSpace, TrashSpace,
    },
    tag_assignments::{self, InspectCardTags, ResolveCardTag},
    tag_deletion::{self, ResolveTagDeletion},
    tag_names::{self, ResolveTagNames},
    tags::{self, CreateTag, DeleteTag, ListTags, ReadTag, RenameTag, SetCardTag},
    wire::{CommandResponse, decode_request},
};
use zedone_storage::Storage;

pub const MAX_REQUEST_BYTES: usize = 64 * 1024;
pub const MAX_EXCHANGE_BYTES: usize = 3 * 1024 * 1024;
pub const MAX_ARCHIVE_UPLOAD_JSON_BYTES: usize =
    snapshots::MAX_ARCHIVE_UPLOAD_CHUNK_BYTES * 2 + MAX_REQUEST_BYTES;
pub const MAX_ARCHIVE_JSON_BYTES: usize = snapshots::MAX_ARCHIVE_BYTES * 2 + MAX_REQUEST_BYTES;

pub fn request_limit(operation: &str) -> usize {
    if matches!(
        operation,
        "space.import"
            | "space.recovery.restore"
            | "space.recovery.inspect_missing"
            | "space.recovery.restore_missing"
    ) {
        MAX_ARCHIVE_JSON_BYTES
    } else if operation == "archive.upload.write" {
        MAX_ARCHIVE_UPLOAD_JSON_BYTES
    } else if operation == "sync.push" {
        MAX_EXCHANGE_BYTES
    } else {
        MAX_REQUEST_BYTES
    }
}

pub fn response_limit(operation: &str) -> usize {
    if operation.split_once('.').is_some_and(|(domain, _)| {
        matches!(
            domain,
            "space" | "column" | "card" | "tag" | "trash" | "history"
        )
    }) || matches!(operation, "backups.catalog.read")
    {
        MAX_ARCHIVE_JSON_BYTES
    } else {
        8 * 1024 * 1024
    }
}

#[derive(Clone)]
pub struct Service {
    storage: Storage,
    backups: Option<std::sync::Arc<backups::Worker>>,
    updates: Option<std::sync::Arc<updates::Updates>>,
}

impl Service {
    pub fn background_enabled(&self) -> bool {
        self.backups.is_some()
    }
    pub async fn settle_updates(&self) {
        if let Some(worker) = &self.updates {
            worker.notify();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(16), async {
                while self.storage.update_in_progress().await.unwrap_or(false) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await;
        }
    }
    pub async fn storage_shutdown(&self) -> Result<(), CommandError> {
        if let Some(updates) = &self.updates {
            updates.shutdown().await;
        }
        if let Some(backups) = &self.backups {
            backups.shutdown().await;
        }
        self.storage
            .clone()
            .shutdown()
            .await
            .map_err(CommandError::from)
    }
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            backups: None,
            updates: None,
        }
    }

    pub fn with_updates(
        mut self,
        build: zedone_storage::updates::UpdateBuild,
        source: std::sync::Arc<dyn updates::UpdateSource>,
    ) -> Self {
        self.updates = Some(std::sync::Arc::new(updates::Updates::start(
            self.storage.clone(),
            build,
            source,
        )));
        self
    }

    pub fn with_daily_backups(mut self) -> Self {
        if self.updates.is_none() {
            self = self.with_updates(
                updates::package_build(),
                std::sync::Arc::new(updates::GitHub),
            );
        }
        self.backups = Some(std::sync::Arc::new(backups::Worker::new(
            self.storage.clone(),
        )));
        self
    }

    pub async fn select_backup_folder(
        &self,
        key: &str,
        root: Option<String>,
        writable: bool,
    ) -> Result<zedone_core::backup_catalog::BackupFolder, CommandError> {
        self.storage
            .select_backup_folder(decode_key(key)?.to_vec(), root, writable)
            .await
            .map_err(CommandError::from)
    }

    pub async fn flush_daily_backups(&self) {
        let _ = self.storage.daily_tick(true).await;
    }

    pub async fn dispatch(
        &self,
        operation: &str,
        body: &[u8],
        key: &str,
    ) -> CommandResponse<Value> {
        self.dispatch_as::<ToValue, _>(operation, body, key).await
    }

    pub async fn dispatch_json(&self, operation: &str, body: &[u8], key: &str) -> String {
        self.dispatch_as::<ToJson, _>(operation, body, key).await
    }

    pub async fn dispatch_json_owned(
        &self,
        operation: &str,
        body: impl AsRef<[u8]>,
        key: &str,
    ) -> String {
        self.dispatch_as::<ToJson, _>(operation, body, key).await
    }

    pub(crate) fn dispatch_invalid_payload(&self, key: &str) -> String {
        let error = match decode_key(key) {
            Ok(_) => CommandError {
                code: ErrorCode::InvalidRequest,
            },
            Err(error) => error,
        };
        ToJson::finish(Err(error))
    }

    pub(crate) async fn dispatch_import_predecoded(
        &self,
        id: zedone_core::replay::CommandId,
        raw: Vec<u8>,
        hex_digest: [u8; 32],
        key: &str,
    ) -> String {
        let result = async {
            let secret = decode_key(key)?;
            let execution = self
                .storage
                .execute_import_predecoded(secret, id, raw, hex_digest)
                .await
                .map_err(CommandError::from)?;
            ToJson::encode(execution)
        }
        .await;
        if result.is_ok()
            && let Some(worker) = &self.backups
        {
            worker.notify();
        }
        ToJson::finish(result)
    }

    async fn dispatch_as<O: DispatchOutput, B: AsRef<[u8]>>(
        &self,
        operation: &str,
        body: B,
        key: &str,
    ) -> O::Output {
        let invalid = || CommandError {
            code: ErrorCode::InvalidRequest,
        };
        let mut recovery_space: Option<String> = None;
        let result = async {
            let secret = decode_key(key)?;
            if body.as_ref().len() > request_limit(operation) {
                return Err(invalid());
            }
            if operation == "updates.execute" {
                let request = decode_request::<zedone_core::updates::UpdateCommand>(body.as_ref())?;
                drop(body);
                let build = self.updates.as_ref().map_or_else(updates::package_build, |u| u.build.clone());
                let result = self.storage.update_command(secret.to_vec(), request, build).await.map_err(CommandError::from)?;
                if let Some(worker) = &self.updates { worker.notify(); }
                return O::encode(result);
            }
            if operation.starts_with("space.backups.") {
                self.storage.initialize_daily_backups().await.map_err(CommandError::from)?;
            }
            macro_rules! run {
                ($command:ty, $handler:path) => {{
                    let request = decode_request::<$command>(body.as_ref())?;
                    drop(body);
                    let execution = self
                        .storage
                        .timed_transact(move |ctx, clock| {
                            Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                        })
                        .await
                        .map_err(|error| {
                            #[cfg(debug_assertions)]
                            if std::env::var_os("ZEDONE_CLOCK_DIAGNOSTICS").as_deref()
                                == Some(std::ffi::OsStr::new("1"))
                            {
                                use std::io::Write;
                                let _ = writeln!(
                                    std::io::stderr().lock(),
                                    "Storage command failed: operation={operation} category={error:?}"
                                );
                            }
                            CommandError::from(error)
                        })?;
                    O::encode(execution)
                }};
            }
            macro_rules! run_recovery {
                ($command:ty, $handler:path) => {{
                    let request = decode_request::<$command>(body.as_ref())?;
                    recovery_space = Some(request.parameters.space.clone());
                    drop(body);
                    let execution = self
                        .storage
                        .timed_transact(move |ctx, clock| {
                            Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                        })
                        .await
                        .map_err(|error| {
                            #[cfg(debug_assertions)]
                            if std::env::var_os("ZEDONE_CLOCK_DIAGNOSTICS").as_deref()
                                == Some(std::ffi::OsStr::new("1"))
                            {
                                use std::io::Write;
                                let _ = writeln!(
                                    std::io::stderr().lock(),
                                    "Storage command failed: operation={operation} category={error:?}"
                                );
                            }
                            CommandError::from(error)
                        })?;
                    O::encode(execution)
                }};
            }
            macro_rules! run_archive {
                ($command:ty, $handler:path) => {{
                    let request = decode_request::<$command>(body.as_ref())?;
                    drop(body);
                    let execution = self
                        .storage
                        .timed_transact(move |ctx, clock| {
                            Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                        })
                        .await
                        .map_err(CommandError::from)?;
                    O::encode_archive(execution)
                }};
            }
            macro_rules! run_recovery_archive {
                ($command:ty, $handler:path) => {{
                    let request = decode_request::<$command>(body.as_ref())?;
                    recovery_space = Some(request.parameters.space.clone());
                    drop(body);
                    let execution = self
                        .storage
                        .timed_transact(move |ctx, clock| {
                            Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                        })
                        .await
                        .map_err(CommandError::from)?;
                    O::encode_archive(execution)
                }};
            }
            match operation {
                "backups.folder.forget" => run!(zedone_core::backup_catalog::ForgetBackupFolder, zedone_core::backup_catalog::forget),
                "backups.folders" => run!(zedone_core::backup_catalog::InspectBackupFolders, zedone_core::backup_catalog::folders),
                "backups.location.inspect" => run!(zedone_core::backup_catalog::InspectBackupLocation, zedone_core::backup_catalog::location),
                "backups.catalog" => run!(zedone_core::backup_catalog::CatalogFolder, zedone_core::backup_catalog::catalog),
                "backups.catalog.read" => run_archive!(zedone_core::backup_catalog::CatalogRead, zedone_core::backup_catalog::read),
                "backups.catalog.delete" => run!(zedone_core::backup_catalog::CatalogDelete, zedone_core::backup_catalog::delete),
                "backups.location.change" => {
                    let request = decode_request::<zedone_core::backup_catalog::ChangeBackupLocation>(body.as_ref())?;
                    drop(body);
                    let execution = self
                        .storage
                        .execute_backup_location_change(secret, request)
                        .await
                        .map_err(CommandError::from)?;
                    O::encode(execution)
                }
                "backups.location.cleanup" => {
                    let request = decode_request::<zedone_core::backup_catalog::CleanupBackupLocation>(body.as_ref())?;
                    drop(body);
                    let execution = self
                        .storage
                        .execute_backup_location_cleanup(secret, request)
                        .await
                        .map_err(CommandError::from)?;
                    O::encode(execution)
                }
                "space.backups.inspect" => run!(zedone_core::backups::InspectDailyBackups, zedone_core::backups::inspect),
                "space.backups.retry" => run!(zedone_core::backups::RetryDailyBackup, zedone_core::backups::retry),
                "space.backups.delete" => run!(zedone_core::backups::DeleteDailyBackup, zedone_core::backups::delete),
                "space.backups.read" => run_archive!(zedone_core::backups::ReadDailyBackup, zedone_core::backups::read),
                "space.recovery.pause" => run_recovery!(zedone_core::recovery::RecoveryPause, zedone_core::recovery::pause),
                "space.recovery.inspect" => run_recovery!(zedone_core::recovery::InspectRecovery, zedone_core::recovery::inspect),
                "space.recovery.restore" => run_recovery!(zedone_core::recovery::RestoreSnapshot, zedone_core::recovery::restore),
                "space.recovery.read_backup" => run_recovery_archive!(zedone_core::recovery::ReadSafetyBackup, zedone_core::recovery::read_backup),
                "space.recovery.inspect_missing" => run!(zedone_core::recovery::missing::InspectMissingRecovery, zedone_core::recovery::missing::inspect),
                "space.recovery.restore_missing" => run_recovery!(zedone_core::recovery::missing::RestoreMissingSnapshot, zedone_core::recovery::missing::restore),
                "sync.inspect" => run!(zedone_core::sync::InspectSync, zedone_core::sync::inspect),
                "sync.select" => run!(zedone_core::sync::SelectSync, zedone_core::sync::select),
                "sync.pause" => run!(zedone_core::sync::PauseSync, zedone_core::sync::pause),
                "sync.catalog" => run!(zedone_core::sync::CatalogSync, zedone_core::sync::catalog),
                "sync.pull" => run!(zedone_core::sync::PullSync, zedone_core::sync::pull),
                "sync.push" => run!(zedone_core::sync::PushSync, zedone_core::sync::push),
                InspectAccess::NAME => run!(InspectAccess, access_commands::inspect),
                RevokeAccess::NAME => run!(RevokeAccess, access_commands::revoke),
                IssueAccess::NAME => run!(IssueAccess, access_commands::issue),
                ReplaceAccess::NAME => run!(ReplaceAccess, access_commands::replace),
                ListAccess::NAME => run!(ListAccess, access_commands::list),
                CreateInvitation::NAME => run!(CreateInvitation, invitations::create),
                InspectInvitation::NAME => run!(InspectInvitation, invitations::inspect),
                CancelInvitation::NAME => run!(CancelInvitation, invitations::cancel),
                ListInvitations::NAME => run!(ListInvitations, invitations::list),
                InspectPairing::NAME => run!(InspectPairing, pending::inspect),
                CancelPairing::NAME => run!(CancelPairing, pending::cancel),
                ListPairings::NAME => run!(ListPairings, pending::list),
                ConfirmPairing::NAME => run!(ConfirmPairing, pending::confirm),
                RejectPairing::NAME => run!(RejectPairing, pending::reject),
                UnlinkPairing::NAME => run!(UnlinkPairing, pending::unlink),
                ExportSpace::NAME => run_archive!(ExportSpace, snapshots::export),
                ImportSpace::NAME => {
                    let request = decode_request::<ImportSpace>(body.as_ref())?;
                    drop(body);
                    let execution = self
                        .storage
                        .execute_import_command(secret, request)
                        .await
                        .map_err(CommandError::from)?;
                    O::encode(execution)
                }
                WriteArchiveUpload::NAME => run!(WriteArchiveUpload, snapshots::write_upload),
                AbortArchiveUpload::NAME => run!(AbortArchiveUpload, snapshots::abort_upload),
                CreateSpace::NAME => run!(CreateSpace, spaces::create),
                ReadSpace::NAME => run!(ReadSpace, spaces::read),
                ListSpaces::NAME => run!(ListSpaces, spaces::list),
                RenameSpace::NAME => run!(RenameSpace, spaces::rename),
                ResolveSpaceName::NAME => run!(ResolveSpaceName, spaces::resolve_name),
                ResolveSpaceDeletion::NAME => run!(ResolveSpaceDeletion, spaces::resolve_deletion),
                TrashSpace::NAME => run!(TrashSpace, spaces::trash),
                RestoreSpace::NAME => run!(RestoreSpace, spaces::restore),
                CreateColumn::NAME => run!(CreateColumn, columns::create),
                ReadColumn::NAME => run!(ReadColumn, columns::read),
                ListColumns::NAME => run!(ListColumns, columns::list),
                RenameColumn::NAME => run!(RenameColumn, columns::rename),
                ResolveColumnName::NAME => run!(ResolveColumnName, columns::resolve_name),
                ResolveColumnDeletion::NAME => run!(ResolveColumnDeletion, columns::resolve_deletion),
                TrashColumn::NAME => run!(TrashColumn, columns::trash),
                RestoreColumn::NAME => run!(RestoreColumn, columns::restore),
                MoveCard::NAME => run!(MoveCard, ordering::move_card),
                MoveColumn::NAME => run!(MoveColumn, ordering::move_column),
                InspectColumnPositions::NAME => run!(InspectColumnPositions, column_positions::inspect),
                ResolveColumnPosition::NAME => run!(ResolveColumnPosition, column_positions::resolve),
                InspectCardPlacements::NAME => run!(InspectCardPlacements, placements::inspect),
                ResolveCardPlacement::NAME => run!(ResolveCardPlacement, placements::resolve),
                CreateCard::NAME => run!(CreateCard, cards::create),
                ReadCard::NAME => run!(ReadCard, cards::read),
                ReadCardHistory::NAME => run!(ReadCardHistory, cards::history),
                ListCards::NAME => run!(ListCards, cards::list),
                SearchCards::NAME => run!(SearchCards, search::search),
                BeginCardEditing::NAME => run!(BeginCardEditing, cards::begin_editing),
                AutosaveCard::NAME => run!(AutosaveCard, cards::autosave),
                FinishCardEditing::NAME => run!(FinishCardEditing, cards::finish_editing),
                RestoreCardText::NAME => run!(RestoreCardText, cards::restore_text),
                EditCard::NAME => run!(EditCard, cards::edit),
                ResolveCardText::NAME => run!(ResolveCardText, cards::resolve_text),
                ResolveCardDeletion::NAME => run!(ResolveCardDeletion, cards::resolve_deletion),
                SetCardCompleted::NAME => run!(SetCardCompleted, cards::set_completed),
                TrashCard::NAME => run!(TrashCard, cards::trash),
                RestoreCard::NAME => run!(RestoreCard, cards::restore),
                InspectTrash::NAME => run!(InspectTrash, cleanup::inspect_trash),
                PurgeTrash::NAME => run!(PurgeTrash, cleanup::purge_trash),
                ResolvePurge::NAME => run!(ResolvePurge, cleanup::resolve_purge),
                InspectHistory::NAME => run!(InspectHistory, cleanup::inspect_history),
                ClearHistory::NAME => run!(ClearHistory, cleanup::clear_history),
                CreateTag::NAME => run!(CreateTag, tags::create),
                ReadTag::NAME => run!(ReadTag, tags::read),
                ListTags::NAME => run!(ListTags, tags::list),
                RenameTag::NAME => run!(RenameTag, tags::rename),
                DeleteTag::NAME => run!(DeleteTag, tags::delete),
                SetCardTag::NAME => run!(SetCardTag, tags::set_card_tag),
                InspectCardTags::NAME => run!(InspectCardTags, tag_assignments::inspect),
                ResolveCardTag::NAME => run!(ResolveCardTag, tag_assignments::resolve),
                ResolveTagNames::NAME => run!(ResolveTagNames, tag_names::resolve),
                ResolveTagDeletion::NAME => run!(ResolveTagDeletion, tag_deletion::resolve),
                _ => Err(invalid()),
            }
        }
        .await;
        if result.is_ok()
            && let Some(space) = recovery_space
        {
            let _ = self.storage.cleanup_restore_backup(space).await;
        }
        if result.is_ok() {
            if matches!(
                operation,
                "backups.location.change" | "backups.catalog.delete"
            ) {
                let _ = self.storage.cleanup_backup_location().await;
            }
            if matches!(operation, "space.backups.retry" | "space.backups.delete") {
                let _ = self.storage.cleanup_daily_backups().await;
            }
            if !operation.starts_with("backups.")
                && !operation.starts_with("archive.upload.")
                && !operation.ends_with(".read")
                && !operation.ends_with(".inspect")
                && !operation.ends_with(".list")
                && !matches!(
                    operation,
                    "card.search"
                        | "card.history"
                        | "space.export"
                        | "space.recovery.read_backup"
                        | "sync.pull"
                        | "sync.catalog"
                        | "space.recovery.inspect_missing"
                )
                && let Some(worker) = &self.backups
            {
                worker.notify();
            }
        }
        O::finish(result)
    }
}

use zedone_core::command::Command;
trait DispatchOutput {
    type Output;
    fn encode<T: serde::Serialize>(execution: Execution<T>) -> Result<Self::Output, CommandError>;
    fn encode_archive(
        execution: Execution<snapshots::SpaceArchive>,
    ) -> Result<Self::Output, CommandError> {
        Self::encode(execution)
    }
    fn finish(result: Result<Self::Output, CommandError>) -> Self::Output;
}

struct ToValue;
impl DispatchOutput for ToValue {
    type Output = CommandResponse<Value>;
    fn encode<T: serde::Serialize>(execution: Execution<T>) -> Result<Self::Output, CommandError> {
        Ok(Ok(value(execution)?).into())
    }
    fn finish(result: Result<Self::Output, CommandError>) -> Self::Output {
        result.unwrap_or_else(|error| Err(error).into())
    }
}

struct ToJson;
impl DispatchOutput for ToJson {
    type Output = String;
    fn encode<T: serde::Serialize>(execution: Execution<T>) -> Result<Self::Output, CommandError> {
        let response: CommandResponse<T> = Ok(execution).into();
        serde_json::to_string(&response).map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })
    }
    fn encode_archive(
        execution: Execution<snapshots::SpaceArchive>,
    ) -> Result<Self::Output, CommandError> {
        let mut s = execution.result.archive;
        if s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            let prefix = r#"{"status":"ok","result":{"archive":""#;
            let suffix = if execution.replayed {
                r#""},"replayed":true}"#
            } else {
                r#""},"replayed":false}"#
            };
            s.reserve(prefix.len() + suffix.len());
            s.insert_str(0, prefix);
            s.push_str(suffix);
            return Ok(s);
        }
        Self::encode(Execution {
            result: snapshots::SpaceArchive { archive: s },
            replayed: execution.replayed,
        })
    }
    fn finish(result: Result<Self::Output, CommandError>) -> Self::Output {
        result.unwrap_or_else(|error| {
            serde_json::to_string(&CommandResponse::<Value>::from(Err(error)))
                .expect("JSON error response is serializable")
        })
    }
}

fn value<T: serde::Serialize>(execution: Execution<T>) -> Result<Execution<Value>, CommandError> {
    Ok(Execution {
        result: serde_json::to_value(execution.result).map_err(|_| CommandError {
            code: ErrorCode::OutcomeUnknown,
        })?,
        replayed: execution.replayed,
    })
}

fn decode_key(key: &str) -> Result<[u8; 32], CommandError> {
    let denied = || CommandError {
        code: ErrorCode::AccessDenied,
    };
    if key.len() != 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(denied());
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&key[index * 2..index * 2 + 2], 16).map_err(|_| denied())?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod archive_encode_tests {
    use super::{DispatchOutput, ToJson};
    use zedone_core::{replay::Execution, snapshots::SpaceArchive, wire::CommandResponse};

    #[test]
    fn fast_archive_json_encoding_matches_serde_for_fresh_and_replayed() {
        for replayed in [false, true] {
            for hex in ["", "00ff", "deadbeef0123456789abcdef"] {
                let exec = Execution {
                    result: SpaceArchive {
                        archive: hex.into(),
                    },
                    replayed,
                };
                let expected = serde_json::to_string(&CommandResponse::from(Ok(Execution {
                    result: SpaceArchive {
                        archive: hex.into(),
                    },
                    replayed,
                })))
                .unwrap();
                let actual = ToJson::encode_archive(exec).unwrap();
                assert_eq!(actual, expected);
            }
        }
    }
}
