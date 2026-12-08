use automerge::{ActorId, Automerge, Change, ChangeHash, ReadDoc, legacy::ObjectId};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap},
    io::{Cursor, Read, Seek, SeekFrom},
};
use zedone_core::{
    error::{CommandError, ErrorCode},
    spaces::SpaceSnapshot as ImportedSpace,
};

use super::{
    DIGEST, HEADER, ScannedEntry, SnapshotLimits, SnapshotMetadata, metadata_bytes, parse_change,
    scan_stream,
};
use crate::{
    StorageError, StorageResult, WriteContext, document::compact_decoded_change,
    space_index::SpaceIndex,
};

pub(crate) mod model;

const APPLY_BATCH_SIZE: usize = 64;

fn invalid() -> StorageError {
    CommandError {
        code: ErrorCode::InvalidRequest,
    }
    .into()
}

fn identifiers(values: BTreeSet<String>) -> StorageResult<BTreeMap<String, String>> {
    let mut fresh = BTreeSet::new();
    while fresh.len() < values.len() {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|_| StorageError::Unavailable)?;
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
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
    entries: &[ScannedEntry],
    by_hash: &HashMap<ChangeHash, usize>,
) -> StorageResult<Vec<usize>> {
    let count = entries.len();
    let mut indeg = vec![0u32; count];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (idx, entry) in entries.iter().enumerate() {
        for dep in &entry.deps {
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

fn read_change<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    len: u32,
    buf: &mut Vec<u8>,
) -> StorageResult<Change> {
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|_| StorageError::Unavailable)?;
    buf.resize(len as usize, 0);
    reader
        .read_exact(buf)
        .map_err(|_| StorageError::Unavailable)?;
    parse_change(buf).map_err(|_| invalid())
}

impl WriteContext<'_> {
    pub(crate) fn import_snapshot_stream<R: Read + Seek>(
        &mut self,
        reader: &mut R,
        total_len: u64,
        expected_file_sha256: Option<&[u8; 32]>,
        limits: SnapshotLimits,
    ) -> StorageResult<String> {
        let result = (|| {
            let scanned = scan_stream(reader, total_len, expected_file_sha256, limits)
                .map_err(|_| invalid())?;
            if !crate::columns::valid_id(&scanned.metadata.space) {
                return Err(invalid());
            }
            let order = strict_topo_order(&scanned.entries, &scanned.by_hash)?;
            let offsets: Vec<(u64, u32)> = scanned
                .entries
                .into_iter()
                .map(|entry| (entry.offset, entry.len))
                .collect();
            drop(scanned.by_hash);
            let metadata = scanned.metadata;

            let mut schema = model::Schema::new_collecting();
            let mut ids = BTreeSet::from([metadata.space.clone()]);
            let mut actor_hexes = BTreeSet::new();
            let mut buf = Vec::new();
            for &idx in &order {
                let (offset, len) = offsets[idx];
                let raw = read_change(reader, offset, len, &mut buf)?;
                let mut decoded = raw.decode();
                if !decoded.extra_bytes.is_empty() || decoded.author.is_some() {
                    return Err(invalid());
                }
                actor_hexes.insert(decoded.actor_id.to_hex_string());
                schema.visit(&mut decoded, &mut |id| {
                    ids.insert(id.into());
                    Ok(id.into())
                })?;
            }
            schema.finish_collection()?;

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

            let doc_actor = Automerge::new().get_actor().to_bytes().to_vec();
            let inserted_doc = self.connection().execute(
                "INSERT INTO documents(space, actor) VALUES (?1, ?2)",
                (&new_space, doc_actor),
            )?;
            let mut gen_bumps = inserted_doc as i64;

            let mut insert_change = self.connection().prepare(
                "INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, ?3) ON CONFLICT(space, hash) DO NOTHING",
            )?;
            let mut hashes = HashMap::<ChangeHash, ChangeHash>::with_capacity(order.len());
            let mut val_hashes = HashMap::<ChangeHash, ChangeHash>::with_capacity(order.len());
            let mut seen_new = BTreeSet::new();
            let mut encoded_size = HEADER + DIGEST + rewritten_meta_len;
            if encoded_size > limits.max_bytes {
                return Err(StorageError::Unavailable);
            }
            let mut val_graph = Automerge::new();
            let mut val_index = SpaceIndex::new();
            let mut val_batch = Vec::with_capacity(APPLY_BATCH_SIZE);

            for &idx in &order {
                let (offset, len) = offsets[idx];
                let raw = read_change(reader, offset, len, &mut buf)?;
                let mut decoded = raw.decode();
                let original = decoded.hash.ok_or_else(invalid)?;
                schema.visit(&mut decoded, &mut |id| {
                    ids.get(id).cloned().ok_or_else(invalid)
                })?;
                for operation in &mut decoded.operations {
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
                }
                decoded.actor_id = actors.get(&decoded.actor_id).cloned().ok_or_else(invalid)?;
                let original_deps = decoded.deps;
                decoded.deps = original_deps
                    .iter()
                    .map(|hash| hashes.get(hash).copied().ok_or_else(invalid))
                    .collect::<StorageResult<_>>()?;
                decoded.deps.sort();
                decoded.hash = None;
                let val_deps: Vec<ChangeHash> = original_deps
                    .iter()
                    .map(|hash| val_hashes.get(hash).copied().ok_or_else(invalid))
                    .collect::<StorageResult<_>>()?;
                let compact = compact_decoded_change(&decoded, val_deps);
                let rewritten = Change::from(decoded);
                parse_change(rewritten.raw_bytes()).map_err(|_| invalid())?;
                let new_hash = rewritten.hash();
                if !seen_new.insert(new_hash) {
                    return Err(invalid());
                }
                encoded_size = encoded_size
                    .checked_add(8)
                    .and_then(|s| s.checked_add(rewritten.raw_bytes().len()))
                    .ok_or(StorageError::Unavailable)?;
                if encoded_size > limits.max_bytes {
                    return Err(StorageError::Unavailable);
                }
                let inserted = insert_change.execute((
                    &new_space,
                    new_hash.as_ref(),
                    rewritten.raw_bytes(),
                ))?;
                gen_bumps = gen_bumps
                    .checked_add(inserted as i64)
                    .ok_or(StorageError::Unavailable)?;
                hashes.insert(original, new_hash);

                val_hashes.insert(original, compact.hash());
                val_batch.push(compact);
                if val_batch.len() == APPLY_BATCH_SIZE {
                    val_index.ingest_batch(&val_batch)?;
                    val_graph
                        .apply_changes(std::mem::take(&mut val_batch))
                        .map_err(|_| invalid())?;
                }
            }
            drop(insert_change);
            if !val_batch.is_empty() {
                val_index.ingest_batch(&val_batch)?;
                val_graph
                    .apply_changes(std::mem::take(&mut val_batch))
                    .map_err(|_| invalid())?;
            }
            if !val_graph.get_missing_deps(&[]).is_empty() {
                return Err(invalid());
            }
            val_index.set_applied_heads(val_graph.get_heads());
            drop(offsets);
            drop(order);
            drop(schema);
            drop(ids);
            drop(actors);
            drop(hashes);
            drop(val_hashes);
            drop(seen_new);
            drop(buf);

            model::validate_indexed(&val_graph, &val_index, &new_space)?;
            drop(val_index);
            drop(val_graph);

            self.record_direct_space_write(&new_space, gen_bumps)?;
            Ok(new_space)
        })();
        self.checked(result)
    }

    pub fn import_snapshot(
        &mut self,
        bytes: &[u8],
        limits: SnapshotLimits,
    ) -> StorageResult<ImportedSpace> {
        let result = (|| {
            let mut cursor = Cursor::new(bytes);
            let space =
                self.import_snapshot_stream(&mut cursor, bytes.len() as u64, None, limits)?;
            let (graph, index) = self.read().space(&space)?;
            crate::spaces::snapshot_indexed(graph, index, &space, true)
        })();
        self.checked(result)
    }
}
