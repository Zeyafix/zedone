use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    io::{Read, Write},
};

use automerge::{
    ActorId, Automerge, Change, ChangeHash, ObjId, ReadDoc, ScalarValue,
    legacy::{Key, ObjectId, OpId, OpType},
    sync::State,
    transaction::Transaction,
};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use zedone_core::replay::RecordedCommand;

use crate::{StorageError, StorageResult, space_index::SpaceIndex};

const RECORDED_ZLIB_MAGIC: &[u8; 8] = b"\0ZEDZLIB";
const RECORDED_COMPRESS_THRESHOLD: usize = 128;
const MAX_RECORDED_BYTES: usize = 2 * zedone_core::snapshots::MAX_ARCHIVE_BYTES + 131_072;

pub(crate) fn encode_recorded_blob(raw: &[u8]) -> StorageResult<Vec<u8>> {
    if raw.len() > MAX_RECORDED_BYTES {
        return Err(StorageError::Unavailable);
    }
    let must_wrap = raw.starts_with(RECORDED_ZLIB_MAGIC);
    if must_wrap || raw.len() >= RECORDED_COMPRESS_THRESHOLD {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder
            .write_all(raw)
            .map_err(|_| StorageError::Unavailable)?;
        let compressed = encoder.finish().map_err(|_| StorageError::Unavailable)?;
        if must_wrap || RECORDED_ZLIB_MAGIC.len() + compressed.len() < raw.len() {
            let mut out = Vec::with_capacity(RECORDED_ZLIB_MAGIC.len() + compressed.len());
            out.extend_from_slice(RECORDED_ZLIB_MAGIC);
            out.extend_from_slice(&compressed);
            return Ok(out);
        }
    }
    Ok(raw.to_vec())
}

pub(crate) fn decode_recorded_blob(stored: Vec<u8>) -> StorageResult<Vec<u8>> {
    if !stored.starts_with(RECORDED_ZLIB_MAGIC) {
        return Ok(stored);
    }
    let payload = &stored[RECORDED_ZLIB_MAGIC.len()..];
    let mut decoder = ZlibDecoder::new(payload);
    let mut out = Vec::new();
    let limit = (MAX_RECORDED_BYTES as u64)
        .checked_add(1)
        .ok_or(StorageError::InvalidDatabase)?;
    decoder
        .by_ref()
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|_| StorageError::InvalidDatabase)?;
    if out.len() > MAX_RECORDED_BYTES || decoder.total_in() != payload.len() as u64 {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(out)
}

const MAX_CACHED_SPACES: usize = 16;
const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;
const STREAM_LOAD_THRESHOLD_BYTES: usize = 4 * 1024 * 1024;
const APPLY_BATCH_SIZE: usize = 64;
const HEADER_PREFIX_BYTES: i64 = 512;
const AUTOMERGE_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];

pub(crate) struct SlimData {
    real_to_compact: HashMap<ChangeHash, ChangeHash>,
    compact_to_real: HashMap<ChangeHash, ChangeHash>,
    card_history_hashes: HashMap<String, Vec<ChangeHash>>,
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

    fn track_objects(&mut self, decoded: &automerge::legacy::Change) {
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

    fn record_compacted_descriptions(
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

    fn prune_overwritten_live_descriptions(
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

pub(crate) struct CachedSpace {
    pub(crate) graph: Automerge,
    pub(crate) index: SpaceIndex,
    pub(crate) slim: Option<SlimData>,
    last_used: u64,
}

pub(crate) struct FlushedDocuments {
    spaces: Vec<(String, CachedSpace)>,
    expected_gen_bumps: i64,
    pub(crate) cleanup_uploads: bool,
}

pub(crate) struct DocumentCache {
    entries: BTreeMap<String, CachedSpace>,
    tick: u64,
    data_version: Option<i64>,
    local_gen: Option<i64>,
    slim_threshold: usize,
    byte_limit: usize,
    defer_next_miss: bool,
}

impl DocumentCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            tick: 0,
            data_version: None,
            local_gen: None,
            slim_threshold: STREAM_LOAD_THRESHOLD_BYTES,
            byte_limit: MAX_CACHED_BYTES,
            defer_next_miss: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_byte_limit(&mut self, bytes: usize) {
        self.byte_limit = bytes;
        self.evict_if_needed();
    }

    #[cfg(test)]
    pub(crate) fn set_slim_threshold(&mut self, bytes: usize) {
        self.slim_threshold = bytes;
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.defer_next_miss = false;
        self.data_version = None;
        self.local_gen = None;
    }

    pub(crate) fn begin_tx(&mut self, connection: &Connection) -> StorageResult<i64> {
        let dv = data_version(connection)?;
        let generation = doc_gen(connection)?;
        if self.data_version != Some(dv) || self.local_gen != Some(generation) {
            self.clear();
            self.data_version = Some(dv);
            self.local_gen = Some(generation);
        }
        Ok(generation)
    }

    fn can_serve(&self, connection: &Connection, expected_bumps: i64) -> StorageResult<bool> {
        let dv = data_version(connection)?;
        let generation = doc_gen(connection)?;
        Ok(self.data_version == Some(dv)
            && self
                .local_gen
                .and_then(|base| base.checked_add(expected_bumps))
                == Some(generation))
    }

    fn total_bytes(&self) -> usize {
        self.entries.values().fold(0usize, |acc, s| {
            acc.saturating_add(s.index.approx_bytes().saturating_mul(2))
        })
    }

    fn evict_if_needed(&mut self) {
        while self.entries.len() > MAX_CACHED_SPACES
            || (self.entries.len() > 1 && self.total_bytes() > self.byte_limit)
        {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    fn admit_read(&mut self, connection: &Connection, space: &str) -> StorageResult<bool> {
        if let Some(entry) = self.entries.get_mut(space) {
            self.tick = self.tick.wrapping_add(1);
            entry.last_used = self.tick;
            return Ok(true);
        }
        if std::mem::take(&mut self.defer_next_miss) && !self.entries.is_empty() {
            return Ok(false);
        }
        let mut loaded = load_space_with_threshold(connection, space, self.slim_threshold)?;
        self.tick = self.tick.wrapping_add(1);
        loaded.last_used = self.tick;
        self.entries.insert(space.to_owned(), loaded);
        self.evict_if_needed();
        Ok(true)
    }

    fn get(&self, space: &str) -> Option<&CachedSpace> {
        self.entries.get(space)
    }

    fn take(&mut self, space: &str) -> Option<CachedSpace> {
        self.entries.remove(space)
    }

    pub(crate) fn commit_flushed(
        &mut self,
        connection: &Connection,
        flushed: FlushedDocuments,
        gen_before: i64,
        gen_after: i64,
    ) {
        if gen_before.checked_add(flushed.expected_gen_bumps) == Some(gen_after) {
            let wrote_documents = !flushed.spaces.is_empty();
            for (space, mut cached) in flushed.spaces {
                self.tick = self.tick.wrapping_add(1);
                cached.last_used = self.tick;
                self.entries.insert(space, cached);
            }
            self.evict_if_needed();
            if wrote_documents {
                self.defer_next_miss = self.total_bytes() > self.byte_limit;
            }
            self.local_gen = Some(gen_after);
            self.data_version = data_version(connection).ok();
        } else {
            self.clear();
        }
    }
}

pub(crate) fn install_cache_triggers(connection: &Connection) -> StorageResult<()> {
    connection.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS _zedone_doc_gen (id INTEGER PRIMARY KEY CHECK (id = 1), gen INTEGER NOT NULL);
         INSERT OR IGNORE INTO temp._zedone_doc_gen(id, gen) VALUES (1, 0);
         CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_di AFTER INSERT ON documents BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;
         CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_du AFTER UPDATE ON documents BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;
         CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_dd AFTER DELETE ON documents BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;
         CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_ci AFTER INSERT ON changes BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;
         CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_cu AFTER UPDATE ON changes BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;
         CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_cd AFTER DELETE ON changes BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;",
    )?;
    Ok(())
}

pub(crate) fn doc_gen(connection: &Connection) -> StorageResult<i64> {
    Ok(connection.query_row(
        "SELECT gen FROM temp._zedone_doc_gen WHERE id = 1",
        [],
        |r| r.get(0),
    )?)
}

fn data_version(connection: &Connection) -> StorageResult<i64> {
    Ok(connection.pragma_query_value(None, "data_version", |r| r.get(0))?)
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

pub(crate) fn compact_decoded_change(
    decoded: &automerge::legacy::Change,
    mut deps: Vec<ChangeHash>,
) -> Change {
    deps.sort();
    let operations = decoded
        .operations
        .iter()
        .map(|op| {
            if let Key::Map(field) = &op.key
                && field.as_str() == "description"
                && let OpType::Put(ScalarValue::Str(text)) = &op.action
            {
                let mut compacted = op.clone();
                compacted.action = OpType::Put(ScalarValue::Str(
                    compact_description_text(text.as_str()).into(),
                ));
                compacted
            } else {
                op.clone()
            }
        })
        .collect();
    Change::from(automerge::legacy::Change {
        operations,
        actor_id: decoded.actor_id.clone(),
        hash: None,
        seq: decoded.seq,
        start_op: decoded.start_op,
        time: decoded.time,
        message: decoded.message.clone(),
        deps,
        extra_bytes: decoded.extra_bytes.clone(),
        author: decoded.author.clone(),
    })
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

fn blank_description_change(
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

pub(crate) fn topo_order_lenient(
    hashes: &[ChangeHash],
    deps_list: &[Vec<ChangeHash>],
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
        for dep in deps {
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

fn read_uleb128(input: &mut &[u8]) -> Option<usize> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    loop {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        if shift >= 64 {
            return None;
        }
        let low = u64::from(byte & 0x7f);
        if shift == 63 && low > 1 {
            return None;
        }
        value |= low << shift;
        if byte & 0x80 == 0 {
            return usize::try_from(value).ok();
        }
        shift += 7;
    }
}

pub(crate) fn parse_change_deps_prefix(prefix: &[u8]) -> Option<Vec<ChangeHash>> {
    if prefix.len() < 10 || prefix[0..4] != AUTOMERGE_MAGIC || prefix[8] != 1 {
        return None;
    }
    let mut rest = &prefix[9..];
    let _chunk_len = read_uleb128(&mut rest)?;
    let num_deps = read_uleb128(&mut rest)?;
    let needed = num_deps.checked_mul(32)?;
    if rest.len() < needed {
        return None;
    }
    let mut deps = Vec::with_capacity(num_deps);
    for chunk in rest[..needed].as_chunks::<32>().0 {
        deps.push(ChangeHash(*chunk));
    }
    Some(deps)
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

fn load_full_graph(connection: &Connection, space: &str) -> StorageResult<Automerge> {
    let actor = load_actor(connection, space)?;
    let total_bytes = space_raw_bytes(connection, space)?;
    let mut graph = Automerge::new().with_actor(actor);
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

fn load_space_with_threshold(
    connection: &Connection,
    space: &str,
    slim_threshold: usize,
) -> StorageResult<CachedSpace> {
    let actor = load_actor(connection, space)?;
    let total_bytes = space_raw_bytes(connection, space)?;
    if total_bytes <= slim_threshold {
        let mut graph = Automerge::new().with_actor(actor);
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
        let index = SpaceIndex::from_graph(&graph)?;
        return Ok(CachedSpace {
            graph,
            index,
            slim: None,
            last_used: 0,
        });
    }
    let (hashes, deps) = scan_space_headers(connection, space)?;
    let (order, has_orphans) = topo_order_lenient(&hashes, &deps);
    drop(deps);
    let mut fetch =
        connection.prepare("SELECT bytes FROM changes WHERE space = ?1 AND hash = ?2")?;
    let mut graph = Automerge::new().with_actor(actor);
    let mut index = SpaceIndex::new();
    let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
    if has_orphans {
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
        index.sync_with_graph(&graph)?;
        return Ok(CachedSpace {
            graph,
            index,
            slim: None,
            last_used: 0,
        });
    }

    let mut slim = SlimData::new(hashes.len());
    for idx in order {
        let bytes: Vec<u8> = fetch.query_row((space, hashes[idx].as_ref()), |r| r.get(0))?;
        let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash() != hashes[idx] {
            return Err(StorageError::InvalidDatabase);
        }
        let mut decoded = change.decode();
        let mut compact_deps = Vec::with_capacity(change.deps().len());
        for dep in change.deps() {
            compact_deps.push(
                *slim
                    .real_to_compact
                    .get(dep)
                    .ok_or(StorageError::InvalidDatabase)?,
            );
        }
        compact_deps.sort();
        let compact = blank_description_change(&mut decoded, compact_deps.clone());
        let compact_hash = compact.hash();
        let compact_len = compact.raw_bytes().len();
        slim.track_objects(&decoded);
        slim.record_compacted_descriptions(&mut index, hashes[idx], &decoded);
        index.ingest_decoded_with_hash(compact_hash, &compact_deps, &decoded, compact_len)?;
        slim.real_to_compact.insert(hashes[idx], compact_hash);
        slim.compact_to_real.insert(compact_hash, hashes[idx]);
        batch.push(compact);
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
    let (hashes, deps) = scan_space_headers(connection, space)?;
    let (order, has_orphans) = topo_order_lenient(&hashes, &deps);
    if has_orphans {
        return Ok(None);
    }
    drop(deps);
    let mut fetch =
        connection.prepare("SELECT bytes FROM changes WHERE space = ?1 AND hash = ?2")?;
    let mut graph = Automerge::new().with_actor(actor);
    let mut index = SpaceIndex::new();
    let mut mapped = HashMap::with_capacity(hashes.len());
    let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
    for idx in order {
        let bytes: Vec<u8> = fetch.query_row((space, hashes[idx].as_ref()), |r| r.get(0))?;
        let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash() != hashes[idx] {
            return Err(StorageError::InvalidDatabase);
        }
        let mut decoded = change.decode();
        let mut new_deps = Vec::with_capacity(change.deps().len());
        for dep in change.deps() {
            new_deps.push(*mapped.get(dep).ok_or(StorageError::InvalidDatabase)?);
        }
        new_deps.sort();
        let compact = blank_description_change(&mut decoded, new_deps.clone());
        let compact_hash = compact.hash();
        index.ingest_decoded_with_hash(
            compact_hash,
            &new_deps,
            &decoded,
            compact.raw_bytes().len(),
        )?;
        mapped.insert(hashes[idx], compact_hash);
        batch.push(compact);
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

struct LocalSpace {
    space: CachedSpace,
    pending: Vec<Change>,
    dirty: bool,
}

pub type RecordedResult = RecordedCommand;

pub struct ReadContext<'a> {
    connection: &'a Connection,
    cache: Option<&'a mut DocumentCache>,
    local: BTreeMap<String, LocalSpace>,
    local_full: BTreeMap<String, Automerge>,
    direct_written: BTreeSet<String>,
    expected_gen_bumps: i64,
}

impl<'a> ReadContext<'a> {
    pub(crate) fn connection(&self) -> &'a Connection {
        self.connection
    }

    pub(crate) fn new(connection: &'a Connection, cache: Option<&'a mut DocumentCache>) -> Self {
        Self {
            connection,
            cache,
            local: BTreeMap::new(),
            local_full: BTreeMap::new(),
            direct_written: BTreeSet::new(),
            expected_gen_bumps: 0,
        }
    }

    fn slim_threshold(&self) -> usize {
        self.cache
            .as_deref()
            .map_or(STREAM_LOAD_THRESHOLD_BYTES, |c| c.slim_threshold)
    }

    pub(crate) fn cached_space(
        &mut self,
        space: &str,
    ) -> StorageResult<Option<(&Automerge, &SpaceIndex)>> {
        if let Some(entry) = self.local.get(space) {
            return Ok(Some((&entry.space.graph, &entry.space.index)));
        }
        if !self.direct_written.contains(space)
            && let Some(cache) = self.cache.as_deref_mut()
        {
            if cache.can_serve(self.connection, self.expected_gen_bumps)? {
                if let Some(cached) = cache.get(space) {
                    return Ok(Some((&cached.graph, &cached.index)));
                }
            } else {
                cache.clear();
            }
        }
        Ok(None)
    }

    pub(crate) fn space(&mut self, space: &str) -> StorageResult<(&Automerge, &SpaceIndex)> {
        let cached = self.space_entry(space)?;
        Ok((&cached.graph, &cached.index))
    }

    fn space_entry(&mut self, space: &str) -> StorageResult<&CachedSpace> {
        let use_cache = if self.local.contains_key(space) || self.direct_written.contains(space) {
            false
        } else if let Some(cache) = self.cache.as_deref_mut() {
            if cache.can_serve(self.connection, self.expected_gen_bumps)? {
                cache.admit_read(self.connection, space)?
            } else {
                cache.clear();
                false
            }
        } else {
            false
        };
        if use_cache {
            let cached = self
                .cache
                .as_deref()
                .expect("cache checked")
                .get(space)
                .expect("space ensured");
            return Ok(cached);
        }
        if !self.local.contains_key(space) {
            let threshold = self.slim_threshold();
            let loaded = load_space_with_threshold(self.connection, space, threshold)?;
            self.local.insert(
                space.to_owned(),
                LocalSpace {
                    space: loaded,
                    pending: Vec::new(),
                    dirty: false,
                },
            );
        }
        let entry = self.local.get(space).expect("local document");
        Ok(&entry.space)
    }

    pub(crate) fn history_descriptions_for_cards(
        &mut self,
        space: &str,
        cards: &[String],
    ) -> StorageResult<HashMap<OpId, String>> {
        let hashes: Vec<ChangeHash> = {
            let entry = self.space_entry(space)?;
            let Some(slim) = &entry.slim else {
                return Ok(HashMap::new());
            };
            let mut set = HashSet::new();
            let mut list = Vec::new();
            for card in cards {
                if let Some(card_hashes) = slim.card_history_hashes.get(card) {
                    for &hash in card_hashes {
                        if set.insert(hash) {
                            list.push(hash);
                        }
                    }
                }
            }
            list
        };
        if hashes.is_empty() {
            return Ok(HashMap::new());
        }
        let mut pending_by_hash: HashMap<ChangeHash, Change> = HashMap::new();
        if let Some(local) = self.local.get(space) {
            for change in &local.pending {
                pending_by_hash.insert(change.hash(), change.clone());
            }
        }
        let mut stmt = self
            .connection
            .prepare("SELECT bytes FROM changes WHERE space = ?1 AND hash = ?2")?;
        let mut resolved = HashMap::new();
        for hash in hashes {
            let change = if let Some(found) = pending_by_hash.get(&hash) {
                found.clone()
            } else {
                let bytes: Vec<u8> = stmt.query_row((space, hash.as_ref()), |r| r.get(0))?;
                let parsed =
                    Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
                if parsed.hash() != hash {
                    return Err(StorageError::InvalidDatabase);
                }
                parsed
            };
            let decoded = change.decode();
            for (op_idx, op) in decoded.operations.iter().enumerate() {
                if matches!(&op.key, Key::Map(field) if field.as_str() == "description")
                    && let OpType::Put(ScalarValue::Str(text)) = &op.action
                {
                    let op_id =
                        OpId::new(decoded.start_op.get() + op_idx as u64, &decoded.actor_id);
                    resolved.insert(op_id, text.to_string());
                }
            }
        }
        Ok(resolved)
    }

    pub(crate) fn has_real_change(
        &mut self,
        space: &str,
        hash: &ChangeHash,
    ) -> StorageResult<bool> {
        let entry = self.space_entry(space)?;
        if let Some(slim) = &entry.slim {
            return Ok(slim.real_to_compact.contains_key(hash));
        }
        Ok(entry.graph.get_change_by_hash(hash).is_some())
    }

    pub(crate) fn real_heads(&mut self, space: &str) -> StorageResult<Vec<ChangeHash>> {
        let entry = self.space_entry(space)?;
        let mut heads = entry.graph.get_heads();
        if let Some(slim) = &entry.slim {
            for head in &mut heads {
                *head = *slim
                    .compact_to_real
                    .get(head)
                    .ok_or(StorageError::InvalidDatabase)?;
            }
            heads.sort_unstable();
        }
        Ok(heads)
    }

    pub(crate) fn slim_sync_hashes(
        &mut self,
        space: &str,
        known: &[ChangeHash],
        limit: usize,
    ) -> StorageResult<Option<Vec<ChangeHash>>> {
        let entry = self.space_entry(space)?;
        let Some(slim) = &entry.slim else {
            return Ok(None);
        };
        let Some(base) = known
            .iter()
            .map(|hash| slim.real_to_compact.get(hash).copied())
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(None);
        };
        for (i, &a) in base.iter().enumerate() {
            for &b in &base[..i] {
                if entry.index.is_ancestor(a, b) != Some(false)
                    || entry.index.is_ancestor(b, a) != Some(false)
                {
                    return Ok(None);
                }
            }
        }
        let hashes = entry
            .graph
            .get_changes_meta(&base)
            .into_iter()
            .take(limit)
            .map(|change| {
                slim.compact_to_real
                    .get(&change.hash)
                    .copied()
                    .ok_or(StorageError::InvalidDatabase)
            })
            .collect::<StorageResult<Vec<_>>>()?;
        Ok(Some(hashes))
    }

    pub fn document(&mut self, space: &str) -> StorageResult<&Automerge> {
        let is_slim = self.space_entry(space)?.slim.is_some();
        if !is_slim {
            return Ok(&self.space_entry(space)?.graph);
        }
        if !self.local_full.contains_key(space) {
            let mut full = load_full_graph(self.connection, space)?;
            if let Some(local) = self.local.get(space)
                && !local.pending.is_empty()
            {
                apply_changes_batched(&mut full, &local.pending)?;
            }
            self.local_full.insert(space.to_owned(), full);
        }
        Ok(self.local_full.get(space).expect("full document loaded"))
    }

    fn ensure_local_mutable(&mut self, space: &str) -> StorageResult<()> {
        self.local_full.remove(space);
        if let Some(entry) = self.local.get_mut(space) {
            entry.dirty = true;
            return Ok(());
        }
        if let Some(cache) = self.cache.as_deref_mut() {
            if cache.can_serve(self.connection, self.expected_gen_bumps)? {
                if let Some(cached) = cache.take(space) {
                    self.local.insert(
                        space.to_owned(),
                        LocalSpace {
                            space: cached,
                            pending: Vec::new(),
                            dirty: true,
                        },
                    );
                    return Ok(());
                }
            } else {
                cache.clear();
            }
        }
        let threshold = self.slim_threshold();
        let loaded = load_space_with_threshold(self.connection, space, threshold)?;
        self.local.insert(
            space.to_owned(),
            LocalSpace {
                space: loaded,
                pending: Vec::new(),
                dirty: true,
            },
        );
        Ok(())
    }

    pub fn recorded(&self, key: &[u8]) -> StorageResult<Option<RecordedResult>> {
        let row: Option<(Vec<u8>, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT request, result FROM command_results WHERE key = ?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some((request, result)) => Ok(Some(RecordedResult {
                request: decode_recorded_blob(request)?,
                result: decode_recorded_blob(result)?,
            })),
        }
    }

    pub(crate) fn evict_space(&mut self, space: &str) {
        self.local_full.remove(space);
        if let Some(cache) = self.cache.as_deref_mut() {
            cache.take(space);
        }
        if self
            .local
            .get(space)
            .is_some_and(|doc| doc.pending.is_empty())
        {
            self.local.remove(space);
        }
    }

    pub(crate) fn release_document(&mut self, space: &str) {
        self.local_full.remove(space);
        if self
            .local
            .get(space)
            .is_some_and(|doc| doc.pending.is_empty() && !doc.dirty)
        {
            self.local.remove(space);
        }
    }

    pub fn peer_state(&self, space: &str, peer: &[u8]) -> StorageResult<State> {
        let bytes: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT state FROM peers WHERE space = ?1 AND peer = ?2",
                (space, peer),
                |r| r.get(0),
            )
            .optional()?;
        bytes
            .map(|b| State::decode(&b).map_err(|_| StorageError::InvalidDatabase))
            .unwrap_or_else(|| Ok(State::new()))
    }
}

pub struct WriteContext<'a> {
    read: ReadContext<'a>,
    failed: bool,
    cleanup_uploads: bool,
}

impl<'a> WriteContext<'a> {
    pub(crate) fn connection(&self) -> &'a Connection {
        self.read.connection
    }

    pub(crate) fn new(connection: &'a Connection, cache: Option<&'a mut DocumentCache>) -> Self {
        Self {
            read: ReadContext::new(connection, cache),
            failed: false,
            cleanup_uploads: false,
        }
    }

    pub(crate) fn mark_cleanup_uploads(&mut self) {
        self.cleanup_uploads = true;
    }

    pub fn read(&mut self) -> &mut ReadContext<'a> {
        &mut self.read
    }

    pub fn record(&mut self, key: &[u8], command: &RecordedCommand) -> StorageResult<()> {
        let result = (|| -> StorageResult<()> {
            let request = encode_recorded_blob(&command.request)?;
            let payload = encode_recorded_blob(&command.result)?;
            self.read.connection.execute(
                "INSERT INTO command_results(key, request, result) VALUES (?1, ?2, ?3)",
                (key, &request, &payload),
            )?;
            Ok(())
        })();
        self.checked(result)
    }

    pub(crate) fn checked<T>(&mut self, result: StorageResult<T>) -> StorageResult<T> {
        self.failed |= result.is_err();
        result
    }

    pub(crate) fn record_direct_space_write(
        &mut self,
        space: &str,
        gen_bumps: i64,
    ) -> StorageResult<()> {
        self.read.expected_gen_bumps = self
            .read
            .expected_gen_bumps
            .checked_add(gen_bumps)
            .ok_or(StorageError::Unavailable)?;
        if let Some(cache) = self.read.cache.as_deref_mut() {
            cache.take(space);
        }
        self.read.local.remove(space);
        self.read.local_full.remove(space);
        self.read.direct_written.insert(space.to_owned());
        Ok(())
    }

    pub fn create_document(&mut self, space: &str) -> StorageResult<()> {
        let result = (|| {
            let graph = Automerge::new();
            let inserted = self.read.connection.execute(
                "INSERT INTO documents(space, actor) VALUES (?1, ?2)",
                (space, graph.get_actor().to_bytes()),
            )?;
            self.read.expected_gen_bumps = self
                .read
                .expected_gen_bumps
                .checked_add(inserted as i64)
                .ok_or(StorageError::Unavailable)?;
            if let Some(cache) = self.read.cache.as_deref_mut() {
                cache.take(space);
            }
            self.read.local_full.remove(space);
            self.read.local.insert(
                space.to_owned(),
                LocalSpace {
                    space: CachedSpace {
                        graph,
                        index: SpaceIndex::new(),
                        slim: None,
                        last_used: 0,
                    },
                    pending: Vec::new(),
                    dirty: true,
                },
            );
            Ok(())
        })();
        self.checked(result)
    }

    pub fn edit<R>(
        &mut self,
        space: &str,
        work: impl FnOnce(&mut Transaction<'_>) -> StorageResult<R>,
    ) -> StorageResult<R> {
        let result = (|| {
            self.read.ensure_local_mutable(space)?;
            let document = self.read.local.get_mut(space).expect("document loaded");
            let mut tx = document.space.graph.transaction();
            let result = work(&mut tx)?;
            let (hash, _) = tx.commit();
            if let Some(hash) = hash {
                let change = document
                    .space
                    .graph
                    .get_change_by_hash(&hash)
                    .ok_or(StorageError::InvalidDatabase)?;
                if let Some(slim) = &mut document.space.slim {
                    let compact_deps = change.deps().to_vec();
                    let mut decoded = change.decode();
                    slim.track_objects(&decoded);
                    slim.prune_overwritten_live_descriptions(&mut document.space.index, &decoded);
                    let mut real_deps = Vec::with_capacity(compact_deps.len());
                    for dep in &compact_deps {
                        real_deps.push(
                            *slim
                                .compact_to_real
                                .get(dep)
                                .ok_or(StorageError::InvalidDatabase)?,
                        );
                    }
                    real_deps.sort();
                    decoded.deps = real_deps;
                    decoded.hash = None;
                    let real_change = Change::from(decoded.clone());
                    let real_hash = real_change.hash();
                    slim.real_to_compact.insert(real_hash, hash);
                    slim.compact_to_real.insert(hash, real_hash);
                    document.space.index.ingest_decoded_with_hash(
                        hash,
                        &compact_deps,
                        &decoded,
                        change.raw_bytes().len(),
                    )?;
                    document
                        .space
                        .index
                        .set_applied_heads(document.space.graph.get_heads());
                    document.pending.push(real_change);
                } else {
                    document
                        .space
                        .index
                        .sync_with_graph(&document.space.graph)?;
                    document.pending.push(change);
                }
            }
            Ok(result)
        })();
        self.checked(result)
    }

    pub fn apply_changes(&mut self, space: &str, changes: Vec<Change>) -> StorageResult<()> {
        let result = (|| {
            self.read.ensure_local_mutable(space)?;
            let is_slim = self
                .read
                .local
                .get(space)
                .expect("document loaded")
                .space
                .slim
                .is_some();
            if !is_slim {
                let document = self.read.local.get_mut(space).expect("document loaded");
                document.space.graph.apply_changes(changes.clone())?;
                document
                    .space
                    .index
                    .sync_with_graph(&document.space.graph)?;
                document.pending.extend(changes);
                return Ok(());
            }

            let all_resolved = {
                let document = self.read.local.get(space).expect("document loaded");
                let slim = document.space.slim.as_ref().expect("slim checked");
                let mut known: HashSet<ChangeHash> = slim.real_to_compact.keys().copied().collect();
                let mut remaining: Vec<&Change> = changes.iter().collect();
                loop {
                    let mut next = Vec::new();
                    let mut progressed = false;
                    for change in remaining {
                        if known.contains(&change.hash()) {
                            continue;
                        }
                        if change.deps().iter().all(|dep| known.contains(dep)) {
                            known.insert(change.hash());
                            progressed = true;
                        } else {
                            next.push(change);
                        }
                    }
                    if next.is_empty() {
                        break true;
                    }
                    if !progressed {
                        break false;
                    }
                    remaining = next;
                }
            };

            if !all_resolved {
                self.flush_document(space)?;
                let mut full = load_full_graph(self.read.connection, space)?;
                full.apply_changes(changes.clone())?;
                let index = SpaceIndex::from_graph(&full)?;
                self.read.local.insert(
                    space.to_owned(),
                    LocalSpace {
                        space: CachedSpace {
                            graph: full,
                            index,
                            slim: None,
                            last_used: 0,
                        },
                        pending: changes,
                        dirty: true,
                    },
                );
                return Ok(());
            }

            let document = self.read.local.get_mut(space).expect("document loaded");
            let slim = document.space.slim.as_mut().expect("slim checked");
            let mut remaining: Vec<usize> = (0..changes.len()).collect();
            let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
            loop {
                let mut next = Vec::new();
                for idx in remaining {
                    let change = &changes[idx];
                    let real_hash = change.hash();
                    if slim.real_to_compact.contains_key(&real_hash) {
                        continue;
                    }
                    if !change
                        .deps()
                        .iter()
                        .all(|dep| slim.real_to_compact.contains_key(dep))
                    {
                        next.push(idx);
                        continue;
                    }
                    let mut compact_deps: Vec<ChangeHash> = change
                        .deps()
                        .iter()
                        .map(|dep| slim.real_to_compact[dep])
                        .collect();
                    compact_deps.sort();
                    let mut decoded = change.decode();
                    let compact = blank_description_change(&mut decoded, compact_deps.clone());
                    let compact_hash = compact.hash();
                    let compact_len = compact.raw_bytes().len();
                    slim.track_objects(&decoded);
                    slim.record_compacted_descriptions(
                        &mut document.space.index,
                        real_hash,
                        &decoded,
                    );
                    document.space.index.ingest_decoded_with_hash(
                        compact_hash,
                        &compact_deps,
                        &decoded,
                        compact_len,
                    )?;
                    slim.real_to_compact.insert(real_hash, compact_hash);
                    slim.compact_to_real.insert(compact_hash, real_hash);
                    batch.push(compact);
                    if batch.len() == APPLY_BATCH_SIZE {
                        document
                            .space
                            .graph
                            .apply_changes(std::mem::take(&mut batch))?;
                    }
                }
                if !batch.is_empty() {
                    document
                        .space
                        .graph
                        .apply_changes(std::mem::take(&mut batch))?;
                }
                if next.is_empty() {
                    break;
                }
                remaining = next;
            }
            document
                .space
                .index
                .set_applied_heads(document.space.graph.get_heads());
            document.pending.extend(changes);
            Ok(())
        })();
        self.checked(result)
    }

    pub fn set_peer_state(&mut self, space: &str, peer: &[u8], state: &State) -> StorageResult<()> {
        let result = (|| {
            for hash in &state.shared_heads {
                if !self.read.has_real_change(space, hash)? {
                    return Err(StorageError::InvalidDatabase);
                }
            }
            self.read.connection.execute(
                "INSERT INTO peers(space, peer, state) VALUES (?1, ?2, ?3)
             ON CONFLICT(space, peer) DO UPDATE SET state = excluded.state",
                (space, peer, state.encode()),
            )?;
            Ok(())
        })();
        self.checked(result)
    }

    pub(crate) fn flush_document(&mut self, space: &str) -> StorageResult<()> {
        let result = (|| {
            if self.failed {
                return Err(StorageError::Unavailable);
            }
            if let Some(document) = self.read.local.get_mut(space)
                && !document.pending.is_empty()
            {
                let mut insert = self.read.connection.prepare(
                    "INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, ?3) ON CONFLICT(space, hash) DO NOTHING",
                )?;
                let pending = std::mem::take(&mut document.pending);
                for change in pending {
                    let inserted =
                        insert.execute((space, change.hash().as_ref(), change.raw_bytes()))?;
                    self.read.expected_gen_bumps = self
                        .read
                        .expected_gen_bumps
                        .checked_add(inserted as i64)
                        .ok_or(StorageError::Unavailable)?;
                }
            }
            if self.read.local.len() > MAX_CACHED_SPACES
                && self
                    .read
                    .local
                    .get(space)
                    .is_some_and(|d| d.pending.is_empty())
            {
                self.read.local.remove(space);
            }
            Ok(())
        })();
        self.checked(result)
    }

    pub(crate) fn flush(mut self) -> StorageResult<FlushedDocuments> {
        if self.failed {
            return Err(StorageError::Unavailable);
        }
        let spaces: Vec<_> = self.read.local.keys().cloned().collect();
        for space in spaces {
            self.flush_document(&space)?;
        }
        let committed = self
            .read
            .local
            .into_iter()
            .filter(|(_, entry)| entry.dirty)
            .map(|(space, entry)| (space, entry.space))
            .collect();
        Ok(FlushedDocuments {
            spaces: committed,
            expected_gen_bumps: self.read.expected_gen_bumps,
            cleanup_uploads: self.cleanup_uploads,
        })
    }
}

pub(crate) fn obj_id_to_op_id(id: &ObjId) -> Option<OpId> {
    match id {
        ObjId::Root => None,
        ObjId::Id(counter, actor, _) => Some(OpId::new(*counter, actor)),
    }
}
