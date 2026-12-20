use crate::card_history::{AutosaveCard, CardHistory};
use crate::{
    access::{Clock, Credential, RequiredAccess, SpacePermission},
    columns::ColumnStore,
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, StateVersion},
    spaces::{SpaceState, valid_id},
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardSnapshot {
    pub space: String,
    pub card: String,
    pub titles: Vec<String>,
    pub descriptions: Vec<String>,
    pub columns: Vec<String>,
    pub positions: Vec<crate::ordering::Rank>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<crate::ordering::CardPlacement>,
    pub completed: Vec<bool>,
    pub tags: Vec<String>,
    pub state: SpaceState,
    pub deletion_groups: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deletion_conflict: bool,
    pub version: StateVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardList {
    pub cards: Vec<CardSnapshot>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateCard {
    pub space: String,
    pub card: String,
    pub column: String,
    pub title: String,
    pub description: String,
}
impl Command for CreateCard {
    const NAME: &'static str = "card.create";
    type Output = CardSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadCard {
    pub space: String,
    pub card: String,
}
impl Command for ReadCard {
    const NAME: &'static str = "card.read";
    type Output = CardSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCards {
    pub space: String,
    pub include_trashed: bool,
}
impl Command for ListCards {
    const NAME: &'static str = "card.list";
    type Output = CardList;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditCard {
    pub space: String,
    pub card: String,
    pub title: String,
    pub description: String,
    pub expected: StateVersion,
}
impl Command for EditCard {
    const NAME: &'static str = "card.edit";
    type Output = CardSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveCardText {
    pub space: String,
    pub card: String,
    pub title: String,
    pub description: String,
    pub expected: StateVersion,
}
impl Command for ResolveCardText {
    const NAME: &'static str = "card.resolve_text";
    type Output = CardSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCardCompleted {
    pub space: String,
    pub card: String,
    pub completed: bool,
    pub expected: StateVersion,
}
impl Command for SetCardCompleted {
    const NAME: &'static str = "card.set_completed";
    type Output = CardSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TrashCard {
    pub space: String,
    pub card: String,
    pub expected: StateVersion,
}
impl Command for TrashCard {
    const NAME: &'static str = "card.trash";
    type Output = CardSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreCard {
    pub space: String,
    pub card: String,
    pub expected: StateVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_column: Option<StateVersion>,
}
impl Command for RestoreCard {
    const NAME: &'static str = "card.restore";
    type Output = CardSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveCardDeletion {
    pub space: String,
    pub card: String,
    pub expected: StateVersion,
    pub keep: bool,
}
impl Command for ResolveCardDeletion {
    const NAME: &'static str = "card.resolve_deletion";
    type Output = CardSnapshot;
}

pub trait CardStore: ColumnStore {
    fn begin_card_editing(
        &mut self,
        space: &str,
        card: &str,
        subject: &str,
        session: &str,
    ) -> CommandResult<()>;
    fn autosave_card(
        &mut self,
        parameters: &AutosaveCard,
        subject: &str,
        command: &str,
        now_ms: i64,
    ) -> CommandResult<()>;
    fn finish_card_editing(
        &mut self,
        space: &str,
        card: &str,
        subject: &str,
        session: &str,
    ) -> CommandResult<()>;
    fn settle_card_history(&mut self, space: &str, card: &str, now_ms: i64) -> CommandResult<()>;
    fn restore_card_text(
        &mut self,
        space: &str,
        card: &str,
        version: &str,
        subject: &str,
        command: &str,
    ) -> CommandResult<()>;
    fn create_card(
        &mut self,
        parameters: &CreateCard,
        subject: &str,
        command: &str,
    ) -> CommandResult<CardSnapshot>;
    fn card_snapshot(&mut self, space: &str, card: &str) -> CommandResult<CardSnapshot>;
    fn card_in_container_group(&mut self, card: &CardSnapshot) -> CommandResult<bool>;
    fn cards(&mut self, space: &str) -> CommandResult<Vec<CardSnapshot>>;
    fn search_cards_in_space(
        &mut self,
        space: &str,
        needle: &str,
    ) -> CommandResult<Vec<CardSnapshot>> {
        Ok(self
            .cards(space)?
            .into_iter()
            .filter(|card| {
                needle.is_empty()
                    || card
                        .titles
                        .iter()
                        .chain(&card.descriptions)
                        .any(|value| crate::text::contains_comparison_key(value, needle))
            })
            .collect())
    }
    fn card_history(&mut self, space: &str, card: &str) -> CommandResult<CardHistory>;
    fn card_histories(&mut self, space: &str, cards: &[String]) -> CommandResult<Vec<CardHistory>>;
    fn edit_card(
        &mut self,
        parameters: &EditCard,
        subject: &str,
        command: &str,
    ) -> CommandResult<()>;
    fn set_card_lifecycle(&mut self, space: &str, card: &str, lifecycle: &str)
    -> CommandResult<()>;
    fn apply_lifecycles(
        &mut self,
        space: &str,
        cards: &[(&str, &str)],
        columns: &[(&str, &str)],
        space_lifecycle: Option<&str>,
    ) -> CommandResult<()> {
        for (card, lifecycle) in cards {
            self.set_card_lifecycle(space, card, lifecycle)?;
        }
        for (column, lifecycle) in columns {
            self.set_column_lifecycle(space, column, lifecycle)?;
        }
        if let Some(lifecycle) = space_lifecycle {
            self.set_space_lifecycle(space, lifecycle)?;
        }
        Ok(())
    }
    fn set_card_completed(&mut self, space: &str, card: &str, completed: bool)
    -> CommandResult<()>;
}

pub(crate) fn validate<C: Command>(
    request: &CommandRequest<C>,
    space: &str,
    card: Option<&str>,
) -> CommandResult<()> {
    if request.operation != C::NAME || !valid_id(space) || card.is_some_and(|s| !valid_id(s)) {
        return Err(CommandError::invalid());
    }
    Ok(())
}
pub(crate) fn title(value: &str) -> CommandResult<()> {
    if value.trim().is_empty() {
        return Err(CommandError::invalid());
    }
    Ok(())
}
fn active(state: SpaceState) -> CommandResult<()> {
    match state {
        SpaceState::Active => Ok(()),
        SpaceState::Conflicted => Err(CommandError::new(ErrorCode::Conflict)),
        SpaceState::Trashed => Err(CommandError::invalid()),
    }
}
pub(crate) fn parents(tx: &mut impl CardStore, space: &str, column: &str) -> CommandResult<()> {
    active(tx.space_state(space)?)?;
    active(tx.column_state(space, column)?)
}
pub(crate) fn required(space: &str, permission: SpacePermission) -> [RequiredAccess<'_>; 1] {
    [RequiredAccess::Space {
        id: space,
        permission,
    }]
}
pub(crate) fn command_id(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn require_unconflicted(before: &CardSnapshot) -> CommandResult<()> {
    if before.state == SpaceState::Conflicted
        || before.titles.len() != 1
        || before.descriptions.len() != 1
        || before.columns.len() != 1
        || before.positions.len() != 1
        || before.completed.len() != 1
    {
        return Err(CommandError::new(ErrorCode::Conflict));
    }
    Ok(())
}

pub(crate) fn mutate_active_card<C, S, F>(
    tx: &mut S,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<C>,
    target: (&str, &str, StateVersion),
    apply: F,
) -> CommandResult<Execution<CardSnapshot>>
where
    C: Command<Output = CardSnapshot>,
    S: CardStore,
    F: FnOnce(&mut S, &str, &CardSnapshot) -> CommandResult<()>,
{
    let (space, card, expected) = target;
    validate(request, space, Some(card))?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &required(space, SpacePermission::ReadWrite),
        request.id,
        &request.parameters,
        |tx, subject| {
            let before = tx.card_snapshot(space, card)?;
            replay::require_current(expected, before.version)?;
            require_unconflicted(&before)?;
            parents(tx, space, &before.columns[0])?;
            if before.state != SpaceState::Active {
                return Err(CommandError::invalid());
            }
            apply(tx, subject, &before)?;
            tx.card_snapshot(space, card)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/card.create", operation_id = "card_create", request_body = CommandRequest<CreateCard>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn create(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<CreateCard>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.card))?;
    if !valid_id(&p.column) {
        return Err(CommandError::invalid());
    }
    title(&p.title)?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::ReadWrite),
        request.id,
        p,
        |tx, subject| {
            parents(tx, &p.space, &p.column)?;
            tx.create_card(p, subject, &command_id(&request.id))
        },
    )
}
#[utoipa::path(post, path = "/v1/commands/card.read", operation_id = "card_read", request_body = CommandRequest<ReadCard>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn read(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ReadCard>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.card))?;
    replay::execute_read::<ReadCard, _>(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::Read),
        request.id,
        |tx| tx.card_snapshot(&p.space, &p.card),
    )
}

pub(crate) fn sort_cards(cards: &mut [CardSnapshot]) {
    cards.sort_by(|a, b| {
        a.columns
            .cmp(&b.columns)
            .then(
                a.positions
                    .iter()
                    .map(|r| r.key(&a.card))
                    .cmp(b.positions.iter().map(|r| r.key(&b.card))),
            )
            .then(a.card.cmp(&b.card))
    });
}

#[utoipa::path(post, path = "/v1/commands/card.list", operation_id = "card_list", request_body = CommandRequest<ListCards>, responses((status = 200, body = CommandResponse<CardList>)), security(("access_key" = [])))]
pub fn list(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ListCards>,
) -> CommandResult<Execution<CardList>> {
    let p = &request.parameters;
    validate(request, &p.space, None)?;
    replay::execute_read::<ListCards, _>(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::Read),
        request.id,
        |tx| {
            let mut cards = tx.cards(&p.space)?;
            cards.retain(|c| p.include_trashed || c.state != SpaceState::Trashed);
            sort_cards(&mut cards);
            Ok(CardList { cards })
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/card.edit", operation_id = "card_edit", request_body = CommandRequest<EditCard>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn edit(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<EditCard>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    title(&p.title)?;
    let command = command_id(&request.id);
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, subject, _| tx.edit_card(p, subject, &command),
    )
}
#[utoipa::path(post, path = "/v1/commands/card.resolve_text", operation_id = "card_resolve_text", request_body = CommandRequest<ResolveCardText>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn resolve_text(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ResolveCardText>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.card))?;
    title(&p.title)?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::ReadWrite),
        request.id,
        p,
        |tx, subject| {
            let before = tx.card_snapshot(&p.space, &p.card)?;
            replay::require_current(p.expected, before.version)?;
            if before.titles.len() < 2 && before.descriptions.len() < 2 {
                return Err(CommandError::new(ErrorCode::Conflict));
            }
            tx.edit_card(
                &EditCard {
                    space: p.space.clone(),
                    card: p.card.clone(),
                    title: p.title.clone(),
                    description: p.description.clone(),
                    expected: p.expected,
                },
                subject,
                &command_id(&request.id),
            )?;
            tx.card_snapshot(&p.space, &p.card)
        },
    )
}
#[utoipa::path(post, path = "/v1/commands/card.set_completed", operation_id = "card_set_completed", request_body = CommandRequest<SetCardCompleted>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn set_completed(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<SetCardCompleted>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, _, before| {
            if before.completed != [p.completed] {
                tx.set_card_completed(&p.space, &p.card, p.completed)?;
            }
            Ok(())
        },
    )
}
#[utoipa::path(post, path = "/v1/commands/card.trash", operation_id = "card_trash", request_body = CommandRequest<TrashCard>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn trash(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<TrashCard>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    let command = command_id(&request.id);
    mutate_active_card(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.card, p.expected),
        |tx, subject, _| {
            tx.set_card_lifecycle(&p.space, &p.card, &format!("trash:{subject}:{command}"))
        },
    )
}
#[utoipa::path(post, path = "/v1/commands/card.restore", operation_id = "card_restore", request_body = CommandRequest<RestoreCard>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn restore(
    tx: &mut impl crate::ordering::OrderStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RestoreCard>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.card))?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::ReadWrite),
        request.id,
        p,
        |tx, _| {
            let before = tx.card_snapshot(&p.space, &p.card)?;
            replay::require_current(p.expected, before.version)?;
            require_unconflicted(&before)?;
            if before.state != SpaceState::Trashed {
                return Err(CommandError::invalid());
            }
            let source = tx.column_snapshot(&p.space, &before.columns[0])?;
            if source.state == SpaceState::Conflicted
                && source
                    .deletion_groups
                    .iter()
                    .any(|group| before.deletion_groups.contains(group))
            {
                return Err(CommandError::new(ErrorCode::Conflict));
            }
            let column = p.column.as_deref().unwrap_or(&before.columns[0]);
            if !valid_id(column) || p.column.is_some() != p.expected_column.is_some() {
                return Err(CommandError::invalid());
            }
            parents(tx, &p.space, column)?;
            let target = tx.column_snapshot(&p.space, column)?;
            if let Some(expected) = p.expected_column {
                replay::require_current(expected, target.version)?;
            }
            if target.names.len() != 1 {
                return Err(CommandError::new(ErrorCode::Conflict));
            }
            if column != before.columns[0] {
                let last = tx.column_last_card_rank(&p.space, column)?;
                let rank = crate::ordering::Rank::between(last.as_deref(), None, &p.card)?;
                tx.place_card(
                    &p.space,
                    &p.card,
                    &crate::ordering::CardPlacement {
                        column: column.into(),
                        rank,
                    },
                )?;
            }
            tx.set_card_lifecycle(&p.space, &p.card, "active")?;
            tx.card_snapshot(&p.space, &p.card)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/card.resolve_deletion", operation_id = "card_resolve_deletion", request_body = CommandRequest<ResolveCardDeletion>, responses((status = 200, body = CommandResponse<CardSnapshot>)), security(("access_key" = [])))]
pub fn resolve_deletion(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ResolveCardDeletion>,
) -> CommandResult<Execution<CardSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.card))?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::ReadWrite),
        request.id,
        p,
        |tx, _| {
            let before = tx.card_snapshot(&p.space, &p.card)?;
            replay::require_current(p.expected, before.version)?;
            if !before.deletion_conflict {
                return Err(CommandError::new(ErrorCode::Conflict));
            }
            for column in &before.columns {
                parents(tx, &p.space, column)?;
            }
            let lifecycle = if p.keep {
                "active"
            } else {
                before
                    .deletion_groups
                    .first()
                    .ok_or_else(|| CommandError::new(ErrorCode::Conflict))?
            };
            tx.set_card_lifecycle(&p.space, &p.card, lifecycle)?;
            tx.card_snapshot(&p.space, &p.card)
        },
    )
}
