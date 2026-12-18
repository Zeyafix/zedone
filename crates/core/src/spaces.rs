use crate::{
    access::{Clock, Credential, RequiredAccess, SpacePermission},
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, ReplayTransaction, StateVersion},
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceState {
    Active,
    Trashed,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceSnapshot {
    pub space: String,
    pub names: Vec<String>,
    pub state: SpaceState,
    pub deletion_groups: Vec<String>,
    pub empty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<SpaceContents>,
    pub version: StateVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceContents {
    pub columns: Vec<crate::columns::ColumnSnapshot>,
    pub cards: Vec<crate::cards::CardSnapshot>,
    pub tags: Vec<crate::tags::TagSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceList {
    pub spaces: Vec<SpaceSnapshot>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSpace {
    pub space: String,
    pub name: String,
}
impl Command for CreateSpace {
    const NAME: &'static str = "space.create";
    type Output = SpaceSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadSpace {
    pub space: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_column_contents: Option<bool>,
}
impl Command for ReadSpace {
    const NAME: &'static str = "space.read";
    type Output = SpaceSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListSpaces {
    pub include_trashed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_contents: Option<bool>,
}
impl Command for ListSpaces {
    const NAME: &'static str = "space.list";
    type Output = SpaceList;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameSpace {
    pub space: String,
    pub name: String,
    pub expected: StateVersion,
}
impl Command for RenameSpace {
    const NAME: &'static str = "space.rename";
    type Output = SpaceSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveSpaceName {
    pub space: String,
    pub name: String,
    pub expected: StateVersion,
}
impl Command for ResolveSpaceName {
    const NAME: &'static str = "space.resolve_name";
    type Output = SpaceSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TrashSpace {
    pub space: String,
    pub expected: StateVersion,
}
impl Command for TrashSpace {
    const NAME: &'static str = "space.trash";
    type Output = SpaceSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreSpace {
    pub space: String,
    pub expected: StateVersion,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveSpaceDeletion {
    pub space: String,
    pub expected: StateVersion,
    pub keep: bool,
}
impl Command for ResolveSpaceDeletion {
    const NAME: &'static str = "space.resolve_deletion";
    type Output = SpaceSnapshot;
}
impl Command for RestoreSpace {
    const NAME: &'static str = "space.restore";
    type Output = SpaceSnapshot;
}

pub trait SpaceStore: ReplayTransaction {
    fn create_space(
        &mut self,
        space: &str,
        name: &str,
        subject: &str,
    ) -> CommandResult<SpaceSnapshot>;
    fn space_snapshot(&mut self, space: &str) -> CommandResult<SpaceSnapshot>;
    fn space_snapshot_with_column_contents(
        &mut self,
        space: &str,
        include_column_contents: bool,
    ) -> CommandResult<SpaceSnapshot> {
        let mut snapshot = self.space_snapshot(space)?;
        if !include_column_contents && let Some(contents) = snapshot.contents.as_mut() {
            for column in &mut contents.columns {
                column.contents = None;
            }
        }
        Ok(snapshot)
    }
    fn space_summary(&mut self, space: &str) -> CommandResult<SpaceSnapshot> {
        let mut snapshot = self.space_snapshot(space)?;
        snapshot.contents = None;
        Ok(snapshot)
    }
    fn space_state(&mut self, space: &str) -> CommandResult<SpaceState> {
        Ok(self.space_snapshot(space)?.state)
    }
    fn spaces_for_subject(&mut self, subject: &str) -> CommandResult<Vec<SpaceSnapshot>>;
    fn spaces_for_subject_with_contents(
        &mut self,
        subject: &str,
        include_contents: bool,
    ) -> CommandResult<Vec<SpaceSnapshot>> {
        let mut spaces = self.spaces_for_subject(subject)?;
        if !include_contents {
            for space in &mut spaces {
                space.contents = None;
            }
        }
        Ok(spaces)
    }
    fn rename_space(&mut self, space: &str, name: &str) -> CommandResult<()>;
    fn set_space_lifecycle(&mut self, space: &str, lifecycle: &str) -> CommandResult<()>;
}

pub(crate) fn sort_space_contents(space: &mut SpaceSnapshot) {
    if let Some(contents) = space.contents.as_mut() {
        crate::columns::sort_columns(&mut contents.columns);
        for column in &mut contents.columns {
            if let Some(cards) = column.contents.as_mut() {
                crate::cards::sort_cards(cards);
            }
        }
        crate::cards::sort_cards(&mut contents.cards);
        crate::tags::sort_tags(&mut contents.tags);
    }
}

pub(crate) fn sort_spaces(spaces: &mut [SpaceSnapshot]) {
    spaces.sort_by_cached_key(|space| {
        if space.names.len() > 1 {
            (0, String::new(), String::new(), space.space.clone())
        } else {
            let name = space.names.first().cloned().unwrap_or_default();
            (1, name.to_lowercase(), name, space.space.clone())
        }
    });
}

fn error(code: ErrorCode) -> CommandError {
    CommandError { code }
}
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id != "00000000000000000000000000000000"
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn validate<C: Command>(request: &CommandRequest<C>, space: Option<&str>) -> CommandResult<()> {
    if request.operation != C::NAME || space.is_some_and(|id| !valid_id(id)) {
        return Err(error(ErrorCode::InvalidRequest));
    }
    Ok(())
}

#[utoipa::path(post, path = "/v1/commands/space.create", request_body = CommandRequest<CreateSpace>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn create(
    tx: &mut impl SpaceStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<CreateSpace>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    validate(request, Some(&request.parameters.space))?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &[RequiredAccess::ActiveGrant],
        request.id,
        &request.parameters,
        |tx, subject| tx.create_space(&request.parameters.space, &request.parameters.name, subject),
    )
}

#[utoipa::path(post, path = "/v1/commands/space.read", request_body = CommandRequest<ReadSpace>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn read(
    tx: &mut impl SpaceStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ReadSpace>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    validate(request, Some(&request.parameters.space))?;
    replay::execute_read::<ReadSpace, _>(
        tx,
        credential,
        clock,
        &[RequiredAccess::Space {
            id: &request.parameters.space,
            permission: SpacePermission::Read,
        }],
        request.id,
        |tx| {
            let include_column_contents =
                request.parameters.include_column_contents.unwrap_or(true);
            let mut snapshot = tx.space_snapshot_with_column_contents(
                &request.parameters.space,
                include_column_contents,
            )?;
            sort_space_contents(&mut snapshot);
            Ok(snapshot)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/space.list", request_body = CommandRequest<ListSpaces>, responses((status = 200, body = CommandResponse<SpaceList>)), security(("access_key" = [])))]
pub fn list(
    tx: &mut impl SpaceStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ListSpaces>,
) -> CommandResult<Execution<SpaceList>> {
    validate(request, None)?;
    replay::execute_read_as::<ListSpaces, _>(
        tx,
        credential,
        clock,
        &[RequiredAccess::ActiveGrant],
        request.id,
        |tx, subject| {
            let include_contents = request.parameters.include_contents.unwrap_or(true);
            let mut spaces = tx.spaces_for_subject_with_contents(subject, include_contents)?;
            spaces.retain(|space| {
                request.parameters.include_trashed || space.state != SpaceState::Trashed
            });
            for space in &mut spaces {
                sort_space_contents(space);
            }
            sort_spaces(&mut spaces);
            Ok(SpaceList { spaces })
        },
    )
}

enum Change<'a> {
    Rename(&'a str),
    ResolveName(&'a str),
    Trash,
    Restore,
    ResolveDeletion(bool),
}
fn change<C: Command<Output = SpaceSnapshot>>(
    tx: &mut impl crate::cards::CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<C>,
    target: (&str, StateVersion),
    action: Change<'_>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    let (space, expected) = target;
    validate(request, Some(space))?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &[RequiredAccess::Space {
            id: space,
            permission: SpacePermission::ReadWrite,
        }],
        request.id,
        &request.parameters,
        |tx, subject| {
            let before = tx.space_snapshot(space)?;
            replay::require_current(expected, before.version)?;
            if !matches!(action, Change::ResolveDeletion(_))
                && (before.state == SpaceState::Conflicted
                    || match action {
                        Change::ResolveName(_) => before.names.len() < 2,
                        _ => before.names.len() != 1,
                    })
            {
                return Err(error(ErrorCode::Conflict));
            }
            match action {
                Change::Rename(name) | Change::ResolveName(name)
                    if before.state == SpaceState::Active =>
                {
                    tx.rename_space(space, name)?
                }
                Change::Trash if before.state == SpaceState::Active => {
                    let contents = lifecycle_scope(&before)?;
                    let id: String = request.id.iter().map(|b| format!("{b:02x}")).collect();
                    let group = format!("trash:{subject}:{id}");
                    let card_updates: Vec<(&str, &str)> = contents
                        .cards
                        .iter()
                        .filter(|card| card.state == SpaceState::Active)
                        .map(|card| (card.card.as_str(), group.as_str()))
                        .collect();
                    let column_updates: Vec<(&str, &str)> = contents
                        .columns
                        .iter()
                        .filter(|column| column.state == SpaceState::Active)
                        .map(|column| (column.column.as_str(), group.as_str()))
                        .collect();
                    tx.apply_lifecycles(space, &card_updates, &column_updates, Some(&group))?;
                }
                Change::Restore if before.state == SpaceState::Trashed => {
                    let contents = lifecycle_scope(&before)?;
                    let [group] = before.deletion_groups.as_slice() else {
                        return Err(error(ErrorCode::Conflict));
                    };
                    let column_updates: Vec<(&str, &str)> = contents
                        .columns
                        .iter()
                        .filter(|column| column.deletion_groups == [group.as_str()])
                        .map(|column| (column.column.as_str(), "active"))
                        .collect();
                    let card_updates: Vec<(&str, &str)> = contents
                        .cards
                        .iter()
                        .filter(|card| card.deletion_groups == [group.as_str()])
                        .map(|card| (card.card.as_str(), "active"))
                        .collect();
                    tx.apply_lifecycles(space, &card_updates, &column_updates, Some("active"))?;
                }
                Change::ResolveDeletion(keep) => {
                    if before.state != SpaceState::Conflicted {
                        return Err(error(ErrorCode::Conflict));
                    }
                    let group = crate::columns::deletion_choice(&before.deletion_groups, keep)?;
                    let contents = before
                        .contents
                        .as_ref()
                        .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
                    let mut column_updates = Vec::new();
                    for column in &contents.columns {
                        if let Some(lifecycle) = crate::columns::member_choice(
                            &before.deletion_groups,
                            &column.deletion_groups,
                            group,
                        )? {
                            column_updates.push((column.column.as_str(), lifecycle));
                        }
                    }
                    let mut card_updates = Vec::new();
                    for card in &contents.cards {
                        let under_independent_deletion = contents
                            .columns
                            .iter()
                            .filter(|column| card.columns.contains(&column.column))
                            .all(|column| {
                                column
                                    .deletion_groups
                                    .iter()
                                    .any(|group| !before.deletion_groups.contains(group))
                            });
                        let target = if under_independent_deletion {
                            "active"
                        } else {
                            group
                        };
                        if let Some(lifecycle) = crate::columns::member_choice(
                            &before.deletion_groups,
                            &card.deletion_groups,
                            target,
                        )? {
                            card_updates.push((card.card.as_str(), lifecycle));
                        }
                    }
                    tx.apply_lifecycles(space, &card_updates, &column_updates, Some(group))?;
                }
                _ => return Err(error(ErrorCode::InvalidRequest)),
            }
            tx.space_snapshot(space)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/space.resolve_deletion", operation_id = "space_resolve_deletion", request_body = CommandRequest<ResolveSpaceDeletion>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn resolve_deletion(
    tx: &mut impl crate::cards::CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ResolveSpaceDeletion>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, p.expected),
        Change::ResolveDeletion(p.keep),
    )
}

#[utoipa::path(post, path = "/v1/commands/space.resolve_name", operation_id = "space_resolve_name", request_body = CommandRequest<ResolveSpaceName>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn resolve_name(
    tx: &mut impl crate::cards::CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ResolveSpaceName>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, p.expected),
        Change::ResolveName(&p.name),
    )
}

pub(crate) fn lifecycle_scope(space: &SpaceSnapshot) -> CommandResult<&SpaceContents> {
    let contents = space
        .contents
        .as_ref()
        .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
    if contents.columns.iter().any(|c| {
        c.state == SpaceState::Conflicted
            || c.names.len() != 1
            || c.positions.len() != 1
            || c.contents.is_none()
    }) || contents
        .cards
        .iter()
        .any(|c| c.state == SpaceState::Conflicted)
        || contents
            .tags
            .iter()
            .any(|t| t.state == crate::tags::TagState::Conflicted)
    {
        return Err(error(ErrorCode::Conflict));
    }
    Ok(contents)
}

#[utoipa::path(post, path = "/v1/commands/space.rename", request_body = CommandRequest<RenameSpace>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn rename(
    tx: &mut impl crate::cards::CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RenameSpace>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, p.expected),
        Change::Rename(&p.name),
    )
}

#[utoipa::path(post, path = "/v1/commands/space.trash", request_body = CommandRequest<TrashSpace>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn trash(
    tx: &mut impl crate::cards::CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<TrashSpace>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, p.expected),
        Change::Trash,
    )
}

#[utoipa::path(post, path = "/v1/commands/space.restore", request_body = CommandRequest<RestoreSpace>, responses((status = 200, body = CommandResponse<SpaceSnapshot>)), security(("access_key" = [])))]
pub fn restore(
    tx: &mut impl crate::cards::CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RestoreSpace>,
) -> CommandResult<Execution<SpaceSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, p.expected),
        Change::Restore,
    )
}
