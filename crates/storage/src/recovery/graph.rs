use crate::{
    StorageError, StorageResult,
    document::{compact_description_text, topo_order_lenient},
    snapshot::{SpaceSnapshot, import::model},
    space_index::SpaceIndex,
};
use automerge::{
    ActorId, Automerge, Change, ChangeHash, ObjId, ObjType, ROOT, ReadDoc, ScalarValue, Value,
    legacy::{Key, ObjectId, OpId, OpType},
    transaction::Transactable,
};
use rusqlite::{Connection, OptionalExtension};
use std::collections::{BTreeSet, HashMap, HashSet};
use zedone_core::error::{CommandError, ErrorCode};

const APPLY_BATCH_SIZE: usize = 64;

fn invalid() -> StorageError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
    .into()
}

fn commit(
    graph: &mut Automerge,
    work: impl FnOnce(&mut automerge::transaction::Transaction<'_>) -> StorageResult<()>,
) -> StorageResult<()> {
    let mut tx = graph.transaction();
    work(&mut tx)?;
    tx.commit();
    Ok(())
}

enum BatchOp {
    Delete(ObjId, String),
    Put(ObjId, String, ScalarValue),
    CreateHistory {
        history: ObjId,
        entry: String,
        sequence: u64,
        title: String,
        description: String,
    },
}

fn flush_batch(graph: &mut Automerge, batch: &mut Vec<BatchOp>) -> StorageResult<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let pending = std::mem::take(batch);
    commit(graph, |tx| {
        for op in pending {
            match op {
                BatchOp::Delete(object, field) => {
                    tx.delete(&object, &field)?;
                }
                BatchOp::Put(object, field, value) => {
                    tx.put(&object, &field, value)?;
                }
                BatchOp::CreateHistory {
                    history,
                    entry,
                    sequence,
                    title,
                    description,
                } => {
                    let object = tx.put_object(&history, &entry, ObjType::Map)?;
                    tx.put(&object, "sequence", sequence)?;
                    tx.put(&object, "title", title.as_str())?;
                    tx.put(&object, "description", description.as_str())?;
                }
            }
        }
        Ok(())
    })
}

fn scalars(graph: &Automerge, object: &ObjId, field: &str) -> StorageResult<Vec<ScalarValue>> {
    let mut result = graph
        .get_all(object, field)?
        .into_iter()
        .map(|(v, _)| match v {
            Value::Scalar(v) => Ok(v.into_owned()),
            _ => Err(invalid()),
        })
        .collect::<StorageResult<Vec<_>>>()?;
    result.sort_by_key(|v| format!("{v:?}"));
    result.dedup();
    Ok(result)
}

fn assign(
    graph: &mut Automerge,
    batch: &mut Vec<BatchOp>,
    object: &ObjId,
    field: &str,
    desired: Vec<ScalarValue>,
) -> StorageResult<()> {
    if scalars(graph, object, field)? == desired {
        return Ok(());
    }
    if desired.is_empty() {
        batch.push(BatchOp::Delete(object.clone(), field.to_owned()));
        return Ok(());
    }
    if desired.len() == 1 {
        let value = desired.into_iter().next().unwrap();
        batch.push(BatchOp::Delete(object.clone(), field.to_owned()));
        batch.push(BatchOp::Put(object.clone(), field.to_owned(), value));
        return Ok(());
    }
    flush_batch(graph, batch)?;
    let base = graph.clone();
    for (index, value) in desired.into_iter().enumerate() {
        if index == 0 {
            commit(graph, |tx| {
                tx.delete(object, field)?;
                tx.put(object, field, value)?;
                Ok(())
            })?;
        } else {
            let mut branch = base.fork();
            commit(&mut branch, |tx| {
                tx.delete(object, field)?;
                tx.put(object, field, value)?;
                Ok(())
            })?;
            graph.merge(&mut branch)?;
        }
    }
    Ok(())
}

fn map_child(
    graph: &mut Automerge,
    batch: &mut Vec<BatchOp>,
    parent: &ObjId,
    field: &str,
) -> StorageResult<ObjId> {
    let existing = graph.get_all(parent, field)?;
    if existing.len() == 1 && existing[0].0 == Value::Object(ObjType::Map) {
        return Ok(existing[0].1.clone());
    }
    flush_batch(graph, batch)?;
    let mut tx = graph.transaction();
    let result = tx.put_object(parent, field, ObjType::Map)?;
    tx.commit();
    Ok(result)
}

fn history_maps_equal(
    graph: &Automerge,
    target_hist: &ObjId,
    source: &Automerge,
    source_hist: &ObjId,
) -> StorageResult<bool> {
    if source.length(source_hist) != graph.length(target_hist) {
        return Ok(false);
    }
    for key in source.keys(source_hist) {
        let src_vals = source.get_all(source_hist, &key)?;
        let dst_vals = graph.get_all(target_hist, &key)?;
        if src_vals.len() != 1
            || dst_vals.len() != 1
            || src_vals[0].0 != Value::Object(ObjType::Map)
            || dst_vals[0].0 != Value::Object(ObjType::Map)
        {
            return Ok(false);
        }
        let src_entry = &src_vals[0].1;
        let dst_entry = &dst_vals[0].1;
        for field in ["sequence", "title", "description"] {
            let s = source.get_all(src_entry, field)?;
            let d = graph.get_all(dst_entry, field)?;
            if s.len() != 1 || d.len() != 1 || s[0].0 != d[0].0 {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn copy_map(
    graph: &mut Automerge,
    batch: &mut Vec<BatchOp>,
    source: &Automerge,
    target: &ObjId,
    original: &ObjId,
    depth: usize,
) -> StorageResult<()> {
    if depth > 4 {
        return Err(invalid());
    }
    let keys: BTreeSet<_> = source.keys(original).chain(graph.keys(target)).collect();
    for key in keys {
        let values = source.get_all(original, &key)?;
        if values.is_empty() {
            if *target == ROOT && key.starts_with("card:")
                || *target == ROOT && key.starts_with("column:")
            {
                let child = map_child(graph, batch, target, &key)?;
                assign(graph, batch, &child, "lifecycle", vec!["purged".into()])?;
                if key.starts_with("column:") {
                    assign(graph, batch, &child, "purge_boundary", vec![true.into()])?;
                }
            } else if *target == ROOT && key.starts_with("tag:") {
                let child = map_child(graph, batch, target, &key)?;
                assign(graph, batch, &child, "deleted", vec![true.into()])?;
            } else {
                batch.push(BatchOp::Delete(target.clone(), key));
            }
        } else if values[0].0 == Value::Object(ObjType::Map) {
            if values.len() != 1 {
                return Err(invalid());
            }
            let child = map_child(graph, batch, target, &key)?;
            if key == "history" && depth == 1 {
                if history_maps_equal(graph, &child, source, &values[0].1)? {
                    continue;
                }
                let desired = crate::cards::history(source, original)?;
                let current_keys: Vec<String> = graph.keys(&child).collect();
                let current_by_id: HashMap<String, zedone_core::cards::CardTextVersion> =
                    match crate::cards::history(graph, target) {
                        Ok(list) => list.into_iter().map(|v| (v.id.clone(), v)).collect(),
                        Err(_) => HashMap::new(),
                    };
                let desired_by_id: HashMap<&str, &zedone_core::cards::CardTextVersion> =
                    desired.iter().map(|v| (v.id.as_str(), v)).collect();
                let mut kept = HashSet::new();
                for existing_key in &current_keys {
                    let matches = current_by_id
                        .get(existing_key)
                        .zip(desired_by_id.get(existing_key.as_str()))
                        .is_some_and(|(cur, want)| {
                            cur.sequence == want.sequence
                                && cur.title == want.title
                                && cur.description == want.description
                        });
                    if matches {
                        kept.insert(existing_key.as_str());
                    } else {
                        batch.push(BatchOp::Delete(child.clone(), existing_key.clone()));
                    }
                }
                for version in desired {
                    if kept.contains(version.id.as_str()) {
                        continue;
                    }
                    let mut bytes = [0; 16];
                    getrandom::fill(&mut bytes).map_err(|_| StorageError::Unavailable)?;
                    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                    let entry = format!("{}:{id}", version.subject);
                    batch.push(BatchOp::CreateHistory {
                        history: child.clone(),
                        entry,
                        sequence: version.sequence,
                        title: version.title,
                        description: version.description,
                    });
                }
            } else {
                copy_map(graph, batch, source, &child, &values[0].1, depth + 1)?;
            }
        } else {
            assign(graph, batch, target, &key, scalars(source, original, &key)?)?;
        }
    }
    Ok(())
}

fn marker(
    graph: &Automerge,
    batch: &mut Vec<BatchOp>,
    object: &ObjId,
    field: &str,
    value: bool,
) -> StorageResult<()> {
    if !value && graph.get_all(object, field)?.is_empty() {
        return Ok(());
    }
    batch.push(BatchOp::Delete(object.clone(), field.to_owned()));
    batch.push(BatchOp::Put(
        object.clone(),
        field.to_owned(),
        ScalarValue::Boolean(value),
    ));
    Ok(())
}

fn preserve_conflicts(
    graph: &mut Automerge,
    batch: &mut Vec<BatchOp>,
    source: &Automerge,
    source_index: &SpaceIndex,
    space: &str,
) -> StorageResult<SpaceIndex> {
    use crate::recovery_flags::{CONFLICT, RETIRED_TAG};
    use zedone_core::spaces::SpaceState;
    let space_summary = crate::spaces::snapshot_summary_indexed(source, source_index, space, true)?
        .ok_or_else(invalid)?;
    marker(
        graph,
        batch,
        &ROOT,
        CONFLICT,
        space_summary.state == SpaceState::Conflicted && !space_summary.deletion_groups.is_empty(),
    )?;
    let columns = crate::columns::summaries(source, source_index, space)?;
    for column in columns {
        let object = map_child(graph, batch, &ROOT, &format!("column:{}", column.column))?;
        if column.deletion_groups.contains(&"purged".into())
            && column.state == SpaceState::Conflicted
        {
            assign(
                graph,
                batch,
                &object,
                "lifecycle",
                vec!["active".into(), "purged".into()],
            )?;
        }
        marker(
            graph,
            batch,
            &object,
            CONFLICT,
            column.state == SpaceState::Conflicted && !column.deletion_groups.is_empty(),
        )?;
    }
    let tags = crate::tags::snapshots(source, source_index, space)?;
    let cards = crate::cards::snapshots_with_tags(source, source_index, space, &tags)?;
    for card in &cards {
        let object = crate::cards::object(graph, &card.card)?;
        if card.deletion_groups.contains(&"purged".into()) && card.state == SpaceState::Conflicted {
            assign(
                graph,
                batch,
                &object,
                "lifecycle",
                vec!["active".into(), "purged".into()],
            )?;
        }
        marker(graph, batch, &object, CONFLICT, card.deletion_conflict)?;
    }
    let roots: Vec<_> = graph
        .keys(ROOT)
        .filter(|key| key.starts_with("tag:"))
        .collect();
    for key in roots {
        let id = key.strip_prefix("tag:").ok_or_else(invalid)?;
        let object = map_child(graph, batch, &ROOT, &key)?;
        if let Some(tag) = tags.get(id) {
            let source_object = source.get(ROOT, &key)?.ok_or_else(invalid)?.1;
            let retired =
                crate::recovery_flags::active(source, &source_object, RETIRED_TAG, "deleted")?;
            marker(graph, batch, &object, RETIRED_TAG, retired)?;
            marker(graph, batch, &object, CONFLICT, tag.deletion_conflict)?;
        } else {
            marker(graph, batch, &object, CONFLICT, false)?;
            marker(graph, batch, &object, RETIRED_TAG, true)?;
        }
    }
    flush_batch(graph, batch)?;
    let mut graph_index = SpaceIndex::from_graph(graph)?;
    let current_tags = crate::tags::snapshots(graph, &graph_index, space)?;
    if !tags.is_empty() || !current_tags.is_empty() {
        for card in &cards {
            let source_object = crate::cards::object(source, &card.card)?;
            let desired = crate::tags::convergence::merged_assignments(
                source,
                source_index,
                &source_object,
                &tags,
            )?;
            let object = crate::cards::object(graph, &card.card)?;
            let actual = crate::tags::convergence::merged_assignments(
                graph,
                &graph_index,
                &object,
                &current_tags,
            )?;
            let assignments = crate::cards::map(graph, &object, "tags")?;
            let mut mutated = false;
            for (tag, values) in desired {
                if actual.get(&tag) != Some(&values) {
                    batch.push(BatchOp::Delete(assignments.clone(), tag.clone()));
                    assign(
                        graph,
                        batch,
                        &assignments,
                        &tag,
                        values.into_iter().map(ScalarValue::Boolean).collect(),
                    )?;
                    mutated = true;
                }
            }
            if mutated {
                flush_batch(graph, batch)?;
                graph_index.sync_with_graph(graph)?;
            }
        }
    }
    Ok(graph_index)
}

struct DescriptionTable {
    live: HashMap<String, String>,
    history_loc: HashMap<String, usize>,
}

impl DescriptionTable {
    fn new() -> Self {
        Self {
            live: HashMap::new(),
            history_loc: HashMap::new(),
        }
    }

    fn resolve(&self, token: &str, snapshot_changes: &[Change]) -> StorageResult<String> {
        if let Some(raw) = token.strip_prefix("r:") {
            return Ok(raw.to_owned());
        }
        if let Some(text) = self.live.get(token) {
            return Ok(text.clone());
        }
        if let Some(&idx) = self.history_loc.get(token) {
            let decoded = snapshot_changes.get(idx).ok_or_else(invalid)?.decode();
            for op in &decoded.operations {
                if let Key::Map(field) = &op.key
                    && field.as_str() == "description"
                    && let OpType::Put(ScalarValue::Str(text)) = &op.action
                    && compact_description_text(text.as_str()) == token
                {
                    return Ok(text.to_string());
                }
            }
        }
        Err(invalid())
    }
}

pub(super) struct CompactSource {
    pub(super) graph: Automerge,
    pub(super) index: SpaceIndex,
    descs: DescriptionTable,
    initial: ChangeHash,
}

struct SourceBuilder {
    graph: Automerge,
    index: SpaceIndex,
    schema: model::Schema,
    descs: DescriptionTable,
    card_objs: HashSet<ObjectId>,
    real_to_compact: HashMap<ChangeHash, ChangeHash>,
    compact_to_real: HashMap<ChangeHash, ChangeHash>,
    batch: Vec<Change>,
}

impl SourceBuilder {
    fn new(capacity: usize) -> Self {
        Self {
            graph: Automerge::new(),
            index: SpaceIndex::new(),
            schema: model::Schema::default(),
            descs: DescriptionTable::new(),
            card_objs: HashSet::new(),
            real_to_compact: HashMap::with_capacity(capacity),
            compact_to_real: HashMap::with_capacity(capacity),
            batch: Vec::with_capacity(APPLY_BATCH_SIZE),
        }
    }

    fn ingest(&mut self, idx: usize, change: &Change, real_hash: ChangeHash) -> StorageResult<()> {
        let mut mapped_deps = Vec::with_capacity(change.deps().len());
        for dep in change.deps() {
            if let Some(&mapped) = self.real_to_compact.get(dep) {
                mapped_deps.push(mapped);
            } else {
                return Ok(());
            }
        }
        let mut decoded = change.decode();
        if !decoded.extra_bytes.is_empty() || decoded.author.is_some() {
            return Err(invalid());
        }
        self.schema.visit(&mut decoded, &mut |id| Ok(id.into()))?;
        for (op_idx, op) in decoded.operations.iter().enumerate() {
            if op.obj == ObjectId::Root
                && op.obj_type().is_some()
                && let Key::Map(name) = &op.key
                && name.as_str().starts_with("card:")
            {
                let op_id = OpId::new(decoded.start_op.get() + op_idx as u64, &decoded.actor_id);
                self.card_objs.insert(ObjectId::Id(op_id));
            }
        }
        for op in &mut decoded.operations {
            if let Key::Map(field) = &op.key
                && field.as_str() == "description"
                && let OpType::Put(ScalarValue::Str(text)) = &mut op.action
            {
                let token = compact_description_text(text.as_str());
                if token.starts_with("h:") {
                    if self.card_objs.contains(&op.obj) {
                        self.descs.live.insert(token.clone(), text.to_string());
                    } else {
                        self.descs.history_loc.entry(token.clone()).or_insert(idx);
                    }
                }
                *text = token.into();
            }
        }
        mapped_deps.sort();
        decoded.deps = mapped_deps.clone();
        decoded.hash = None;
        let compact = Change::from(decoded);
        let compact_hash = compact.hash();
        let compact_decoded = compact.decode();
        self.index.ingest_decoded_with_hash(
            compact_hash,
            &mapped_deps,
            &compact_decoded,
            change.raw_bytes().len(),
        )?;
        self.real_to_compact.insert(real_hash, compact_hash);
        self.compact_to_real.insert(compact_hash, real_hash);
        self.batch.push(compact);
        if self.batch.len() == APPLY_BATCH_SIZE {
            self.graph
                .apply_changes(std::mem::take(&mut self.batch))
                .map_err(|_| invalid())?;
        }
        Ok(())
    }

    fn flush(&mut self) -> StorageResult<()> {
        if !self.batch.is_empty() {
            self.graph
                .apply_changes(std::mem::take(&mut self.batch))
                .map_err(|_| invalid())?;
        }
        Ok(())
    }

    fn finish(mut self, space: &str) -> StorageResult<CompactSource> {
        self.flush()?;
        self.index.set_applied_heads(self.graph.get_heads());
        self.schema.check_references()?;
        model::validate_indexed(&self.graph, &self.index, space)?;
        let initial_compact = self
            .graph
            .get_changes(&[])
            .first()
            .ok_or_else(invalid)?
            .hash();
        let initial = *self
            .compact_to_real
            .get(&initial_compact)
            .ok_or_else(invalid)?;
        Ok(CompactSource {
            graph: self.graph,
            index: self.index,
            descs: self.descs,
            initial,
        })
    }
}

pub(super) fn build_source(snapshot: &SpaceSnapshot) -> StorageResult<CompactSource> {
    let changes = snapshot.changes();
    let hashes: Vec<ChangeHash> = changes.iter().map(Change::hash).collect();
    let deps: Vec<Vec<ChangeHash>> = changes.iter().map(|c| c.deps().to_vec()).collect();
    let (order, _) = topo_order_lenient(&hashes, &deps);
    drop(deps);

    let mut builder = SourceBuilder::new(changes.len());
    for idx in order {
        builder.ingest(idx, &changes[idx], hashes[idx])?;
    }
    builder.finish(&snapshot.metadata().space)
}

#[cfg(test)]
pub(super) fn source(snapshot: &SpaceSnapshot) -> StorageResult<Automerge> {
    let mut source = Automerge::new();
    crate::document::apply_changes_batched(&mut source, snapshot.changes())
        .map_err(|_| invalid())?;
    model::validate(&source, &snapshot.metadata().space)?;
    let mut schema = model::Schema::default();
    for change in source.get_changes(&[]) {
        let mut decoded = change.decode();
        if !decoded.extra_bytes.is_empty() || decoded.author.is_some() {
            return Err(invalid());
        }
        schema.visit(&mut decoded, &mut |id| Ok(id.into()))?;
    }
    schema.check_references()?;
    Ok(source)
}

fn expand_delta_changes(
    delta_compact: Vec<Change>,
    compact_to_real: &mut HashMap<ChangeHash, ChangeHash>,
    descs: &DescriptionTable,
    snapshot_changes: &[Change],
) -> StorageResult<Vec<Change>> {
    let mut expanded = Vec::with_capacity(delta_compact.len());
    for compact in delta_compact {
        let compact_hash = compact.hash();
        let mut decoded = compact.decode();
        let mut real_deps = Vec::with_capacity(decoded.deps.len());
        for dep in &decoded.deps {
            let real = *compact_to_real.get(dep).ok_or_else(invalid)?;
            real_deps.push(real);
        }
        real_deps.sort();
        decoded.deps = real_deps;
        for op in &mut decoded.operations {
            if let Key::Map(field) = &op.key
                && field.as_str() == "description"
                && let OpType::Put(ScalarValue::Str(text)) = &mut op.action
            {
                let real_text = descs.resolve(text.as_str(), snapshot_changes)?;
                *text = real_text.into();
            }
        }
        decoded.hash = None;
        let real = Change::from(decoded);
        compact_to_real.insert(compact_hash, real.hash());
        expanded.push(real);
    }
    Ok(expanded)
}

fn apply_missing_snapshot_changes(
    result: &mut Automerge,
    snapshot: &SpaceSnapshot,
    real_to_compact: &mut HashMap<ChangeHash, ChangeHash>,
    compact_to_real: &mut HashMap<ChangeHash, ChangeHash>,
    existing: &HashSet<ChangeHash>,
) -> StorageResult<Vec<Change>> {
    let changes = snapshot.changes();
    let missing_indices: Vec<usize> = changes
        .iter()
        .enumerate()
        .filter(|(_, c)| !existing.contains(&c.hash()))
        .map(|(i, _)| i)
        .collect();
    if missing_indices.is_empty() {
        return Ok(Vec::new());
    }
    let mut missing_changes = Vec::with_capacity(missing_indices.len());
    for &i in &missing_indices {
        missing_changes.push(changes[i].clone());
    }
    let mut remaining: Vec<usize> = missing_indices;
    let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
    loop {
        let mut next_remaining = Vec::new();
        let mut progressed = false;
        for idx in remaining {
            let change = &changes[idx];
            if real_to_compact.contains_key(&change.hash()) {
                continue;
            }
            let mut mapped_deps = Vec::with_capacity(change.deps().len());
            let mut ready = true;
            for dep in change.deps() {
                if let Some(&mapped) = real_to_compact.get(dep) {
                    mapped_deps.push(mapped);
                } else {
                    ready = false;
                    break;
                }
            }
            if ready {
                let compact = crate::document::compact_description_change(change, mapped_deps);
                let compact_hash = compact.hash();
                real_to_compact.insert(change.hash(), compact_hash);
                compact_to_real.insert(compact_hash, change.hash());
                batch.push(compact);
                if batch.len() == APPLY_BATCH_SIZE {
                    result
                        .apply_changes(std::mem::take(&mut batch))
                        .map_err(|_| invalid())?;
                }
                progressed = true;
            } else {
                next_remaining.push(idx);
            }
        }
        if !batch.is_empty() {
            result
                .apply_changes(std::mem::take(&mut batch))
                .map_err(|_| invalid())?;
        }
        if !progressed || next_remaining.is_empty() {
            break;
        }
        remaining = next_remaining;
    }
    Ok(missing_changes)
}

fn finish_plan(
    mut result: Automerge,
    mut compact_to_real: HashMap<ChangeHash, ChangeHash>,
    source: CompactSource,
    snapshot: &SpaceSnapshot,
    missing_changes: Vec<Change>,
) -> StorageResult<Vec<Change>> {
    let after_merge = result.get_heads();
    let mut batch = Vec::new();
    copy_map(&mut result, &mut batch, &source.graph, &ROOT, &ROOT, 0)?;
    flush_batch(&mut result, &mut batch)?;
    let mut result_index = preserve_conflicts(
        &mut result,
        &mut batch,
        &source.graph,
        &source.index,
        &snapshot.metadata().space,
    )?;
    batch.push(BatchOp::Delete(ROOT, "format".to_owned()));
    batch.push(BatchOp::Put(
        ROOT,
        "format".to_owned(),
        ScalarValue::Str("zedone.space.v1".into()),
    ));
    flush_batch(&mut result, &mut batch)?;
    result_index.sync_with_graph(&result)?;
    model::validate_indexed(&result, &result_index, &snapshot.metadata().space)?;
    drop(result_index);
    let delta_compact = result.get_changes(&after_merge);
    let CompactSource {
        graph: source_graph,
        index: source_index,
        descs,
        ..
    } = source;
    drop(source_graph);
    drop(source_index);
    drop(result);
    let delta_real = expand_delta_changes(
        delta_compact,
        &mut compact_to_real,
        &descs,
        snapshot.changes(),
    )?;
    let total_new_count = missing_changes.len() + delta_real.len();
    let total_new_bytes: usize = missing_changes
        .iter()
        .chain(&delta_real)
        .map(|c| c.raw_bytes().len())
        .sum();
    if total_new_count > zedone_core::snapshots::MAX_ARCHIVE_CHANGES
        || total_new_bytes > zedone_core::snapshots::MAX_ARCHIVE_BYTES
    {
        return Err(StorageError::Unavailable);
    }
    let mut all = missing_changes;
    all.extend(delta_real);
    Ok(all)
}

pub(super) fn plan_existing(
    connection: &Connection,
    space: &str,
    snapshot: &SpaceSnapshot,
    validate_current_for_export: bool,
) -> StorageResult<(Vec<Change>, bool)> {
    let actor_bytes: Vec<u8> = connection
        .query_row(
            "SELECT actor FROM documents WHERE space = ?1",
            [space],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(StorageError::Rejected(CommandError {
            code: ErrorCode::NotFound,
        }))?;
    let (existing_hashes, existing_deps) = crate::document::scan_space_headers(connection, space)?;
    let existing: HashSet<ChangeHash> = existing_hashes.iter().copied().collect();

    let snap_changes = snapshot.changes();
    let snap_hashes: Vec<ChangeHash> = snap_changes.iter().map(Change::hash).collect();
    let snap_deps: Vec<Vec<ChangeHash>> = snap_changes.iter().map(|c| c.deps().to_vec()).collect();
    let (snap_order, _) = topo_order_lenient(&snap_hashes, &snap_deps);
    drop(snap_deps);

    let mut common_set: HashSet<ChangeHash> = HashSet::with_capacity(snap_changes.len());
    let mut common_order: Vec<usize> = Vec::with_capacity(snap_changes.len());
    let mut snap_only_order: Vec<usize> = Vec::new();
    let mut common_snap_index: HashMap<ChangeHash, usize> =
        HashMap::with_capacity(snap_changes.len());
    for idx in snap_order {
        let hash = snap_hashes[idx];
        if existing.contains(&hash)
            && snap_changes[idx]
                .deps()
                .iter()
                .all(|dep| common_set.contains(dep))
        {
            common_set.insert(hash);
            common_snap_index.insert(hash, idx);
            common_order.push(idx);
        } else {
            snap_only_order.push(idx);
        }
    }

    let mut current_only_changes: HashMap<ChangeHash, Change> = HashMap::new();
    let mut verified_common = 0usize;
    {
        let mut stmt = connection.prepare("SELECT hash, bytes FROM changes WHERE space = ?1")?;
        let mut rows = stmt.query([space])?;
        while let Some(row) = rows.next()? {
            let hash_bytes: Vec<u8> = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            let hash = ChangeHash::try_from(hash_bytes.as_slice())
                .map_err(|_| StorageError::InvalidDatabase)?;
            if let Some(&snap_idx) = common_snap_index.get(&hash) {
                if bytes.as_slice() != snap_changes[snap_idx].raw_bytes() {
                    return Err(StorageError::InvalidDatabase);
                }
                verified_common += 1;
            } else {
                let change =
                    Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
                if change.hash() != hash {
                    return Err(StorageError::InvalidDatabase);
                }
                current_only_changes.insert(hash, change);
            }
        }
    }
    if verified_common != common_set.len() {
        return Err(StorageError::InvalidDatabase);
    }

    let mut builder = SourceBuilder::new(snap_changes.len());
    for idx in common_order {
        builder.ingest(idx, &snap_changes[idx], snap_hashes[idx])?;
    }
    builder.flush()?;

    let mut result = builder.graph.clone().with_actor(ActorId::from(actor_bytes));
    let mut result_real_to_compact = builder.real_to_compact.clone();
    let mut result_compact_to_real = builder.compact_to_real.clone();
    let mut current_index = if validate_current_for_export {
        Some(builder.index.clone())
    } else {
        None
    };

    for idx in snap_only_order {
        builder.ingest(idx, &snap_changes[idx], snap_hashes[idx])?;
    }
    let source = builder.finish(&snapshot.metadata().space)?;

    if !current_only_changes.is_empty() {
        let (existing_order, _) = topo_order_lenient(&existing_hashes, &existing_deps);
        drop(existing_deps);
        let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
        for idx in existing_order {
            let hash = existing_hashes[idx];
            if result_real_to_compact.contains_key(&hash) {
                continue;
            }
            let Some(change) = current_only_changes.remove(&hash) else {
                continue;
            };
            let mut mapped_deps = Vec::with_capacity(change.deps().len());
            let mut ready = true;
            for dep in change.deps() {
                if let Some(&mapped) = result_real_to_compact.get(dep) {
                    mapped_deps.push(mapped);
                } else {
                    ready = false;
                    break;
                }
            }
            if !ready {
                continue;
            }
            let compact = crate::document::compact_description_change(&change, mapped_deps.clone());
            let compact_hash = compact.hash();
            if let Some(index) = current_index.as_mut() {
                let decoded = compact.decode();
                index.ingest_decoded_with_hash(
                    compact_hash,
                    &mapped_deps,
                    &decoded,
                    change.raw_bytes().len(),
                )?;
            }
            result_real_to_compact.insert(hash, compact_hash);
            result_compact_to_real.insert(compact_hash, hash);
            batch.push(compact);
            if batch.len() == APPLY_BATCH_SIZE {
                result
                    .apply_changes(std::mem::take(&mut batch))
                    .map_err(|_| StorageError::InvalidDatabase)?;
            }
        }
        if !batch.is_empty() {
            result
                .apply_changes(std::mem::take(&mut batch))
                .map_err(|_| StorageError::InvalidDatabase)?;
        }
    } else {
        drop(existing_deps);
    }

    if !result_real_to_compact.contains_key(&source.initial) {
        return Err(invalid());
    }

    let current_export_validated = if let Some(mut index) = current_index {
        index.set_applied_heads(result.get_heads());
        if !crate::spaces::has_supported_contents(&result, &index)? {
            return Err(StorageError::InvalidDatabase);
        }
        crate::snapshot::export::validate_export_graph(&result, &index, space)?;
        true
    } else {
        false
    };

    let missing_changes = apply_missing_snapshot_changes(
        &mut result,
        snapshot,
        &mut result_real_to_compact,
        &mut result_compact_to_real,
        &existing,
    )?;
    let planned = finish_plan(
        result,
        result_compact_to_real,
        source,
        snapshot,
        missing_changes,
    )?;
    Ok((planned, current_export_validated))
}

pub(super) fn plan_missing(
    source: CompactSource,
    snapshot: &SpaceSnapshot,
) -> StorageResult<Vec<Change>> {
    let mut result = Automerge::new();
    let mut real_to_compact = HashMap::with_capacity(snapshot.changes().len());
    let mut compact_to_real = HashMap::with_capacity(snapshot.changes().len());
    let existing = HashSet::new();
    let missing_changes = apply_missing_snapshot_changes(
        &mut result,
        snapshot,
        &mut real_to_compact,
        &mut compact_to_real,
        &existing,
    )?;
    finish_plan(result, compact_to_real, source, snapshot, missing_changes)
}
