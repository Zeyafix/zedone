use crate::{
    access::{Clock, Credential, RequiredAccess, SpacePermission},
    cards::{CardSnapshot, CardStore},
    command::{Command, CommandResult},
    error::{CommandError, ErrorCode},
    replay::{self, Execution, StateVersion},
    spaces::{SpaceState, SpaceStore, valid_id},
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ColumnSnapshot {
    pub space: String,
    pub column: String,
    pub names: Vec<String>,
    pub state: SpaceState,
    pub deletion_groups: Vec<String>,
    pub positions: Vec<crate::ordering::Rank>,
    pub empty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<Vec<CardSnapshot>>,
    pub version: StateVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ColumnList {
    pub columns: Vec<ColumnSnapshot>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateColumn {
    pub space: String,
    pub column: String,
    pub name: String,
}
impl Command for CreateColumn {
    const NAME: &'static str = "column.create";
    type Output = ColumnSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadColumn {
    pub space: String,
    pub column: String,
}
impl Command for ReadColumn {
    const NAME: &'static str = "column.read";
    type Output = ColumnSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListColumns {
    pub space: String,
    pub include_trashed: bool,
}
impl Command for ListColumns {
    const NAME: &'static str = "column.list";
    type Output = ColumnList;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameColumn {
    pub space: String,
    pub column: String,
    pub name: String,
    pub expected: StateVersion,
}
impl Command for RenameColumn {
    const NAME: &'static str = "column.rename";
    type Output = ColumnSnapshot;
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveColumnName {
    pub space: String,
    pub column: String,
    pub name: String,
    pub expected: StateVersion,
}
impl Command for ResolveColumnName {
    const NAME: &'static str = "column.resolve_name";
    type Output = ColumnSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TrashColumn {
    pub space: String,
    pub column: String,
    pub expected: StateVersion,
}
impl Command for TrashColumn {
    const NAME: &'static str = "column.trash";
    type Output = ColumnSnapshot;
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreColumn {
    pub space: String,
    pub column: String,
    pub expected: StateVersion,
}
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveColumnDeletion {
    pub space: String,
    pub column: String,
    pub expected: StateVersion,
    pub keep: bool,
}
impl Command for ResolveColumnDeletion {
    const NAME: &'static str = "column.resolve_deletion";
    type Output = ColumnSnapshot;
}
impl Command for RestoreColumn {
    const NAME: &'static str = "column.restore";
    type Output = ColumnSnapshot;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnSummary {
    pub column: String,
    pub state: SpaceState,
    pub deletion_groups: Vec<String>,
    pub positions: Vec<crate::ordering::Rank>,
}

pub trait ColumnStore: SpaceStore {
    fn create_column(
        &mut self,
        space: &str,
        column: &str,
        name: &str,
    ) -> CommandResult<ColumnSnapshot>;
    fn column_snapshot(&mut self, space: &str, column: &str) -> CommandResult<ColumnSnapshot>;
    fn column_state(&mut self, space: &str, column: &str) -> CommandResult<SpaceState> {
        Ok(self.column_snapshot(space, column)?.state)
    }
    fn columns(&mut self, space: &str) -> CommandResult<Vec<ColumnSnapshot>>;
    fn columns_summary(&mut self, space: &str) -> CommandResult<Vec<ColumnSummary>> {
        Ok(self
            .columns(space)?
            .into_iter()
            .map(|c| ColumnSummary {
                column: c.column,
                state: c.state,
                deletion_groups: c.deletion_groups,
                positions: c.positions,
            })
            .collect())
    }
    fn rename_column(&mut self, space: &str, column: &str, name: &str) -> CommandResult<()>;
    fn set_column_lifecycle(
        &mut self,
        space: &str,
        column: &str,
        lifecycle: &str,
    ) -> CommandResult<()>;
}

fn error(code: ErrorCode) -> CommandError {
    CommandError { code }
}
fn validate<C: Command>(
    request: &CommandRequest<C>,
    space: &str,
    column: Option<&str>,
) -> CommandResult<()> {
    if request.operation != C::NAME || !valid_id(space) || column.is_some_and(|id| !valid_id(id)) {
        return Err(error(ErrorCode::InvalidRequest));
    }
    Ok(())
}
fn active(tx: &mut impl ColumnStore, space: &str) -> CommandResult<()> {
    match tx.space_state(space)? {
        SpaceState::Active => Ok(()),
        SpaceState::Conflicted => Err(error(ErrorCode::Conflict)),
        SpaceState::Trashed => Err(error(ErrorCode::InvalidRequest)),
    }
}
fn required(space: &str, permission: SpacePermission) -> [RequiredAccess<'_>; 1] {
    [RequiredAccess::Space {
        id: space,
        permission,
    }]
}

#[utoipa::path(post, path = "/v1/commands/column.create", operation_id = "column_create", request_body = CommandRequest<CreateColumn>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn create(
    tx: &mut impl ColumnStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<CreateColumn>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.column))?;
    replay::execute(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::ReadWrite),
        request.id,
        p,
        |tx| {
            active(tx, &p.space)?;
            tx.create_column(&p.space, &p.column, &p.name)
        },
    )
}

#[utoipa::path(post, path = "/v1/commands/column.read", operation_id = "column_read", request_body = CommandRequest<ReadColumn>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn read(
    tx: &mut impl ColumnStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ReadColumn>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    validate(request, &p.space, Some(&p.column))?;
    replay::execute_read::<ReadColumn, _>(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::Read),
        request.id,
        |tx| tx.column_snapshot(&p.space, &p.column),
    )
}

pub(crate) fn sort_columns(columns: &mut [ColumnSnapshot]) {
    columns.sort_by(|a, b| {
        a.positions
            .iter()
            .map(|r| r.key(&a.column))
            .cmp(b.positions.iter().map(|r| r.key(&b.column)))
            .then(a.column.cmp(&b.column))
    });
}

#[utoipa::path(post, path = "/v1/commands/column.list", operation_id = "column_list", request_body = CommandRequest<ListColumns>, responses((status = 200, body = CommandResponse<ColumnList>)), security(("access_key" = [])))]
pub fn list(
    tx: &mut impl ColumnStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ListColumns>,
) -> CommandResult<Execution<ColumnList>> {
    let p = &request.parameters;
    validate(request, &p.space, None)?;
    replay::execute_read::<ListColumns, _>(
        tx,
        credential,
        clock,
        &required(&p.space, SpacePermission::Read),
        request.id,
        |tx| {
            let mut columns = tx.columns(&p.space)?;
            columns.retain(|c| p.include_trashed || c.state != SpaceState::Trashed);
            sort_columns(&mut columns);
            Ok(ColumnList { columns })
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
fn change<C: Command<Output = ColumnSnapshot>>(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<C>,
    target: (&str, &str, StateVersion),
    action: Change<'_>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let (space, column, expected) = target;
    validate(request, space, Some(column))?;
    replay::execute_as(
        tx,
        credential,
        clock,
        &required(space, SpacePermission::ReadWrite),
        request.id,
        &request.parameters,
        |tx, subject| {
            active(tx, space)?;
            let before = tx.column_snapshot(space, column)?;
            replay::require_current(expected, before.version)?;
            if !matches!(action, Change::ResolveDeletion(_))
                && (before.state == SpaceState::Conflicted
                    || match action {
                        Change::ResolveName(_) => before.names.len() < 2,
                        _ => before.names.len() != 1 || before.positions.len() != 1,
                    })
            {
                return Err(error(ErrorCode::Conflict));
            }
            match action {
                Change::Rename(name) | Change::ResolveName(name)
                    if before.state == SpaceState::Active =>
                {
                    tx.rename_column(space, column, name)?
                }
                Change::Trash if before.state == SpaceState::Active => {
                    let cards = group_members(&before, None)?;
                    let id: String = request.id.iter().map(|b| format!("{b:02x}")).collect();
                    let group = format!("trash:{subject}:{id}");
                    let card_updates: Vec<(&str, &str)> = cards
                        .iter()
                        .map(|card| (card.card.as_str(), group.as_str()))
                        .collect();
                    tx.apply_lifecycles(space, &card_updates, &[(column, group.as_str())], None)?;
                }
                Change::Restore if before.state == SpaceState::Trashed => {
                    let [group] = before.deletion_groups.as_slice() else {
                        return Err(error(ErrorCode::Conflict));
                    };
                    let cards = group_members(&before, Some(group))?;
                    let card_updates: Vec<(&str, &str)> = cards
                        .iter()
                        .map(|card| (card.card.as_str(), "active"))
                        .collect();
                    tx.apply_lifecycles(space, &card_updates, &[(column, "active")], None)?;
                }
                Change::ResolveDeletion(keep) => {
                    if before.state != SpaceState::Conflicted {
                        return Err(error(ErrorCode::Conflict));
                    }
                    let group = deletion_choice(&before.deletion_groups, keep)?;
                    let contents = before
                        .contents
                        .as_ref()
                        .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
                    let mut card_updates = Vec::new();
                    for card in contents {
                        let destination = if card.columns.iter().any(|id| id == column) {
                            group
                        } else {
                            "active"
                        };
                        if let Some(lifecycle) = member_choice(
                            &before.deletion_groups,
                            &card.deletion_groups,
                            destination,
                        )? {
                            card_updates.push((card.card.as_str(), lifecycle));
                        }
                    }
                    tx.apply_lifecycles(space, &card_updates, &[(column, group)], None)?;
                }
                _ => return Err(error(ErrorCode::InvalidRequest)),
            }
            tx.column_snapshot(space, column)
        },
    )
}

pub(crate) fn deletion_choice(groups: &[String], keep: bool) -> CommandResult<&str> {
    if groups.iter().any(|group| group == "purged") {
        return Err(error(ErrorCode::Conflict));
    }
    let group = groups.first().ok_or_else(|| error(ErrorCode::Conflict))?;
    Ok(if keep { "active" } else { group })
}

pub(crate) fn member_choice<'a>(
    groups: &[String],
    current: &'a [String],
    target: &'a str,
) -> CommandResult<Option<&'a str>> {
    if current.is_empty() {
        return Ok((target != "active").then_some(target));
    }
    if current.iter().all(|group| !groups.contains(group)) {
        return Ok(None);
    }
    let mut other = current.iter().filter(|group| !groups.contains(group));
    let choice = other.next().map_or(target, String::as_str);
    if other.next().is_some() {
        return Err(error(ErrorCode::Conflict));
    }
    Ok(Some(choice))
}

#[utoipa::path(post, path = "/v1/commands/column.resolve_deletion", operation_id = "column_resolve_deletion", request_body = CommandRequest<ResolveColumnDeletion>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn resolve_deletion(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ResolveColumnDeletion>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.column, p.expected),
        Change::ResolveDeletion(p.keep),
    )
}

#[utoipa::path(post, path = "/v1/commands/column.resolve_name", operation_id = "column_resolve_name", request_body = CommandRequest<ResolveColumnName>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn resolve_name(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<ResolveColumnName>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.column, p.expected),
        Change::ResolveName(&p.name),
    )
}

fn group_members<'a>(
    column: &'a ColumnSnapshot,
    restore_group: Option<&str>,
) -> CommandResult<Vec<&'a CardSnapshot>> {
    let contents = column
        .contents
        .as_ref()
        .ok_or_else(|| error(ErrorCode::InvalidRequest))?;
    if contents
        .iter()
        .any(|c| c.state == SpaceState::Conflicted || c.columns != [column.column.as_str()])
    {
        return Err(error(ErrorCode::Conflict));
    }
    Ok(contents
        .iter()
        .filter(|c| match restore_group {
            None => c.state == SpaceState::Active,
            Some(group) => c.deletion_groups == [group],
        })
        .collect())
}

#[utoipa::path(post, path = "/v1/commands/column.rename", operation_id = "column_rename", request_body = CommandRequest<RenameColumn>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn rename(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RenameColumn>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.column, p.expected),
        Change::Rename(&p.name),
    )
}
#[utoipa::path(post, path = "/v1/commands/column.trash", operation_id = "column_trash", request_body = CommandRequest<TrashColumn>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn trash(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<TrashColumn>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.column, p.expected),
        Change::Trash,
    )
}
#[utoipa::path(post, path = "/v1/commands/column.restore", operation_id = "column_restore", request_body = CommandRequest<RestoreColumn>, responses((status = 200, body = CommandResponse<ColumnSnapshot>)), security(("access_key" = [])))]
pub fn restore(
    tx: &mut impl CardStore,
    credential: &Credential<'_>,
    clock: &impl Clock,
    request: &CommandRequest<RestoreColumn>,
) -> CommandResult<Execution<ColumnSnapshot>> {
    let p = &request.parameters;
    change(
        tx,
        credential,
        clock,
        request,
        (&p.space, &p.column, p.expected),
        Change::Restore,
    )
}
