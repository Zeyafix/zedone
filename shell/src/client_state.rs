use serde::{Deserialize, Serialize};
use zedone_adapters::LocalClientState;
use zedone_core::error::ErrorCode;
use zedone_storage::client_state::{
    ClientScope, ClientStateBundle, ClientStateError, ClientStateResult, ClientStateStore,
    HandoffSourceKind, HandoffStatus, ImportReceipt, ImportVerification,
};

use crate::Shell;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeError {
    AccessDenied,
    InvalidRequest,
    InvalidScope,
    ScopeMismatch,
    IdentityChanged,
    CorruptData,
    InvalidDraft,
    InvalidIntention,
    IntentionMismatch,
    DraftConflict,
    DraftLocked,
    NotFound,
    PendingIntentionsExist,
    ImportNotVerified,
    InsufficientSpace,
    Interrupted,
    Unavailable,
}

impl From<ClientStateError> for BridgeError {
    fn from(value: ClientStateError) -> Self {
        match value {
            ClientStateError::InvalidScope => Self::InvalidScope,
            ClientStateError::ScopeMismatch => Self::ScopeMismatch,
            ClientStateError::IdentityChanged => Self::IdentityChanged,
            ClientStateError::CorruptData => Self::CorruptData,
            ClientStateError::InvalidDraft => Self::InvalidDraft,
            ClientStateError::InvalidIntention => Self::InvalidIntention,
            ClientStateError::IntentionMismatch => Self::IntentionMismatch,
            ClientStateError::DraftConflict => Self::DraftConflict,
            ClientStateError::DraftLocked => Self::DraftLocked,
            ClientStateError::NotFound => Self::NotFound,
            ClientStateError::PendingIntentionsExist => Self::PendingIntentionsExist,
            ClientStateError::ImportNotVerified => Self::ImportNotVerified,
            ClientStateError::InsufficientSpace => Self::InsufficientSpace,
            ClientStateError::Interrupted => Self::Interrupted,
            ClientStateError::Unavailable => Self::Unavailable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BridgeReply<T> {
    Ok { result: T },
    Error { code: BridgeError },
}

impl<T> From<Result<T, BridgeError>> for BridgeReply<T> {
    fn from(value: Result<T, BridgeError>) -> Self {
        match value {
            Ok(result) => Self::Ok { result },
            Err(code) => Self::Error { code },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusReply {
    pub scope: ClientScope,
    pub handoff: HandoffStatus,
    pub drafts: usize,
    pub intentions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyRequest {
    pub bundle_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnavailableRequest {
    pub source_kind: HandoffSourceKind,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkipRequest {
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportRequest {
    pub source_kind: HandoffSourceKind,
    #[serde(default)]
    pub origin: Option<String>,
}

impl Shell {
    pub fn database_path(&self) -> std::path::PathBuf {
        if let Some(maintenance) = &self.maintenance {
            return maintenance.database_path().to_path_buf();
        }
        self.credential_path
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("zedone.sqlite")
    }

    pub fn client_state_store(&self) -> ClientStateResult<ClientStateStore> {
        ClientStateStore::open_for_database(&self.database_path())
    }

    pub fn client_scope(&self, subject: &str) -> ClientStateResult<ClientScope> {
        let installation = self
            .maintenance
            .as_ref()
            .ok_or(ClientStateError::Unavailable)?
            .installation_identity()
            .map_err(|_| ClientStateError::Unavailable)?;
        let channel = zedone_adapters::updates::package_build().channel;
        Ok(ClientScope {
            installation,
            channel,
            subject: subject.to_owned(),
        })
    }

    pub fn local_client_state(&self) -> ClientStateResult<LocalClientState> {
        Ok(LocalClientState::new(
            self.client_state_store()?,
            self.command_client(),
        ))
    }

    async fn authorized_client_context(
        &self,
        key: &str,
    ) -> Result<(ClientStateStore, ClientScope), BridgeError> {
        let service = self.current_service().ok_or(BridgeError::Unavailable)?;
        let subject = service.authorize_subject(key).await.map_err(|error| {
            if error.code == ErrorCode::AccessDenied {
                BridgeError::AccessDenied
            } else {
                BridgeError::Unavailable
            }
        })?;
        let scope = self.client_scope(&subject).map_err(BridgeError::from)?;
        let store = self.client_state_store().map_err(BridgeError::from)?;
        Ok((store, scope))
    }

    pub async fn client_state_status(&self, key: &str) -> Result<StatusReply, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            let handoff = store.handoff_status(&scope).map_err(BridgeError::from)?;
            let drafts = store.list_drafts(&scope).map_err(BridgeError::from)?.len();
            let intentions = store
                .list_intentions(&scope, None)
                .map_err(BridgeError::from)?
                .len();
            Ok(StatusReply {
                scope,
                handoff,
                drafts,
                intentions,
            })
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }

    pub async fn client_state_import(
        &self,
        key: &str,
        bundle_bytes: Vec<u8>,
    ) -> Result<ImportReceipt, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            let bundle =
                ClientStateBundle::from_json_bytes(&bundle_bytes).map_err(BridgeError::from)?;
            store
                .import_bundle(&scope, &bundle)
                .map_err(BridgeError::from)
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }

    pub async fn client_state_verify(
        &self,
        key: &str,
        request: VerifyRequest,
    ) -> Result<ImportVerification, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            store
                .verify_import(&scope, &request.bundle_sha256)
                .map_err(BridgeError::from)
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }

    pub async fn client_state_mark_cleaned(
        &self,
        key: &str,
        request: VerifyRequest,
    ) -> Result<ImportVerification, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            store
                .mark_source_cleaned(&scope, &request.bundle_sha256)
                .map_err(BridgeError::from)?;
            store
                .verify_import(&scope, &request.bundle_sha256)
                .map_err(BridgeError::from)
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }

    pub async fn client_state_record_unavailable(
        &self,
        key: &str,
        request: UnavailableRequest,
    ) -> Result<HandoffStatus, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            store
                .record_source_unavailable(&scope, request.source_kind, &request.reason)
                .map_err(BridgeError::from)
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }

    pub async fn client_state_record_skip(
        &self,
        key: &str,
        request: SkipRequest,
    ) -> Result<HandoffStatus, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            store
                .record_explicit_skip(&scope, &request.reason)
                .map_err(BridgeError::from)
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }

    pub async fn client_state_export(
        &self,
        key: &str,
        request: ExportRequest,
    ) -> Result<ClientStateBundle, BridgeError> {
        let (store, scope) = self.authorized_client_context(key).await?;
        tokio::task::spawn_blocking(move || {
            store
                .export_bundle(&scope, request.source_kind, request.origin)
                .map_err(BridgeError::from)
        })
        .await
        .map_err(|_| BridgeError::Unavailable)?
    }
}
