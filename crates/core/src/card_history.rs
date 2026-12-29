use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    access::{Clock, Credential, SpacePermission},
    cards::{CardSnapshot, CardStore, command_id, mutate_active_card, required, title, validate},
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, StateVersion},
    spaces::valid_id,
    wire::{CommandRequest, CommandResponse},
};

pub const SERIES_IDLE_MS: i64 = 30_000;

pub(crate) fn now_ms(clock: &impl Clock) -> CommandResult<i64> {
    clock
        .now()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .ok_or(CommandError::new(ErrorCode::Unavailable))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardTextVersion {
    pub id: String,
    pub subject: String,
    pub sequence: u64,
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardHistory {
    pub space: String,
    pub card: String,
    pub versions: Vec<CardTextVersion>,
    pub next: Option<String>,
    pub version: StateVersion,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadCardHistory {
    pub space: String,
    pub card: String,
    pub after: Option<String>,
    pub limit: u16,
    pub expected: Option<StateVersion>,
}
impl Command for ReadCardHistory {
    const NAME: &'static str = "card.history";
    type Output = CardHistory;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(
    description = "The command ID becomes the session ID. Begin anew after a client restart;\nretry an uncertain begin with its original ID before making a new intention."
)]
pub struct BeginCardEditing {
    pub space: String,
    pub card: String,
    pub expected: StateVersion,
}
impl Command for BeginCardEditing {
    const NAME: &'static str = "card.begin_editing";
    type Output = CardSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AutosaveCard {
    pub space: String,
    pub card: String,
    pub session: String,
    pub title: String,
    pub description: String,
    pub expected: StateVersion,
}
impl Command for AutosaveCard {
    const NAME: &'static str = "card.autosave";
    type Output = CardSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishCardEditing {
    pub space: String,
    pub card: String,
    pub session: String,
    pub expected: StateVersion,
}
impl Command for FinishCardEditing {
    const NAME: &'static str = "card.finish_editing";
    type Output = CardSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreCardText {
    pub space: String,
    pub card: String,
    pub text_version: String,
    pub expected: StateVersion,
}
impl Command for RestoreCardText {
    const NAME: &'static str = "card.restore_text";
    type Output = CardSnapshot;
}

#[utoipa::path(post, path = "/v1/commands/card.history", operation_id = "card_history", request_body = CommandRequest<ReadCardHistory>, responses((status = 200, body = CommandResponse<CardHistory>)), security(("access_key" = [])))]
pub fn history(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ReadCardHistory>,
) -> CommandResult<Execution<CardHistory>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.card))?;
    if !(1..=100).contains(&p.limit) || (p.after.is_some() && p.expected.is_none()) {
        return Err(CommandError::invalid());
    }
    replay::execute_read::<ReadCardHistory, _>(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::Read),
        request.id,
        |tx| {
            tx.settle_card_history(&p.space, &p.card, now_ms(clock)?)?;
            let mut history = tx.card_history(&p.space, &p.card)?;
            if let Some(expected) = p.expected {
                replay::require_current(expected, history.version)?;
            }
            let start = match &p.after {
                None => 0,
                Some(after) => {
                    history
                        .versions
                        .iter()
                        .position(|v| &v.id == after)
                        .ok_or_else(CommandError::invalid)?
                        + 1
                }
            };
            let end = (start + usize::from(p.limit)).min(history.versions.len());
            history.next = if end < history.versions.len() {
                Some(history.versions[end - 1].id.clone())
            } else {
                None
            };
            history.versions = history.versions.drain(start..end).collect();
            Ok(history)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/card.begin_editing", operation_id = "card_begin_editing", request_body = CommandRequest<BeginCardEditing>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn begin_editing(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<BeginCardEditing>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    let session = command_id(&request.id);
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, subject, _| tx.begin_card_editing(&p.space, &p.card, subject, &session),
    )
}

#[utoipa::path(post, path = "/v1/commands/card.autosave", operation_id = "card_autosave", request_body = CommandRequest<AutosaveCard>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn autosave(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<AutosaveCard>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    title(&p.title)?;
    if !valid_id(&p.session) {
        return Err(CommandError::invalid());
    }
    let command = command_id(&request.id);
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, subject, _| tx.autosave_card(p, subject, &command, now_ms(clock)?),
    )
}

#[utoipa::path(post, path = "/v1/commands/card.finish_editing", operation_id = "card_finish_editing", request_body = CommandRequest<FinishCardEditing>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn finish_editing(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<FinishCardEditing>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    if !valid_id(&p.session) {
        return Err(CommandError::invalid());
    }
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, subject, _| tx.finish_card_editing(&p.space, &p.card, subject, &p.session),
    )
}

#[utoipa::path(post, path = "/v1/commands/card.restore_text", operation_id = "card_restore_text", request_body = CommandRequest<RestoreCardText>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn restore_text(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RestoreCardText>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    let parts: Vec<_> = p.text_version.split(':').collect();
    if parts.len() != 2 || !parts.iter().all(|part| valid_id(part)) {
        return Err(CommandError::invalid());
    }
    let command = command_id(&request.id);
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, subject, _| {
            tx.restore_card_text(&p.space, &p.card, &p.text_version, subject, &command)
        },
    )
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use super::*;
    use crate::{
        access::{AccessTransaction, Grant, GrantScope, ResolvedAccess},
        cards::{self, CreateCard, EditCard, SetCardCompleted, TrashCard},
        columns::{ColumnSnapshot, ColumnStore},
        ordering::Rank,
        replay::{RecordedCommand, ReplayTransaction},
        spaces::{SpaceSnapshot, SpaceState, SpaceStore},
    };

    struct FixedClock(u64);
    impl Clock for FixedClock {
        fn now(&self) -> CommandResult<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_millis(self.0))
        }
    }

    struct CardOnlyTx {
        space: String,
        column: String,
        card: String,
        subject: String,
        recorded: BTreeMap<Vec<u8>, RecordedCommand>,
        calls: Vec<&'static str>,
    }

    impl CardOnlyTx {
        fn new() -> Self {
            Self {
                space: format!("{:032x}", 1),
                column: format!("{:032x}", 2),
                card: format!("{:032x}", 3),
                subject: format!("{:032x}", 9),
                recorded: BTreeMap::new(),
                calls: Vec::new(),
            }
        }
    }

    impl AccessTransaction for CardOnlyTx {
        fn resolve_access(&mut self, _: &Credential<'_>) -> CommandResult<Option<ResolvedAccess>> {
            Ok(Some(ResolvedAccess {
                subject: self.subject.clone(),
                grant: Grant {
                    subject: self.subject.clone(),
                    scope: GrantScope::Spaces(BTreeMap::from([(
                        self.space.clone(),
                        SpacePermission::ReadWrite,
                    )])),
                    expires_at: None,
                    revoked: false,
                },
            }))
        }
    }

    impl ReplayTransaction for CardOnlyTx {
        fn recorded(&mut self, key: &[u8]) -> CommandResult<Option<RecordedCommand>> {
            Ok(self.recorded.get(key).map(|item| RecordedCommand {
                request: item.request.clone(),
                result: item.result.clone(),
            }))
        }

        fn record(&mut self, key: &[u8], command: &RecordedCommand) -> CommandResult<()> {
            self.recorded.insert(
                key.to_vec(),
                RecordedCommand {
                    request: command.request.clone(),
                    result: command.result.clone(),
                },
            );
            Ok(())
        }

        fn digest_bytes(&self, _: &[u8]) -> [u8; 32] {
            [0; 32]
        }
    }

    impl SpaceStore for CardOnlyTx {
        fn create_space(&mut self, _: &str, _: &str, _: &str) -> CommandResult<SpaceSnapshot> {
            unreachable!()
        }
        fn space_snapshot(&mut self, space: &str) -> CommandResult<SpaceSnapshot> {
            Ok(SpaceSnapshot {
                space: space.into(),
                names: vec!["Board".into()],
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                empty: false,
                contents: None,
                version: StateVersion([1; 32]),
            })
        }
        fn spaces_for_subject(&mut self, _: &str) -> CommandResult<Vec<SpaceSnapshot>> {
            unreachable!()
        }
        fn rename_space(&mut self, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_space_lifecycle(&mut self, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl ColumnStore for CardOnlyTx {
        fn create_column(&mut self, _: &str, _: &str, _: &str) -> CommandResult<ColumnSnapshot> {
            unreachable!()
        }
        fn column_snapshot(&mut self, space: &str, column: &str) -> CommandResult<ColumnSnapshot> {
            Ok(ColumnSnapshot {
                space: space.into(),
                column: column.into(),
                names: vec!["Inbox".into()],
                positions: vec![Rank::Legacy(0)],
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                empty: false,
                contents: None,
                version: StateVersion([2; 32]),
            })
        }
        fn columns(&mut self, _: &str) -> CommandResult<Vec<ColumnSnapshot>> {
            unreachable!()
        }
        fn rename_column(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
        fn set_column_lifecycle(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            unreachable!()
        }
    }

    impl CardStore for CardOnlyTx {
        fn begin_card_editing(&mut self, _: &str, _: &str, _: &str, _: &str) -> CommandResult<()> {
            self.calls.push("begin");
            Ok(())
        }
        fn autosave_card(
            &mut self,
            _: &AutosaveCard,
            _: &str,
            _: &str,
            _: i64,
        ) -> CommandResult<()> {
            self.calls.push("autosave");
            Ok(())
        }
        fn finish_card_editing(&mut self, _: &str, _: &str, _: &str, _: &str) -> CommandResult<()> {
            self.calls.push("finish");
            Ok(())
        }
        fn settle_card_history(&mut self, _: &str, _: &str, _: i64) -> CommandResult<()> {
            self.calls.push("settle");
            Ok(())
        }
        fn restore_card_text(
            &mut self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> CommandResult<()> {
            self.calls.push("restore_text");
            Ok(())
        }
        fn create_card(&mut self, _: &CreateCard, _: &str, _: &str) -> CommandResult<CardSnapshot> {
            unreachable!()
        }
        fn card_snapshot(&mut self, space: &str, card: &str) -> CommandResult<CardSnapshot> {
            Ok(CardSnapshot {
                space: space.into(),
                card: card.into(),
                titles: vec!["Title".into()],
                descriptions: vec!["Body".into()],
                columns: vec![self.column.clone()],
                positions: vec![Rank::Legacy(0)],
                placements: Vec::new(),
                completed: vec![false],
                tags: Vec::new(),
                state: SpaceState::Active,
                deletion_groups: Vec::new(),
                deletion_conflict: false,
                version: StateVersion([3; 32]),
            })
        }
        fn card_in_container_group(&mut self, _: &CardSnapshot) -> CommandResult<bool> {
            Ok(false)
        }
        fn cards(&mut self, _: &str) -> CommandResult<Vec<CardSnapshot>> {
            unreachable!()
        }
        fn card_history(&mut self, space: &str, card: &str) -> CommandResult<CardHistory> {
            Ok(CardHistory {
                space: space.into(),
                card: card.into(),
                versions: Vec::new(),
                next: None,
                version: StateVersion([3; 32]),
            })
        }
        fn card_histories(&mut self, _: &str, _: &[String]) -> CommandResult<Vec<CardHistory>> {
            unreachable!()
        }
        fn edit_card(&mut self, _: &EditCard, _: &str, _: &str) -> CommandResult<()> {
            self.calls.push("edit");
            Ok(())
        }
        fn set_card_lifecycle(&mut self, _: &str, _: &str, _: &str) -> CommandResult<()> {
            self.calls.push("trash");
            Ok(())
        }
        fn set_card_completed(&mut self, _: &str, _: &str, _: bool) -> CommandResult<()> {
            self.calls.push("completed");
            Ok(())
        }
    }

    fn req<C: Command>(id: u8, parameters: C) -> CommandRequest<C> {
        CommandRequest {
            id: [id; 16],
            operation: C::NAME.into(),
            parameters,
        }
    }

    #[test]
    fn non_ordering_card_and_history_commands_only_require_card_store() {
        let mut tx = CardOnlyTx::new();
        let space = tx.space.clone();
        let card = tx.card.clone();
        let cred = Credential(&[7; 32]);
        let clock = FixedClock(1_000);
        let expected = StateVersion([3; 32]);
        let session = format!("{:032x}", 4);
        let version_id = format!("{:032x}:{:032x}", 5, 6);

        begin_editing(
            &mut tx,
            &cred,
            &clock,
            &req(
                1,
                BeginCardEditing {
                    space: space.clone(),
                    card: card.clone(),
                    expected,
                },
            ),
        )
        .unwrap();
        autosave(
            &mut tx,
            &cred,
            &clock,
            &req(
                2,
                AutosaveCard {
                    space: space.clone(),
                    card: card.clone(),
                    session: session.clone(),
                    title: "Updated".into(),
                    description: "Draft".into(),
                    expected,
                },
            ),
        )
        .unwrap();
        finish_editing(
            &mut tx,
            &cred,
            &clock,
            &req(
                3,
                FinishCardEditing {
                    space: space.clone(),
                    card: card.clone(),
                    session,
                    expected,
                },
            ),
        )
        .unwrap();
        restore_text(
            &mut tx,
            &cred,
            &clock,
            &req(
                4,
                RestoreCardText {
                    space: space.clone(),
                    card: card.clone(),
                    text_version: version_id,
                    expected,
                },
            ),
        )
        .unwrap();
        history(
            &mut tx,
            &cred,
            &clock,
            &req(
                5,
                ReadCardHistory {
                    space: space.clone(),
                    card: card.clone(),
                    after: None,
                    limit: 10,
                    expected: Some(expected),
                },
            ),
        )
        .unwrap();
        cards::edit(
            &mut tx,
            &cred,
            &clock,
            &req(
                6,
                EditCard {
                    space: space.clone(),
                    card: card.clone(),
                    title: "Edited".into(),
                    description: "Body".into(),
                    expected,
                },
            ),
        )
        .unwrap();
        cards::set_completed(
            &mut tx,
            &cred,
            &clock,
            &req(
                7,
                SetCardCompleted {
                    space: space.clone(),
                    card: card.clone(),
                    completed: true,
                    expected,
                },
            ),
        )
        .unwrap();
        cards::trash(
            &mut tx,
            &cred,
            &clock,
            &req(
                8,
                TrashCard {
                    space,
                    card,
                    expected,
                },
            ),
        )
        .unwrap();

        assert_eq!(
            tx.calls,
            vec![
                "begin",
                "autosave",
                "finish",
                "restore_text",
                "settle",
                "edit",
                "completed",
                "trash"
            ]
        );
    }
}
