use automerge::{
    Automerge, ObjId, ObjType, ROOT, ReadDoc, ScalarValue, ScalarValueRef, ValueRef,
    legacy::{Change, Key, ObjectId, OpId, OpType},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use zedone_core::ordering::{CardPlacement, Rank};

use super::{StorageResult, invalid};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Root,
    Column,
    Card,
    Tag,
    Assignments,
    History,
    Version,
}

#[derive(Default)]
pub(crate) struct Schema {
    objects: HashMap<ObjectId, Kind>,
    definitions: BTreeSet<(Kind, String)>,
    references: BTreeSet<(Kind, String)>,
    version_desc_seen: HashSet<ObjectId>,
    multi_desc_versions: HashSet<ObjectId>,
    has_retired_tag: bool,
}

impl Schema {
    pub(crate) fn new_collecting() -> Self {
        Self::default()
    }

    pub(crate) fn finish_collection(&mut self) -> StorageResult<()> {
        self.check_references()?;
        self.definitions.clear();
        self.references.clear();
        self.version_desc_seen.clear();
        Ok(())
    }

    pub(crate) fn has_retired_tag(&self) -> bool {
        self.has_retired_tag
    }

    pub(crate) fn is_multi_desc_version(&self, obj: &ObjectId) -> bool {
        self.multi_desc_versions.contains(obj)
    }
}

fn collect_id(value: &str, ids: Option<&mut BTreeSet<String>>) -> StorageResult<()> {
    if !crate::columns::valid_id(value) {
        return Err(invalid());
    }
    if let Some(ids) = ids
        && !ids.contains(value)
    {
        ids.insert(value.to_owned());
    }
    Ok(())
}

fn map_id(value: &str, ids: &BTreeMap<String, String>) -> StorageResult<String> {
    if !crate::columns::valid_id(value) {
        return Err(invalid());
    }
    ids.get(value).cloned().ok_or_else(invalid)
}

fn parse_compound(value: &str, group: bool) -> StorageResult<(&str, &str)> {
    let rest = if group {
        value.strip_prefix("trash:").ok_or_else(invalid)?
    } else {
        value
    };
    let (first, second) = rest.split_once(':').ok_or_else(invalid)?;
    if second.contains(':') || !crate::columns::valid_id(first) || !crate::columns::valid_id(second)
    {
        return Err(invalid());
    }
    Ok((first, second))
}

fn collect_compound(
    value: &str,
    group: bool,
    ids: Option<&mut BTreeSet<String>>,
) -> StorageResult<()> {
    let (_, second) = parse_compound(value, group)?;
    collect_id(second, ids)
}

fn rewrite_compound(
    value: &str,
    group: bool,
    ids: &BTreeMap<String, String>,
) -> StorageResult<String> {
    let (first, second) = parse_compound(value, group)?;
    let mapped = map_id(second, ids)?;
    Ok(format!(
        "{}{}:{}",
        if group { "trash:" } else { "" },
        first,
        mapped
    ))
}

fn collect_rank(value: &Rank, mut ids: Option<&mut BTreeSet<String>>) -> StorageResult<()> {
    if !value.valid() {
        return Err(invalid());
    }
    if let Rank::Path(path) = value {
        for part in path {
            if !part.id.is_empty() {
                collect_id(&part.id, ids.as_deref_mut())?;
            }
        }
    }
    Ok(())
}

fn rewrite_rank(value: &mut Rank, ids: &BTreeMap<String, String>) -> StorageResult<()> {
    if !value.valid() {
        return Err(invalid());
    }
    if let Rank::Path(path) = value {
        for part in path {
            if !part.id.is_empty() {
                part.id = map_id(&part.id, ids)?;
            }
        }
    }
    Ok(())
}

fn unsigned(value: &ScalarValue) -> Option<u64> {
    match value {
        ScalarValue::Uint(value) => Some(*value),
        ScalarValue::Int(value) => u64::try_from(*value).ok(),
        _ => None,
    }
}

impl Schema {
    pub(crate) fn check_references(&self) -> StorageResult<()> {
        if !self.references.is_subset(&self.definitions) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn validate_change(&mut self, change: &Change) -> StorageResult<()> {
        self.collect_inner(change, None)
    }

    pub(crate) fn collect(
        &mut self,
        change: &Change,
        ids: &mut BTreeSet<String>,
    ) -> StorageResult<()> {
        self.collect_inner(change, Some(ids))
    }

    fn collect_inner(
        &mut self,
        change: &Change,
        mut ids: Option<&mut BTreeSet<String>>,
    ) -> StorageResult<()> {
        for (index, op) in change.operations.iter().enumerate() {
            if op.insert {
                return Err(invalid());
            }
            let parent = if op.obj == ObjectId::Root {
                Kind::Root
            } else {
                *self.objects.get(&op.obj).ok_or_else(invalid)?
            };
            let Key::Map(key) = &op.key else {
                return Err(invalid());
            };
            let field = key.as_str();
            let mut child = None;
            match parent {
                Kind::Root => {
                    for (prefix, kind) in [
                        ("column:", Kind::Column),
                        ("card:", Kind::Card),
                        ("tag:", Kind::Tag),
                    ] {
                        if let Some(original) = field.strip_prefix(prefix) {
                            collect_id(original, ids.as_deref_mut())?;
                            child = Some(kind);
                            if matches!(op.action, OpType::Make(ObjType::Map)) {
                                self.definitions.insert((kind, original.into()));
                            }
                            break;
                        }
                    }
                }
                Kind::Card if field == "tags" => child = Some(Kind::Assignments),
                Kind::Card if field == "history" => child = Some(Kind::History),
                Kind::History => {
                    collect_compound(field, false, ids.as_deref_mut())?;
                    child = Some(Kind::Version);
                }
                Kind::Assignments => {
                    collect_id(field, ids.as_deref_mut())?;
                    self.references.insert((Kind::Tag, field.into()));
                }
                _ => {}
            }
            match &op.action {
                OpType::Make(ObjType::Map) if child.is_some() => {
                    let counter = change
                        .start_op
                        .get()
                        .checked_add(index as u64)
                        .ok_or_else(invalid)?;
                    self.objects.insert(
                        ObjectId::Id(OpId::new(counter, &change.actor_id)),
                        child.ok_or_else(invalid)?,
                    );
                }
                OpType::Delete if child.is_some() => {}
                OpType::Put(value) if child.is_none() => {
                    if parent == Kind::Version
                        && field == "description"
                        && !self.version_desc_seen.insert(op.obj.clone())
                    {
                        self.multi_desc_versions.insert(op.obj.clone());
                    }
                    if field == crate::recovery_flags::RETIRED_TAG {
                        self.has_retired_tag = true;
                    }
                    self.collect_scalar(parent, field, value, ids.as_deref_mut())?;
                }
                OpType::Delete if child.is_none() => {
                    if !known(parent, field) {
                        return Err(invalid());
                    }
                }
                _ => return Err(invalid()),
            }
        }
        Ok(())
    }

    pub(crate) fn rewrite(
        &self,
        change: &mut Change,
        ids: &BTreeMap<String, String>,
    ) -> StorageResult<()> {
        for op in &mut change.operations {
            let parent = if op.obj == ObjectId::Root {
                Kind::Root
            } else {
                *self.objects.get(&op.obj).ok_or_else(invalid)?
            };
            let Key::Map(key) = &mut op.key else {
                return Err(invalid());
            };
            let mut child = false;
            match parent {
                Kind::Root => {
                    for prefix in ["column:", "card:", "tag:"] {
                        if let Some(original) = key.as_str().strip_prefix(prefix) {
                            let mapped = map_id(original, ids)?;
                            *key = format!("{prefix}{mapped}").into();
                            child = true;
                            break;
                        }
                    }
                }
                Kind::Card if key.as_str() == "tags" || key.as_str() == "history" => {
                    child = true;
                }
                Kind::History => {
                    let mapped = rewrite_compound(key.as_str(), false, ids)?;
                    *key = mapped.into();
                    child = true;
                }
                Kind::Assignments => {
                    let mapped = map_id(key.as_str(), ids)?;
                    *key = mapped.into();
                }
                _ => {}
            }
            if !child && let OpType::Put(value) = &mut op.action {
                rewrite_scalar(key.as_str(), value, ids)?;
            }
        }
        Ok(())
    }

    fn collect_scalar(
        &mut self,
        parent: Kind,
        field: &str,
        value: &ScalarValue,
        mut ids: Option<&mut BTreeSet<String>>,
    ) -> StorageResult<()> {
        if !known(parent, field) {
            return Err(invalid());
        }
        match field {
            "format" => {
                let expected = match parent {
                    Kind::Root => "zedone.space.v1",
                    Kind::Column => "zedone.column.v1",
                    Kind::Card => "zedone.card.v1",
                    Kind::Tag => "zedone.tag.v1",
                    _ => return Err(invalid()),
                };
                if value.as_str() != Some(expected) {
                    return Err(invalid());
                }
            }
            "name" | "title" if parent != Kind::Assignments => {
                if value.as_str().is_none_or(|s| s.trim().is_empty()) {
                    return Err(invalid());
                }
            }
            "description" if parent != Kind::Assignments => {
                if value.as_str().is_none() {
                    return Err(invalid());
                }
            }
            "lifecycle" => {
                let state = value.as_str().ok_or_else(invalid)?;
                if state != "active" && state != "purged" {
                    collect_compound(state, true, ids)?;
                }
            }
            "column" => {
                let original = value.as_str().ok_or_else(invalid)?;
                self.references.insert((Kind::Column, original.into()));
                collect_id(original, ids)?;
            }
            "position" => {
                if unsigned(value).is_none() {
                    let position: Rank = serde_json::from_str(value.as_str().ok_or_else(invalid)?)
                        .map_err(|_| invalid())?;
                    collect_rank(&position, ids)?;
                }
            }
            "placement" => {
                let place: CardPlacement =
                    serde_json::from_str(value.as_str().ok_or_else(invalid)?)
                        .map_err(|_| invalid())?;
                self.references.insert((Kind::Column, place.column.clone()));
                collect_id(&place.column, ids.as_deref_mut())?;
                collect_rank(&place.rank, ids)?;
            }
            "sequence" => {
                if unsigned(value).is_none() {
                    return Err(invalid());
                }
            }
            "purge_boundary" => {
                if value.as_bool() != Some(true) {
                    return Err(invalid());
                }
            }
            _ => {
                if value.as_bool().is_none() {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }
}

fn rewrite_scalar(
    field: &str,
    value: &mut ScalarValue,
    ids: &BTreeMap<String, String>,
) -> StorageResult<()> {
    match field {
        "lifecycle" => {
            let state = value.as_str().ok_or_else(invalid)?;
            if state != "active" && state != "purged" {
                *value = rewrite_compound(state, true, ids)?.into();
            }
        }
        "column" => {
            let original = value.as_str().ok_or_else(invalid)?;
            *value = map_id(original, ids)?.into();
        }
        "position" => {
            if unsigned(value).is_none() {
                let mut position: Rank = serde_json::from_str(value.as_str().ok_or_else(invalid)?)
                    .map_err(|_| invalid())?;
                rewrite_rank(&mut position, ids)?;
                *value = serde_json::to_string(&position)
                    .map_err(|_| invalid())?
                    .into();
            }
        }
        "placement" => {
            let mut place: CardPlacement =
                serde_json::from_str(value.as_str().ok_or_else(invalid)?).map_err(|_| invalid())?;
            place.column = map_id(&place.column, ids)?;
            rewrite_rank(&mut place.rank, ids)?;
            *value = serde_json::to_string(&place).map_err(|_| invalid())?.into();
        }
        _ => {}
    }
    Ok(())
}

fn known(parent: Kind, field: &str) -> bool {
    match parent {
        Kind::Root => matches!(
            field,
            "format" | "name" | "lifecycle" | "purge_boundary" | "restored_conflict"
        ),
        Kind::Column => matches!(
            field,
            "format" | "name" | "lifecycle" | "position" | "purge_boundary" | "restored_conflict"
        ),
        Kind::Card => matches!(
            field,
            "format"
                | "title"
                | "description"
                | "completed"
                | "lifecycle"
                | "column"
                | "position"
                | "placement"
                | "restored_conflict"
        ),
        Kind::Tag => matches!(
            field,
            "format" | "name" | "deleted" | "restored_conflict" | "retired_by_restore"
        ),
        Kind::Assignments => crate::columns::valid_id(field),
        Kind::Version => matches!(field, "sequence" | "title" | "description"),
        Kind::History => false,
    }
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

fn value_ref_u64(value: &ValueRef<'_>) -> Option<u64> {
    match value {
        ValueRef::Scalar(ScalarValueRef::Uint(n)) => Some(*n),
        ValueRef::Scalar(ScalarValueRef::Int(n)) => u64::try_from(*n).ok(),
        _ => None,
    }
}

fn check_single_or_all_strs(
    graph: &Automerge,
    object: &ObjId,
    key: &str,
    value: &ValueRef<'_>,
    conflict: bool,
    mut check: impl FnMut(&str) -> bool,
) -> StorageResult<()> {
    if !conflict {
        let text = value_ref_str(value).ok_or_else(invalid)?;
        if !check(text) {
            return Err(invalid());
        }
        return Ok(());
    }
    let values = graph.get_all(object, key).map_err(|_| invalid())?;
    if values.is_empty() {
        return Err(invalid());
    }
    for (v, _) in values {
        let text = v.as_str().ok_or_else(invalid)?;
        if !check(text) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn check_single_or_all_bools(
    graph: &Automerge,
    object: &ObjId,
    key: &str,
    value: &ValueRef<'_>,
    conflict: bool,
    require_true: bool,
) -> StorageResult<()> {
    if !conflict {
        let flag = value_ref_bool(value).ok_or_else(invalid)?;
        if require_true && !flag {
            return Err(invalid());
        }
        return Ok(());
    }
    let values = graph.get_all(object, key).map_err(|_| invalid())?;
    if values.is_empty() {
        return Err(invalid());
    }
    for (v, _) in values {
        let flag = v.as_bool().ok_or_else(invalid)?;
        if require_true && !flag {
            return Err(invalid());
        }
    }
    Ok(())
}

fn check_rank_ref(value: &ValueRef<'_>) -> StorageResult<()> {
    if value_ref_u64(value).is_some() {
        return Ok(());
    }
    let text = value_ref_str(value).ok_or_else(invalid)?;
    let rank: Rank = serde_json::from_str(text).map_err(|_| invalid())?;
    if !rank.valid() {
        return Err(invalid());
    }
    Ok(())
}

fn check_single_or_all_ranks(
    graph: &Automerge,
    object: &ObjId,
    key: &str,
    value: &ValueRef<'_>,
    conflict: bool,
) -> StorageResult<()> {
    if !conflict {
        return check_rank_ref(value);
    }
    let values = graph.get_all(object, key).map_err(|_| invalid())?;
    if values.is_empty() {
        return Err(invalid());
    }
    for (v, _) in values {
        crate::ordering::decode_rank(v).map_err(|_| invalid())?;
    }
    Ok(())
}

fn valid_lifecycle_str(state: &str) -> bool {
    state == "active" || state == "purged" || crate::spaces::valid_group(state)
}

fn validate_version(graph: &Automerge, version: &ObjId) -> StorageResult<()> {
    let mut has_title = false;
    let mut has_description = false;
    let mut has_sequence = false;
    for item in graph.map_range(version, ..) {
        match item.key.as_ref() {
            "title" => {
                if !item.conflict {
                    let text = value_ref_str(&item.value).ok_or_else(invalid)?;
                    if text.trim().is_empty() {
                        return Err(invalid());
                    }
                } else {
                    let mut values = graph
                        .get_all(version, "title")
                        .map_err(|_| invalid())?
                        .into_iter()
                        .map(|(v, _)| v.as_str().map(str::to_owned).ok_or_else(invalid))
                        .collect::<StorageResult<Vec<_>>>()?;
                    values.sort();
                    values.dedup();
                    if values.len() != 1 || values[0].trim().is_empty() {
                        return Err(invalid());
                    }
                }
                has_title = true;
            }
            "description" => {
                if !item.conflict {
                    value_ref_str(&item.value).ok_or_else(invalid)?;
                } else {
                    let mut values = graph
                        .get_all(version, "description")
                        .map_err(|_| invalid())?
                        .into_iter()
                        .map(|(v, _)| v.as_str().map(str::to_owned).ok_or_else(invalid))
                        .collect::<StorageResult<Vec<_>>>()?;
                    values.sort();
                    values.dedup();
                    if values.len() != 1 {
                        return Err(invalid());
                    }
                }
                has_description = true;
            }
            "sequence" => {
                if !item.conflict {
                    value_ref_u64(&item.value).ok_or_else(invalid)?;
                } else {
                    let mut values = graph
                        .get_all(version, "sequence")
                        .map_err(|_| invalid())?
                        .into_iter()
                        .map(|(v, _)| v.as_u64().ok_or_else(invalid))
                        .collect::<StorageResult<Vec<_>>>()?;
                    values.sort();
                    values.dedup();
                    if values.len() != 1 {
                        return Err(invalid());
                    }
                }
                has_sequence = true;
            }
            _ => return Err(invalid()),
        }
    }
    if !(has_title && has_description && has_sequence) {
        return Err(invalid());
    }
    Ok(())
}

fn validate_card(
    graph: &Automerge,
    card_obj: &ObjId,
    columns: &HashSet<String>,
) -> StorageResult<()> {
    let mut has_format = false;
    let mut has_title = false;
    let mut has_description = false;
    let mut has_position = false;
    let mut has_completed = false;
    let mut has_lifecycle = false;
    let mut placement_cols: Vec<String> = Vec::new();
    let mut legacy_cols: Vec<String> = Vec::new();
    let mut tags_obj: Option<ObjId> = None;
    let mut history_obj: Option<ObjId> = None;

    for item in graph.map_range(card_obj, ..) {
        let key = item.key.as_ref();
        match key {
            "format" => {
                check_single_or_all_strs(graph, card_obj, key, &item.value, item.conflict, |s| {
                    s == "zedone.card.v1"
                })?;
                has_format = true;
            }
            "title" => {
                check_single_or_all_strs(graph, card_obj, key, &item.value, item.conflict, |s| {
                    !s.trim().is_empty()
                })?;
                has_title = true;
            }
            "description" => {
                check_single_or_all_strs(graph, card_obj, key, &item.value, item.conflict, |_| {
                    true
                })?;
                has_description = true;
            }
            "column" => {
                check_single_or_all_strs(graph, card_obj, key, &item.value, item.conflict, |s| {
                    if crate::columns::valid_id(s) {
                        legacy_cols.push(s.to_owned());
                        true
                    } else {
                        false
                    }
                })?;
            }
            "position" => {
                check_single_or_all_ranks(graph, card_obj, key, &item.value, item.conflict)?;
                has_position = true;
            }
            "placement" => {
                check_single_or_all_strs(graph, card_obj, key, &item.value, item.conflict, |s| {
                    if let Ok(place) = crate::ordering::decode_place(s) {
                        placement_cols.push(place.column);
                        true
                    } else {
                        false
                    }
                })?;
            }
            "completed" => {
                check_single_or_all_bools(graph, card_obj, key, &item.value, item.conflict, false)?;
                has_completed = true;
            }
            "lifecycle" => {
                check_single_or_all_strs(
                    graph,
                    card_obj,
                    key,
                    &item.value,
                    item.conflict,
                    valid_lifecycle_str,
                )?;
                has_lifecycle = true;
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
                history_obj = Some(item.id());
            }
            crate::recovery_flags::CONFLICT => {
                check_single_or_all_bools(graph, card_obj, key, &item.value, item.conflict, false)?;
            }
            _ => return Err(invalid()),
        }
    }

    if !(has_format && has_title && has_description && has_completed && has_lifecycle) {
        return Err(invalid());
    }
    if !placement_cols.is_empty() {
        for col in &placement_cols {
            if !columns.contains(col) {
                return Err(invalid());
            }
        }
    } else {
        if legacy_cols.is_empty() || !has_position {
            return Err(invalid());
        }
        for col in &legacy_cols {
            if !columns.contains(col) {
                return Err(invalid());
            }
        }
    }

    let tags_obj = tags_obj.ok_or_else(invalid)?;
    for item in graph.map_range(&tags_obj, ..) {
        let tag_key = item.key.as_ref();
        if !crate::columns::valid_id(tag_key) {
            return Err(invalid());
        }
        check_single_or_all_bools(graph, &tags_obj, tag_key, &item.value, item.conflict, false)?;
    }

    let history_obj = history_obj.ok_or_else(invalid)?;
    for item in graph.map_range(&history_obj, ..) {
        let vid = item.key.as_ref();
        parse_compound(vid, false)?;
        if item.conflict || !matches!(item.value, ValueRef::Object(ObjType::Map)) {
            return Err(invalid());
        }
        validate_version(graph, &item.id())?;
    }

    Ok(())
}

fn validate_column_obj(graph: &Automerge, col_obj: &ObjId) -> StorageResult<()> {
    let mut has_format = false;
    let mut has_name = false;
    let mut has_lifecycle = false;
    let mut has_position = false;
    for item in graph.map_range(col_obj, ..) {
        let key = item.key.as_ref();
        match key {
            "format" => {
                check_single_or_all_strs(graph, col_obj, key, &item.value, item.conflict, |s| {
                    s == "zedone.column.v1"
                })?;
                has_format = true;
            }
            "name" => {
                check_single_or_all_strs(graph, col_obj, key, &item.value, item.conflict, |_| {
                    true
                })?;
                has_name = true;
            }
            "lifecycle" => {
                check_single_or_all_strs(
                    graph,
                    col_obj,
                    key,
                    &item.value,
                    item.conflict,
                    valid_lifecycle_str,
                )?;
                has_lifecycle = true;
            }
            "position" => {
                check_single_or_all_ranks(graph, col_obj, key, &item.value, item.conflict)?;
                has_position = true;
            }
            crate::cards::deletion::PURGE_BOUNDARY => {
                check_single_or_all_bools(graph, col_obj, key, &item.value, item.conflict, true)?;
            }
            crate::recovery_flags::CONFLICT => {
                check_single_or_all_bools(graph, col_obj, key, &item.value, item.conflict, false)?;
            }
            _ => return Err(invalid()),
        }
    }
    if !(has_format && has_name && has_lifecycle && has_position) {
        return Err(invalid());
    }
    Ok(())
}

fn validate_tag_obj(graph: &Automerge, tag_obj: &ObjId, check_birth: bool) -> StorageResult<()> {
    let mut has_format = false;
    let mut has_name = false;
    let mut has_deleted = false;
    for item in graph.map_range(tag_obj, ..) {
        let key = item.key.as_ref();
        match key {
            "format" => {
                check_single_or_all_strs(graph, tag_obj, key, &item.value, item.conflict, |s| {
                    s == "zedone.tag.v1"
                })?;
                has_format = true;
            }
            "name" => {
                check_single_or_all_strs(graph, tag_obj, key, &item.value, item.conflict, |s| {
                    !s.trim().is_empty()
                })?;
                has_name = true;
            }
            "deleted" => {
                check_single_or_all_bools(graph, tag_obj, key, &item.value, item.conflict, false)?;
                has_deleted = true;
            }
            crate::recovery_flags::CONFLICT | crate::recovery_flags::RETIRED_TAG => {
                check_single_or_all_bools(graph, tag_obj, key, &item.value, item.conflict, false)?;
            }
            _ => return Err(invalid()),
        }
    }
    if !(has_format && has_name && has_deleted) {
        return Err(invalid());
    }
    if check_birth {
        let hash = graph.hash_for_opid(tag_obj).ok_or_else(invalid)?;
        let initial = graph
            .get_all_at(tag_obj, "name", &[hash])
            .map_err(|_| invalid())?;
        if initial.len() != 1 || initial[0].0.as_str().is_none() {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(crate) fn validate_imported(
    graph: &Automerge,
    space: &str,
    has_retired_tag: bool,
) -> StorageResult<()> {
    if !crate::columns::valid_id(space) {
        return Err(invalid());
    }
    let mut has_format = false;
    let mut has_name = false;
    let mut has_lifecycle = false;
    let mut column_ids: HashSet<String> = HashSet::new();
    let mut column_objs: Vec<ObjId> = Vec::new();
    let mut card_objs: Vec<ObjId> = Vec::new();
    let mut tag_objs: Vec<ObjId> = Vec::new();

    for item in graph.map_range(ROOT, ..) {
        let key = item.key.as_ref();
        if let Some(col) = key.strip_prefix("column:") {
            if !crate::columns::valid_id(col)
                || item.conflict
                || !matches!(item.value, ValueRef::Object(ObjType::Map))
            {
                return Err(invalid());
            }
            column_ids.insert(col.to_owned());
            column_objs.push(item.id());
        } else if let Some(card) = key.strip_prefix("card:") {
            if !crate::columns::valid_id(card)
                || item.conflict
                || !matches!(item.value, ValueRef::Object(ObjType::Map))
            {
                return Err(invalid());
            }
            card_objs.push(item.id());
        } else if let Some(tag) = key.strip_prefix("tag:") {
            if !crate::columns::valid_id(tag)
                || item.conflict
                || !matches!(item.value, ValueRef::Object(ObjType::Map))
            {
                return Err(invalid());
            }
            tag_objs.push(item.id());
        } else {
            match key {
                "format" => {
                    check_single_or_all_strs(graph, &ROOT, key, &item.value, item.conflict, |s| {
                        s == "zedone.space.v1"
                    })?;
                    has_format = true;
                }
                "name" => {
                    check_single_or_all_strs(
                        graph,
                        &ROOT,
                        key,
                        &item.value,
                        item.conflict,
                        |_| true,
                    )?;
                    has_name = true;
                }
                "lifecycle" => {
                    check_single_or_all_strs(
                        graph,
                        &ROOT,
                        key,
                        &item.value,
                        item.conflict,
                        valid_lifecycle_str,
                    )?;
                    has_lifecycle = true;
                }
                crate::cards::deletion::PURGE_BOUNDARY => {
                    check_single_or_all_bools(graph, &ROOT, key, &item.value, item.conflict, true)?;
                }
                crate::recovery_flags::CONFLICT => {
                    check_single_or_all_bools(
                        graph,
                        &ROOT,
                        key,
                        &item.value,
                        item.conflict,
                        false,
                    )?;
                }
                _ => return Err(invalid()),
            }
        }
    }

    if !(has_format && has_name && has_lifecycle) {
        return Err(invalid());
    }
    if has_retired_tag && !tag_objs.is_empty() {
        let index = crate::space_index::SpaceIndex::from_graph(graph).map_err(|_| invalid())?;
        crate::tags::snapshots(graph, &index, space).map_err(|_| invalid())?;
    } else {
        for tag_obj in &tag_objs {
            validate_tag_obj(graph, tag_obj, true)?;
        }
    }
    for col_obj in &column_objs {
        validate_column_obj(graph, col_obj)?;
    }
    for card_obj in &card_objs {
        validate_card(graph, card_obj, &column_ids)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn validate(graph: &Automerge, space: &str) -> StorageResult<()> {
    let index = crate::space_index::SpaceIndex::from_graph(graph).map_err(|_| invalid())?;
    validate_indexed(graph, &index, space)
}

pub(crate) fn validate_indexed(
    graph: &Automerge,
    index: &crate::space_index::SpaceIndex,
    space: &str,
) -> StorageResult<()> {
    if !crate::columns::valid_id(space) {
        return Err(invalid());
    }
    if !crate::spaces::has_supported_contents(graph, index).map_err(|_| invalid())? {
        return Err(invalid());
    }
    crate::spaces::snapshot_summary_indexed(graph, index, space, true).map_err(|_| invalid())?;
    index.check_memberships_valid().map_err(|_| invalid())?;
    let tag_map = crate::tags::snapshots(graph, index, space).map_err(|_| invalid())?;
    for root in graph.keys(automerge::ROOT) {
        if let Some(column) = root.strip_prefix("column:") {
            crate::columns::validate_column(graph, index, column).map_err(|_| invalid())?;
        } else if let Some(card) = root.strip_prefix("card:") {
            if !crate::columns::valid_id(card) {
                return Err(invalid());
            }
            match crate::cards::snapshot(graph, index, space, card, &tag_map) {
                Ok(_) => {}
                Err(crate::StorageError::Rejected(zedone_core::error::CommandError {
                    code: zedone_core::error::ErrorCode::NotFound,
                })) => {}
                Err(_) => return Err(invalid()),
            }
            let object = crate::cards::object(graph, card).map_err(|_| invalid())?;
            crate::cards::history(graph, &object).map_err(|_| invalid())?;
        }
    }
    Ok(())
}
