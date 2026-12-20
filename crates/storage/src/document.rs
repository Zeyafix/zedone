use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    io::{Read, Write},
};

use automerge::{
    ActorId, Automerge, Change, ChangeHash, ObjId, ReadDoc, ScalarValue, Value,
    legacy::{Key, ObjectId, OpId, OpType},
    sync::State,
    transaction::{Transactable, Transaction},
};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use zedone_core::replay::RecordedCommand;

use crate::{StorageError, StorageResult, space_index::SpaceIndex};

#[cfg(test)]
thread_local! {
    static TEST_DOCUMENT_ACTOR: std::cell::Cell<Option<[u8; 16]>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_test_document_actor(actor: Option<[u8; 16]>) {
    TEST_DOCUMENT_ACTOR.with(|slot| slot.set(actor));
}

#[cfg(test)]
fn new_document_graph() -> Automerge {
    match TEST_DOCUMENT_ACTOR.with(std::cell::Cell::get) {
        Some(bytes) => Automerge::new().with_actor(ActorId::from(bytes.as_slice())),
        None => Automerge::new(),
    }
}

#[cfg(not(test))]
fn new_document_graph() -> Automerge {
    Automerge::new()
}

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
const SUMMARY_CACHE_EAGER_BYTES: usize = 1024 * 1024;
const APPLY_BATCH_SIZE: usize = 64;
const PARALLEL_DECODE_BATCH: usize = 4096;
const PIPELINE_APPLY_BATCH: usize = 2048;
const MAX_LOAD_THREADS: usize = 8;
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

impl CachedSpace {
    fn cache_bytes(&self) -> usize {
        self.index.approx_bytes().saturating_mul(2)
    }
}

pub(crate) struct FlushedDocuments {
    spaces: Vec<(String, CachedSpace)>,
    expected_gen_bumps: i64,
    pub(crate) cleanup_uploads: bool,
    pub(crate) defer_wal_checkpoint: bool,
}

pub(crate) struct DocumentCache {
    entries: BTreeMap<String, CachedSpace>,
    tick: u64,
    data_version: Option<i64>,
    local_gen: Option<i64>,
    slim_threshold: usize,
    byte_limit: usize,
    last_write: Option<String>,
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
            last_write: None,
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
        self.last_write = None;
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
        self.entries
            .values()
            .fold(0usize, |acc, s| acc.saturating_add(s.cache_bytes()))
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

    fn read_or_load(
        &mut self,
        connection: &Connection,
        space: &str,
    ) -> StorageResult<Option<CachedSpace>> {
        if let Some(entry) = self.entries.get_mut(space) {
            self.tick = self.tick.wrapping_add(1);
            entry.last_used = self.tick;
            return Ok(None);
        }
        let mut loaded = load_space_with_threshold(connection, space, self.slim_threshold)?;
        if let Some(written) = self.last_write.take()
            && let Some(active) = self.entries.get(&written)
            && active.cache_bytes().saturating_add(loaded.cache_bytes()) > self.byte_limit
        {
            return Ok(Some(loaded));
        }
        self.tick = self.tick.wrapping_add(1);
        loaded.last_used = self.tick;
        self.entries.insert(space.to_owned(), loaded);
        self.evict_if_needed();
        Ok(None)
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
            for (space, mut cached) in flushed.spaces {
                self.tick = self.tick.wrapping_add(1);
                cached.last_used = self.tick;
                self.last_write = Some(space.clone());
                self.entries.insert(space, cached);
            }
            self.evict_if_needed();
            self.local_gen = Some(gen_after);
            self.data_version = data_version(connection).ok();
        } else {
            self.clear();
        }
    }
}

const CHANGE_INSERT_TRIGGER_SQL: &str = "CREATE TEMP TRIGGER IF NOT EXISTS _zedone_dg_ci AFTER INSERT ON changes BEGIN UPDATE _zedone_doc_gen SET gen = gen + 1 WHERE id = 1; END;";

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

pub(crate) fn disable_change_insert_trigger(connection: &Connection) -> StorageResult<()> {
    connection.execute("DROP TRIGGER IF EXISTS temp._zedone_dg_ci", [])?;
    Ok(())
}

pub(crate) fn restore_change_insert_trigger(
    connection: &Connection,
    inserted: i64,
) -> StorageResult<()> {
    if inserted > 0 {
        connection.execute(
            "UPDATE temp._zedone_doc_gen SET gen = gen + ?1 WHERE id = 1",
            [inserted],
        )?;
    }
    connection.execute_batch(CHANGE_INSERT_TRIGGER_SQL)?;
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

fn load_space_with_threshold(
    connection: &Connection,
    space: &str,
    slim_threshold: usize,
) -> StorageResult<CachedSpace> {
    let actor = load_actor(connection, space)?;
    let (items, mut kept_descriptions) =
        match scan_space_stream(connection, space, Some(slim_threshold), true)? {
            ScannedSpace::Small(raw_rows) => {
                let changes = decode_raw_rows_small(raw_rows)?;
                let mut graph = Automerge::new().with_actor(actor);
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

    let hashes: Vec<ChangeHash> = items.iter().map(|item| item.real_hash).collect();
    let dep_slices: Vec<&[ChangeHash]> = items.iter().map(|item| item.deps.as_slice()).collect();
    let (order, has_orphans) = topo_order_lenient(&hashes, &dep_slices);
    drop(dep_slices);
    drop(hashes);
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
    let graph = std::thread::scope(|scope| -> StorageResult<Automerge> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<Change>>(4);
        let applier = scope.spawn(move || -> StorageResult<Automerge> {
            let mut graph = Automerge::new().with_actor(actor);
            while let Ok(batch) = rx.recv() {
                graph
                    .apply_changes(batch)
                    .map_err(|_| StorageError::InvalidDatabase)?;
            }
            Ok(graph)
        });
        let produce_res = (|| -> StorageResult<()> {
            let mut batch = Vec::with_capacity(PIPELINE_APPLY_BATCH);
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
                batch.push(compact);
                if batch.len() == PIPELINE_APPLY_BATCH
                    && tx.send(std::mem::take(&mut batch)).is_err()
                {
                    return Err(StorageError::InvalidDatabase);
                }
            }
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
    let hashes: Vec<ChangeHash> = items.iter().map(|item| item.real_hash).collect();
    let dep_slices: Vec<&[ChangeHash]> = items.iter().map(|item| item.deps.as_slice()).collect();
    let (order, has_orphans) = topo_order_lenient(&hashes, &dep_slices);
    drop(dep_slices);
    drop(hashes);
    if has_orphans {
        return Ok(None);
    }
    let mut slots: Vec<Option<DecodedSlimItem>> = items.into_iter().map(Some).collect();
    let mut index = SpaceIndex::new();
    let mut mapped = HashMap::with_capacity(slots.len());
    let graph = std::thread::scope(|scope| -> StorageResult<Automerge> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<Change>>(4);
        let applier = scope.spawn(move || -> StorageResult<Automerge> {
            let mut graph = Automerge::new().with_actor(actor);
            while let Ok(batch) = rx.recv() {
                graph
                    .apply_changes(batch)
                    .map_err(|_| StorageError::InvalidDatabase)?;
            }
            Ok(graph)
        });
        let produce_res = (|| -> StorageResult<()> {
            let mut batch = Vec::with_capacity(PIPELINE_APPLY_BATCH);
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
                batch.push(compact);
                if batch.len() == PIPELINE_APPLY_BATCH
                    && tx.send(std::mem::take(&mut batch)).is_err()
                {
                    return Err(StorageError::InvalidDatabase);
                }
            }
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
        if self.local.contains_key(space) {
            return Ok(&self.local[space].space);
        }
        let threshold = self.slim_threshold();
        let mut local = None;
        if !self.direct_written.contains(space)
            && let Some(cache) = self.cache.as_deref_mut()
        {
            if cache.can_serve(self.connection, self.expected_gen_bumps)? {
                local = cache.read_or_load(self.connection, space)?;
                if local.is_none() {
                    return Ok(cache.get(space).expect("space admitted"));
                }
            } else {
                cache.clear();
            }
        }
        let loaded = match local {
            Some(loaded) => loaded,
            None => load_space_with_threshold(self.connection, space, threshold)?,
        };
        self.local.insert(
            space.to_owned(),
            LocalSpace {
                space: loaded,
                pending: Vec::new(),
                dirty: false,
            },
        );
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
    defer_wal_checkpoint: bool,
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
            defer_wal_checkpoint: false,
        }
    }

    pub(crate) fn mark_cleanup_uploads(&mut self) {
        self.cleanup_uploads = true;
    }

    pub(crate) fn mark_defer_wal_checkpoint(&mut self) {
        self.defer_wal_checkpoint = true;
    }

    pub fn read(&mut self) -> &mut ReadContext<'a> {
        &mut self.read
    }

    pub fn record(&mut self, key: &[u8], command: &RecordedCommand) -> StorageResult<()> {
        if key.is_empty() || crate::internal_state::is_reserved_key(key) {
            return self.checked(Err(StorageError::Unavailable));
        }
        self.record_raw(key, command)
    }

    pub(crate) fn record_internal(
        &mut self,
        key: &[u8],
        command: &RecordedCommand,
    ) -> StorageResult<()> {
        if !crate::internal_state::is_reserved_key(key) {
            return self.checked(Err(StorageError::Unavailable));
        }
        self.record_raw(key, command)
    }

    fn record_raw(&mut self, key: &[u8], command: &RecordedCommand) -> StorageResult<()> {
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
        crate::spaces::summary_cache::remove(self.read.connection, space)?;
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
            let graph = new_document_graph();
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
            let mut inserted_hashes = Vec::new();
            if let Some(document) = self.read.local.get_mut(space)
                && !document.pending.is_empty()
            {
                let mut insert = self.read.connection.prepare(
                    "INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, ?3) ON CONFLICT(space, hash) DO NOTHING",
                )?;
                let pending = std::mem::take(&mut document.pending);
                for change in pending {
                    let hash = change.hash();
                    let inserted = insert.execute((space, hash.as_ref(), change.raw_bytes()))?;
                    if inserted > 0 {
                        inserted_hashes.push(hash);
                    }
                    self.read.expected_gen_bumps = self
                        .read
                        .expected_gen_bumps
                        .checked_add(inserted as i64)
                        .ok_or(StorageError::Unavailable)?;
                }
            }
            if !inserted_hashes.is_empty()
                && let Some(document) = self.read.local.get(space)
            {
                let only_if_existing =
                    document.space.index.approx_bytes() < SUMMARY_CACHE_EAGER_BYTES;
                match crate::spaces::snapshot_summary_indexed(
                    &document.space.graph,
                    &document.space.index,
                    space,
                    false,
                ) {
                    Ok(summary) => {
                        crate::spaces::summary_cache::refresh_after_flush(
                            self.read.connection,
                            space,
                            summary.as_ref(),
                            &inserted_hashes,
                            only_if_existing,
                        )?;
                    }
                    Err(_) => {
                        crate::spaces::summary_cache::remove(self.read.connection, space)?;
                    }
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
            defer_wal_checkpoint: self.defer_wal_checkpoint,
        })
    }
}

pub(crate) fn put_fresh_scalar<O: AsRef<ObjId>, V: Into<ScalarValue>>(
    doc: &mut Transaction<'_>,
    object: O,
    prop: &str,
    value: V,
) -> StorageResult<()> {
    let object = object.as_ref();
    let scalar = value.into();
    if doc.get_all(object, prop)?.iter().any(
        |(current, _)| matches!(current, Value::Scalar(existing) if existing.as_ref() == &scalar),
    ) {
        doc.delete(object, prop)?;
    }
    doc.put(object, prop, scalar)?;
    Ok(())
}

pub(crate) fn obj_id_to_op_id(id: &ObjId) -> Option<OpId> {
    match id {
        ObjId::Root => None,
        ObjId::Id(counter, actor, _) => Some(OpId::new(*counter, actor)),
    }
}
