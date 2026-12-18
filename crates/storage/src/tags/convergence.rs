use super::*;
use crate::space_index::SpaceIndex;
use automerge::{ChangeHash, Value};
use std::collections::BTreeSet;
mod lifecycle;

struct Candidate<T> {
    object: ObjId,
    operation: ObjId,
    value: T,
}

fn context(graph: &Automerge, operation: &ObjId) -> StorageResult<Vec<ChangeHash>> {
    let hash = graph.hash_for_opid(operation).ok_or_else(invalid)?;
    Ok(graph
        .get_change_by_hash(&hash)
        .ok_or_else(invalid)?
        .deps()
        .to_vec())
}

fn frontier<T>(
    graph: &Automerge,
    index: &SpaceIndex,
    candidates: Vec<Candidate<T>>,
) -> StorageResult<Vec<Candidate<T>>> {
    if candidates.len() < 2 {
        return Ok(candidates);
    }
    let contexts: Vec<Vec<ChangeHash>> = candidates
        .iter()
        .map(|c| context(graph, &c.operation))
        .collect::<StorageResult<Vec<_>>>()?;
    let hashes: Vec<ChangeHash> = candidates
        .iter()
        .map(|c| graph.hash_for_opid(&c.operation).ok_or_else(invalid))
        .collect::<StorageResult<Vec<_>>>()?;

    let mut exact = true;
    let mut superseded_flags = vec![false; candidates.len()];
    'outer: for (i, &hash) in hashes.iter().enumerate() {
        for ctx in &contexts {
            for &dep in ctx {
                match index.is_ancestor(hash, dep) {
                    Some(true) => {
                        superseded_flags[i] = true;
                        break;
                    }
                    Some(false) => {}
                    None => {
                        exact = false;
                        break 'outer;
                    }
                }
            }
            if superseded_flags[i] {
                break;
            }
        }
    }
    if exact {
        let mut result: Vec<_> = candidates
            .into_iter()
            .zip(superseded_flags)
            .filter_map(|(c, sup)| (!sup).then_some(c))
            .collect();
        result.sort_by_key(|c| c.operation.to_string());
        return Ok(result);
    }

    let unseen = contexts
        .iter()
        .map(|ctx| {
            graph
                .get_changes_meta(ctx)
                .into_iter()
                .map(|change| change.hash)
                .collect::<BTreeSet<_>>()
        })
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    for (candidate, hash) in candidates.into_iter().zip(hashes) {
        let mut superseded = false;
        for unseen in &unseen {
            if !unseen.contains(&hash) {
                superseded = true;
                break;
            }
        }
        if !superseded {
            result.push(candidate);
        }
    }
    result.sort_by_key(|c| c.operation.to_string());
    Ok(result)
}

fn candidates<T>(
    graph: &Automerge,
    index: &SpaceIndex,
    objects: &[ObjId],
    field: &str,
    decode: impl Fn(Value<'_>) -> Option<T>,
) -> StorageResult<Vec<Candidate<T>>> {
    let mut result = Vec::new();
    for object in objects {
        for (value, operation) in graph.get_all(object, field)? {
            result.push(Candidate {
                object: object.clone(),
                operation,
                value: decode(value).ok_or_else(invalid)?,
            });
        }
    }
    frontier(graph, index, result)
}

pub(super) struct Group {
    pub ids: Vec<String>,
    pub names: Vec<String>,
    pub deleted: Vec<bool>,
    pub ambiguous: bool,
    pub bridge: Vec<String>,
}

pub(super) fn groups(graph: &Automerge, index: &SpaceIndex) -> StorageResult<Vec<Group>> {
    if !index.has_tags() && !index.has_unknown_roots() {
        return Ok(Vec::new());
    }
    let mut births = BTreeMap::<String, Vec<(String, ObjId, Vec<ChangeHash>)>>::new();
    let mut retired = Vec::new();
    let roots: Vec<String> = if !index.has_unknown_roots() {
        index.tag_roots().iter().cloned().collect()
    } else {
        graph.keys(ROOT).collect()
    };
    for root in roots {
        if let Some(id) = root.strip_prefix("tag:") {
            if !valid_id(id) {
                return Err(invalid());
            }
            if !index.has_unknown_roots() && graph.get_all(ROOT, &root)?.is_empty() {
                continue;
            }
            raw(graph, id)?;
            let object = object(graph, id)?;
            if crate::recovery_flags::active_indexed(
                graph,
                index,
                &object,
                crate::recovery_flags::RETIRED_TAG,
                "deleted",
            )? && lifecycle::values(graph, index, &[id.into()])? == [true]
            {
                retired.push(Group {
                    ids: vec![id.into()],
                    names: strings(graph, &object, "name")?,
                    deleted: vec![true],
                    ambiguous: false,
                    bridge: Vec::new(),
                });
                continue;
            }
            let hash = graph.hash_for_opid(&object).ok_or_else(invalid)?;
            let initial = graph.get_all_at(&object, "name", &[hash])?;
            if initial.len() != 1 {
                return Err(invalid());
            }
            let name = initial[0].0.as_str().ok_or_else(invalid)?;
            births.entry(name_key(name)).or_default().push((
                id.into(),
                object.clone(),
                context(graph, &object)?,
            ));
        }
    }
    let mut result = retired;
    for mut cohort in births.into_values() {
        cohort.sort_by(|a, b| a.0.cmp(&b.0));
        let mut membership: Vec<usize> = (0..cohort.len()).collect();
        let mut ordered = BTreeSet::new();
        for (i, (left, _, left_context)) in cohort.iter().enumerate() {
            for (j, (right, _, right_context)) in cohort.iter().enumerate().skip(i + 1) {
                let concurrent = graph.hash_for_opid(&cohort[i].1)
                    != graph.hash_for_opid(&cohort[j].1)
                    && graph.get_at(ROOT, key(left), right_context)?.is_none()
                    && graph.get_at(ROOT, key(right), left_context)?.is_none();
                if concurrent {
                    let (from, to) = (
                        membership[i].max(membership[j]),
                        membership[i].min(membership[j]),
                    );
                    for member in &mut membership {
                        if *member == from {
                            *member = to;
                        }
                    }
                } else {
                    ordered.insert((i, j));
                }
            }
        }
        let ambiguous: BTreeSet<_> = ordered
            .into_iter()
            .filter(|(i, j)| membership[*i] == membership[*j])
            .map(|(i, _)| membership[i])
            .collect();
        let mut members = BTreeMap::<usize, Vec<usize>>::new();
        for (i, group) in membership.iter().enumerate() {
            members
                .entry(if ambiguous.contains(group) { i } else { *group })
                .or_default()
                .push(i);
        }
        for indices in members.into_values() {
            let bridge: Vec<_> = if ambiguous.contains(&membership[indices[0]]) {
                cohort
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| membership[*i] == membership[indices[0]])
                    .map(|(_, c)| c.0.clone())
                    .collect()
            } else {
                Vec::new()
            };
            let objects: Vec<_> = indices.iter().map(|i| cohort[*i].1.clone()).collect();
            let names = candidates(graph, index, &objects, "name", |v| {
                v.as_str().map(str::to_owned)
            })?;
            let mut unresolved_bridge = false;
            for name in &names {
                let deps = context(graph, &name.operation)?;
                for id in &bridge {
                    unresolved_bridge |= graph.get_at(ROOT, key(id), &deps)?.is_none();
                }
            }
            let mut unique: Vec<String> = names.iter().map(|c| c.value.clone()).collect();
            if names
                .iter()
                .all(|c| graph.hash_for_opid(&c.operation) == graph.hash_for_opid(&c.object))
            {
                unique.truncate(1);
            } else {
                unique.sort();
                unique.dedup();
            }
            let mut deleted: Vec<_> =
                candidates(graph, index, &objects, "deleted", |v| v.as_bool())?
                    .into_iter()
                    .map(|c| c.value)
                    .collect();
            deleted.sort();
            deleted.dedup();
            result.push(Group {
                ids: indices.iter().map(|i| cohort[*i].0.clone()).collect(),
                names: unique,
                deleted,
                ambiguous: unresolved_bridge,
                bridge,
            });
        }
    }
    for group in &mut result {
        group.deleted = lifecycle::values(graph, index, &group.ids)?;
    }
    let blocked: BTreeSet<_> = result
        .iter()
        .filter(|g| g.deleted != [true] && (g.ambiguous || g.names.len() != 1))
        .flat_map(|g| g.bridge.iter().cloned())
        .collect();
    for group in &mut result {
        group.ambiguous |= group.bridge.iter().any(|id| blocked.contains(id));
    }
    Ok(result)
}

pub(super) fn aliases(
    graph: &Automerge,
    index: &SpaceIndex,
    tag: &str,
) -> StorageResult<Vec<String>> {
    object(graph, tag)?;
    groups(graph, index)?
        .into_iter()
        .find(|g| g.ids.iter().any(|id| id == tag))
        .map(|g| g.ids)
        .ok_or_else(invalid)
}

pub(crate) fn merged_assignments_from_map(
    graph: &Automerge,
    index: &SpaceIndex,
    map: &ObjId,
    tags: &BTreeMap<String, TagSnapshot>,
) -> StorageResult<BTreeMap<String, Vec<bool>>> {
    let assignments = assignments_from_map(graph, map)?;
    if assignments.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut by_tag = BTreeMap::<String, Vec<Candidate<bool>>>::new();
    for alias in assignments.keys() {
        let tag = tags.get(alias).map_or(alias, |t| &t.tag);
        let ids: Vec<_> = tags
            .iter()
            .filter(|(_, t)| t.tag == *tag)
            .map(|(id, _)| id.clone())
            .collect();
        by_tag
            .entry(tag.clone())
            .or_default()
            .extend(lifecycle::links(graph, map, alias, &ids, None)?);
    }
    by_tag
        .into_iter()
        .map(|(tag, values)| {
            let mut values: Vec<_> = frontier(graph, index, values)?
                .into_iter()
                .map(|c| c.value)
                .collect();
            values.sort();
            values.dedup();
            if tags.get(&tag).is_some_and(|t| t.state == TagState::Deleted) {
                values = vec![false];
            }
            Ok((tag, values))
        })
        .collect()
}

pub(crate) fn merged_assignments(
    graph: &Automerge,
    index: &SpaceIndex,
    card: &ObjId,
    tags: &BTreeMap<String, TagSnapshot>,
) -> StorageResult<BTreeMap<String, Vec<bool>>> {
    let map = graph.get_all(card, "tags")?;
    if map.len() != 1 || map[0].0 != automerge::Value::Object(ObjType::Map) {
        return Err(invalid());
    }
    merged_assignments_from_map(graph, index, &map[0].1, tags)
}

pub(crate) fn blocks_card(
    graph: &Automerge,
    index: &SpaceIndex,
    tag: &str,
    tags: &BTreeMap<String, TagSnapshot>,
) -> StorageResult<bool> {
    let ids = tags
        .iter()
        .filter(|(_, snapshot)| snapshot.tag == tag)
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    Ok(lifecycle::values(graph, index, &ids)? == [false, true])
}
