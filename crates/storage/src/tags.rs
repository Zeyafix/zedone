use crate::{
    StorageError, StorageResult, WriteContext,
    columns::{strings, valid_id},
    space_index::SpaceIndex,
    state_version,
};
use automerge::{
    Automerge, ObjId, ObjType, ROOT, ReadDoc, ScalarValueRef, ValueRef, transaction::Transactable,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use zedone_core::{
    cards::CardStore,
    command::CommandResult,
    error::{CommandError, ErrorCode},
    spaces::SpaceStore,
    tags::{CreateTag, SetCardTag, TagSnapshot, TagState, TagStore, name_key},
};

pub(crate) mod convergence;
mod name_groups;
#[cfg(test)]
mod tests;

fn invalid() -> StorageError {
    StorageError::InvalidDatabase
}
fn key(tag: &str) -> String {
    format!("tag:{tag}")
}
fn object(graph: &Automerge, tag: &str) -> StorageResult<ObjId> {
    let values = graph.get_all(ROOT, key(tag))?;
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

pub(crate) fn assignments_from_map(
    graph: &Automerge,
    map: &ObjId,
) -> StorageResult<BTreeMap<String, Vec<bool>>> {
    let mut result = BTreeMap::new();
    for item in graph.map_range(map, ..) {
        let tag = item.key.as_ref();
        if !valid_id(tag) {
            return Err(invalid());
        }
        let values = if !item.conflict {
            let value = match &item.value {
                ValueRef::Scalar(ScalarValueRef::Boolean(flag)) => *flag,
                _ => return Err(invalid()),
            };
            vec![value]
        } else {
            let mut values = graph
                .get_all(map, tag)?
                .into_iter()
                .map(|(v, _)| v.as_bool().ok_or_else(invalid))
                .collect::<StorageResult<Vec<_>>>()?;
            if values.is_empty() {
                return Err(invalid());
            }
            values.sort();
            values.dedup();
            values
        };
        result.insert(tag.to_owned(), values);
    }
    Ok(result)
}

pub(crate) fn assignments(
    graph: &Automerge,
    card: &ObjId,
) -> StorageResult<(ObjId, BTreeMap<String, Vec<bool>>)> {
    let map = graph.get_all(card, "tags")?;
    if map.len() != 1 || map[0].0 != automerge::Value::Object(ObjType::Map) {
        return Err(invalid());
    }
    let map = map[0].1.clone();
    let result = assignments_from_map(graph, &map)?;
    Ok((map, result))
}
fn deleted(graph: &Automerge, object: &ObjId) -> StorageResult<Vec<bool>> {
    let mut values = graph
        .get_all(object, "deleted")?
        .into_iter()
        .map(|(v, _)| v.as_bool().ok_or_else(invalid))
        .collect::<StorageResult<Vec<_>>>()?;
    if values.is_empty() {
        return Err(invalid());
    }
    values.sort();
    values.dedup();
    Ok(values)
}
fn raw(graph: &Automerge, tag: &str) -> StorageResult<()> {
    let object = object(graph, tag)?;
    if strings(graph, &object, "format")? != ["zedone.tag.v1"]
        || graph.keys(&object).any(|k| {
            !matches!(
                k.as_str(),
                "format"
                    | "name"
                    | "deleted"
                    | crate::recovery_flags::CONFLICT
                    | crate::recovery_flags::RETIRED_TAG
            )
        })
    {
        return Err(invalid());
    }
    let names = strings(graph, &object, "name")?;
    if names.iter().any(|n| n.trim().is_empty()) {
        return Err(invalid());
    }
    deleted(graph, &object)?;
    Ok(())
}

pub(crate) fn snapshots(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
) -> StorageResult<BTreeMap<String, TagSnapshot>> {
    if !index.has_tags() && !index.has_unknown_roots() {
        return Ok(BTreeMap::new());
    }
    let groups = convergence::groups(graph, index)?;
    if groups.is_empty() {
        return Ok(BTreeMap::new());
    }
    let name_groups = name_groups::groups(graph, index, &groups)?;
    let unknown_digest = index.unknown_digest();
    let all_tags_digest = index.all_tags_digest();
    let mut result = BTreeMap::new();
    for raw in &groups {
        let tag = &raw.ids[0];
        let collision = raw.deleted != [true]
            && groups.iter().any(|other| {
                other.ids[0] != *tag
                    && other.deleted != [true]
                    && raw
                        .names
                        .iter()
                        .any(|n| other.names.iter().any(|m| name_key(n) == name_key(m)))
            });
        let state = if raw.deleted == [true] {
            TagState::Deleted
        } else if raw.names.len() != 1 || raw.deleted.len() != 1 || collision || raw.ambiguous {
            TagState::Conflicted
        } else {
            TagState::Active
        };
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.tag-state.v1");
        hasher.update((raw.ids.len() as u64).to_le_bytes());
        for id in &raw.ids {
            hasher.update((id.len() as u64).to_le_bytes());
            hasher.update(id.as_bytes());
            let d = index.domain_root_digest(&key(id)).ok_or_else(invalid)?;
            hasher.update(d);
            if let Some(cards) = index.card_tag_links(id) {
                hasher.update((cards.len() as u64).to_le_bytes());
                for (card_root, ops) in cards {
                    hasher.update((card_root.len() as u64).to_le_bytes());
                    hasher.update(card_root.as_bytes());
                    hasher.update(ops.digest());
                }
            } else {
                hasher.update(0u64.to_le_bytes());
            }
        }
        hasher.update(unknown_digest);
        hasher.update(all_tags_digest);
        let state_digest: [u8; 32] = hasher.finalize().into();
        let version = state_version(&("tag.v1", space, tag), &state_digest)?;
        let snapshot = TagSnapshot {
            space: space.into(),
            tag: tag.clone(),
            names: raw.names.clone(),
            state,
            deletion_conflict: raw.deleted == [false, true],
            name_group: name_groups
                .get(tag)
                .filter(|ids| ids.len() > 1 || raw.names.len() > 1)
                .cloned()
                .unwrap_or_default(),
            version,
        };
        for id in &raw.ids {
            result.insert(id.clone(), snapshot.clone());
        }
    }
    let blocked: BTreeSet<_> = result
        .values()
        .filter(|t| t.state == TagState::Conflicted)
        .flat_map(|t| t.name_group.iter().cloned())
        .collect();
    for snapshot in result.values_mut() {
        if blocked.contains(&snapshot.tag) {
            snapshot.state = TagState::Conflicted;
        }
    }
    Ok(result)
}

impl TagStore for WriteContext<'_> {
    fn resolve_tag_deletion(&mut self, space: &str, tag: &str, keep: bool) -> CommandResult<()> {
        let (graph, index) = self.read().space(space)?;
        let objects = convergence::aliases(graph, index, tag)?
            .iter()
            .map(|id| object(graph, id))
            .collect::<StorageResult<Vec<_>>>()?;
        Ok(self.edit(space, |doc| {
            for object in objects {
                doc.delete(&object, "deleted")?;
                doc.put(&object, "deleted", !keep)?;
            }
            Ok(())
        })?)
    }
    fn tag_name_group(&mut self, space: &str, tag: &str) -> CommandResult<Vec<TagSnapshot>> {
        let snapshot = self.tag_snapshot(space, tag)?;
        let (graph, index) = self.read().space(space)?;
        let groups = convergence::groups(graph, index)?;
        if snapshot.name_group.is_empty()
            || groups
                .iter()
                .any(|g| snapshot.name_group.contains(&g.ids[0]) && g.deleted != [false])
        {
            return Err(CommandError {
                code: ErrorCode::Conflict,
            });
        }
        let snapshots = snapshots(graph, index, space)?;
        Ok(snapshot
            .name_group
            .iter()
            .map(|id| snapshots.get(id).cloned().ok_or_else(invalid))
            .collect::<StorageResult<_>>()?)
    }
    fn resolve_tag_names(
        &mut self,
        space: &str,
        names: &[zedone_core::tag_names::TagNameChoice],
    ) -> CommandResult<()> {
        let (graph, index) = self.read().space(space)?;
        let objects = names
            .iter()
            .map(|n| {
                convergence::aliases(graph, index, &n.tag)?
                    .iter()
                    .map(|id| object(graph, id))
                    .collect::<StorageResult<Vec<_>>>()
            })
            .collect::<StorageResult<Vec<_>>>()?;
        Ok(self.edit(space, |doc| {
            for (choice, aliases) in names.iter().zip(objects) {
                for object in aliases {
                    doc.delete(&object, "name")?;
                    doc.put(&object, "name", choice.name.as_str())?;
                }
            }
            Ok(())
        })?)
    }
    fn card_tag_assignments(
        &mut self,
        space: &str,
        card: &str,
    ) -> CommandResult<Vec<zedone_core::tag_assignments::TagAssignment>> {
        self.card_snapshot(space, card)?;
        let (graph, index) = self.read().space(space)?;
        let tags = snapshots(graph, index, space)?;
        Ok(convergence::merged_assignments(
            graph,
            index,
            &crate::cards::object(graph, card)?,
            &tags,
        )?
        .into_iter()
        .map(|(tag, values)| zedone_core::tag_assignments::TagAssignment { tag, values })
        .collect())
    }
    fn create_tag(&mut self, p: &CreateTag) -> CommandResult<TagSnapshot> {
        let result = (|| -> StorageResult<_> {
            if !self
                .read()
                .space(&p.space)?
                .0
                .get_all(ROOT, key(&p.tag))?
                .is_empty()
            {
                return Err(CommandError {
                    code: ErrorCode::StaleState,
                }
                .into());
            }
            self.edit(&p.space, |doc| {
                let object = doc.put_object(ROOT, key(&p.tag), ObjType::Map)?;
                doc.put(&object, "format", "zedone.tag.v1")?;
                doc.put(&object, "name", p.name.as_str())?;
                doc.put(&object, "deleted", false)?;
                Ok(())
            })?;
            Ok(self.tag_snapshot(&p.space, &p.tag)?)
        })();
        Ok(self.checked(result)?)
    }
    fn tag_snapshot(&mut self, space: &str, tag: &str) -> CommandResult<TagSnapshot> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        object(graph, tag)?;
        Ok(snapshots(graph, index, space)?
            .remove(tag)
            .ok_or_else(invalid)?)
    }
    fn tags(&mut self, space: &str) -> CommandResult<Vec<TagSnapshot>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(snapshots(graph, index, space)?
            .into_iter()
            .filter(|(id, tag)| *id == tag.tag)
            .map(|(_, tag)| tag)
            .collect())
    }
    fn rename_tag(&mut self, space: &str, tag: &str, name: &str) -> CommandResult<()> {
        let (graph, index) = self.read().space(space)?;
        let objects = convergence::aliases(graph, index, tag)?
            .iter()
            .map(|id| object(graph, id))
            .collect::<StorageResult<Vec<_>>>()?;
        Ok(self.edit(space, |doc| {
            for object in objects {
                doc.put(&object, "name", name)?;
            }
            Ok(())
        })?)
    }
    fn delete_tag(&mut self, space: &str, tag: &str) -> CommandResult<()> {
        let result = (|| -> StorageResult<_> {
            let (graph, index) = self.read().space(space)?;
            let aliases = convergence::aliases(graph, index, tag)?;
            let objects = aliases
                .iter()
                .map(|id| object(graph, id))
                .collect::<StorageResult<Vec<_>>>()?;
            let mut candidate_cards = BTreeSet::new();
            if !index.has_unknown_roots() {
                for alias in &aliases {
                    if let Some(cards) = index.card_tag_links(alias) {
                        for root in cards.keys() {
                            candidate_cards.insert(root.clone());
                        }
                    }
                }
            } else {
                for root in graph.keys(ROOT) {
                    if root.starts_with("card:") {
                        candidate_cards.insert(root);
                    }
                }
            }
            let mut maps = Vec::new();
            for root in candidate_cards {
                if let Some(card) = root.strip_prefix("card:") {
                    if graph.get_all(ROOT, &root)?.is_empty() {
                        continue;
                    }
                    let card = crate::cards::object(graph, card)?;
                    let (map, assignments) = assignments(graph, &card)?;
                    if aliases
                        .iter()
                        .any(|id| assignments.get(id).is_some_and(|v| v.contains(&true)))
                    {
                        maps.push(map);
                    }
                }
            }
            self.edit(space, |doc| {
                for map in maps {
                    for alias in &aliases {
                        doc.put(&map, alias.as_str(), false)?;
                    }
                }
                for object in objects {
                    doc.put(&object, "deleted", true)?;
                }
                Ok(())
            })
        })();
        Ok(self.checked(result)?)
    }
    fn set_card_tag(&mut self, p: &SetCardTag) -> CommandResult<()> {
        let (graph, index) = self.read().space(&p.space)?;
        let card = crate::cards::object(graph, &p.card)?;
        let map = assignments(graph, &card)?.0;
        let aliases = convergence::aliases(graph, index, &p.tag)?;
        Ok(self.edit(&p.space, |doc| {
            for alias in aliases {
                doc.delete(&map, alias.as_str())?;
                doc.put(&map, alias, p.present)?;
            }
            Ok(())
        })?)
    }
}
