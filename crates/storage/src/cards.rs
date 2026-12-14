use crate::{
    StorageError, StorageResult, WriteContext,
    columns::{object as column_object, strings, valid_id},
    space_index::{ColumnAppendState, SpaceIndex},
    spaces::valid_group,
    state_version,
};
use automerge::{
    Automerge, ObjId, ObjType, ROOT, ReadDoc, ScalarValueRef, ValueRef, legacy::OpId,
    transaction::Transactable,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use zedone_core::{
    cards::{CardHistory, CardSnapshot, CardStore, CardTextVersion, CreateCard, EditCard},
    command::CommandResult,
    error::{CommandError, ErrorCode},
    ordering::{Rank, RankPart},
    spaces::{SpaceState, SpaceStore},
};

pub(crate) mod deletion;
#[cfg(test)]
mod tests;

fn invalid() -> StorageError {
    StorageError::InvalidDatabase
}
fn key(card: &str) -> String {
    format!("card:{card}")
}
pub(crate) fn object(graph: &Automerge, card: &str) -> StorageResult<ObjId> {
    let values = graph.get_all(ROOT, key(card))?;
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
pub(super) fn map(graph: &Automerge, object: &ObjId, field: &str) -> StorageResult<ObjId> {
    let values = graph.get_all(object, field)?;
    if values.len() != 1 || values[0].0 != automerge::Value::Object(ObjType::Map) {
        return Err(invalid());
    }
    Ok(values[0].1.clone())
}
fn registers<T: Ord>(
    graph: &Automerge,
    object: &ObjId,
    field: &str,
    decode: impl Fn(automerge::Value<'_>) -> Option<T>,
) -> StorageResult<Vec<T>> {
    let mut values = graph
        .get_all(object, field)?
        .into_iter()
        .map(|(v, _)| decode(v).ok_or_else(invalid))
        .collect::<StorageResult<Vec<_>>>()?;
    if values.is_empty() {
        return Err(invalid());
    }
    values.sort();
    values.dedup();
    Ok(values)
}
fn card_descriptions(
    graph: &Automerge,
    index: &SpaceIndex,
    object: &ObjId,
) -> StorageResult<Vec<String>> {
    let mut values = graph
        .get_all(object, "description")?
        .into_iter()
        .map(|(v, op)| {
            if let Some(real) = index.live_description(&op) {
                Ok(real.to_owned())
            } else {
                v.as_str().map(str::to_owned).ok_or_else(invalid)
            }
        })
        .collect::<StorageResult<Vec<_>>>()?;
    if values.is_empty() {
        return Err(invalid());
    }
    values.sort();
    values.dedup();
    Ok(values)
}

pub(super) fn history(graph: &Automerge, card: &ObjId) -> StorageResult<Vec<CardTextVersion>> {
    history_with_descriptions(graph, card, &HashMap::new())
}

pub(super) fn history_with_descriptions(
    graph: &Automerge,
    card: &ObjId,
    resolved: &HashMap<OpId, String>,
) -> StorageResult<Vec<CardTextVersion>> {
    let history = map(graph, card, "history")?;
    let mut result = Vec::new();
    for id in graph.keys(&history) {
        let parts: Vec<_> = id.split(':').collect();
        if parts.len() != 2 || !parts.iter().all(|s| valid_id(s)) {
            return Err(invalid());
        }
        let version = map(graph, &history, &id)?;
        if graph
            .keys(&version)
            .any(|k| !matches!(k.as_str(), "title" | "description" | "sequence"))
        {
            return Err(invalid());
        }
        let titles = strings(graph, &version, "title")?;
        let mut descriptions = graph
            .get_all(&version, "description")?
            .into_iter()
            .map(|(v, op)| {
                if let Some(op_id) = crate::document::obj_id_to_op_id(&op)
                    && let Some(real) = resolved.get(&op_id)
                {
                    return Ok(real.clone());
                }
                v.as_str().map(str::to_owned).ok_or_else(invalid)
            })
            .collect::<StorageResult<Vec<_>>>()?;
        if descriptions.is_empty() {
            return Err(invalid());
        }
        descriptions.sort();
        descriptions.dedup();
        let sequences = registers(graph, &version, "sequence", |v| v.as_u64())?;
        if titles.len() != 1
            || descriptions.len() != 1
            || sequences.len() != 1
            || titles[0].trim().is_empty()
        {
            return Err(invalid());
        }
        result.push(CardTextVersion {
            id: id.clone(),
            subject: parts[0].into(),
            sequence: sequences[0],
            title: titles[0].clone(),
            description: descriptions[0].clone(),
        });
    }
    result.sort_by(|a, b| a.sequence.cmp(&b.sequence).then(a.id.cmp(&b.id)));
    Ok(result)
}
fn value_ref_str<'a>(value: &'a ValueRef<'a>) -> Option<&'a str> {
    match value {
        ValueRef::Scalar(ScalarValueRef::Str(text)) => Some(text.as_ref()),
        _ => None,
    }
}

fn value_ref_bool(value: &ValueRef<'_>) -> Option<bool> {
    match value {
        ValueRef::Scalar(ScalarValueRef::Boolean(flag)) => Some(*flag),
        _ => None,
    }
}

fn value_ref_rank(value: &ValueRef<'_>) -> Option<Rank> {
    let rank = match value {
        ValueRef::Scalar(ScalarValueRef::Uint(n)) => Rank::Legacy(*n),
        ValueRef::Scalar(ScalarValueRef::Str(text)) => {
            serde_json::from_str::<Rank>(text.as_ref()).ok()?
        }
        _ => return None,
    };
    rank.valid().then_some(rank)
}

fn snapshot_with_object(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    card: &str,
    object: &ObjId,
    tag_snapshots: &BTreeMap<String, zedone_core::tags::TagSnapshot>,
    known_columns: Option<&HashMap<String, ObjId>>,
) -> StorageResult<CardSnapshot> {
    let mut format_ok = false;
    let mut titles: Option<Vec<String>> = None;
    let mut descriptions: Option<Vec<String>> = None;
    let mut placements = Vec::new();
    let mut column_single: Option<(Option<String>, bool)> = None;
    let mut position_single: Option<(Option<Rank>, bool)> = None;
    let mut completed: Option<Vec<bool>> = None;
    let mut lifecycle: Option<Vec<String>> = None;
    let mut tags_obj: Option<ObjId> = None;
    let mut has_history = false;

    for item in graph.map_range(object, ..) {
        match item.key.as_ref() {
            "format" => {
                if !item.conflict {
                    if value_ref_str(&item.value) != Some("zedone.card.v1") {
                        return Err(invalid());
                    }
                } else if strings(graph, object, "format")? != ["zedone.card.v1"] {
                    return Err(invalid());
                }
                format_ok = true;
            }
            "title" => {
                let list = if !item.conflict {
                    let text = value_ref_str(&item.value).ok_or_else(invalid)?;
                    if text.trim().is_empty() {
                        return Err(invalid());
                    }
                    vec![text.to_owned()]
                } else {
                    let list = strings(graph, object, "title")?;
                    if list.iter().any(|s| s.trim().is_empty()) {
                        return Err(invalid());
                    }
                    list
                };
                titles = Some(list);
            }
            "description" => {
                let list = if !item.conflict {
                    let text = if let Some(real) = index.live_description(&item.id()) {
                        real.to_owned()
                    } else {
                        value_ref_str(&item.value).ok_or_else(invalid)?.to_owned()
                    };
                    vec![text]
                } else {
                    card_descriptions(graph, index, object)?
                };
                descriptions = Some(list);
            }
            "placement" => {
                placements = if !item.conflict {
                    let raw = value_ref_str(&item.value).ok_or_else(invalid)?;
                    vec![crate::ordering::decode_place(raw)?]
                } else {
                    crate::ordering::placements(graph, object)?
                };
            }
            "column" => {
                column_single = Some((
                    (!item.conflict)
                        .then(|| value_ref_str(&item.value).map(str::to_owned))
                        .flatten(),
                    item.conflict,
                ));
            }
            "position" => {
                position_single = Some((
                    (!item.conflict)
                        .then(|| value_ref_rank(&item.value))
                        .flatten(),
                    item.conflict,
                ));
            }
            "completed" => {
                let list = if !item.conflict {
                    vec![value_ref_bool(&item.value).ok_or_else(invalid)?]
                } else {
                    registers(graph, object, "completed", |v| v.as_bool())?
                };
                completed = Some(list);
            }
            "lifecycle" => {
                let list = if !item.conflict {
                    vec![value_ref_str(&item.value).ok_or_else(invalid)?.to_owned()]
                } else {
                    strings(graph, object, "lifecycle")?
                };
                lifecycle = Some(list);
            }
            "tags" => {
                if item.conflict || !matches!(item.value, ValueRef::Object(ObjType::Map)) {
                    return Err(invalid());
                }
                tags_obj = Some(item.id());
            }
            "history" => {
                if item.conflict || !matches!(item.value, ValueRef::Object(ObjType::Map)) {
                    return Err(invalid());
                }
                has_history = true;
            }
            crate::recovery_flags::CONFLICT => {}
            _ => return Err(invalid()),
        }
    }

    if !format_ok || !has_history {
        return Err(invalid());
    }
    let titles = titles.ok_or_else(invalid)?;
    let descriptions = descriptions.ok_or_else(invalid)?;
    let completed = completed.ok_or_else(invalid)?;
    let mut lifecycle = lifecycle.ok_or_else(invalid)?;
    let tags_obj = tags_obj.ok_or_else(invalid)?;

    let (mut columns, mut positions) = if placements.is_empty() {
        let cols = match column_single {
            Some((Some(col), false)) => vec![col],
            Some((_, true)) => strings(graph, object, "column")?,
            _ => return Err(invalid()),
        };
        let ranks = match position_single {
            Some((Some(rank), false)) => vec![rank],
            Some((_, true)) => crate::ordering::ranks(graph, object)?,
            _ => return Err(invalid()),
        };
        (cols, ranks)
    } else {
        (
            placements.iter().map(|p| p.column.clone()).collect(),
            placements.iter().map(|p| p.rank.clone()).collect(),
        )
    };
    if columns.len() > 1 {
        columns.sort();
        columns.dedup();
    }
    if positions.len() > 1 {
        positions.sort_by_key(|r| r.key(card));
        positions.dedup();
    }
    let mut parents = Vec::with_capacity(columns.len());
    for column in &columns {
        if !valid_id(column) {
            return Err(invalid());
        }
        if let Some(known) = known_columns {
            parents.push(known.get(column).cloned().ok_or_else(invalid)?);
        } else {
            parents.push(column_object(graph, column).map_err(|error| match error {
                StorageError::Rejected(CommandError {
                    code: ErrorCode::NotFound,
                }) => invalid(),
                other => other,
            })?);
        }
    }
    let assignments = crate::tags::convergence::merged_assignments_from_map(
        graph,
        index,
        &tags_obj,
        tag_snapshots,
    )?;
    let mut tags = Vec::new();
    let mut tags_conflicted = false;
    let mut has_known_tag = false;
    for (tag, values) in assignments {
        if values.len() > 1 {
            tags_conflicted = true;
        }
        if values.contains(&true) {
            if tag_snapshots.contains_key(&tag) {
                tags_conflicted |=
                    crate::tags::convergence::blocks_card(graph, index, &tag, tag_snapshots)?;
                has_known_tag = true;
            } else {
                tags_conflicted = true;
            }
            tags.push(tag);
        }
    }
    tags.sort();
    if lifecycle
        .iter()
        .any(|s| s != "active" && s != "purged" && !valid_group(s))
    {
        return Err(invalid());
    }
    let stored_purge = lifecycle.iter().any(|value| value == "purged");
    if stored_purge
        && !lifecycle.iter().any(|value| value == "active")
        && !deletion::has_independent_edit(graph, index, object, Some("purged"))?
    {
        return Err(CommandError {
            code: ErrorCode::NotFound,
        }
        .into());
    }
    let mut late_arrival = false;
    if !stored_purge && lifecycle == ["active"] {
        for ancestor in parents.iter().chain(std::iter::once(&ROOT)) {
            if deletion::activated_across_purge(graph, index, object, ancestor)? {
                late_arrival = true;
                lifecycle.push("purged".into());
                break;
            }
        }
    }
    let purge_conflict = stored_purge || late_arrival;
    let restored_conflict = crate::recovery_flags::active_indexed(
        graph,
        index,
        object,
        crate::recovery_flags::CONFLICT,
        "lifecycle",
    )?;
    let deletion_conflict = restored_conflict
        || !purge_conflict
            && (lifecycle.len() > 1
                || (lifecycle[0] != "active"
                    && deletion::has_independent_edit(graph, index, object, None)?))
            && !deletion::has_container_group(graph, index, &lifecycle)?;
    let conflicted = tags_conflicted
        || placements.len() > 1
        || titles.len() != 1
        || descriptions.len() != 1
        || columns.len() != 1
        || positions.len() != 1
        || completed.len() != 1
        || lifecycle.len() != 1
        || purge_conflict
        || deletion_conflict;
    let state = if conflicted {
        SpaceState::Conflicted
    } else if lifecycle[0] == "active" {
        SpaceState::Active
    } else {
        SpaceState::Trashed
    };
    let deletion_groups = lifecycle.into_iter().filter(|s| s != "active").collect();
    let card_digest = index.domain_root_digest(&key(card)).ok_or_else(invalid)?;
    let unknown_digest = index.unknown_digest();
    let version = if has_known_tag {
        let all_tags_digest = index.all_tags_digest();
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.card-tags.v1");
        hasher.update(card_digest);
        hasher.update(unknown_digest);
        hasher.update(all_tags_digest);
        hasher.update((tags.len() as u64).to_le_bytes());
        for tag in &tags {
            hasher.update((tag.len() as u64).to_le_bytes());
            hasher.update(tag.as_bytes());
        }
        let digest: [u8; 32] = hasher.finalize().into();
        state_version(&("card.v1", space, card), &digest)?
    } else {
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.card.v1");
        hasher.update(card_digest);
        hasher.update(unknown_digest);
        let digest: [u8; 32] = hasher.finalize().into();
        state_version(&("card.v1", space, card), &digest)?
    };
    let version = if late_arrival {
        state_version(&("card.purge.v1", space, card), &version)?
    } else {
        version
    };
    Ok(CardSnapshot {
        space: space.into(),
        card: card.into(),
        titles,
        descriptions,
        columns,
        positions,
        completed,
        placements,
        tags,
        state,
        deletion_groups,
        deletion_conflict,
        version,
    })
}

pub(crate) fn snapshot(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    card: &str,
    tag_snapshots: &BTreeMap<String, zedone_core::tags::TagSnapshot>,
) -> StorageResult<CardSnapshot> {
    let object = object(graph, card)?;
    snapshot_with_object(graph, index, space, card, &object, tag_snapshots, None)
}

pub(crate) fn snapshots_with_tags(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    tags: &BTreeMap<String, zedone_core::tags::TagSnapshot>,
) -> StorageResult<Vec<CardSnapshot>> {
    let mut column_objects: HashMap<String, ObjId> = HashMap::new();
    let mut card_entries: Vec<(String, ObjId)> = Vec::with_capacity(index.card_roots().len());
    for item in graph.map_range(ROOT, ..) {
        let root = item.key.as_ref();
        if let Some(column) = root.strip_prefix("column:") {
            if valid_id(column)
                && !item.conflict
                && matches!(item.value, ValueRef::Object(ObjType::Map))
            {
                column_objects.insert(column.to_owned(), item.id());
            }
        } else if let Some(card) = root.strip_prefix("card:") {
            if !valid_id(card)
                || item.conflict
                || !matches!(item.value, ValueRef::Object(ObjType::Map))
            {
                return Err(invalid());
            }
            card_entries.push((card.to_owned(), item.id()));
        }
    }
    let mut result = Vec::with_capacity(card_entries.len());
    for (card, obj) in card_entries {
        match snapshot_with_object(
            graph,
            index,
            space,
            &card,
            &obj,
            tags,
            Some(&column_objects),
        ) {
            Ok(card) => result.push(card),
            Err(StorageError::Rejected(CommandError {
                code: ErrorCode::NotFound,
            })) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(result)
}

pub(crate) fn snapshots(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
) -> StorageResult<Vec<CardSnapshot>> {
    let tags = crate::tags::snapshots(graph, index, space)?;
    snapshots_with_tags(graph, index, space, &tags)
}

pub(crate) fn next_sequence(index: &SpaceIndex, card: &str) -> StorageResult<u64> {
    index.next_history_sequence(card)
}

pub(super) fn append_version(
    doc: &mut automerge::transaction::Transaction<'_>,
    history: &ObjId,
    id: &str,
    sequence: u64,
    title: &str,
    description: &str,
) -> StorageResult<()> {
    let v = doc.put_object(history, id, ObjType::Map)?;
    doc.put(&v, "sequence", sequence)?;
    doc.put(&v, "title", title)?;
    doc.put(&v, "description", description)?;
    Ok(())
}

fn column_append_state(
    graph: &Automerge,
    index: &SpaceIndex,
    column: &str,
) -> StorageResult<ColumnAppendState> {
    index.check_memberships_valid()?;
    if let Some(cached) = index.cached_column_append(column) {
        return Ok(cached);
    }
    let mut all_legacy = true;
    let mut max_legacy: Option<u64> = None;
    let mut max_key: Option<Vec<RankPart>> = None;
    if let Some(roots) = index.column_membership_roots(column) {
        for root in roots {
            let Some(card_id) = root.strip_prefix("card:") else {
                continue;
            };
            if graph.get_all(ROOT, root)?.is_empty() {
                continue;
            }
            let obj = object(graph, card_id)?;
            let lifecycle = strings(graph, &obj, "lifecycle")?;
            let stored_purge = lifecycle.iter().any(|v| v == "purged");
            if stored_purge
                && !lifecycle.iter().any(|v| v == "active")
                && !deletion::has_independent_edit(graph, index, &obj, Some("purged"))?
            {
                continue;
            }
            let placements = crate::ordering::placements(graph, &obj)?;
            let (mut cols, mut positions) = if placements.is_empty() {
                (
                    strings(graph, &obj, "column")?,
                    crate::ordering::ranks(graph, &obj)?,
                )
            } else {
                (
                    placements.iter().map(|p| p.column.clone()).collect(),
                    placements.iter().map(|p| p.rank.clone()).collect(),
                )
            };
            cols.sort();
            cols.dedup();
            if !cols.iter().any(|c| c == column) {
                continue;
            }
            positions.sort_by_key(|r| r.key(card_id));
            positions.dedup();
            for rank in positions {
                match rank {
                    Rank::Legacy(n) => {
                        if all_legacy {
                            max_legacy = Some(max_legacy.map_or(n, |m| m.max(n)));
                        }
                    }
                    Rank::Path(_) => {
                        all_legacy = false;
                    }
                }
                let k = rank.key(card_id);
                if max_key.as_ref().is_none_or(|m| k > *m) {
                    max_key = Some(k);
                }
            }
        }
    }
    let state = ColumnAppendState {
        all_legacy,
        max_legacy,
        max_key,
    };
    index.set_column_append(column, state.clone());
    Ok(state)
}

pub(crate) fn column_last_rank(
    graph: &Automerge,
    index: &SpaceIndex,
    column: &str,
) -> StorageResult<Option<Vec<RankPart>>> {
    Ok(column_append_state(graph, index, column)?.max_key)
}

pub(crate) fn column_active_card_ranks(
    graph: &Automerge,
    index: &SpaceIndex,
    space: &str,
    column: &str,
) -> StorageResult<Vec<(String, Rank)>> {
    index.check_memberships_valid()?;
    if index.has_unknown_roots() {
        let mut items = Vec::new();
        for c in snapshots(graph, index, space)? {
            if c.columns == [column]
                && c.positions.len() == 1
                && c.placements.len() <= 1
                && c.deletion_groups.is_empty()
            {
                items.push((c.card, c.positions[0].clone()));
            }
        }
        return Ok(items);
    }
    let col_obj = column_object(graph, column)?;
    let check_purge = index.has_purge_boundary();
    let mut items = Vec::new();
    if let Some(roots) = index.column_membership_roots(column) {
        for root in roots {
            let Some(card_id) = root.strip_prefix("card:") else {
                continue;
            };
            if graph.get_all(ROOT, root)?.is_empty() {
                continue;
            }
            let obj = object(graph, card_id)?;
            let lifecycle = strings(graph, &obj, "lifecycle")?;
            if lifecycle != ["active"] {
                continue;
            }
            let placements = crate::ordering::placements(graph, &obj)?;
            if placements.len() > 1 {
                continue;
            }
            let (mut cols, mut positions) = if placements.is_empty() {
                (
                    strings(graph, &obj, "column")?,
                    crate::ordering::ranks(graph, &obj)?,
                )
            } else {
                (
                    vec![placements[0].column.clone()],
                    vec![placements[0].rank.clone()],
                )
            };
            cols.sort();
            cols.dedup();
            if cols != [column] {
                continue;
            }
            positions.sort_by_key(|r| r.key(card_id));
            positions.dedup();
            if positions.len() != 1 {
                continue;
            }
            if check_purge
                && (deletion::activated_across_purge(graph, index, &obj, &col_obj)?
                    || deletion::activated_across_purge(graph, index, &obj, &ROOT)?)
            {
                continue;
            }
            items.push((card_id.to_owned(), positions.into_iter().next().unwrap()));
        }
    }
    Ok(items)
}

fn column_append_rank(
    graph: &Automerge,
    index: &SpaceIndex,
    column: &str,
    new_card: &str,
) -> StorageResult<Rank> {
    let state = column_append_state(graph, index, column)?;
    if state.all_legacy
        && let Some(n) = state.max_legacy.map_or(Some(0), |n| n.checked_add(1))
    {
        return Ok(Rank::Legacy(n));
    }
    Ok(Rank::between(state.max_key.as_deref(), None, new_card)?)
}

impl CardStore for WriteContext<'_> {
    fn card_in_container_group(&mut self, card: &CardSnapshot) -> CommandResult<bool> {
        if card.deletion_groups.is_empty() {
            return Ok(false);
        }
        let (graph, index) = self.read().space(&card.space)?;
        Ok(deletion::has_container_group(
            graph,
            index,
            &card.deletion_groups,
        )?)
    }
    fn begin_card_editing(
        &mut self,
        space: &str,
        card: &str,
        subject: &str,
        session: &str,
    ) -> CommandResult<()> {
        Ok(self.start_text_session(space, card, subject, session)?)
    }
    fn autosave_card(
        &mut self,
        p: &zedone_core::card_history::AutosaveCard,
        subject: &str,
        command: &str,
        now_ms: i64,
    ) -> CommandResult<()> {
        Ok(self.save_text_series(p, subject, command, now_ms)?)
    }
    fn finish_card_editing(
        &mut self,
        space: &str,
        card: &str,
        subject: &str,
        session: &str,
    ) -> CommandResult<()> {
        Ok(self.end_text_session(space, card, subject, session)?)
    }
    fn settle_card_history(&mut self, space: &str, card: &str, now_ms: i64) -> CommandResult<()> {
        Ok(self.expire_text_series(space, card, now_ms)?)
    }
    fn restore_card_text(
        &mut self,
        space: &str,
        card: &str,
        version: &str,
        subject: &str,
        command: &str,
    ) -> CommandResult<()> {
        Ok(self.restore_text_version(space, card, version, subject, command)?)
    }
    fn create_card(
        &mut self,
        p: &CreateCard,
        subject: &str,
        command: &str,
    ) -> CommandResult<CardSnapshot> {
        let result = (|| -> StorageResult<_> {
            let (graph, index) = self.read().space(&p.space)?;
            if !graph.get_all(ROOT, key(&p.card))?.is_empty()
                || index.has_domain_root(&key(&p.card))
            {
                return Err(CommandError {
                    code: ErrorCode::StaleState,
                }
                .into());
            }
            let position = column_append_rank(graph, index, &p.column, &p.card)?;
            self.edit(&p.space, |doc| {
                let object = doc.put_object(ROOT, key(&p.card), ObjType::Map)?;
                doc.put(&object, "format", "zedone.card.v1")?;
                doc.put(&object, "title", p.title.as_str())?;
                doc.put(&object, "description", p.description.as_str())?;
                doc.put(&object, "column", p.column.as_str())?;
                crate::ordering::put_rank(doc, &object, &position)?;
                doc.put(&object, "completed", false)?;
                doc.put_object(&object, "tags", ObjType::Map)?;
                doc.put(&object, "lifecycle", "active")?;
                let history = doc.put_object(&object, "history", ObjType::Map)?;
                append_version(
                    doc,
                    &history,
                    &format!("{subject}:{command}"),
                    0,
                    &p.title,
                    &p.description,
                )
            })?;
            Ok(self.card_snapshot(&p.space, &p.card)?)
        })();
        Ok(self.checked(result)?)
    }
    fn card_snapshot(&mut self, space: &str, card: &str) -> CommandResult<CardSnapshot> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        let tags = crate::tags::snapshots(graph, index, space)?;
        Ok(snapshot(graph, index, space, card, &tags)?)
    }
    fn cards(&mut self, space: &str) -> CommandResult<Vec<CardSnapshot>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(snapshots(graph, index, space)?)
    }
    fn search_cards_in_space(
        &mut self,
        space: &str,
        needle: &str,
    ) -> CommandResult<Vec<CardSnapshot>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        if index.has_unknown_roots() || needle.is_empty() {
            let all = snapshots(graph, index, space)?;
            if needle.is_empty() {
                return Ok(all);
            }
            return Ok(all
                .into_iter()
                .filter(|card| {
                    card.titles
                        .iter()
                        .chain(&card.descriptions)
                        .any(|value| zedone_core::text::contains_comparison_key(value, needle))
                })
                .collect());
        }
        let mut tags: Option<BTreeMap<String, zedone_core::tags::TagSnapshot>> = None;
        let mut result = Vec::new();
        for root in index.card_roots() {
            let Some(card) = root.strip_prefix("card:") else {
                continue;
            };
            if graph
                .get_all(ROOT, root)
                .map_err(StorageError::from)?
                .is_empty()
            {
                continue;
            }
            let obj = object(graph, card)?;
            let mut matched = false;
            for (value, _) in graph.get_all(&obj, "title").map_err(StorageError::from)? {
                let text = value.as_str().ok_or_else(invalid)?;
                if zedone_core::text::contains_comparison_key(text, needle) {
                    matched = true;
                    break;
                }
            }
            if !matched {
                for (value, op) in graph
                    .get_all(&obj, "description")
                    .map_err(StorageError::from)?
                {
                    let text = if let Some(real) = index.live_description(&op) {
                        real
                    } else {
                        value.as_str().ok_or_else(invalid)?
                    };
                    if zedone_core::text::contains_comparison_key(text, needle) {
                        matched = true;
                        break;
                    }
                }
            }
            if !matched {
                continue;
            }
            let tag_map = match &tags {
                Some(map) => map,
                None => tags.insert(crate::tags::snapshots(graph, index, space)?),
            };
            match snapshot(graph, index, space, card, tag_map) {
                Ok(card) => result.push(card),
                Err(StorageError::Rejected(CommandError {
                    code: ErrorCode::NotFound,
                })) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(result)
    }
    fn card_history(&mut self, space: &str, card: &str) -> CommandResult<CardHistory> {
        self.card_snapshot(space, card)?;
        Ok(self.card_histories(space, &[card.into()])?.remove(0))
    }
    fn card_histories(&mut self, space: &str, cards: &[String]) -> CommandResult<Vec<CardHistory>> {
        self.space_state(space)?;
        let resolved = self.read().history_descriptions_for_cards(space, cards)?;
        let (graph, index) = self.read().space(space)?;
        cards
            .iter()
            .map(|card| {
                let object = object(graph, card)?;
                let digest = index.history_root_digest(&key(card)).ok_or_else(invalid)?;
                Ok(CardHistory {
                    space: space.into(),
                    card: card.clone(),
                    versions: history_with_descriptions(graph, &object, &resolved)?,
                    next: None,
                    version: state_version(&("card.history.v1", space, card), &digest)?,
                })
            })
            .collect()
    }
    fn edit_card(&mut self, p: &EditCard, subject: &str, command: &str) -> CommandResult<()> {
        let result = (|| -> StorageResult<_> {
            let before = self.card_snapshot(&p.space, &p.card)?;
            if before.titles == [p.title.as_str()]
                && before.descriptions == [p.description.as_str()]
            {
                return Ok(());
            }
            self.finish_pending_text(&p.space, &p.card)?;
            let (graph, index) = self.read().space(&p.space)?;
            let object = object(graph, &p.card)?;
            let sequence = next_sequence(index, &p.card)?;
            let history = map(graph, &object, "history")?;
            self.edit(&p.space, |doc| {
                if before.titles.len() > 1 {
                    doc.delete(&object, "title")?;
                }
                if before.descriptions.len() > 1 {
                    doc.delete(&object, "description")?;
                }
                doc.put(&object, "title", p.title.as_str())?;
                doc.put(&object, "description", p.description.as_str())?;
                append_version(
                    doc,
                    &history,
                    &format!("{subject}:{command}"),
                    sequence,
                    &p.title,
                    &p.description,
                )
            })
        })();
        Ok(self.checked(result)?)
    }
    fn set_card_completed(
        &mut self,
        space: &str,
        card: &str,
        completed: bool,
    ) -> CommandResult<()> {
        let object = object(self.read().space(space)?.0, card)?;
        Ok(self.edit(space, |doc| {
            doc.put(&object, "completed", completed)?;
            Ok(())
        })?)
    }
    fn set_card_lifecycle(
        &mut self,
        space: &str,
        card: &str,
        lifecycle: &str,
    ) -> CommandResult<()> {
        self.finish_pending_text(space, card)?;
        let deletion = self
            .connection()
            .execute(
                "DELETE FROM card_editing WHERE space = ?1 AND card = ?2",
                (space, card),
            )
            .map_err(StorageError::from);
        self.checked(deletion)?;
        let object = object(self.read().space(space)?.0, card)?;
        Ok(self.edit(space, |doc| {
            if doc
                .get_all(&object, "lifecycle")?
                .iter()
                .all(|(value, _)| value.as_str() == Some(lifecycle))
            {
                doc.delete(&object, "lifecycle")?;
            }
            doc.put(&object, "lifecycle", lifecycle)?;
            Ok(())
        })?)
    }
    fn apply_lifecycles(
        &mut self,
        space: &str,
        cards: &[(&str, &str)],
        columns: &[(&str, &str)],
        space_lifecycle: Option<&str>,
    ) -> CommandResult<()> {
        let result = (|| -> StorageResult<()> {
            if !cards.is_empty() {
                let editing: HashSet<String> = self
                    .connection()
                    .prepare("SELECT card FROM card_editing WHERE space = ?1")?
                    .query_map([space], |r| r.get::<_, String>(0))?
                    .collect::<Result<_, _>>()?;
                if !editing.is_empty() {
                    for &(card, _) in cards {
                        if editing.contains(card) {
                            self.finish_pending_text(space, card)?;
                            self.connection().execute(
                                "DELETE FROM card_editing WHERE space = ?1 AND card = ?2",
                                (space, card),
                            )?;
                        }
                    }
                }
            }
            let (card_objs, col_objs) = {
                let (graph, _) = self.read().space(space)?;
                let card_objs = cards
                    .iter()
                    .map(|&(card, lifecycle)| Ok((object(graph, card)?, lifecycle)))
                    .collect::<StorageResult<Vec<_>>>()?;
                let col_objs = columns
                    .iter()
                    .map(|&(column, lifecycle)| Ok((column_object(graph, column)?, lifecycle)))
                    .collect::<StorageResult<Vec<_>>>()?;
                (card_objs, col_objs)
            };
            if card_objs.is_empty() && col_objs.is_empty() && space_lifecycle.is_none() {
                return Ok(());
            }
            self.edit(space, |doc| {
                for (obj, lifecycle) in &card_objs {
                    if doc
                        .get_all(obj, "lifecycle")?
                        .iter()
                        .all(|(value, _)| value.as_str() == Some(*lifecycle))
                    {
                        doc.delete(obj, "lifecycle")?;
                    }
                    doc.put(obj, "lifecycle", *lifecycle)?;
                }
                for (obj, lifecycle) in &col_objs {
                    if doc
                        .get_all(obj, "lifecycle")?
                        .iter()
                        .any(|(value, _)| value.as_str() == Some(*lifecycle))
                    {
                        doc.delete(obj, "lifecycle")?;
                    }
                    doc.put(obj, "lifecycle", *lifecycle)?;
                }
                if let Some(lifecycle) = space_lifecycle {
                    if doc
                        .get_all(ROOT, "lifecycle")?
                        .iter()
                        .any(|(value, _)| value.as_str() == Some(lifecycle))
                    {
                        doc.delete(ROOT, "lifecycle")?;
                    }
                    doc.put(ROOT, "lifecycle", lifecycle)?;
                }
                Ok(())
            })
        })();
        Ok(self.checked(result)?)
    }
}
