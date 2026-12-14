use crate::{StorageError, StorageResult, WriteContext, space_index::SpaceIndex, state_version};
use automerge::{
    Automerge, ROOT, ReadDoc,
    legacy::{Key, ObjectId},
    transaction::Transactable,
};
use std::collections::BTreeMap;
use zedone_core::{
    command::CommandResult,
    error::{CommandError, ErrorCode},
    spaces::{SpaceContents, SpaceSnapshot, SpaceState, SpaceStore},
};

pub(crate) mod summary_cache;
#[cfg(test)]
mod tests;

fn invalid() -> StorageError {
    StorageError::InvalidDatabase
}

pub(crate) fn domain_projections(graph: &Automerge) -> StorageResult<BTreeMap<String, [u8; 32]>> {
    Ok(SpaceIndex::from_graph(graph)?.domain_digests_map())
}

fn strings(graph: &Automerge, key: &str) -> StorageResult<Vec<String>> {
    let mut result = graph
        .get_all(ROOT, key)?
        .into_iter()
        .map(|(value, _)| value.as_str().map(str::to_owned).ok_or_else(invalid))
        .collect::<StorageResult<Vec<_>>>()?;
    if result.is_empty() {
        return Err(invalid());
    }
    result.sort();
    result.dedup();
    Ok(result)
}

fn check_independent_space_change(
    graph: &Automerge,
    index: &SpaceIndex,
    lifecycle: &[String],
) -> StorageResult<bool> {
    if lifecycle.len() != 1 || !valid_group(&lifecycle[0]) {
        return Ok(false);
    }
    crate::cards::deletion::has_independent_change(graph, index, &ROOT, None, |change| {
        change.operations.iter().any(|operation| {
            let Key::Map(field) = &operation.key else {
                return false;
            };
            if operation.obj == ObjectId::Root {
                field.as_str() == "name"
                    || operation.obj_type().is_some()
                        && (field.as_str().starts_with("column:")
                            || field.as_str().starts_with("card:")
                            || field.as_str().starts_with("tag:"))
            } else {
                matches!(
                    field.as_str(),
                    "title"
                        | "description"
                        | "completed"
                        | "placement"
                        | "column"
                        | "position"
                        | "name"
                        | "deleted"
                ) || crate::columns::valid_id(field.as_str())
                    && matches!(
                        operation.primitive_value(),
                        Some(automerge::ScalarValue::Boolean(_))
                    )
                    || field.as_str() == "lifecycle"
                        && matches!(
                            operation.primitive_value(),
                            Some(automerge::ScalarValue::Str(value)) if value.as_str() == "active"
                        )
            }
        })
    })
}

pub(crate) fn has_supported_contents(graph: &Automerge, index: &SpaceIndex) -> StorageResult<bool> {
    if strings(graph, "format")? != ["zedone.space.v1"] {
        return Err(invalid());
    }
    strings(graph, "name")?;
    let lifecycle = strings(graph, "lifecycle")?;
    if lifecycle
        .iter()
        .any(|s| s != "active" && s != "purged" && !valid_group(s))
    {
        return Err(invalid());
    }
    Ok(!index.has_unknown_roots() || graph.keys(ROOT).all(|k| crate::columns::known_root(&k)))
}

pub(crate) fn space_state_indexed(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
) -> StorageResult<SpaceState> {
    if strings(graph, "format")? != ["zedone.space.v1"] {
        return Err(invalid());
    }
    strings(graph, "name")?;
    let lifecycle = strings(graph, "lifecycle")?;
    if lifecycle
        .iter()
        .any(|s| s != "active" && s != "purged" && !valid_group(s))
    {
        return Err(invalid());
    }
    let purge_conflict = lifecycle.iter().any(|value| value == "purged");
    if purge_conflict && lifecycle.len() == 1 {
        return Ok(snapshot_indexed_with_column_contents(graph, index, space, false, false)?.state);
    }
    let independent = check_independent_space_change(graph, index, &lifecycle)?;
    let restored_conflict = crate::recovery_flags::active_indexed(
        graph,
        index,
        &ROOT,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    let state = if lifecycle.len() != 1 || independent || purge_conflict || restored_conflict {
        SpaceState::Conflicted
    } else if lifecycle[0] == "active" {
        SpaceState::Active
    } else {
        SpaceState::Trashed
    };
    Ok(state)
}

#[cfg(test)]
pub(crate) fn snapshot(
    graph: &Automerge,
    space: &str,
    include_purged: bool,
) -> StorageResult<SpaceSnapshot> {
    let index = SpaceIndex::from_graph(graph)?;
    snapshot_indexed(graph, &index, space, include_purged)
}

pub(crate) fn snapshot_summary_indexed(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    include_purged: bool,
) -> StorageResult<Option<SpaceSnapshot>> {
    if strings(graph, "format")? != ["zedone.space.v1"] {
        return Err(invalid());
    }
    let names = strings(graph, "name")?;
    let lifecycle = strings(graph, "lifecycle")?;
    if lifecycle
        .iter()
        .any(|s| s != "active" && s != "purged" && !valid_group(s))
    {
        return Err(invalid());
    }
    let purge_conflict = lifecycle.iter().any(|value| value == "purged");
    if !include_purged && purge_conflict && lifecycle.len() == 1 {
        return Ok(None);
    }
    let independent = check_independent_space_change(graph, index, &lifecycle)?;
    let restored_conflict = crate::recovery_flags::active_indexed(
        graph,
        index,
        &ROOT,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    let state = if lifecycle.len() != 1 || independent || purge_conflict || restored_conflict {
        SpaceState::Conflicted
    } else if lifecycle[0] == "active" {
        SpaceState::Active
    } else {
        SpaceState::Trashed
    };
    let deletion_groups = lifecycle.into_iter().filter(|s| s != "active").collect();
    let empty = if index.column_roots().is_empty()
        && index.card_roots().is_empty()
        && index.tag_roots().is_empty()
        && !index.has_unknown_roots()
    {
        true
    } else {
        graph.keys(ROOT).all(|key| {
            matches!(
                key.as_str(),
                "format"
                    | "name"
                    | "lifecycle"
                    | "history"
                    | crate::cards::deletion::PURGE_BOUNDARY
                    | crate::recovery_flags::CONFLICT
            )
        })
    };
    let version = state_version(&("space.v1", space), &index.space_domain_digest())?;
    Ok(Some(SpaceSnapshot {
        space: space.into(),
        names,
        state,
        deletion_groups,
        empty,
        contents: None,
        version,
    }))
}

pub(crate) fn snapshot_indexed(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    include_purged: bool,
) -> StorageResult<SpaceSnapshot> {
    snapshot_indexed_with_column_contents(graph, index, space, include_purged, true)
}

pub(crate) fn snapshot_indexed_with_column_contents(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    include_purged: bool,
    include_column_contents: bool,
) -> StorageResult<SpaceSnapshot> {
    if strings(graph, "format")? != ["zedone.space.v1"] {
        return Err(invalid());
    }
    let names = strings(graph, "name")?;
    let lifecycle = strings(graph, "lifecycle")?;
    if lifecycle
        .iter()
        .any(|s| s != "active" && s != "purged" && !valid_group(s))
    {
        return Err(invalid());
    }
    let independent = check_independent_space_change(graph, index, &lifecycle)?;
    let purge_conflict = lifecycle.iter().any(|value| value == "purged");
    let known =
        !index.has_unknown_roots() || graph.keys(ROOT).all(|k| crate::columns::known_root(&k));
    let contents = if known {
        let tag_map = crate::tags::snapshots(graph, index, space)?;
        let cards = crate::cards::snapshots_with_tags(graph, index, space, &tag_map)?;
        let columns = crate::columns::snapshots_with_cards_with_contents(
            graph,
            index,
            space,
            &cards,
            include_column_contents,
        )?;
        let tags = tag_map
            .into_iter()
            .filter(|(id, tag)| *id == tag.tag)
            .map(|(_, tag)| tag)
            .collect();
        Some(SpaceContents {
            columns,
            cards,
            tags,
        })
    } else {
        None
    };
    if !include_purged
        && purge_conflict
        && lifecycle.len() == 1
        && contents
            .as_ref()
            .is_none_or(|contents| contents.columns.is_empty() && contents.cards.is_empty())
    {
        return Err(CommandError {
            code: ErrorCode::NotFound,
        }
        .into());
    }
    let restored_conflict = crate::recovery_flags::active_indexed(
        graph,
        index,
        &ROOT,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    let state = if lifecycle.len() != 1 || independent || purge_conflict || restored_conflict {
        SpaceState::Conflicted
    } else if lifecycle[0] == "active" {
        SpaceState::Active
    } else {
        SpaceState::Trashed
    };
    let deletion_groups = lifecycle.into_iter().filter(|s| s != "active").collect();
    let empty = if index.column_roots().is_empty()
        && index.card_roots().is_empty()
        && index.tag_roots().is_empty()
        && !index.has_unknown_roots()
    {
        true
    } else {
        graph.keys(ROOT).all(|key| {
            matches!(
                key.as_str(),
                "format"
                    | "name"
                    | "lifecycle"
                    | "history"
                    | crate::cards::deletion::PURGE_BOUNDARY
                    | crate::recovery_flags::CONFLICT
            )
        })
    };
    let version = state_version(&("space.v1", space), &index.space_domain_digest())?;
    Ok(SpaceSnapshot {
        space: space.into(),
        names,
        state,
        deletion_groups,
        empty,
        contents,
        version,
    })
}

pub(crate) fn valid_group(group: &str) -> bool {
    let parts: Vec<_> = group.split(':').collect();
    parts.len() == 3
        && parts[0] == "trash"
        && parts[1..].iter().all(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

impl SpaceStore for WriteContext<'_> {
    fn create_space(
        &mut self,
        space: &str,
        name: &str,
        subject: &str,
    ) -> CommandResult<SpaceSnapshot> {
        let result = (|| -> StorageResult<SpaceSnapshot> {
            let exists: bool = self.connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM documents WHERE space = ?1)",
                [space],
                |r| r.get(0),
            )?;
            if exists {
                return Err(CommandError {
                    code: ErrorCode::StaleState,
                }
                .into());
            }
            self.create_document(space)?;
            self.edit(space, |doc| {
                doc.put(ROOT, "format", "zedone.space.v1")?;
                doc.put(ROOT, "name", name)?;
                doc.put(ROOT, "lifecycle", "active")?;
                Ok(())
            })?;
            self.connection().execute(
                "INSERT INTO access_spaces VALUES (?1, ?2, 1)",
                (subject, space),
            )?;
            Ok(self.space_snapshot(space)?)
        })();
        Ok(self.checked(result)?)
    }

    fn space_snapshot(&mut self, space: &str) -> CommandResult<SpaceSnapshot> {
        let (graph, index) = self.read().space(space)?;
        Ok(snapshot_indexed(graph, index, space, false)?)
    }

    fn space_snapshot_with_column_contents(
        &mut self,
        space: &str,
        include_column_contents: bool,
    ) -> CommandResult<SpaceSnapshot> {
        let (graph, index) = self.read().space(space)?;
        Ok(snapshot_indexed_with_column_contents(
            graph,
            index,
            space,
            false,
            include_column_contents,
        )?)
    }

    fn space_summary(&mut self, space: &str) -> CommandResult<SpaceSnapshot> {
        let (graph, index) = self.read().space(space)?;
        if let Some(summary) = snapshot_summary_indexed(graph, index, space, false)? {
            return Ok(summary);
        }
        let mut full = snapshot_indexed_with_column_contents(graph, index, space, false, false)?;
        full.contents = None;
        Ok(full)
    }

    fn space_state(&mut self, space: &str) -> CommandResult<SpaceState> {
        let (graph, index) = self.read().space(space)?;
        Ok(space_state_indexed(graph, index, space)?)
    }

    fn spaces_for_subject(&mut self, subject: &str) -> CommandResult<Vec<SpaceSnapshot>> {
        self.subject_spaces(subject, false)
    }

    fn spaces_for_subject_with_contents(
        &mut self,
        subject: &str,
        include_contents: bool,
    ) -> CommandResult<Vec<SpaceSnapshot>> {
        if include_contents {
            self.subject_spaces(subject, false)
        } else {
            self.subject_spaces_summary(subject, false)
        }
    }

    fn rename_space(&mut self, space: &str, name: &str) -> CommandResult<()> {
        Ok(self.edit(space, |doc| {
            if doc.get_all(ROOT, "name")?.len() > 1 {
                doc.delete(ROOT, "name")?;
            }
            doc.put(ROOT, "name", name)?;
            Ok(())
        })?)
    }
    fn set_space_lifecycle(&mut self, space: &str, lifecycle: &str) -> CommandResult<()> {
        Ok(self.edit(space, |doc| {
            if doc
                .get_all(ROOT, "lifecycle")?
                .iter()
                .any(|(value, _)| value.as_str() == Some(lifecycle))
            {
                doc.delete(ROOT, "lifecycle")?;
            }
            doc.put(ROOT, "lifecycle", lifecycle)?;
            Ok(())
        })?)
    }
}

impl WriteContext<'_> {
    pub(crate) fn subject_spaces_summary(
        &mut self,
        subject: &str,
        include_purged: bool,
    ) -> CommandResult<Vec<SpaceSnapshot>> {
        let spaces = self
            .connection()
            .prepare("SELECT space FROM access_spaces WHERE subject = ?1 ORDER BY space")
            .map_err(StorageError::from)?
            .query_map([subject], |row| row.get::<_, String>(0))
            .map_err(StorageError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(StorageError::from)?;
        let mut result = Vec::new();
        for space in spaces {
            let mut isolated = WriteContext::new(self.connection(), None);
            let (summary, reader) =
                if let Some((graph, index)) = self.read().cached_space(&space)? {
                    let summary = snapshot_summary_indexed(graph, index, &space, false)?;
                    (summary, self.read())
                } else {
                    let summary = summary_cache::read_or_rebuild(&mut isolated, &space)?;
                    (summary, isolated.read())
                };
            if let Some(snap) = summary {
                result.push(snap);
            } else {
                let snap = {
                    let (graph, index) = reader.space(&space)?;
                    snapshot_indexed_with_column_contents(
                        graph,
                        index,
                        &space,
                        include_purged,
                        false,
                    )
                };
                match snap {
                    Ok(mut space) => {
                        space.contents = None;
                        result.push(space);
                    }
                    Err(StorageError::Rejected(CommandError {
                        code: ErrorCode::NotFound,
                    })) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            self.read().release_document(&space);
        }
        Ok(result)
    }

    pub(crate) fn subject_spaces(
        &mut self,
        subject: &str,
        include_purged: bool,
    ) -> CommandResult<Vec<SpaceSnapshot>> {
        let spaces = self
            .connection()
            .prepare("SELECT space FROM access_spaces WHERE subject = ?1 ORDER BY space")
            .map_err(StorageError::from)?
            .query_map([subject], |row| row.get::<_, String>(0))
            .map_err(StorageError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(StorageError::from)?;
        let mut result = Vec::new();
        for space in spaces {
            let snap = {
                let (graph, index) = self.read().space(&space)?;
                snapshot_indexed(graph, index, &space, include_purged)
            };
            match snap {
                Ok(space) => result.push(space),
                Err(StorageError::Rejected(CommandError {
                    code: ErrorCode::NotFound,
                })) => {}
                Err(error) => return Err(error.into()),
            }
            self.read().release_document(&space);
        }
        Ok(result)
    }
}
