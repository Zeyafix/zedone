use serde::{Deserialize, Serialize};
use serde_json::Value;
use zedone_core::{
    cards::{CardSnapshot, EditCard, ReadCard},
    command::Command,
    error::CommandError,
    replay::CommandId,
    snapshots::{AbortArchiveUpload, ImportSpace},
    wire::{CommandRequest, CommandResponse},
};
use zedone_storage::client_state::{
    ClientScope, ClientStateError, ClientStateResult, ClientStateStore, EditorDraft,
    PendingIntention,
};

use crate::{CommandClient, LocalCommand};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PendingDelivery {
    Completed { result: Value, replayed: bool },
    Pending { error: CommandError },
    IdentityChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumedDraft {
    pub draft: EditorDraft,
    pub live_card: CardSnapshot,
    pub version_matches: bool,
    pub pending_for_card: Option<PendingIntention>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftCommitOutcome {
    Saved {
        draft: Box<EditorDraft>,
        card: Box<CardSnapshot>,
        replayed: bool,
    },
    Pending {
        intention_id: String,
        error: CommandError,
    },
    IdentityChanged,
}

#[derive(Clone)]
pub struct LocalClientState {
    store: ClientStateStore,
    client: CommandClient,
}

fn hex_command_id(id: CommandId) -> String {
    let mut out = String::with_capacity(32);
    for byte in id {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn random_command_id() -> ClientStateResult<CommandId> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|_| ClientStateError::Unavailable)?;
    if id == [0u8; 16] {
        return Err(ClientStateError::Unavailable);
    }
    Ok(id)
}

impl LocalClientState {
    pub fn new(store: ClientStateStore, client: CommandClient) -> Self {
        Self { store, client }
    }

    pub fn store(&self) -> &ClientStateStore {
        &self.store
    }

    pub fn client(&self) -> &CommandClient {
        &self.client
    }

    pub fn prepare_command<C: LocalCommand>(
        &self,
        scope: &ClientScope,
        namespace: &str,
        id: CommandId,
        parameters: &C,
    ) -> ClientStateResult<PendingIntention> {
        if id == [0u8; 16] {
            return Err(ClientStateError::InvalidIntention);
        }
        let body = serde_json::to_string(&CommandRequest {
            id,
            operation: C::NAME.to_owned(),
            parameters,
        })
        .map_err(|_| ClientStateError::InvalidIntention)?;
        let intention = PendingIntention {
            namespace: namespace.to_owned(),
            id: hex_command_id(id),
            subject: scope.subject.clone(),
            operation: C::NAME.to_owned(),
            body,
        };
        self.store.save_intention(scope, &intention)?;
        Ok(intention)
    }

    pub async fn deliver_pending(
        &self,
        scope: &ClientScope,
        namespace: &str,
        id: &str,
        credential_subject: &str,
        credential_key: &str,
    ) -> ClientStateResult<PendingDelivery> {
        let Some(intention) = self.store.load_intention(scope, namespace, id)? else {
            return Err(ClientStateError::NotFound);
        };
        if credential_subject != scope.subject || intention.subject != scope.subject {
            return Ok(PendingDelivery::IdentityChanged);
        }
        match self
            .client
            .dispatch_wire(
                &intention.operation,
                intention.body.as_bytes(),
                credential_key,
            )
            .await
        {
            CommandResponse::Ok(success) => {
                self.store.remove_intention(scope, namespace, id)?;
                Ok(PendingDelivery::Completed {
                    result: success.result,
                    replayed: success.replayed,
                })
            }
            CommandResponse::Error(failure) => Ok(PendingDelivery::Pending {
                error: failure.error,
            }),
        }
    }

    pub async fn discard_pending(
        &self,
        scope: &ClientScope,
        namespace: &str,
        id: &str,
        credential_key: Option<&str>,
    ) -> ClientStateResult<bool> {
        let existing = self.store.load_intention(scope, namespace, id)?;
        let removed = self.store.remove_intention(scope, namespace, id)?;
        if let Some(intention) = existing
            && intention.operation == ImportSpace::NAME
            && let Some(key) = credential_key
            && let Ok(parsed) = serde_json::from_str::<Value>(&intention.body)
            && let Some(upload) = parsed
                .pointer("/parameters/upload/upload")
                .and_then(Value::as_str)
            && let Ok(abort_id) = random_command_id()
        {
            let _ = self
                .client
                .execute(
                    abort_id,
                    AbortArchiveUpload {
                        upload: upload.to_owned(),
                    },
                    key,
                )
                .await;
        }
        Ok(removed)
    }

    pub async fn resume_draft(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
        credential_key: &str,
    ) -> Result<ResumedDraft, (ClientStateError, Option<CommandError>)> {
        let draft = self
            .store
            .resume_draft(scope, draft_id, holder)
            .map_err(|err| (err, None))?;
        let read_id = match random_command_id() {
            Ok(id) => id,
            Err(err) => {
                let _ = self.store.release_draft_lock(scope, draft_id, holder);
                return Err((err, None));
            }
        };
        let live_card = match self
            .client
            .execute(
                read_id,
                ReadCard {
                    space: draft.space.clone(),
                    card: draft.card.clone(),
                },
                credential_key,
            )
            .await
        {
            CommandResponse::Ok(success) => success.result,
            CommandResponse::Error(failure) => {
                let _ = self.store.release_draft_lock(scope, draft_id, holder);
                return Err((ClientStateError::Unavailable, Some(failure.error)));
            }
        };
        let pending = match self.store.list_intentions(scope, Some("shell")) {
            Ok(items) => items,
            Err(err) => {
                let _ = self.store.release_draft_lock(scope, draft_id, holder);
                return Err((err, None));
            }
        };
        let pending_for_card = pending.into_iter().find(|item| {
            serde_json::from_str::<Value>(&item.body)
                .ok()
                .is_some_and(|body| {
                    body.pointer("/parameters/space").and_then(Value::as_str)
                        == Some(draft.space.as_str())
                        && body.pointer("/parameters/card").and_then(Value::as_str)
                            == Some(draft.card.as_str())
                })
        });
        let version_matches = draft.version == live_card.version;
        Ok(ResumedDraft {
            draft,
            live_card,
            version_matches,
            pending_for_card,
        })
    }

    pub async fn commit_draft_edit(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
        command_id: CommandId,
        credential_subject: &str,
        credential_key: &str,
    ) -> ClientStateResult<DraftCommitOutcome> {
        if credential_subject != scope.subject {
            return Ok(DraftCommitOutcome::IdentityChanged);
        }
        let Some(mut draft) = self.store.load_draft(scope, draft_id)? else {
            return Err(ClientStateError::NotFound);
        };
        self.store.acquire_draft_lock(scope, draft_id, holder)?;
        let intention = self.prepare_command(
            scope,
            "shell",
            command_id,
            &EditCard {
                space: draft.space.clone(),
                card: draft.card.clone(),
                title: draft.title.clone(),
                description: draft.description.clone(),
                expected: draft.version,
            },
        )?;
        match self
            .deliver_pending(
                scope,
                "shell",
                &intention.id,
                credential_subject,
                credential_key,
            )
            .await?
        {
            PendingDelivery::Completed { result, replayed } => {
                let card: CardSnapshot =
                    serde_json::from_value(result).map_err(|_| ClientStateError::CorruptData)?;
                draft.version = card.version;
                draft.saved_title = card.titles.first().cloned().unwrap_or_default();
                draft.saved_description = card.descriptions.first().cloned().unwrap_or_default();
                self.store.save_draft(scope, &draft, Some(holder))?;
                Ok(DraftCommitOutcome::Saved {
                    draft: Box::new(draft),
                    card: Box::new(card),
                    replayed,
                })
            }
            PendingDelivery::Pending { error } => Ok(DraftCommitOutcome::Pending {
                intention_id: intention.id,
                error,
            }),
            PendingDelivery::IdentityChanged => Ok(DraftCommitOutcome::IdentityChanged),
        }
    }

    pub fn discard_draft(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
    ) -> ClientStateResult<bool> {
        self.store.discard_draft(scope, draft_id, holder)
    }

    pub fn release_draft_lock(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
    ) -> ClientStateResult<()> {
        self.store.release_draft_lock(scope, draft_id, holder)
    }
}
