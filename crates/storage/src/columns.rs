use crate::{
    StorageError, StorageResult, WriteContext, space_index::SpaceIndex, spaces::valid_group,
    state_version,
};
use automerge::{Automerge, ObjId, ObjType, ROOT, ReadDoc, transaction::Transactable};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use zedone_core::{
    cards::CardSnapshot,
    columns::{ColumnSnapshot, ColumnStore, ColumnSummary},
    command::CommandResult,
    error::{CommandError, ErrorCode},
    spaces::{SpaceState, SpaceStore},
};

#[cfg(test)]
mod tests;

fn invalid() -> StorageError {
    StorageError::InvalidDatabase
}
fn key(column: &str) -> String {
    format!("column:{column}")
}
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id != "00000000000000000000000000000000"
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(crate) fn known_root(key: &str) -> bool {
    matches!(
        key,
        "format"
            | "name"
            | "lifecycle"
            | "history"
            | crate::cards::deletion::PURGE_BOUNDARY
            | crate::recovery_flags::CONFLICT
    ) || key.strip_prefix("column:").is_some_and(valid_id)
        || key.strip_prefix("card:").is_some_and(valid_id)
        || key.strip_prefix("tag:").is_some_and(valid_id)
}
pub(crate) fn object(graph: &Automerge, column: &str) -> StorageResult<ObjId> {
    let values = graph.get_all(ROOT, key(column))?;
    if values.is_empty() {
        return Err(CommandError {
            code: ErrorCode::NotFound,
        }
        .into());
    }
    if values.len() != 1 || values[0].0 != automerge::Value::Object(ObjType::Map) {
        return Err(invalid());
    }
    Ok(values[0].1.clone())
}
pub(crate) fn strings(graph: &Automerge, object: &ObjId, key: &str) -> StorageResult<Vec<String>> {
    let mut values = graph
        .get_all(object, key)?
        .into_iter()
        .map(|(v, _)| v.as_str().map(str::to_owned).ok_or_else(invalid))
        .collect::<StorageResult<Vec<_>>>()?;
    if values.is_empty() {
        return Err(invalid());
    }
    values.sort();
    values.dedup();
    Ok(values)
}

fn known_content(graph: &Automerge, index: &SpaceIndex) -> bool {
    !index.has_unknown_roots() || graph.keys(ROOT).all(|key| known_root(&key))
}

struct ColumnHeader {
    object: ObjId,
    names: Vec<String>,
    lifecycle: Vec<String>,
    positions: Vec<zedone_core::ordering::Rank>,
    inherited: bool,
    digest: [u8; 32],
}

fn build_snapshot(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    column: &str,
    members: &[&CardSnapshot],
    include_contents: bool,
    header: ColumnHeader,
) -> StorageResult<(ColumnSnapshot, bool)> {
    let unknown_digest = index.unknown_digest();
    let space_known_content = known_content(graph, index);
    let ColumnHeader {
        object,
        names,
        lifecycle,
        positions,
        inherited,
        digest: col_digest,
    } = header;
    let active = lifecycle == ["active"];
    let concurrent = lifecycle.len() != 1;
    let lifecycle_has_active =
        active || concurrent && lifecycle.iter().any(|value| value == "active");
    let deletion_groups: Vec<_> = lifecycle.into_iter().filter(|s| s != "active").collect();
    let supported = space_known_content
        && graph.keys(&object).all(|k| {
            matches!(
                k.as_str(),
                "format"
                    | "name"
                    | "lifecycle"
                    | "position"
                    | crate::cards::deletion::PURGE_BOUNDARY
                    | crate::recovery_flags::CONFLICT
            )
        });
    let empty = supported
        && !members
            .iter()
            .any(|card| card.columns.iter().any(|id| id == column));
    let purge_conflict = deletion_groups.iter().any(|value| value == "purged");
    if purge_conflict && !lifecycle_has_active && members.is_empty() {
        return Err(CommandError {
            code: ErrorCode::NotFound,
        }
        .into());
    }
    let restored_conflict = crate::recovery_flags::active_indexed(
        graph,
        index,
        &object,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    let state = if restored_conflict {
        SpaceState::Conflicted
    } else if active {
        SpaceState::Active
    } else if purge_conflict
        || concurrent
        || !inherited
            && crate::cards::deletion::has_independent_column_change(
                graph, index, &object, members,
            )?
    {
        SpaceState::Conflicted
    } else {
        SpaceState::Trashed
    };
    let version = if let Some(card_roots) = index.column_membership_roots(column) {
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.column-members.v1");
        hasher.update(col_digest);
        hasher.update(unknown_digest);
        hasher.update((card_roots.len() as u64).to_le_bytes());
        for root in card_roots {
            hasher.update((root.len() as u64).to_le_bytes());
            hasher.update(root.as_bytes());
            let d = index.domain_root_digest(root).unwrap_or([0u8; 32]);
            hasher.update(d);
        }
        hasher.update((members.len() as u64).to_le_bytes());
        for c in members {
            hasher.update((c.card.len() as u64).to_le_bytes());
            hasher.update(c.card.as_bytes());
            hasher.update(c.version.0);
        }
        let digest: [u8; 32] = hasher.finalize().into();
        state_version(&("column.v1", space, column), &digest)?
    } else {
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.column.v1");
        hasher.update(col_digest);
        hasher.update(unknown_digest);
        let digest: [u8; 32] = hasher.finalize().into();
        state_version(&("column.v1", space, column), &digest)?
    };
    let version = if state == SpaceState::Conflicted {
        state_version(
            &("column.deletion.v1", space, column),
            &(version, &deletion_groups),
        )?
    } else {
        version
    };
    let contents = if supported && include_contents {
        Some(members.iter().map(|card| (*card).clone()).collect())
    } else {
        None
    };
    Ok((
        ColumnSnapshot {
            space: space.into(),
            column: column.into(),
            names,
            state,
            deletion_groups,
            positions,
            empty,
            contents,
            version,
        },
        supported,
    ))
}

pub(crate) fn validate_column(
    graph: &Automerge,
    index: &SpaceIndex,
    column: &str,
) -> StorageResult<()> {
    if !valid_id(column) {
        return Err(invalid());
    }
    let header = read_header(graph, index, column)?;
    index.domain_root_digest(&key(column)).ok_or_else(invalid)?;
    let _ = crate::recovery_flags::active_indexed(
        graph,
        index,
        &header.object,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    Ok(())
}

fn read_header(graph: &Automerge, index: &SpaceIndex, column: &str) -> StorageResult<ColumnHeader> {
    let object = object(graph, column)?;
    if strings(graph, &object, "format")? != ["zedone.column.v1"] {
        return Err(invalid());
    }
    let names = strings(graph, &object, "name")?;
    let mut lifecycle = strings(graph, &object, "lifecycle")?;
    if lifecycle
        .iter()
        .any(|s| s != "active" && s != "purged" && !valid_group(s))
    {
        return Err(invalid());
    }
    let late_arrival = lifecycle == ["active"]
        && crate::cards::deletion::activated_across_purge(graph, index, &object, &ROOT)?;
    if late_arrival {
        lifecycle.push("purged".into());
    }
    let positions = crate::ordering::ranks(graph, &object)?;
    let inherited = graph.get_all(ROOT, "lifecycle")?.iter().any(|(value, _)| {
        value
            .as_str()
            .is_some_and(|group| group != "active" && lifecycle.iter().any(|own| own == group))
    });
    Ok(ColumnHeader {
        object,
        names,
        lifecycle,
        positions,
        inherited,
        digest: index.domain_root_digest(&key(column)).unwrap_or([0u8; 32]),
    })
}

fn single_snapshot(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    column: &str,
) -> StorageResult<ColumnSnapshot> {
    index.check_memberships_valid()?;
    let header = read_header(graph, index, column)?;
    let active = header.lifecycle == ["active"];
    let needs_group_scan = !active && !header.inherited;
    let members = if !needs_group_scan {
        let mut list = Vec::new();
        if let Some(roots) = index.column_membership_roots(column) {
            let tags = crate::tags::snapshots(graph, index, space)?;
            for root in roots {
                if let Some(card_id) = root.strip_prefix("card:") {
                    if graph.get_all(ROOT, root)?.is_empty() {
                        continue;
                    }
                    match crate::cards::snapshot(graph, index, space, card_id, &tags) {
                        Ok(card) => {
                            if card.columns.iter().any(|id| id == column) {
                                list.push(card);
                            }
                        }
                        Err(StorageError::Rejected(CommandError {
                            code: ErrorCode::NotFound,
                        })) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        list
    } else {
        let all_cards = crate::cards::snapshots(graph, index, space)?;
        let deletion_groups: Vec<&str> = header
            .lifecycle
            .iter()
            .map(String::as_str)
            .filter(|s| *s != "active")
            .collect();
        all_cards
            .into_iter()
            .filter(|c| {
                c.columns.iter().any(|id| id == column)
                    || c.deletion_groups
                        .iter()
                        .any(|group| group != "purged" && deletion_groups.contains(&group.as_str()))
            })
            .collect()
    };
    let (mut snap, supported) = {
        let refs: Vec<&CardSnapshot> = members.iter().collect();
        build_snapshot(graph, index, space, column, &refs, false, header)?
    };
    if supported {
        snap.contents = Some(members);
    }
    Ok(snap)
}

pub(crate) fn column_state_indexed(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    column: &str,
) -> StorageResult<SpaceState> {
    let header = read_header(graph, index, column)?;
    let restored_conflict = crate::recovery_flags::active_indexed(
        graph,
        index,
        &header.object,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    if restored_conflict {
        return Ok(SpaceState::Conflicted);
    }
    if header.lifecycle == ["active"] {
        return Ok(SpaceState::Active);
    }
    Ok(single_snapshot(graph, index, space, column)?.state)
}

pub(crate) fn snapshots_with_cards_with_contents(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    all_cards: &[CardSnapshot],
    include_contents: bool,
) -> StorageResult<Vec<ColumnSnapshot>> {
    index.check_memberships_valid()?;

    let mut by_column: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut by_group: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, card) in all_cards.iter().enumerate() {
        for col in &card.columns {
            by_column.entry(col.as_str()).or_default().push(idx);
        }
        for group in &card.deletion_groups {
            if group != "purged" {
                by_group.entry(group.as_str()).or_default().push(idx);
            }
        }
    }

    let roots: Vec<String> = if !index.has_unknown_roots() {
        index.column_roots().iter().cloned().collect()
    } else {
        graph.keys(ROOT).collect()
    };

    let mut result = Vec::new();
    for root in roots {
        if let Some(column) = root.strip_prefix("column:") {
            if !valid_id(column) {
                return Err(invalid());
            }
            if !index.has_unknown_roots() && graph.get_all(ROOT, &root)?.is_empty() {
                continue;
            }
            let col_digest = index.domain_root_digest(&root).ok_or_else(invalid)?;
            let mut header = read_header(graph, index, column)?;
            header.digest = col_digest;
            let active = header.lifecycle == ["active"];
            let members: Vec<&CardSnapshot> = if active || header.inherited {
                by_column
                    .get(column)
                    .map(|indices| indices.iter().map(|&i| &all_cards[i]).collect())
                    .unwrap_or_default()
            } else {
                let mut selected: BTreeMap<usize, ()> = BTreeMap::new();
                if let Some(indices) = by_column.get(column) {
                    for &i in indices {
                        selected.insert(i, ());
                    }
                }
                for group in &header.lifecycle {
                    if group != "active"
                        && group != "purged"
                        && let Some(indices) = by_group.get(group.as_str())
                    {
                        for &i in indices {
                            selected.insert(i, ());
                        }
                    }
                }
                selected.into_keys().map(|i| &all_cards[i]).collect()
            };
            match build_snapshot(
                graph,
                index,
                space,
                column,
                &members,
                include_contents,
                header,
            ) {
                Ok((col, _)) => result.push(col),
                Err(StorageError::Rejected(CommandError {
                    code: ErrorCode::NotFound,
                })) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(result)
}

pub(crate) fn snapshots_with_cards(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    all_cards: &[CardSnapshot],
) -> StorageResult<Vec<ColumnSnapshot>> {
    snapshots_with_cards_with_contents(graph, index, space, all_cards, true)
}

pub(crate) fn summaries(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
) -> StorageResult<Vec<ColumnSummary>> {
    index.check_memberships_valid()?;
    let roots: Vec<String> = if !index.has_unknown_roots() {
        index.column_roots().iter().cloned().collect()
    } else {
        graph.keys(ROOT).collect()
    };
    let mut result = Vec::new();
    for root in roots {
        if let Some(column) = root.strip_prefix("column:") {
            if !valid_id(column) {
                return Err(invalid());
            }
            if !index.has_unknown_roots() && graph.get_all(ROOT, &root)?.is_empty() {
                continue;
            }
            let header = read_header(graph, index, column)?;
            if header.lifecycle == ["active"] {
                let restored_conflict = crate::recovery_flags::active_indexed(
                    graph,
                    index,
                    &header.object,
                    crate::recovery_flags::CONFLICT,
                    "lifecycle",
                )?;
                result.push(ColumnSummary {
                    column: column.into(),
                    state: if restored_conflict {
                        SpaceState::Conflicted
                    } else {
                        SpaceState::Active
                    },
                    deletion_groups: Vec::new(),
                    positions: header.positions,
                });
            } else {
                match single_snapshot(graph, index, space, column) {
                    Ok(col) => result.push(ColumnSummary {
                        column: col.column,
                        state: col.state,
                        deletion_groups: col.deletion_groups,
                        positions: col.positions,
                    }),
                    Err(StorageError::Rejected(CommandError {
                        code: ErrorCode::NotFound,
                    })) => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(result)
}

pub(crate) fn snapshots(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
) -> StorageResult<Vec<ColumnSnapshot>> {
    let cards = crate::cards::snapshots(graph, index, space)?;
    snapshots_with_cards(graph, index, space, &cards)
}

impl ColumnStore for WriteContext<'_> {
    fn create_column(
        &mut self,
        space: &str,
        column: &str,
        name: &str,
    ) -> CommandResult<ColumnSnapshot> {
        let result = (|| -> StorageResult<_> {
            let (graph, index) = self.read().space(space)?;
            if !graph.get_all(ROOT, key(column))?.is_empty() || index.has_domain_root(&key(column))
            {
                return Err(CommandError {
                    code: ErrorCode::StaleState,
                }
                .into());
            }
            let roots: Vec<String> = if !index.has_unknown_roots() {
                index.column_roots().iter().cloned().collect()
            } else {
                graph.keys(ROOT).collect()
            };
            let mut items = Vec::new();
            for root in roots {
                if let Some(col_id) = root.strip_prefix("column:") {
                    if !valid_id(col_id) {
                        return Err(invalid());
                    }
                    if !index.has_unknown_roots() && graph.get_all(ROOT, &root)?.is_empty() {
                        continue;
                    }
                    let header = read_header(graph, index, col_id)?;
                    if header.lifecycle.iter().any(|v| v == "purged")
                        && !header.lifecycle.iter().any(|v| v == "active")
                    {
                        match single_snapshot(graph, index, space, col_id) {
                            Ok(col) => {
                                for rank in col.positions {
                                    items.push((col.column.clone(), rank));
                                }
                            }
                            Err(StorageError::Rejected(CommandError {
                                code: ErrorCode::NotFound,
                            })) => {}
                            Err(error) => return Err(error),
                        }
                    } else {
                        for rank in header.positions {
                            items.push((col_id.to_owned(), rank));
                        }
                    }
                }
            }
            let position = crate::ordering::append(items.into_iter(), column)?;
            self.edit(space, |doc| {
                let object = doc.put_object(ROOT, key(column), ObjType::Map)?;
                doc.put(&object, "format", "zedone.column.v1")?;
                doc.put(&object, "name", name)?;
                doc.put(&object, "lifecycle", "active")?;
                crate::ordering::put_rank(doc, &object, &position)?;
                Ok(())
            })?;
            Ok(self.column_snapshot(space, column)?)
        })();
        Ok(self.checked(result)?)
    }
    fn column_snapshot(&mut self, space: &str, column: &str) -> CommandResult<ColumnSnapshot> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(single_snapshot(graph, index, space, column)?)
    }
    fn column_state(&mut self, space: &str, column: &str) -> CommandResult<SpaceState> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(column_state_indexed(graph, index, space, column)?)
    }
    fn columns(&mut self, space: &str) -> CommandResult<Vec<ColumnSnapshot>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(snapshots(graph, index, space)?)
    }
    fn columns_summary(&mut self, space: &str) -> CommandResult<Vec<ColumnSummary>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(summaries(graph, index, space)?)
    }

    fn rename_column(&mut self, space: &str, column: &str, name: &str) -> CommandResult<()> {
        let object = object(self.read().space(space)?.0, column)?;
        Ok(self.edit(space, |doc| {
            if doc.get_all(&object, "name")?.len() > 1 {
                doc.delete(&object, "name")?;
            }
            doc.put(&object, "name", name)?;
            Ok(())
        })?)
    }
    fn set_column_lifecycle(
        &mut self,
        space: &str,
        column: &str,
        lifecycle: &str,
    ) -> CommandResult<()> {
        let object = object(self.read().space(space)?.0, column)?;
        Ok(self.edit(space, |doc| {
            if doc
                .get_all(&object, "lifecycle")?
                .iter()
                .any(|(value, _)| value.as_str() == Some(lifecycle))
            {
                doc.delete(&object, "lifecycle")?;
            }
            doc.put(&object, "lifecycle", lifecycle)?;
            Ok(())
        })?)
    }
}
