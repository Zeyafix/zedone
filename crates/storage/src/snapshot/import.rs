use automerge::{
    ActorId, Automerge, Change, ChangeHash, ReadDoc, ScalarValue,
    legacy::{Key, ObjectId, OpType},
};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap},
    io::{Read, Seek, SeekFrom},
};
use zedone_core::{
    error::{CommandError, ErrorCode},
    spaces::SpaceSnapshot as ImportedSpace,
};

use super::{
    DIGEST, HEADER, MAGIC, SnapshotLimits, SnapshotMetadata, VERSION, decode_hex_bytes,
    metadata_bytes, parse_change,
};
use crate::{StorageError, StorageResult, WriteContext, document::compact_description_text};

pub(crate) mod model;

const PARALLEL_THRESHOLD: usize = 256;
const BULK_TRIGGER_THRESHOLD: usize = 256;
const EAGER_SUMMARY_CACHE_BYTES: usize = 1024 * 1024;
const DEFER_CHECKPOINT_CHANGES: usize = 1024;
const DEFER_CHECKPOINT_BYTES: usize = 4 * 1024 * 1024;
const MAX_IMPORT_THREADS: usize = 8;

fn invalid() -> StorageError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
    .into()
}

fn worker_threads(count: usize) -> usize {
    if count <= PARALLEL_THRESHOLD {
        return 1;
    }
    std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, MAX_IMPORT_THREADS))
        .unwrap_or(1)
}

fn format_hex_16(bytes: &[u8; 16]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 32];
    for (i, &b) in bytes.iter().enumerate() {
        out[i * 2] = DIGITS[(b >> 4) as usize];
        out[i * 2 + 1] = DIGITS[(b & 0x0f) as usize];
    }
    std::str::from_utf8(&out)
        .expect("hex digits are ascii")
        .to_owned()
}

fn identifiers(values: BTreeSet<String>) -> StorageResult<BTreeMap<String, String>> {
    let mut fresh = BTreeSet::new();
    while fresh.len() < values.len() {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| StorageError::Unavailable)?;
        let id = format_hex_16(&bytes);
        if crate::columns::valid_id(&id) && !values.contains(&id) {
            fresh.insert(id);
        }
    }
    Ok(values.into_iter().zip(fresh).collect())
}

fn hex_bytes(value: &str) -> StorageResult<Vec<u8>> {
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).map_err(|_| invalid()))
        .collect()
}

fn strict_topo_order(
    deps_list: &[Vec<ChangeHash>],
    by_hash: &HashMap<ChangeHash, usize>,
) -> StorageResult<Vec<usize>> {
    let count = deps_list.len();
    let mut indeg = vec![0u32; count];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (idx, deps) in deps_list.iter().enumerate() {
        for dep in deps {
            let &parent = by_hash.get(dep).ok_or_else(invalid)?;
            children[parent].push(idx);
            indeg[idx] += 1;
        }
    }
    let mut ready = BinaryHeap::new();
    for (idx, &deg) in indeg.iter().enumerate() {
        if deg == 0 {
            ready.push(Reverse(idx));
        }
    }
    let mut order = Vec::with_capacity(count);
    while let Some(Reverse(u)) = ready.pop() {
        order.push(u);
        for &v in &children[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 {
                ready.push(Reverse(v));
            }
        }
    }
    if order.len() != count {
        return Err(invalid());
    }
    Ok(order)
}

enum ValidationState {
    Ready(StorageResult<Option<ImportedSpace>>),
    Running(std::thread::JoinHandle<StorageResult<Option<ImportedSpace>>>),
}

pub(crate) struct PreparedImport {
    pub(crate) new_space: String,
    doc_actor: Vec<u8>,
    changes: Vec<(ChangeHash, Vec<u8>)>,
    total_change_bytes: usize,
    fingerprint_sum: [u64; 4],
    fingerprint_count: u64,
    validation: Option<ValidationState>,
}

impl PreparedImport {
    fn finish_validation(&mut self) -> StorageResult<Option<ImportedSpace>> {
        match self.validation.take() {
            Some(ValidationState::Ready(result)) => result,
            Some(ValidationState::Running(handle)) => {
                handle.join().map_err(|_| StorageError::Unavailable)?
            }
            None => Ok(None),
        }
    }
}

impl Drop for PreparedImport {
    fn drop(&mut self) {
        if let Some(ValidationState::Running(handle)) = self.validation.take() {
            let _ = handle.join();
        }
    }
}

struct RunningGuard(Option<std::thread::JoinHandle<StorageResult<Option<ImportedSpace>>>>);

impl RunningGuard {
    fn into_handle(mut self) -> std::thread::JoinHandle<StorageResult<Option<ImportedSpace>>> {
        self.0.take().expect("validation handle present")
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = handle.join();
        }
    }
}

struct CompactEntry {
    decoded: automerge::legacy::Change,
    dep_positions: Vec<usize>,
    op_entries: Vec<[u8; 32]>,
}

fn validate_compact_entries(
    entries: Vec<CompactEntry>,
    new_space: &str,
    has_retired_tag: bool,
) -> StorageResult<Option<ImportedSpace>> {
    let count = entries.len();
    let mut val_hashes = vec![ChangeHash([0; 32]); count];
    let mut compact_changes = Vec::with_capacity(count);
    let mut index = crate::space_index::SpaceIndex::new();
    for (pos, mut entry) in entries.into_iter().enumerate() {
        let mut deps: Vec<ChangeHash> =
            entry.dep_positions.iter().map(|&d| val_hashes[d]).collect();
        deps.sort();
        let pending = index
            .ingest_decoded_precomputed_begin(&deps, &entry.decoded, &entry.op_entries)
            .map_err(|_| invalid())?;
        entry.decoded.deps = deps;
        entry.decoded.hash = None;
        let compact = Change::from(entry.decoded);
        let compact_hash = compact.hash();
        index
            .ingest_decoded_precomputed_finish(pending, compact_hash, compact.raw_bytes().len())
            .map_err(|_| invalid())?;
        val_hashes[pos] = compact_hash;
        compact_changes.push(compact);
    }
    let mut graph = Automerge::new();
    graph
        .apply_changes(compact_changes)
        .map_err(|_| invalid())?;
    if !graph.get_missing_deps(&[]).is_empty() {
        return Err(invalid());
    }
    index.set_applied_heads(graph.get_heads());
    model::validate_imported(&graph, new_space, has_retired_tag)?;
    crate::spaces::snapshot_summary_indexed(&graph, &index, new_space, false).map_err(|_| invalid())
}

fn rewrite_change_pair(
    schema: &model::Schema,
    ids: &BTreeMap<String, String>,
    actors: &BTreeMap<ActorId, ActorId>,
    decoded: &mut automerge::legacy::Change,
) -> StorageResult<(automerge::legacy::Change, Vec<[u8; 32]>)> {
    schema.rewrite(decoded, ids)?;
    let mut compact_ops = Vec::with_capacity(decoded.operations.len());
    for operation in &mut decoded.operations {
        let keep_desc_hash = schema.is_multi_desc_version(&operation.obj);
        if let ObjectId::Id(id) = &mut operation.obj {
            id.1 = actors.get(&id.1).cloned().ok_or_else(invalid)?;
        }
        operation.pred = operation
            .pred
            .iter()
            .map(|id| {
                Ok(automerge::legacy::OpId::new(
                    id.counter(),
                    actors.get(id.actor()).ok_or_else(invalid)?,
                ))
            })
            .collect::<StorageResult<Vec<_>>>()?
            .into();
        if let Key::Map(field) = &operation.key
            && field.as_str() == "description"
            && let OpType::Put(ScalarValue::Str(text)) = &operation.action
        {
            let mut compact_op = operation.clone();
            compact_op.action = if keep_desc_hash {
                OpType::Put(ScalarValue::Str(
                    compact_description_text(text.as_str()).into(),
                ))
            } else {
                OpType::Put(ScalarValue::Str("".into()))
            };
            compact_ops.push(compact_op);
        } else {
            compact_ops.push(operation.clone());
        }
    }
    decoded.actor_id = actors.get(&decoded.actor_id).cloned().ok_or_else(invalid)?;
    let op_entries = crate::space_index::precompute_op_entries(decoded);
    Ok((
        automerge::legacy::Change {
            operations: compact_ops,
            actor_id: decoded.actor_id.clone(),
            hash: None,
            seq: decoded.seq,
            start_op: decoded.start_op,
            time: decoded.time,
            message: decoded.message.clone(),
            deps: Vec::new(),
            extra_bytes: Vec::new(),
            author: None,
        },
        op_entries,
    ))
}

fn parse_record_slice(
    slice: &[u8],
) -> StorageResult<(ChangeHash, Vec<ChangeHash>, automerge::legacy::Change)> {
    let raw = parse_change(slice).map_err(|_| invalid())?;
    let hash = raw.hash();
    let deps = raw.deps().to_vec();
    let decoded = raw.decode();
    if !decoded.extra_bytes.is_empty() || decoded.author.is_some() {
        return Err(invalid());
    }
    Ok((hash, deps, decoded))
}

fn verify_archive_digests(
    raw: &[u8],
    body_end: usize,
    expected_file_sha256: Option<&[u8; 32]>,
) -> bool {
    let mut hasher = Sha256::new();
    hasher.update(&raw[..body_end]);
    let body_digest = hasher.clone().finalize();
    if body_digest.as_slice() != &raw[body_end..] {
        return false;
    }
    if let Some(expected) = expected_file_sha256 {
        hasher.update(&raw[body_end..]);
        if hasher.finalize().as_slice() != expected {
            return false;
        }
    }
    true
}

pub(crate) fn prepare_import_bytes(
    raw: Vec<u8>,
    expected_file_sha256: Option<&[u8; 32]>,
    limits: SnapshotLimits,
) -> StorageResult<PreparedImport> {
    let total_len = raw.len();
    if total_len > limits.max_bytes || total_len < HEADER + DIGEST {
        return Err(invalid());
    }
    if &raw[..8] != MAGIC || raw[8..12] != VERSION.to_le_bytes() {
        return Err(invalid());
    }
    let metadata_len = usize::try_from(u64::from_le_bytes(raw[12..20].try_into().unwrap()))
        .map_err(|_| invalid())?;
    let count = usize::try_from(u64::from_le_bytes(raw[20..28].try_into().unwrap()))
        .map_err(|_| invalid())?;
    if count > limits.max_changes {
        return Err(invalid());
    }
    let body_end = total_len - DIGEST;
    let mut pos = HEADER;
    if metadata_len > body_end.saturating_sub(pos) {
        return Err(invalid());
    }
    let metadata: SnapshotMetadata =
        serde_json::from_slice(&raw[pos..pos + metadata_len]).map_err(|_| invalid())?;
    metadata_bytes(&metadata).map_err(|_| invalid())?;
    if !crate::columns::valid_id(&metadata.space) {
        return Err(invalid());
    }
    pos += metadata_len;
    if count > body_end.saturating_sub(pos) / 9 {
        return Err(invalid());
    }
    let mut slices = Vec::with_capacity(count);
    for _ in 0..count {
        if body_end.saturating_sub(pos) < 8 {
            return Err(invalid());
        }
        let len = usize::try_from(u64::from_le_bytes(raw[pos..pos + 8].try_into().unwrap()))
            .map_err(|_| invalid())?;
        pos += 8;
        if len > body_end.saturating_sub(pos) {
            return Err(invalid());
        }
        slices.push((pos, pos + len));
        pos += len;
    }
    if pos != body_end {
        return Err(invalid());
    }

    let threads = worker_threads(count);
    let parsed = if threads <= 1 {
        if !verify_archive_digests(&raw, body_end, expected_file_sha256) {
            return Err(invalid());
        }
        let mut out = Vec::with_capacity(count);
        for (start, end) in slices {
            out.push(parse_record_slice(&raw[start..end])?);
        }
        out
    } else {
        std::thread::scope(|scope| -> StorageResult<_> {
            let raw_ref = raw.as_slice();
            let sha_handle = scope
                .spawn(move || verify_archive_digests(raw_ref, body_end, expected_file_sha256));
            let parse_threads = threads.saturating_sub(1).max(1);
            let chunk_size = slices.len().div_ceil(parse_threads);
            let mut handles = Vec::with_capacity(parse_threads);
            for chunk in slices.chunks(chunk_size) {
                handles.push(scope.spawn(move || {
                    let mut out = Vec::with_capacity(chunk.len());
                    for &(start, end) in chunk {
                        out.push(parse_record_slice(&raw_ref[start..end])?);
                    }
                    Ok::<_, StorageError>(out)
                }));
            }
            let mut all = Vec::with_capacity(count);
            for handle in handles {
                all.extend(handle.join().map_err(|_| StorageError::Unavailable)??);
            }
            let sha_ok = sha_handle.join().map_err(|_| StorageError::Unavailable)?;
            if !sha_ok {
                return Err(invalid());
            }
            Ok(all)
        })?
    };
    drop(raw);

    let mut by_hash = HashMap::with_capacity(count);
    let mut deps_list = Vec::with_capacity(count);
    let mut decoded_vec = Vec::with_capacity(count);
    let mut previous_hash: Option<ChangeHash> = None;
    for (idx, (hash, deps, decoded)) in parsed.into_iter().enumerate() {
        if previous_hash.is_some_and(|prev| prev >= hash) {
            return Err(invalid());
        }
        previous_hash = Some(hash);
        by_hash.insert(hash, idx);
        deps_list.push(deps);
        decoded_vec.push(Some(decoded));
    }

    let order = strict_topo_order(&deps_list, &by_hash)?;
    let mut topo_pos = vec![0usize; count];
    for (pos, &idx) in order.iter().enumerate() {
        topo_pos[idx] = pos;
    }

    let mut ordered_full: Vec<automerge::legacy::Change> = Vec::with_capacity(count);
    let mut ordered_dep_positions: Vec<Vec<usize>> = Vec::with_capacity(count);
    for &idx in &order {
        let decoded = decoded_vec[idx].take().expect("change present once");
        let dep_positions = deps_list[idx]
            .iter()
            .map(|dep| topo_pos[*by_hash.get(dep).expect("dep validated")])
            .collect();
        ordered_full.push(decoded);
        ordered_dep_positions.push(dep_positions);
    }
    drop(decoded_vec);
    drop(deps_list);
    drop(by_hash);
    drop(order);
    drop(topo_pos);

    let mut schema = model::Schema::new_collecting();
    let mut ids = BTreeSet::from([metadata.space.clone()]);
    let mut actor_hexes = BTreeSet::new();
    for decoded in &ordered_full {
        actor_hexes.insert(decoded.actor_id.to_hex_string());
        schema.collect(decoded, &mut ids)?;
    }
    schema.finish_collection()?;
    let has_retired_tag = schema.has_retired_tag();

    let ids = identifiers(ids)?;
    let actor_map = identifiers(actor_hexes)?;
    let mut actors = BTreeMap::new();
    for (old_hex, new_hex) in actor_map {
        actors.insert(
            ActorId::from(hex_bytes(&old_hex)?),
            ActorId::from(hex_bytes(&new_hex)?),
        );
    }
    let new_space = ids.get(&metadata.space).cloned().ok_or_else(invalid)?;
    let rewritten_meta_len = metadata_bytes(&SnapshotMetadata {
        space: new_space.clone(),
        created_at_unix_ms: metadata.created_at_unix_ms,
    })
    .map_err(|_| invalid())?
    .len();
    let mut encoded_size = HEADER + DIGEST + rewritten_meta_len;
    if encoded_size > limits.max_bytes {
        return Err(StorageError::Unavailable);
    }

    let compact_decoded = if threads <= 1 {
        let mut out = Vec::with_capacity(count);
        for decoded in &mut ordered_full {
            out.push(rewrite_change_pair(&schema, &ids, &actors, decoded)?);
        }
        out
    } else {
        std::thread::scope(|scope| -> StorageResult<_> {
            let schema_ref = &schema;
            let ids_ref = &ids;
            let actors_ref = &actors;
            let chunk_size = ordered_full.len().div_ceil(threads);
            let mut handles = Vec::with_capacity(threads);
            for chunk in ordered_full.chunks_mut(chunk_size) {
                handles.push(scope.spawn(move || {
                    let mut out = Vec::with_capacity(chunk.len());
                    for decoded in chunk {
                        out.push(rewrite_change_pair(
                            schema_ref, ids_ref, actors_ref, decoded,
                        )?);
                    }
                    Ok::<_, StorageError>(out)
                }));
            }
            let mut all = Vec::with_capacity(count);
            for handle in handles {
                all.extend(handle.join().map_err(|_| StorageError::Unavailable)??);
            }
            Ok(all)
        })?
    };
    drop(schema);
    drop(ids);
    drop(actors);

    let compact_entries: Vec<CompactEntry> = compact_decoded
        .into_iter()
        .zip(ordered_dep_positions.iter())
        .map(|((decoded, op_entries), deps)| CompactEntry {
            decoded,
            dep_positions: deps.clone(),
            op_entries,
        })
        .collect();

    let doc_actor = Automerge::new().get_actor().to_bytes().to_vec();

    let mut ready_summary = None;
    let validation_guard = if count > PARALLEL_THRESHOLD {
        let space_for_val = new_space.clone();
        let handle = std::thread::Builder::new()
            .name("zedone-import-validation".into())
            .spawn(move || {
                validate_compact_entries(compact_entries, &space_for_val, has_retired_tag)
            })
            .map_err(|_| StorageError::Unavailable)?;
        Some(RunningGuard(Some(handle)))
    } else {
        ready_summary = validate_compact_entries(compact_entries, &new_space, has_retired_tag)?;
        None
    };

    let mut hashes = vec![ChangeHash([0; 32]); count];
    let mut seen_new = BTreeSet::new();
    let mut changes = Vec::with_capacity(count);
    let mut total_change_bytes = 0usize;
    let mut fingerprint_sum = [0u64; 4];
    let mut fingerprint_count = 0u64;
    for (pos, (mut decoded, dep_positions)) in ordered_full
        .into_iter()
        .zip(ordered_dep_positions)
        .enumerate()
    {
        decoded.deps = dep_positions.iter().map(|&d| hashes[d]).collect();
        decoded.deps.sort();
        decoded.hash = None;
        let rewritten = Change::from(decoded);
        let new_hash = rewritten.hash();
        let raw_bytes = rewritten.raw_bytes();
        if raw_bytes.len() <= 8
            || raw_bytes[8] != 1
            || raw_bytes[4..8] != new_hash.as_ref()[..4]
            || !seen_new.insert(new_hash)
        {
            return Err(invalid());
        }
        encoded_size = encoded_size
            .checked_add(8)
            .and_then(|s| s.checked_add(raw_bytes.len()))
            .ok_or(StorageError::Unavailable)?;
        if encoded_size > limits.max_bytes {
            return Err(StorageError::Unavailable);
        }
        total_change_bytes = total_change_bytes.saturating_add(raw_bytes.len());
        crate::spaces::summary_cache::accumulate_hash(
            &mut fingerprint_sum,
            &mut fingerprint_count,
            &new_hash.0,
        );
        hashes[pos] = new_hash;
        changes.push((new_hash, raw_bytes.to_vec()));
    }
    changes.sort_unstable_by_key(|a| a.0);

    let validation = match validation_guard {
        Some(guard) => ValidationState::Running(guard.into_handle()),
        None => ValidationState::Ready(Ok(ready_summary)),
    };

    Ok(PreparedImport {
        new_space,
        doc_actor,
        changes,
        total_change_bytes,
        fingerprint_sum,
        fingerprint_count,
        validation: Some(validation),
    })
}

pub(crate) fn prepare_import_hex(
    archive: &str,
    limits: SnapshotLimits,
) -> StorageResult<PreparedImport> {
    let raw = decode_hex_bytes(archive, limits).map_err(|_| invalid())?;
    prepare_import_bytes(raw, None, limits)
}

pub(crate) fn read_exact_bounded<R: Read + Seek>(
    reader: &mut R,
    total_len: u64,
    limits: SnapshotLimits,
) -> StorageResult<Vec<u8>> {
    let total_usize = usize::try_from(total_len).map_err(|_| invalid())?;
    if total_usize > limits.max_bytes || total_usize < HEADER + DIGEST {
        return Err(invalid());
    }
    reader
        .seek(SeekFrom::Start(0))
        .map_err(|_| StorageError::Unavailable)?;
    let mut raw = vec![0u8; total_usize];
    reader.read_exact(&mut raw).map_err(|_| invalid())?;
    let mut trailing = [0u8; 1];
    if matches!(reader.read(&mut trailing), Ok(n) if n > 0) {
        return Err(invalid());
    }
    Ok(raw)
}

impl WriteContext<'_> {
    pub(crate) fn persist_prepared_import(
        &mut self,
        mut prepared: PreparedImport,
    ) -> StorageResult<String> {
        let result = (|| {
            let new_space = prepared.new_space.clone();
            let inserted_doc = self.connection().execute(
                "INSERT INTO documents(space, actor) VALUES (?1, ?2)",
                (&new_space, &prepared.doc_actor),
            )?;
            let mut gen_bumps = inserted_doc as i64;

            let use_bulk_trigger = prepared.changes.len() >= BULK_TRIGGER_THRESHOLD;
            if use_bulk_trigger {
                crate::document::disable_change_insert_trigger(self.connection())?;
            }
            let mut inserted_changes = 0i64;
            let insert_res = (|| -> StorageResult<()> {
                let mut insert_change = self.connection().prepare(
                    "INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, ?3) ON CONFLICT(space, hash) DO NOTHING",
                )?;
                for (new_hash, bytes) in &prepared.changes {
                    let inserted =
                        insert_change.execute((&new_space, new_hash.as_ref(), bytes.as_slice()))?;
                    inserted_changes = inserted_changes
                        .checked_add(inserted as i64)
                        .ok_or(StorageError::Unavailable)?;
                }
                Ok(())
            })();
            if use_bulk_trigger {
                let restore_res = crate::document::restore_change_insert_trigger(
                    self.connection(),
                    inserted_changes,
                );
                insert_res?;
                restore_res?;
            } else {
                insert_res?;
            }
            gen_bumps = gen_bumps
                .checked_add(inserted_changes)
                .ok_or(StorageError::Unavailable)?;

            let eager_summary_cache = prepared.changes.len() >= BULK_TRIGGER_THRESHOLD
                || prepared.total_change_bytes >= EAGER_SUMMARY_CACHE_BYTES;
            let defer_checkpoint = prepared.changes.len() >= DEFER_CHECKPOINT_CHANGES
                || prepared.total_change_bytes >= DEFER_CHECKPOINT_BYTES;
            prepared.changes.clear();
            prepared.changes.shrink_to_fit();

            let summary = prepared.finish_validation()?;

            if defer_checkpoint {
                self.mark_defer_wal_checkpoint();
            }
            self.record_direct_space_write(&new_space, gen_bumps)?;
            if eager_summary_cache
                && let Some(summary) = summary
                && u64::try_from(inserted_changes).ok() == Some(prepared.fingerprint_count)
            {
                crate::spaces::summary_cache::store(
                    self.connection(),
                    &new_space,
                    &summary,
                    prepared.fingerprint_sum,
                    prepared.fingerprint_count,
                )?;
            }
            Ok(new_space)
        })();
        self.checked(result)
    }

    pub(crate) fn import_snapshot_stream<R: Read + Seek>(
        &mut self,
        reader: &mut R,
        total_len: u64,
        expected_file_sha256: Option<&[u8; 32]>,
        limits: SnapshotLimits,
    ) -> StorageResult<String> {
        let result = (|| {
            let raw = read_exact_bounded(reader, total_len, limits)?;
            let prepared = prepare_import_bytes(raw, expected_file_sha256, limits)?;
            self.persist_prepared_import(prepared)
        })();
        self.checked(result)
    }

    pub(crate) fn import_snapshot_hex(
        &mut self,
        archive: &str,
        limits: SnapshotLimits,
    ) -> StorageResult<String> {
        let result = (|| {
            let prepared = prepare_import_hex(archive, limits)?;
            self.persist_prepared_import(prepared)
        })();
        self.checked(result)
    }

    pub fn import_snapshot(
        &mut self,
        bytes: &[u8],
        limits: SnapshotLimits,
    ) -> StorageResult<ImportedSpace> {
        let result = (|| {
            let prepared = prepare_import_bytes(bytes.to_vec(), None, limits)?;
            let space = self.persist_prepared_import(prepared)?;
            let (graph, index) = self.read().space(&space)?;
            crate::spaces::snapshot_indexed(graph, index, &space, true)
        })();
        self.checked(result)
    }
}
