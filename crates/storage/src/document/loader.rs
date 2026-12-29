use std::collections::{HashMap, HashSet, VecDeque};

use automerge::{
    ActorId, Automerge, Change, ChangeHash, ScalarValue,
    legacy::{Key, ObjectId, OpId, OpType},
};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use super::CachedSpace;
use crate::{
    StorageError, StorageResult, automerge_wire::parse_change_deps_prefix, space_index::SpaceIndex,
};

pub(super) const STREAM_LOAD_THRESHOLD_BYTES: usize = 4 * 1024 * 1024;
pub(super) const APPLY_BATCH_SIZE: usize = 64;
const PARALLEL_DECODE_BATCH: usize = 4096;
const PIPELINE_APPLY_BATCH: usize = 2048;
const MAX_LOAD_THREADS: usize = 8;
const HEADER_PREFIX_BYTES: i64 = 512;

pub(crate) struct SlimData {
    pub(super) real_to_compact: HashMap<ChangeHash, ChangeHash>,
    pub(super) compact_to_real: HashMap<ChangeHash, ChangeHash>,
    pub(super) card_history_hashes: HashMap<String, Vec<ChangeHash>>,
    card_objs: HashMap<ObjectId, String>,
    history_objs: HashMap<ObjectId, String>,
    version_objs: HashMap<ObjectId, String>,
}

impl SlimData {
    fn new(capacity: usize) -> Self {
        Self {
            real_to_compact: HashMap::with_capacity(capacity),
            compact_to_real: HashMap::with_capacity(capacity),
            card_history_hashes: HashMap::new(),
            card_objs: HashMap::new(),
            history_objs: HashMap::new(),
            version_objs: HashMap::new(),
        }
    }

    pub(super) fn track_objects(&mut self, decoded: &automerge::legacy::Change) {
        for (op_idx, op) in decoded.operations.iter().enumerate() {
            if op.obj_type().is_none() {
                continue;
            }
            let obj_id = ObjectId::Id(OpId::new(
                decoded.start_op.get() + op_idx as u64,
                &decoded.actor_id,
            ));
            if op.obj == ObjectId::Root {
                if let Key::Map(name) = &op.key
                    && let Some(card_id) = name.strip_prefix("card:")
                    && crate::columns::valid_id(card_id)
                {
                    self.card_objs.insert(obj_id, card_id.to_owned());
                }
            } else if let Some(card_id) = self.card_objs.get(&op.obj).cloned() {
                if matches!(&op.key, Key::Map(field) if field.as_str() == "history") {
                    self.history_objs.insert(obj_id, card_id);
                }
            } else if let Some(card_id) = self.history_objs.get(&op.obj).cloned() {
                self.version_objs.insert(obj_id, card_id);
            }
        }
    }

    pub(super) fn record_compacted_descriptions(
        &mut self,
        index: &mut SpaceIndex,
        real_hash: ChangeHash,
        decoded: &automerge::legacy::Change,
    ) {
        for (op_idx, op) in decoded.operations.iter().enumerate() {
            if !matches!(&op.key, Key::Map(field) if field.as_str() == "description") {
                continue;
            }
            if self.card_objs.contains_key(&op.obj) {
                for pred in op.pred.iter() {
                    index.remove_live_description(pred);
                }
                if let OpType::Put(ScalarValue::Str(text)) = &op.action
                    && !text.is_empty()
                {
                    let op_id =
                        OpId::new(decoded.start_op.get() + op_idx as u64, &decoded.actor_id);
                    index.insert_live_description(op_id, text.to_string());
                }
            } else if let Some(card_id) = self.version_objs.get(&op.obj) {
                let list = self.card_history_hashes.entry(card_id.clone()).or_default();
                if list.last().copied() != Some(real_hash) {
                    list.push(real_hash);
                }
            }
        }
    }

    fn record_blanked_descriptions(
        &mut self,
        index: &mut SpaceIndex,
        real_hash: ChangeHash,
        decoded: &automerge::legacy::Change,
        kept_descriptions: &mut HashMap<OpId, String>,
    ) {
        for (op_idx, op) in decoded.operations.iter().enumerate() {
            if !matches!(&op.key, Key::Map(field) if field.as_str() == "description") {
                continue;
            }
            if self.card_objs.contains_key(&op.obj) {
                for pred in op.pred.iter() {
                    index.remove_live_description(pred);
                }
                let op_id = OpId::new(decoded.start_op.get() + op_idx as u64, &decoded.actor_id);
                if let Some(text) = kept_descriptions.remove(&op_id)
                    && !text.is_empty()
                {
                    index.insert_live_description(op_id, text);
                }
            } else if let Some(card_id) = self.version_objs.get(&op.obj) {
                let list = self.card_history_hashes.entry(card_id.clone()).or_default();
                if list.last().copied() != Some(real_hash) {
                    list.push(real_hash);
                }
            }
        }
    }

    pub(super) fn prune_overwritten_live_descriptions(
        &self,
        index: &mut SpaceIndex,
        decoded: &automerge::legacy::Change,
    ) {
        for op in &decoded.operations {
            if matches!(&op.key, Key::Map(field) if field.as_str() == "description")
                && self.card_objs.contains_key(&op.obj)
            {
                for pred in op.pred.iter() {
                    index.remove_live_description(pred);
                }
            }
        }
    }
}

pub(crate) fn compact_description_text(text: &str) -> String {
    if text.len() <= 128 {
        format!("r:{text}")
    } else {
        let digest = Sha256::digest(text.as_bytes());
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut hex = String::with_capacity(66);
        hex.push_str("h:");
        for byte in digest {
            hex.push(DIGITS[(byte >> 4) as usize] as char);
            hex.push(DIGITS[(byte & 15) as usize] as char);
        }
        hex
    }
}

pub(crate) fn compact_description_change(raw: &Change, deps: Vec<ChangeHash>) -> Change {
    let mut decoded = raw.decode();
    let mut changed = decoded.deps != deps;
    for op in &mut decoded.operations {
        if let Key::Map(field) = &op.key
            && field.as_str() == "description"
            && let OpType::Put(ScalarValue::Str(text)) = &mut op.action
        {
            *text = compact_description_text(text.as_str()).into();
            changed = true;
        }
    }
    if !changed {
        return raw.clone();
    }
    decoded.deps = deps;
    decoded.deps.sort();
    decoded.hash = None;
    Change::from(decoded)
}

pub(super) fn blank_description_change(
    decoded: &mut automerge::legacy::Change,
    mut deps: Vec<ChangeHash>,
) -> Change {
    deps.sort();
    let mut saved: Vec<(usize, ScalarValue)> = Vec::new();
    for (idx, op) in decoded.operations.iter_mut().enumerate() {
        if let Key::Map(field) = &op.key
            && field.as_str() == "description"
            && let OpType::Put(value @ ScalarValue::Str(_)) = &mut op.action
        {
            let original = std::mem::replace(value, ScalarValue::Str("".into()));
            saved.push((idx, original));
        }
    }
    let old_deps = std::mem::replace(&mut decoded.deps, deps);
    let old_hash = decoded.hash.take();
    let compact = Change::from(decoded.clone());
    decoded.deps = old_deps;
    decoded.hash = old_hash;
    for (idx, original) in saved {
        decoded.operations[idx].action = OpType::Put(original);
    }
    compact
}

pub(crate) fn topo_order_lenient<D: AsRef<[ChangeHash]>>(
    hashes: &[ChangeHash],
    deps_list: &[D],
) -> (Vec<usize>, bool) {
    let count = hashes.len();
    let mut by_hash = HashMap::with_capacity(count);
    for (idx, &hash) in hashes.iter().enumerate() {
        by_hash.insert(hash, idx);
    }
    let mut indeg = vec![0u32; count];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut missing = vec![false; count];
    let mut has_orphans = false;
    for (idx, deps) in deps_list.iter().enumerate() {
        for dep in deps.as_ref() {
            if let Some(&parent) = by_hash.get(dep) {
                children[parent].push(idx);
                indeg[idx] += 1;
            } else {
                missing[idx] = true;
                has_orphans = true;
            }
        }
    }
    let mut ready = VecDeque::new();
    for idx in 0..count {
        if indeg[idx] == 0 && !missing[idx] {
            ready.push_back(idx);
        }
    }
    let mut order = Vec::with_capacity(count);
    let mut emitted = vec![false; count];
    while let Some(u) = ready.pop_front() {
        emitted[u] = true;
        order.push(u);
        for &v in &children[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 && !missing[v] {
                ready.push_back(v);
            }
        }
    }
    if order.len() < count {
        has_orphans = true;
        for (idx, &done) in emitted.iter().enumerate() {
            if !done {
                order.push(idx);
            }
        }
    }
    (order, has_orphans)
}

fn space_raw_bytes(connection: &Connection, space: &str) -> StorageResult<usize> {
    let raw: i64 = connection.query_row(
        "SELECT coalesce(sum(length(bytes)), 0) FROM changes WHERE space = ?1",
        [space],
        |r| r.get(0),
    )?;
    usize::try_from(raw).map_err(|_| StorageError::Unavailable)
}

fn load_actor(connection: &Connection, space: &str) -> StorageResult<ActorId> {
    let actor: Vec<u8> = connection
        .query_row(
            "SELECT actor FROM documents WHERE space = ?1",
            [space],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(StorageError::Rejected(zedone_core::error::CommandError {
            code: zedone_core::error::ErrorCode::NotFound,
        }))?;
    Ok(ActorId::from(actor))
}

pub(crate) fn scan_space_headers(
    connection: &Connection,
    space: &str,
) -> StorageResult<(Vec<ChangeHash>, Vec<Vec<ChangeHash>>)> {
    let mut statement =
        connection.prepare("SELECT hash, substr(bytes, 1, ?2) FROM changes WHERE space = ?1")?;
    let mut fallback =
        connection.prepare("SELECT bytes FROM changes WHERE space = ?1 AND hash = ?2")?;
    let rows = statement.query_map((space, HEADER_PREFIX_BYTES), |r| {
        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
    })?;
    let mut hashes = Vec::new();
    let mut deps = Vec::new();
    for row in rows {
        let (hash_bytes, prefix) = row?;
        let hash_arr: [u8; 32] = hash_bytes
            .as_slice()
            .try_into()
            .map_err(|_| StorageError::InvalidDatabase)?;
        let expected_hash = ChangeHash(hash_arr);
        if let Some(parsed_deps) = parse_change_deps_prefix(&prefix) {
            hashes.push(expected_hash);
            deps.push(parsed_deps);
        } else {
            let full: Vec<u8> = fallback.query_row((space, hash_bytes.as_slice()), |r| r.get(0))?;
            let change = Change::from_bytes(full).map_err(|_| StorageError::InvalidDatabase)?;
            if change.hash() != expected_hash {
                return Err(StorageError::InvalidDatabase);
            }
            hashes.push(expected_hash);
            deps.push(change.deps().to_vec());
        }
    }
    Ok((hashes, deps))
}

pub(super) fn load_full_graph(connection: &Connection, space: &str) -> StorageResult<Automerge> {
    let actor = load_actor(connection, space)?;
    let total_bytes = space_raw_bytes(connection, space)?;
    let mut graph = super::new_graph_with_actor(actor)?;
    if total_bytes <= STREAM_LOAD_THRESHOLD_BYTES {
        let mut statement =
            connection.prepare("SELECT hash, bytes FROM changes WHERE space = ?1")?;
        let rows = statement.query_map([space], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        let mut changes = Vec::new();
        for row in rows {
            let (hash, bytes) = row?;
            let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
            if change.hash().as_ref() != hash {
                return Err(StorageError::InvalidDatabase);
            }
            changes.push(change);
        }
        graph
            .apply_changes(changes)
            .map_err(|_| StorageError::InvalidDatabase)?;
        return Ok(graph);
    }
    let (hashes, deps) = scan_space_headers(connection, space)?;
    let (order, _) = topo_order_lenient(&hashes, &deps);
    drop(deps);
    let mut fetch =
        connection.prepare("SELECT bytes FROM changes WHERE space = ?1 AND hash = ?2")?;
    let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
    for idx in order {
        let bytes: Vec<u8> = fetch.query_row((space, hashes[idx].as_ref()), |r| r.get(0))?;
        let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash() != hashes[idx] {
            return Err(StorageError::InvalidDatabase);
        }
        batch.push(change);
        if batch.len() == APPLY_BATCH_SIZE {
            graph
                .apply_changes(std::mem::take(&mut batch))
                .map_err(|_| StorageError::InvalidDatabase)?;
        }
    }
    if !batch.is_empty() {
        graph
            .apply_changes(std::mem::take(&mut batch))
            .map_err(|_| StorageError::InvalidDatabase)?;
    }
    Ok(graph)
}

struct DecodedSlimItem {
    real_hash: ChangeHash,
    deps: Vec<ChangeHash>,
    decoded: automerge::legacy::Change,
    op_entries: Vec<[u8; 32]>,
}

struct DecodedSlimBatch {
    items: Vec<DecodedSlimItem>,
    desc_preds: Vec<OpId>,
    kept_descriptions: Vec<(OpId, String)>,
}

enum ScannedSpace {
    Small(Vec<(ChangeHash, Vec<u8>)>),
    Slim {
        items: Vec<DecodedSlimItem>,
        kept_descriptions: HashMap<OpId, String>,
    },
}

fn load_worker_threads(count: usize) -> usize {
    if count <= 64 {
        return 1;
    }
    std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, MAX_LOAD_THREADS))
        .unwrap_or(1)
}

fn decode_slim_chunk(
    chunk: Vec<(ChangeHash, Vec<u8>)>,
    keep_live_descriptions: bool,
) -> StorageResult<DecodedSlimBatch> {
    let mut items = Vec::with_capacity(chunk.len());
    let mut desc_preds = Vec::new();
    let mut kept_descriptions = Vec::new();
    for (expected_hash, bytes) in chunk {
        let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash() != expected_hash {
            return Err(StorageError::InvalidDatabase);
        }
        let deps = change.deps().to_vec();
        let mut decoded = change.decode();
        let op_entries = crate::space_index::precompute_op_entries(&decoded);
        if keep_live_descriptions {
            let mut local_non_root_makes: HashSet<ObjectId> = HashSet::new();
            let start = decoded.start_op.get();
            for (op_idx, op) in decoded.operations.iter().enumerate() {
                if op.obj_type().is_some() && op.obj != ObjectId::Root {
                    local_non_root_makes.insert(ObjectId::Id(OpId::new(
                        start + op_idx as u64,
                        &decoded.actor_id,
                    )));
                }
            }
            for (op_idx, op) in decoded.operations.iter_mut().enumerate() {
                if !matches!(&op.key, Key::Map(field) if field.as_str() == "description") {
                    continue;
                }
                let local_non_root = local_non_root_makes.contains(&op.obj);
                if !local_non_root {
                    for pred in op.pred.iter() {
                        desc_preds.push(pred.clone());
                    }
                }
                if let OpType::Put(value @ ScalarValue::Str(_)) = &mut op.action {
                    let original = std::mem::replace(value, ScalarValue::Str("".into()));
                    if !local_non_root
                        && let ScalarValue::Str(text) = original
                        && !text.is_empty()
                    {
                        kept_descriptions.push((
                            OpId::new(start + op_idx as u64, &decoded.actor_id),
                            text.to_string(),
                        ));
                    }
                }
            }
        } else {
            for op in &mut decoded.operations {
                if matches!(&op.key, Key::Map(field) if field.as_str() == "description")
                    && let OpType::Put(value @ ScalarValue::Str(_)) = &mut op.action
                {
                    *value = ScalarValue::Str("".into());
                }
            }
        }
        items.push(DecodedSlimItem {
            real_hash: expected_hash,
            deps,
            decoded,
            op_entries,
        });
    }
    Ok(DecodedSlimBatch {
        items,
        desc_preds,
        kept_descriptions,
    })
}

fn spawn_decode_slim_batch<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    mut raw_batch: Vec<(ChangeHash, Vec<u8>)>,
    max_workers: usize,
    keep_live_descriptions: bool,
) -> Vec<std::thread::ScopedJoinHandle<'scope, StorageResult<DecodedSlimBatch>>> {
    let workers = if raw_batch.len() <= 64 {
        1
    } else {
        max_workers.clamp(1, raw_batch.len())
    };
    let chunk_size = raw_batch.len().div_ceil(workers);
    let mut handles = Vec::with_capacity(workers);
    while !raw_batch.is_empty() {
        let take = raw_batch.len().min(chunk_size);
        let chunk: Vec<(ChangeHash, Vec<u8>)> = raw_batch.drain(..take).collect();
        handles.push(scope.spawn(move || decode_slim_chunk(chunk, keep_live_descriptions)));
    }
    handles
}

fn merge_slim_batch(
    batch: DecodedSlimBatch,
    keep_live_descriptions: bool,
    items: &mut Vec<DecodedSlimItem>,
    overwritten_desc_preds: &mut HashSet<OpId>,
    kept_descriptions: &mut HashMap<OpId, String>,
) {
    items.extend(batch.items);
    if keep_live_descriptions {
        for pred in batch.desc_preds {
            kept_descriptions.remove(&pred);
            overwritten_desc_preds.insert(pred);
        }
        for (op_id, text) in batch.kept_descriptions {
            if !overwritten_desc_preds.contains(&op_id) {
                kept_descriptions.insert(op_id, text);
            }
        }
    }
}

fn join_slim_handles(
    handles: Vec<std::thread::ScopedJoinHandle<'_, StorageResult<DecodedSlimBatch>>>,
    keep_live_descriptions: bool,
    items: &mut Vec<DecodedSlimItem>,
    overwritten_desc_preds: &mut HashSet<OpId>,
    kept_descriptions: &mut HashMap<OpId, String>,
) -> StorageResult<()> {
    let mut first_err = None;
    for handle in handles {
        match handle.join() {
            Ok(Ok(batch)) => {
                if first_err.is_none() {
                    merge_slim_batch(
                        batch,
                        keep_live_descriptions,
                        items,
                        overwritten_desc_preds,
                        kept_descriptions,
                    );
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
            Err(_) => {
                if first_err.is_none() {
                    first_err = Some(StorageError::Unavailable);
                }
            }
        }
    }
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn scan_space_stream(
    connection: &Connection,
    space: &str,
    slim_threshold: Option<usize>,
    keep_live_descriptions: bool,
) -> StorageResult<ScannedSpace> {
    let total_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, MAX_LOAD_THREADS))
        .unwrap_or(1);
    let pipeline_threads = total_threads.saturating_sub(1).max(1);
    let mut statement = connection.prepare("SELECT hash, bytes FROM changes WHERE space = ?1")?;
    let mut rows = statement.query([space])?;

    std::thread::scope(|scope| -> StorageResult<ScannedSpace> {
        let mut slim_mode = slim_threshold.is_none();
        let mut total_bytes = 0usize;
        let mut small_rows: Vec<(ChangeHash, Vec<u8>)> = Vec::new();
        let mut cur_batch: Vec<(ChangeHash, Vec<u8>)> = Vec::new();
        let mut in_flight: Option<
            Vec<std::thread::ScopedJoinHandle<'_, StorageResult<DecodedSlimBatch>>>,
        > = None;
        let mut items: Vec<DecodedSlimItem> = Vec::new();
        let mut overwritten_desc_preds: HashSet<OpId> = HashSet::new();
        let mut kept_descriptions: HashMap<OpId, String> = HashMap::new();

        while let Some(row) = rows.next()? {
            let hash_bytes: Vec<u8> = row.get(0)?;
            let hash_arr: [u8; 32] = hash_bytes
                .as_slice()
                .try_into()
                .map_err(|_| StorageError::InvalidDatabase)?;
            let expected_hash = ChangeHash(hash_arr);
            let bytes: Vec<u8> = row.get(1)?;
            if !slim_mode {
                total_bytes = total_bytes.saturating_add(bytes.len());
                small_rows.push((expected_hash, bytes));
                if let Some(threshold) = slim_threshold
                    && total_bytes > threshold
                {
                    slim_mode = true;
                    let mut initial = std::mem::take(&mut small_rows);
                    while initial.len() >= PARALLEL_DECODE_BATCH {
                        let batch: Vec<(ChangeHash, Vec<u8>)> =
                            initial.drain(..PARALLEL_DECODE_BATCH).collect();
                        if let Some(handles) = in_flight.take() {
                            join_slim_handles(
                                handles,
                                keep_live_descriptions,
                                &mut items,
                                &mut overwritten_desc_preds,
                                &mut kept_descriptions,
                            )?;
                        }
                        in_flight = Some(spawn_decode_slim_batch(
                            scope,
                            batch,
                            pipeline_threads,
                            keep_live_descriptions,
                        ));
                    }
                    cur_batch = initial;
                }
                continue;
            }
            cur_batch.push((expected_hash, bytes));
            if cur_batch.len() >= PARALLEL_DECODE_BATCH {
                if let Some(handles) = in_flight.take() {
                    join_slim_handles(
                        handles,
                        keep_live_descriptions,
                        &mut items,
                        &mut overwritten_desc_preds,
                        &mut kept_descriptions,
                    )?;
                }
                in_flight = Some(spawn_decode_slim_batch(
                    scope,
                    std::mem::take(&mut cur_batch),
                    pipeline_threads,
                    keep_live_descriptions,
                ));
            }
        }

        if !slim_mode {
            return Ok(ScannedSpace::Small(small_rows));
        }

        if let Some(handles) = in_flight.take() {
            join_slim_handles(
                handles,
                keep_live_descriptions,
                &mut items,
                &mut overwritten_desc_preds,
                &mut kept_descriptions,
            )?;
        }
        if !cur_batch.is_empty() {
            if total_threads <= 1 || cur_batch.len() <= 64 {
                let batch = decode_slim_chunk(cur_batch, keep_live_descriptions)?;
                merge_slim_batch(
                    batch,
                    keep_live_descriptions,
                    &mut items,
                    &mut overwritten_desc_preds,
                    &mut kept_descriptions,
                );
            } else {
                let handles = spawn_decode_slim_batch(
                    scope,
                    cur_batch,
                    total_threads,
                    keep_live_descriptions,
                );
                join_slim_handles(
                    handles,
                    keep_live_descriptions,
                    &mut items,
                    &mut overwritten_desc_preds,
                    &mut kept_descriptions,
                )?;
            }
        }
        Ok(ScannedSpace::Slim {
            items,
            kept_descriptions,
        })
    })
}

fn decode_raw_rows_small(mut raw_rows: Vec<(ChangeHash, Vec<u8>)>) -> StorageResult<Vec<Change>> {
    let workers = load_worker_threads(raw_rows.len());
    if workers <= 1 {
        let mut changes = Vec::with_capacity(raw_rows.len());
        for (expected_hash, bytes) in raw_rows {
            let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
            if change.hash() != expected_hash {
                return Err(StorageError::InvalidDatabase);
            }
            changes.push(change);
        }
        return Ok(changes);
    }
    let count = raw_rows.len();
    let chunk_size = count.div_ceil(workers);
    std::thread::scope(|scope| -> StorageResult<Vec<Change>> {
        let mut handles = Vec::with_capacity(workers);
        while !raw_rows.is_empty() {
            let take = raw_rows.len().min(chunk_size);
            let chunk: Vec<(ChangeHash, Vec<u8>)> = raw_rows.drain(..take).collect();
            handles.push(scope.spawn(move || -> StorageResult<Vec<Change>> {
                let mut out = Vec::with_capacity(chunk.len());
                for (expected_hash, bytes) in chunk {
                    let change =
                        Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
                    if change.hash() != expected_hash {
                        return Err(StorageError::InvalidDatabase);
                    }
                    out.push(change);
                }
                Ok(out)
            }));
        }
        let mut all = Vec::with_capacity(count);
        let mut first_err = None;
        for handle in handles {
            match handle.join() {
                Ok(Ok(part)) => {
                    if first_err.is_none() {
                        all.extend(part);
                    }
                }
                Ok(Err(err)) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
                Err(_) => {
                    if first_err.is_none() {
                        first_err = Some(StorageError::Unavailable);
                    }
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(all),
        }
    })
}

fn order_slim_items(items: &[DecodedSlimItem]) -> (Vec<usize>, bool) {
    let hashes: Vec<ChangeHash> = items.iter().map(|item| item.real_hash).collect();
    let dep_slices: Vec<&[ChangeHash]> = items.iter().map(|item| item.deps.as_slice()).collect();
    topo_order_lenient(&hashes, &dep_slices)
}

fn run_compacted_pipeline(
    actor: ActorId,
    produce: impl FnOnce(&mut dyn FnMut(Change) -> StorageResult<()>) -> StorageResult<()>,
) -> StorageResult<Automerge> {
    std::thread::scope(|scope| -> StorageResult<Automerge> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<Change>>(4);
        let applier = scope.spawn(move || -> StorageResult<Automerge> {
            let mut graph = super::new_graph_with_actor(actor)?;
            while let Ok(batch) = rx.recv() {
                graph
                    .apply_changes(batch)
                    .map_err(|_| StorageError::InvalidDatabase)?;
            }
            Ok(graph)
        });
        let produce_res = (|| -> StorageResult<()> {
            let mut batch = Vec::with_capacity(PIPELINE_APPLY_BATCH);
            produce(&mut |compact| {
                batch.push(compact);
                if batch.len() == PIPELINE_APPLY_BATCH
                    && tx.send(std::mem::take(&mut batch)).is_err()
                {
                    return Err(StorageError::InvalidDatabase);
                }
                Ok(())
            })?;
            if !batch.is_empty() && tx.send(batch).is_err() {
                return Err(StorageError::InvalidDatabase);
            }
            Ok(())
        })();
        drop(tx);
        let graph_res = applier.join().map_err(|_| StorageError::Unavailable)?;
        match (produce_res, graph_res) {
            (Ok(()), Ok(graph)) => Ok(graph),
            (_, Err(err)) => Err(err),
            (Err(err), Ok(_)) => Err(err),
        }
    })
}

pub(super) fn load_space_with_threshold(
    connection: &Connection,
    space: &str,
    slim_threshold: usize,
) -> StorageResult<CachedSpace> {
    let actor = load_actor(connection, space)?;
    let (items, mut kept_descriptions) =
        match scan_space_stream(connection, space, Some(slim_threshold), true)? {
            ScannedSpace::Small(raw_rows) => {
                let changes = decode_raw_rows_small(raw_rows)?;
                let mut graph = super::new_graph_with_actor(actor)?;
                graph
                    .apply_changes(changes)
                    .map_err(|_| StorageError::InvalidDatabase)?;
                let index = SpaceIndex::from_graph(&graph)?;
                return Ok(CachedSpace {
                    graph,
                    index,
                    slim: None,
                    last_used: 0,
                });
            }
            ScannedSpace::Slim {
                items,
                kept_descriptions,
            } => (items, kept_descriptions),
        };

    let (order, has_orphans) = order_slim_items(&items);
    if has_orphans {
        drop(items);
        drop(kept_descriptions);
        drop(order);
        let graph = load_full_graph(connection, space)?;
        let index = SpaceIndex::from_graph(&graph)?;
        return Ok(CachedSpace {
            graph,
            index,
            slim: None,
            last_used: 0,
        });
    }

    let mut slots: Vec<Option<DecodedSlimItem>> = items.into_iter().map(Some).collect();
    let mut slim = SlimData::new(slots.len());
    let mut index = SpaceIndex::new();
    let graph = run_compacted_pipeline(actor, |emit| {
        for idx in order {
            let mut item = slots[idx].take().ok_or(StorageError::InvalidDatabase)?;
            let mut compact_deps = Vec::with_capacity(item.deps.len());
            for dep in &item.deps {
                compact_deps.push(
                    *slim
                        .real_to_compact
                        .get(dep)
                        .ok_or(StorageError::InvalidDatabase)?,
                );
            }
            compact_deps.sort();
            slim.track_objects(&item.decoded);
            slim.record_blanked_descriptions(
                &mut index,
                item.real_hash,
                &item.decoded,
                &mut kept_descriptions,
            );
            let pending = index.ingest_decoded_precomputed_begin(
                &compact_deps,
                &item.decoded,
                &item.op_entries,
            )?;
            item.decoded.deps = compact_deps;
            item.decoded.hash = None;
            let compact = Change::from(item.decoded);
            let compact_hash = compact.hash();
            let compact_len = compact.raw_bytes().len();
            index.ingest_decoded_precomputed_finish(pending, compact_hash, compact_len)?;
            slim.real_to_compact.insert(item.real_hash, compact_hash);
            slim.compact_to_real.insert(compact_hash, item.real_hash);
            emit(compact)?;
        }
        Ok(())
    })?;
    index.set_applied_heads(graph.get_heads());
    Ok(CachedSpace {
        graph,
        index,
        slim: Some(slim),
        last_used: 0,
    })
}

pub(crate) fn load_compacted_space(
    connection: &Connection,
    space: &str,
) -> StorageResult<Option<(Automerge, SpaceIndex)>> {
    let actor = load_actor(connection, space)?;
    let ScannedSpace::Slim { items, .. } = scan_space_stream(connection, space, None, false)?
    else {
        return Err(StorageError::Unavailable);
    };
    let (order, has_orphans) = order_slim_items(&items);
    if has_orphans {
        return Ok(None);
    }
    let mut slots: Vec<Option<DecodedSlimItem>> = items.into_iter().map(Some).collect();
    let mut index = SpaceIndex::new();
    let mut mapped = HashMap::with_capacity(slots.len());
    let graph = run_compacted_pipeline(actor, |emit| {
        for idx in order {
            let mut item = slots[idx].take().ok_or(StorageError::InvalidDatabase)?;
            let mut new_deps = Vec::with_capacity(item.deps.len());
            for dep in &item.deps {
                new_deps.push(*mapped.get(dep).ok_or(StorageError::InvalidDatabase)?);
            }
            new_deps.sort();
            let pending = index.ingest_decoded_precomputed_begin(
                &new_deps,
                &item.decoded,
                &item.op_entries,
            )?;
            item.decoded.deps = new_deps;
            item.decoded.hash = None;
            let compact = Change::from(item.decoded);
            let compact_hash = compact.hash();
            let compact_len = compact.raw_bytes().len();
            index.ingest_decoded_precomputed_finish(pending, compact_hash, compact_len)?;
            mapped.insert(item.real_hash, compact_hash);
            emit(compact)?;
        }
        Ok(())
    })?;
    index.set_applied_heads(graph.get_heads());
    Ok(Some((graph, index)))
}

pub(crate) fn apply_changes_batched(
    graph: &mut Automerge,
    changes: &[Change],
) -> StorageResult<()> {
    let hashes: Vec<ChangeHash> = changes.iter().map(Change::hash).collect();
    let deps: Vec<Vec<ChangeHash>> = changes.iter().map(|c| c.deps().to_vec()).collect();
    let (order, _) = topo_order_lenient(&hashes, &deps);
    let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
    for idx in order {
        batch.push(changes[idx].clone());
        if batch.len() == APPLY_BATCH_SIZE {
            graph
                .apply_changes(std::mem::take(&mut batch))
                .map_err(|_| StorageError::InvalidDatabase)?;
        }
    }
    if !batch.is_empty() {
        graph
            .apply_changes(std::mem::take(&mut batch))
            .map_err(|_| StorageError::InvalidDatabase)?;
    }
    Ok(())
}
