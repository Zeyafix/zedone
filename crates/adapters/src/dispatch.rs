use std::{
    future::Future,
    io::{self, Write},
    sync::Arc,
    time::Duration,
};
use zedone_core::{
    access::Credential,
    access_commands::{self, InspectAccess, IssueAccess, ListAccess, ReplaceAccess, RevokeAccess},
    backup_catalog::{
        self, CatalogDelete, CatalogFolder, CatalogRead, ChangeBackupLocation,
        CleanupBackupLocation, ForgetBackupFolder, InspectBackupFolders, InspectBackupLocation,
    },
    backups::{
        self as daily_backups, DeleteDailyBackup, InspectDailyBackups, ReadDailyBackup,
        RetryDailyBackup,
    },
    card_history::{
        self, AutosaveCard, BeginCardEditing, FinishCardEditing, ReadCardHistory, RestoreCardText,
    },
    cards::{
        self, CreateCard, EditCard, ListCards, ReadCard, ResolveCardDeletion, ResolveCardText,
        RestoreCard, SetCardCompleted, TrashCard,
    },
    cleanup::{self, ClearHistory, InspectHistory, InspectTrash, PurgeTrash, ResolvePurge},
    column_positions::{self, InspectColumnPositions, ResolveColumnPosition},
    columns::{
        self, CreateColumn, ListColumns, ReadColumn, RenameColumn, ResolveColumnDeletion,
        ResolveColumnName, RestoreColumn, TrashColumn,
    },
    command::Command,
    error::{CommandError, ErrorCode},
    installation_cleanup::CleanupCommand,
    installation_setup::SetupCommand,
    invitations::{self, CancelInvitation, CreateInvitation, InspectInvitation, ListInvitations},
    maintenance::MaintenanceCommand,
    ordering::{self, MoveCard, MoveColumn},
    pairing::{
        self as pending, CancelPairing, ConfirmPairing, InspectPairing, ListPairings,
        RejectPairing, UnlinkPairing,
    },
    placements::{self, InspectCardPlacements, ResolveCardPlacement},
    recovery::{
        self, InspectRecovery, ReadSafetyBackup, RecoveryPause, RestoreSnapshot,
        missing::{self as missing_recovery, InspectMissingRecovery, RestoreMissingSnapshot},
    },
    replay::{CommandId, Execution},
    search::{self, SearchCards},
    snapshots::{self, AbortArchiveUpload, ExportSpace, ImportSpace, WriteArchiveUpload},
    spaces::{
        self, CreateSpace, ListSpaces, ReadSpace, RenameSpace, ResolveSpaceDeletion,
        ResolveSpaceName, RestoreSpace, TrashSpace,
    },
    sync::{self, CatalogSync, InspectSync, PauseSync, PullSync, PushSync, SelectSync},
    tag_assignments::{self, InspectCardTags, ResolveCardTag},
    tag_deletion::{self, ResolveTagDeletion},
    tag_names::{self, ResolveTagNames},
    tags::{self, CreateTag, DeleteTag, ListTags, ReadTag, RenameTag, SetCardTag},
    updates::UpdateCommand,
    wire::{COMMAND_RESPONSE_TIMEOUT_MS, CommandRequest, CommandResponse, decode_request},
};

use crate::{
    DispatchOutput, Service, decode_key, maintenance::Maintenance, request_limit, updates,
};

fn invalid() -> CommandError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
}

struct LimitedCounter {
    written: usize,
    limit: usize,
}

impl Write for LimitedCounter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written = self.written.saturating_add(buf.len());
        if self.written > self.limit {
            return Err(io::Error::other("request limit exceeded"));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn validate_typed_request<C: Command>(request: &CommandRequest<C>) -> Result<(), CommandError> {
    if request.id == [0; 16] || C::NAME.is_empty() || request.operation != C::NAME {
        return Err(invalid());
    }
    let mut counter = LimitedCounter {
        written: 0,
        limit: request_limit(C::NAME),
    };
    serde_json::to_writer(&mut counter, request).map_err(|_| invalid())?;
    Ok(())
}

mod sealed {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CommandTarget {
        Service,
        Maintenance,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PostEffect {
        None,
        NotifyBackups,
        CleanupBackupLocation,
        CleanupDailyBackupsAndNotify,
    }

    pub trait Sealed: Command + Send + 'static {
        const TARGET: CommandTarget;
        const POST_EFFECT: PostEffect;

        fn execute_service(
            service: &Service,
            secret: [u8; 32],
            request: CommandRequest<Self>,
        ) -> impl Future<Output = Result<Execution<Self::Output>, CommandError>> + Send;

        fn execute_maintenance(
            maintenance: &Arc<Maintenance>,
            key: &str,
            request: CommandRequest<Self>,
        ) -> impl Future<Output = Result<Execution<Self::Output>, CommandError>> + Send;
    }
}

use sealed::{CommandTarget, PostEffect, Sealed as _};

pub trait LocalCommand: sealed::Sealed {}

impl<T: sealed::Sealed> LocalCommand for T {}

impl Service {
    fn map_storage_error(
        operation: &str,
        error: zedone_storage::StorageError,
        log_clock_diagnostics: bool,
    ) -> CommandError {
        #[cfg(debug_assertions)]
        if log_clock_diagnostics
            && std::env::var_os("ZEDONE_CLOCK_DIAGNOSTICS").as_deref()
                == Some(std::ffi::OsStr::new("1"))
        {
            let _ = writeln!(
                io::stderr().lock(),
                "Storage command failed: operation={operation} category={error:?}"
            );
        }
        let _ = (operation, log_clock_diagnostics);
        CommandError::from(error)
    }

    async fn finish_command(&self, recovery_space: Option<String>, post_effect: PostEffect) {
        if let Some(space) = recovery_space {
            let _ = self.storage.cleanup_restore_backup(space).await;
        }
        match post_effect {
            PostEffect::None => {}
            PostEffect::NotifyBackups => {
                if let Some(worker) = &self.backups {
                    worker.notify();
                }
            }
            PostEffect::CleanupBackupLocation => {
                let _ = self.storage.cleanup_backup_location().await;
            }
            PostEffect::CleanupDailyBackupsAndNotify => {
                let _ = self.storage.cleanup_daily_backups().await;
                if let Some(worker) = &self.backups {
                    worker.notify();
                }
            }
        }
    }

    async fn execute_updates(
        &self,
        secret: [u8; 32],
        request: CommandRequest<UpdateCommand>,
    ) -> Result<Execution<zedone_core::updates::UpdateView>, CommandError> {
        let is_cancel = matches!(request.parameters, UpdateCommand::CancelDownload { .. });
        let build = self
            .updates
            .as_ref()
            .map_or_else(updates::package_build, |u| u.build.clone());
        let result = self
            .storage
            .update_command(secret.to_vec(), request, build)
            .await
            .map_err(CommandError::from)?;
        if let Some(worker) = &self.updates {
            if is_cancel {
                worker.cancel_download();
            } else {
                worker.notify();
            }
        }
        self.finish_command(None, UpdateCommand::POST_EFFECT).await;
        Ok(result)
    }

    async fn execute_backup_location_change(
        &self,
        secret: [u8; 32],
        request: CommandRequest<ChangeBackupLocation>,
    ) -> Result<Execution<zedone_core::backup_catalog::BackupLocation>, CommandError> {
        let execution = self
            .storage
            .execute_backup_location_change(secret, request)
            .await
            .map_err(CommandError::from)?;
        self.finish_command(None, ChangeBackupLocation::POST_EFFECT)
            .await;
        Ok(execution)
    }

    async fn execute_backup_location_cleanup(
        &self,
        secret: [u8; 32],
        request: CommandRequest<CleanupBackupLocation>,
    ) -> Result<Execution<zedone_core::backup_catalog::BackupLocation>, CommandError> {
        let execution = self
            .storage
            .execute_backup_location_cleanup(secret, request)
            .await
            .map_err(CommandError::from)?;
        self.finish_command(None, CleanupBackupLocation::POST_EFFECT)
            .await;
        Ok(execution)
    }

    async fn execute_import(
        &self,
        secret: [u8; 32],
        request: CommandRequest<ImportSpace>,
    ) -> Result<Execution<zedone_core::snapshots::ImportedSpace>, CommandError> {
        let execution = self
            .storage
            .execute_import_command(secret, request)
            .await
            .map_err(CommandError::from)?;
        self.finish_command(None, ImportSpace::POST_EFFECT).await;
        Ok(execution)
    }

    pub async fn execute<C: LocalCommand>(
        &self,
        id: CommandId,
        parameters: C,
        key: &str,
    ) -> CommandResponse<C::Output> {
        self.execute_request(
            CommandRequest {
                id,
                operation: C::NAME.to_owned(),
                parameters,
            },
            key,
        )
        .await
    }

    pub async fn execute_request<C: LocalCommand>(
        &self,
        request: CommandRequest<C>,
        key: &str,
    ) -> CommandResponse<C::Output> {
        self.execute_validated(request, key).await.into()
    }

    pub(crate) async fn execute_validated<C: LocalCommand>(
        &self,
        request: CommandRequest<C>,
        key: &str,
    ) -> Result<Execution<C::Output>, CommandError> {
        let secret = decode_key(key)?;
        if C::TARGET != CommandTarget::Service {
            return Err(invalid());
        }
        validate_typed_request(&request)?;
        C::execute_service(self, secret, request).await
    }
}

macro_rules! impl_service_entry {
    ($cmd:ty, standard, $handler:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                let execution = service
                    .storage
                    .timed_transact(move |ctx, clock| {
                        Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                    })
                    .await
                    .map_err(|error| Service::map_storage_error(Self::NAME, error, true))?;
                service.finish_command(None, Self::POST_EFFECT).await;
                Ok(execution)
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
    ($cmd:ty, archive, $handler:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                let execution = service
                    .storage
                    .timed_transact(move |ctx, clock| {
                        Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                    })
                    .await
                    .map_err(|error| Service::map_storage_error(Self::NAME, error, false))?;
                service.finish_command(None, Self::POST_EFFECT).await;
                Ok(execution)
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
    ($cmd:ty, daily_backup, $handler:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                service
                    .storage
                    .initialize_daily_backups()
                    .await
                    .map_err(CommandError::from)?;
                let execution = service
                    .storage
                    .timed_transact(move |ctx, clock| {
                        Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                    })
                    .await
                    .map_err(|error| Service::map_storage_error(Self::NAME, error, true))?;
                service.finish_command(None, Self::POST_EFFECT).await;
                Ok(execution)
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
    ($cmd:ty, daily_backup_archive, $handler:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                service
                    .storage
                    .initialize_daily_backups()
                    .await
                    .map_err(CommandError::from)?;
                let execution = service
                    .storage
                    .timed_transact(move |ctx, clock| {
                        Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                    })
                    .await
                    .map_err(|error| Service::map_storage_error(Self::NAME, error, false))?;
                service.finish_command(None, Self::POST_EFFECT).await;
                Ok(execution)
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
    ($cmd:ty, recovery, $handler:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                let space = request.parameters.space.clone();
                let execution = service
                    .storage
                    .timed_transact(move |ctx, clock| {
                        Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                    })
                    .await
                    .map_err(|error| Service::map_storage_error(Self::NAME, error, true))?;
                service.finish_command(Some(space), Self::POST_EFFECT).await;
                Ok(execution)
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
    ($cmd:ty, recovery_archive, $handler:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                let space = request.parameters.space.clone();
                let execution = service
                    .storage
                    .timed_transact(move |ctx, clock| {
                        Ok($handler(ctx, &Credential(&secret), clock, &request)?)
                    })
                    .await
                    .map_err(|error| Service::map_storage_error(Self::NAME, error, false))?;
                service.finish_command(Some(space), Self::POST_EFFECT).await;
                Ok(execution)
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
    ($cmd:ty, custom, $method:path, $post:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Service;
            const POST_EFFECT: PostEffect = PostEffect::$post;

            async fn execute_service(
                service: &Service,
                secret: [u8; 32],
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                $method(service, secret, request).await
            }

            async fn execute_maintenance(
                _maintenance: &Arc<Maintenance>,
                _key: &str,
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }
        }
    };
}

macro_rules! impl_maintenance_entry {
    ($cmd:ty, $method:ident) => {
        impl sealed::Sealed for $cmd {
            const TARGET: CommandTarget = CommandTarget::Maintenance;
            const POST_EFFECT: PostEffect = PostEffect::None;

            async fn execute_service(
                _service: &Service,
                _secret: [u8; 32],
                _request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                Err(invalid())
            }

            async fn execute_maintenance(
                maintenance: &Arc<Maintenance>,
                key: &str,
                request: CommandRequest<Self>,
            ) -> Result<Execution<Self::Output>, CommandError> {
                maintenance.$method(request, key).await
            }
        }
    };
}

macro_rules! encode_service_output {
    (archive, $out:ty, $execution:expr) => {
        <$out>::encode_archive($execution)
    };
    (daily_backup_archive, $out:ty, $execution:expr) => {
        <$out>::encode_archive($execution)
    };
    (recovery_archive, $out:ty, $execution:expr) => {
        <$out>::encode_archive($execution)
    };
    ($other:ident, $out:ty, $execution:expr) => {
        <$out>::encode($execution)
    };
}

macro_rules! define_dispatch {
    (
        service {
            $( $svc_cmd:ty => $svc_kind:ident ($svc_handler:path, $svc_post:ident) ),* $(,)?
        }
        maintenance {
            $( $mnt_cmd:ty => $mnt_method:ident ),* $(,)?
        }
    ) => {
        $( impl_service_entry!($svc_cmd, $svc_kind, $svc_handler, $svc_post); )*
        $( impl_maintenance_entry!($mnt_cmd, $mnt_method); )*

        pub const SERVICE_OPERATIONS: &[&str] = &[
            $( <$svc_cmd as Command>::NAME ),*
        ];

        pub const MAINTENANCE_OPERATIONS: &[&str] = &[
            $( <$mnt_cmd as Command>::NAME ),*
        ];

        pub const REGISTERED_OPERATIONS: &[&str] = &[
            $( <$svc_cmd as Command>::NAME, )*
            $( <$mnt_cmd as Command>::NAME, )*
        ];

        pub fn is_maintenance_command(operation: &str) -> bool {
            matches!(operation, $( <$mnt_cmd as Command>::NAME )|*)
        }

        #[cfg(test)]
        pub(crate) fn post_effect_for(operation: &str) -> Option<PostEffect> {
            match operation {
                $( <$svc_cmd as Command>::NAME => Some(<$svc_cmd as sealed::Sealed>::POST_EFFECT), )*
                $( <$mnt_cmd as Command>::NAME => Some(<$mnt_cmd as sealed::Sealed>::POST_EFFECT), )*
                _ => None,
            }
        }

        impl Service {
            pub(crate) async fn dispatch_as<O: DispatchOutput, B: AsRef<[u8]>>(
                &self,
                operation: &str,
                body: B,
                key: &str,
            ) -> O::Output {
                let result = async {
                    let secret = decode_key(key)?;
                    if body.as_ref().len() > request_limit(operation) {
                        return Err(invalid());
                    }
                    match operation {
                        $(
                            <$svc_cmd as Command>::NAME => {
                                let request = decode_request::<$svc_cmd>(body.as_ref())?;
                                drop(body);
                                let execution = <$svc_cmd as sealed::Sealed>::execute_service(
                                    self,
                                    secret,
                                    request,
                                )
                                .await?;
                                encode_service_output!($svc_kind, O, execution)
                            }
                        )*
                        _ => Err(invalid()),
                    }
                }
                .await;
                O::finish(result)
            }
        }

        impl Maintenance {
            pub(crate) async fn dispatch_as<O: DispatchOutput>(
                self: &Arc<Self>,
                operation: &str,
                body: &[u8],
                key: &str,
            ) -> O::Output {
                let result = async {
                    if body.len() > request_limit(operation) {
                        return Err(invalid());
                    }
                    match operation {
                        $(
                            <$mnt_cmd as Command>::NAME => {
                                let request = decode_request::<$mnt_cmd>(body)?;
                                let execution =
                                    <$mnt_cmd as sealed::Sealed>::execute_maintenance(
                                        self,
                                        key,
                                        request,
                                    )
                                    .await?;
                                O::encode(execution)
                            }
                        )*
                        _ => Err(invalid()),
                    }
                }
                .await;
                O::finish(result)
            }

            pub async fn execute<C: LocalCommand>(
                self: &Arc<Self>,
                id: CommandId,
                parameters: C,
                key: &str,
            ) -> CommandResponse<C::Output> {
                self.execute_request(
                    CommandRequest {
                        id,
                        operation: C::NAME.to_owned(),
                        parameters,
                    },
                    key,
                )
                .await
            }

            pub async fn execute_request<C: LocalCommand>(
                self: &Arc<Self>,
                request: CommandRequest<C>,
                key: &str,
            ) -> CommandResponse<C::Output> {
                self.execute_validated(request, key).await.into()
            }

            pub(crate) async fn execute_validated<C: LocalCommand>(
                self: &Arc<Self>,
                request: CommandRequest<C>,
                key: &str,
            ) -> Result<Execution<C::Output>, CommandError> {
                if C::TARGET != CommandTarget::Maintenance {
                    return Err(invalid());
                }
                validate_typed_request(&request)?;
                C::execute_maintenance(self, key, request).await
            }
        }
    };
}

define_dispatch! {
    service {
        UpdateCommand => custom(Service::execute_updates, None),
        ForgetBackupFolder => standard(backup_catalog::forget, None),
        InspectBackupFolders => standard(backup_catalog::folders, None),
        InspectBackupLocation => standard(backup_catalog::location, None),
        CatalogFolder => standard(backup_catalog::catalog, None),
        CatalogRead => archive(backup_catalog::read, None),
        CatalogDelete => standard(backup_catalog::delete, CleanupBackupLocation),
        ChangeBackupLocation => custom(Service::execute_backup_location_change, CleanupBackupLocation),
        CleanupBackupLocation => custom(Service::execute_backup_location_cleanup, None),
        InspectDailyBackups => daily_backup(daily_backups::inspect, None),
        RetryDailyBackup => daily_backup(daily_backups::retry, CleanupDailyBackupsAndNotify),
        DeleteDailyBackup => daily_backup(daily_backups::delete, CleanupDailyBackupsAndNotify),
        ReadDailyBackup => daily_backup_archive(daily_backups::read, None),
        RecoveryPause => recovery(recovery::pause, NotifyBackups),
        InspectRecovery => recovery(recovery::inspect, None),
        RestoreSnapshot => recovery(recovery::restore, NotifyBackups),
        ReadSafetyBackup => recovery_archive(recovery::read_backup, None),
        InspectMissingRecovery => standard(missing_recovery::inspect, None),
        RestoreMissingSnapshot => recovery(missing_recovery::restore, NotifyBackups),
        InspectSync => standard(sync::inspect, None),
        SelectSync => standard(sync::select, NotifyBackups),
        PauseSync => standard(sync::pause, NotifyBackups),
        CatalogSync => standard(sync::catalog, None),
        PullSync => standard(sync::pull, None),
        PushSync => standard(sync::push, NotifyBackups),
        InspectAccess => standard(access_commands::inspect, None),
        RevokeAccess => standard(access_commands::revoke, NotifyBackups),
        IssueAccess => standard(access_commands::issue, NotifyBackups),
        ReplaceAccess => standard(access_commands::replace, NotifyBackups),
        ListAccess => standard(access_commands::list, None),
        CreateInvitation => standard(invitations::create, NotifyBackups),
        InspectInvitation => standard(invitations::inspect, None),
        CancelInvitation => standard(invitations::cancel, NotifyBackups),
        ListInvitations => standard(invitations::list, None),
        InspectPairing => standard(pending::inspect, None),
        CancelPairing => standard(pending::cancel, NotifyBackups),
        ListPairings => standard(pending::list, None),
        ConfirmPairing => standard(pending::confirm, NotifyBackups),
        RejectPairing => standard(pending::reject, NotifyBackups),
        UnlinkPairing => standard(pending::unlink, NotifyBackups),
        ExportSpace => archive(snapshots::export, None),
        ImportSpace => custom(Service::execute_import, NotifyBackups),
        WriteArchiveUpload => standard(snapshots::write_upload, None),
        AbortArchiveUpload => standard(snapshots::abort_upload, None),
        CreateSpace => standard(spaces::create, NotifyBackups),
        ReadSpace => standard(spaces::read, None),
        ListSpaces => standard(spaces::list, None),
        RenameSpace => standard(spaces::rename, NotifyBackups),
        ResolveSpaceName => standard(spaces::resolve_name, NotifyBackups),
        ResolveSpaceDeletion => standard(spaces::resolve_deletion, NotifyBackups),
        TrashSpace => standard(spaces::trash, NotifyBackups),
        RestoreSpace => standard(spaces::restore, NotifyBackups),
        CreateColumn => standard(columns::create, NotifyBackups),
        ReadColumn => standard(columns::read, None),
        ListColumns => standard(columns::list, None),
        RenameColumn => standard(columns::rename, NotifyBackups),
        ResolveColumnName => standard(columns::resolve_name, NotifyBackups),
        ResolveColumnDeletion => standard(columns::resolve_deletion, NotifyBackups),
        TrashColumn => standard(columns::trash, NotifyBackups),
        RestoreColumn => standard(columns::restore, NotifyBackups),
        MoveCard => standard(ordering::move_card, NotifyBackups),
        MoveColumn => standard(ordering::move_column, NotifyBackups),
        InspectColumnPositions => standard(column_positions::inspect, None),
        ResolveColumnPosition => standard(column_positions::resolve, NotifyBackups),
        InspectCardPlacements => standard(placements::inspect, None),
        ResolveCardPlacement => standard(placements::resolve, NotifyBackups),
        CreateCard => standard(cards::create, NotifyBackups),
        ReadCard => standard(cards::read, None),
        ReadCardHistory => standard(card_history::history, None),
        ListCards => standard(cards::list, None),
        SearchCards => standard(search::search, None),
        BeginCardEditing => standard(card_history::begin_editing, NotifyBackups),
        AutosaveCard => standard(card_history::autosave, NotifyBackups),
        FinishCardEditing => standard(card_history::finish_editing, NotifyBackups),
        RestoreCardText => standard(card_history::restore_text, NotifyBackups),
        EditCard => standard(cards::edit, NotifyBackups),
        ResolveCardText => standard(cards::resolve_text, NotifyBackups),
        ResolveCardDeletion => standard(cards::resolve_deletion, NotifyBackups),
        SetCardCompleted => standard(cards::set_completed, NotifyBackups),
        TrashCard => standard(cards::trash, NotifyBackups),
        RestoreCard => standard(cards::restore, NotifyBackups),
        InspectTrash => standard(cleanup::inspect_trash, None),
        PurgeTrash => standard(cleanup::purge_trash, NotifyBackups),
        ResolvePurge => standard(cleanup::resolve_purge, NotifyBackups),
        InspectHistory => standard(cleanup::inspect_history, None),
        ClearHistory => standard(cleanup::clear_history, NotifyBackups),
        CreateTag => standard(tags::create, NotifyBackups),
        ReadTag => standard(tags::read, None),
        ListTags => standard(tags::list, None),
        RenameTag => standard(tags::rename, NotifyBackups),
        DeleteTag => standard(tags::delete, NotifyBackups),
        SetCardTag => standard(tags::set_card_tag, NotifyBackups),
        InspectCardTags => standard(tag_assignments::inspect, None),
        ResolveCardTag => standard(tag_assignments::resolve, NotifyBackups),
        ResolveTagNames => standard(tag_names::resolve, NotifyBackups),
        ResolveTagDeletion => standard(tag_deletion::resolve, NotifyBackups),
    }
    maintenance {
        SetupCommand => execute_setup,
        CleanupCommand => execute_cleanup,
        MaintenanceCommand => execute_maintenance,
    }
}

#[derive(Clone)]
pub struct CommandClient {
    service: Option<Service>,
    maintenance: Option<Arc<Maintenance>>,
    timeout: Duration,
}

impl CommandClient {
    pub fn service(service: Service) -> Self {
        Self::new(Some(service), None)
    }

    pub fn maintenance(maintenance: Arc<Maintenance>) -> Self {
        Self::new(None, Some(maintenance))
    }

    pub fn new(service: Option<Service>, maintenance: Option<Arc<Maintenance>>) -> Self {
        Self {
            service,
            maintenance,
            timeout: Duration::from_millis(COMMAND_RESPONSE_TIMEOUT_MS),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub async fn select_backup_folder(
        &self,
        key: &str,
        root: Option<String>,
    ) -> Result<zedone_core::backup_catalog::BackupFolder, CommandError> {
        self.active_service()
            .ok_or(CommandError {
                code: ErrorCode::Unavailable,
            })?
            .select_backup_folder(key, root, true)
            .await
    }

    fn active_service(&self) -> Option<Service> {
        match &self.maintenance {
            Some(maintenance) => maintenance.service(),
            None => self.service.clone(),
        }
    }

    pub async fn execute<C: LocalCommand>(
        &self,
        id: CommandId,
        parameters: C,
        key: &str,
    ) -> CommandResponse<C::Output> {
        self.execute_request(
            CommandRequest {
                id,
                operation: C::NAME.to_owned(),
                parameters,
            },
            key,
        )
        .await
    }

    pub async fn execute_request<C: LocalCommand>(
        &self,
        request: CommandRequest<C>,
        key: &str,
    ) -> CommandResponse<C::Output> {
        let execution = tokio::time::timeout(self.timeout, async {
            match C::TARGET {
                CommandTarget::Maintenance => {
                    if let Some(maintenance) = &self.maintenance {
                        maintenance.execute_validated(request, key).await
                    } else if self.service.is_some() {
                        Err(invalid())
                    } else {
                        Err(CommandError {
                            code: ErrorCode::Unavailable,
                        })
                    }
                }
                CommandTarget::Service => {
                    let service = self.active_service().ok_or(CommandError {
                        code: ErrorCode::Unavailable,
                    })?;
                    service.execute_validated(request, key).await
                }
            }
        })
        .await;
        match execution {
            Ok(result) => result.into(),
            Err(_) => Err(CommandError {
                code: ErrorCode::OutcomeUnknown,
            })
            .into(),
        }
    }

    pub async fn dispatch_wire(
        &self,
        operation: &str,
        body: &[u8],
        key: &str,
    ) -> CommandResponse<serde_json::Value> {
        let outcome = tokio::time::timeout(self.timeout, async {
            if is_maintenance_command(operation) {
                if let Some(maintenance) = &self.maintenance {
                    maintenance.dispatch(operation, body, key).await
                } else if self.service.is_some() {
                    Err(invalid()).into()
                } else {
                    Err(CommandError {
                        code: ErrorCode::Unavailable,
                    })
                    .into()
                }
            } else if let Some(service) = self.active_service() {
                service.dispatch(operation, body, key).await
            } else {
                Err(CommandError {
                    code: ErrorCode::Unavailable,
                })
                .into()
            }
        })
        .await;
        match outcome {
            Ok(response) => response,
            Err(_) => Err(CommandError {
                code: ErrorCode::OutcomeUnknown,
            })
            .into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PostEffect, SERVICE_OPERATIONS, post_effect_for};

    #[test]
    fn every_service_operation_has_expected_backup_post_effect() {
        for &operation in SERVICE_OPERATIONS {
            let effect = post_effect_for(operation).expect(operation);
            let is_read_or_non_backup_state = matches!(
                operation,
                "updates.execute"
                    | "backups.folder.forget"
                    | "backups.location.cleanup"
                    | "archive.upload.write"
                    | "archive.upload.abort"
            ) || operation.ends_with(".read")
                || operation.ends_with(".list")
                || operation.ends_with(".inspect")
                || operation.ends_with(".inspect_positions")
                || operation.ends_with(".inspect_placements")
                || operation.ends_with(".inspect_tags")
                || operation.ends_with(".inspect_missing")
                || operation.ends_with(".read_backup")
                || operation.ends_with(".history")
                || operation.ends_with(".search")
                || operation.ends_with(".export")
                || operation.ends_with(".catalog")
                || operation.ends_with(".folders")
                || operation.ends_with(".pull");
            if is_read_or_non_backup_state {
                assert_eq!(effect, PostEffect::None, "{operation}");
            } else {
                assert_ne!(effect, PostEffect::None, "{operation}");
            }
        }
    }
}
