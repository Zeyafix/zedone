use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    access::{Clock, Credential, RequiredAccess, SpacePermission, with_authorized},
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, ReplayTransaction},
    wire::{CommandRequest, CommandResponse},
};

pub const MAX_ARCHIVE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_ARCHIVE_CHANGES: usize = 65_536;
pub const MAX_ARCHIVE_UPLOAD_CHUNK_BYTES: usize = 1024 * 1024;

pub(crate) fn archive_schema() -> utoipa::openapi::schema::Object {
    use utoipa::openapi::schema::{ObjectBuilder, Type};
    ObjectBuilder::new()
        .schema_type(Type::String)
        .pattern(Some(format!(
            r"^([0-9a-f]{{2}}){{1,{MAX_ARCHIVE_BYTES}}}(?![\s\S])"
        )))
        .build()
}

pub(crate) fn upload_chunk_schema() -> utoipa::openapi::schema::Object {
    use utoipa::openapi::schema::{ObjectBuilder, Type};
    ObjectBuilder::new()
        .schema_type(Type::String)
        .max_length(Some(MAX_ARCHIVE_UPLOAD_CHUNK_BYTES * 2))
        .build()
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportSpace {
    pub space: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceArchive {
    #[schema(schema_with = archive_schema)]
    pub archive: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StagedArchive {
    pub upload: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportSpace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(schema_with = archive_schema)]
    pub archive: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<StagedArchive>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedSpace {
    pub space: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteArchiveUpload {
    pub upload: String,
    pub offset: u64,
    #[schema(schema_with = upload_chunk_schema)]
    pub chunk: String,
    #[serde(rename = "final")]
    pub finish: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchiveUploadStatus {
    pub upload: String,
    pub bytes: u64,
    pub finalized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AbortArchiveUpload {
    pub upload: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AbortedArchiveUpload {
    pub upload: String,
    pub deleted: bool,
}

impl Command for ExportSpace {
    const NAME: &'static str = "space.export";
    type Output = SpaceArchive;
}

impl Command for ImportSpace {
    const NAME: &'static str = "space.import";
    type Output = ImportedSpace;
}

impl Command for WriteArchiveUpload {
    const NAME: &'static str = "archive.upload.write";
    type Output = ArchiveUploadStatus;
}

impl Command for AbortArchiveUpload {
    const NAME: &'static str = "archive.upload.abort";
    type Output = AbortedArchiveUpload;
}

pub trait SnapshotStore: ReplayTransaction {
    fn export_space(&mut self, space: &str, created_at_unix_ms: u64)
    -> CommandResult<SpaceArchive>;
    fn import_space(&mut self, archive: &str, subject: &str) -> CommandResult<ImportedSpace>;
    fn import_staged_space(
        &mut self,
        upload: &StagedArchive,
        subject: &str,
    ) -> CommandResult<ImportedSpace>;
    fn write_archive_upload(
        &mut self,
        request: &WriteArchiveUpload,
        subject: &str,
    ) -> CommandResult<ArchiveUploadStatus>;
    fn abort_archive_upload(
        &mut self,
        upload: &str,
        subject: &str,
    ) -> CommandResult<AbortedArchiveUpload>;
}

fn invalid() -> CommandError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
}

const LOWER_HEX: [u8; 256] = {
    let mut table = [1u8; 256];
    let digits = b"0123456789abcdef";
    let mut i = 0;
    while i < digits.len() {
        table[digits[i] as usize] = 0;
        i += 1;
    }
    table
};

fn is_lower_hex(value: &str) -> bool {
    let (chunks, tail) = value.as_bytes().as_chunks::<8>();
    let mut bad = 0u8;
    for chunk in chunks {
        bad |= LOWER_HEX[chunk[0] as usize]
            | LOWER_HEX[chunk[1] as usize]
            | LOWER_HEX[chunk[2] as usize]
            | LOWER_HEX[chunk[3] as usize]
            | LOWER_HEX[chunk[4] as usize]
            | LOWER_HEX[chunk[5] as usize]
            | LOWER_HEX[chunk[6] as usize]
            | LOWER_HEX[chunk[7] as usize];
    }
    for &b in tail {
        bad |= LOWER_HEX[b as usize];
    }
    bad == 0
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && is_lower_hex(value)
}

#[utoipa::path(post, path = "/v1/commands/space.export", operation_id = "space_export", request_body = CommandRequest<ExportSpace>, responses((status = 200, body = CommandResponse<SpaceArchive>)), security(("access_key" = [])))]
pub fn export(
    tx: &mut impl SnapshotStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ExportSpace>,
) -> CommandResult<Execution<SpaceArchive>> {
    if request.operation != ExportSpace::NAME || !crate::spaces::valid_id(&request.parameters.space)
    {
        return Err(invalid());
    }
    replay::execute_read::<ExportSpace, _>(
        tx,
        credential,
        clock,
        &[RequiredAccess::Space {
            id: &request.parameters.space,
            permission: SpacePermission::Read,
        }],
        request.id,
        |tx| {
            let now = clock
                .now()?
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| CommandError {
                    code: ErrorCode::Unavailable,
                })?;
            let now = u64::try_from(now.as_millis()).map_err(|_| CommandError {
                code: ErrorCode::Unavailable,
            })?;
            tx.export_space(&request.parameters.space, now)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/space.import", operation_id = "space_import", request_body = CommandRequest<ImportSpace>, responses((status = 200, body = CommandResponse<ImportedSpace>)), security(("access_key" = [])))]
pub fn import(
    tx: &mut impl SnapshotStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ImportSpace>,
) -> CommandResult<Execution<ImportedSpace>> {
    if request.operation != ImportSpace::NAME {
        return Err(invalid());
    }
    match (&request.parameters.archive, &request.parameters.upload) {
        (Some(archive), None) => {
            if archive.is_empty()
                || archive.len() > MAX_ARCHIVE_BYTES * 2
                || !archive.len().is_multiple_of(2)
                || !is_lower_hex(archive)
            {
                return Err(invalid());
            }
        }
        (None, Some(staged)) => {
            if !crate::spaces::valid_id(&staged.upload)
                || staged.bytes == 0
                || staged.bytes > MAX_ARCHIVE_BYTES as u64
                || !valid_sha256(&staged.sha256)
            {
                return Err(invalid());
            }
        }
        _ => return Err(invalid()),
    }
    let execution = if let Some(archive) = &request.parameters.archive {
        let fingerprint = (
            "archive",
            replay::hex_digest(tx.digest_bytes(archive.as_bytes())),
        );
        replay::execute_as_with_fingerprint(
            tx,
            credential,
            clock,
            &[RequiredAccess::ActiveGrant],
            request.id,
            (&request.parameters, &fingerprint),
            |tx, subject| tx.import_space(archive, subject),
        )?
    } else if let Some(staged) = &request.parameters.upload {
        replay::execute_as(
            tx,
            credential,
            clock,
            &[RequiredAccess::ActiveGrant],
            request.id,
            &request.parameters,
            |tx, subject| tx.import_staged_space(staged, subject),
        )?
    } else {
        return Err(invalid());
    };
    with_authorized(
        tx,
        credential,
        &[RequiredAccess::Space {
            id: &execution.result.space,
            permission: SpacePermission::Read,
        }],
        clock,
        |_, _| Ok(()),
    )?;
    Ok(execution)
}

#[utoipa::path(post, path = "/v1/commands/archive.upload.write", operation_id = "archive_upload_write", request_body = CommandRequest<WriteArchiveUpload>, responses((status = 200, body = CommandResponse<ArchiveUploadStatus>)), security(("access_key" = [])))]
pub fn write_upload(
    tx: &mut impl SnapshotStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<WriteArchiveUpload>,
) -> CommandResult<Execution<ArchiveUploadStatus>> {
    let p = &request.parameters;
    let chunk_bytes = (p.chunk.len() / 2) as u64;
    if request.operation != WriteArchiveUpload::NAME
        || !crate::spaces::valid_id(&p.upload)
        || p.chunk.len() > MAX_ARCHIVE_UPLOAD_CHUNK_BYTES * 2
        || !p.chunk.len().is_multiple_of(2)
        || !is_lower_hex(&p.chunk)
        || (chunk_bytes == 0 && (!p.finish || p.offset == 0))
        || p.offset
            .checked_add(chunk_bytes)
            .is_none_or(|end| end > MAX_ARCHIVE_BYTES as u64)
    {
        return Err(invalid());
    }
    replay::execute_read_as::<WriteArchiveUpload, _>(
        tx,
        credential,
        clock,
        &[RequiredAccess::ActiveGrant],
        request.id,
        |tx, subject| tx.write_archive_upload(p, subject),
    )
}

#[utoipa::path(post, path = "/v1/commands/archive.upload.abort", operation_id = "archive_upload_abort", request_body = CommandRequest<AbortArchiveUpload>, responses((status = 200, body = CommandResponse<AbortedArchiveUpload>)), security(("access_key" = [])))]
pub fn abort_upload(
    tx: &mut impl SnapshotStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<AbortArchiveUpload>,
) -> CommandResult<Execution<AbortedArchiveUpload>> {
    if request.operation != AbortArchiveUpload::NAME
        || !crate::spaces::valid_id(&request.parameters.upload)
    {
        return Err(invalid());
    }
    replay::execute_read_as::<AbortArchiveUpload, _>(
        tx,
        credential,
        clock,
        &[RequiredAccess::ActiveGrant],
        request.id,
        |tx, subject| tx.abort_archive_upload(&request.parameters.upload, subject),
    )
}
