use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    io::{Read, Write},
};

use automerge::{
    ActorId, Automerge, Change, ChangeHash, ReadDoc, ScalarValue,
    legacy::{Key, OpType},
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
const SUMMARY_COMPACT_THRESHOLD_BYTES: usize = 16 * 1024 * 1024;
const APPLY_BATCH_SIZE: usize = 64;

pub(crate) struct CachedSpace {
    pub(crate) graph: Automerge,
    pub(crate) index: SpaceIndex,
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
}

impl DocumentCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            tick: 0,
            data_version: None,
            local_gen: None,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.data_version = None;
        self.local_gen = None;
    }

    pub(crate) fn begin_tx(&mut self, connection: &Connection) -> StorageResult<i64> {
        let dv = data_version(connection)?;
        let generation = doc_gen(connection)?;
        if self.data_version != Some(dv) || self.local_gen != Some(generation) {
            self.entries.clear();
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
            || (self.entries.len() > 1 && self.total_bytes() > MAX_CACHED_BYTES)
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

    fn ensure_loaded(&mut self, connection: &Connection, space: &str) -> StorageResult<()> {
        if let Some(entry) = self.entries.get_mut(space) {
            self.tick = self.tick.wrapping_add(1);
            entry.last_used = self.tick;
            return Ok(());
        }
        let mut loaded = load_space(connection, space)?;
        self.tick = self.tick.wrapping_add(1);
        loaded.last_used = self.tick;
        self.entries.insert(space.to_owned(), loaded);
        self.evict_if_needed();
        Ok(())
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

fn compact_description_text(text: &str) -> String {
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

fn topo_order_lenient(hashes: &[ChangeHash], deps_list: &[Vec<ChangeHash>]) -> (Vec<usize>, bool) {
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

fn scan_space_headers(
    connection: &Connection,
    space: &str,
) -> StorageResult<(Vec<ChangeHash>, Vec<Vec<ChangeHash>>)> {
    let mut statement = connection.prepare("SELECT hash, bytes FROM changes WHERE space = ?1")?;
    let rows = statement.query_map([space], |r| {
        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
    })?;
    let mut hashes = Vec::new();
    let mut deps = Vec::new();
    for row in rows {
        let (hash, bytes) = row?;
        let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash().as_ref() != hash {
            return Err(StorageError::InvalidDatabase);
        }
        hashes.push(change.hash());
        deps.push(change.deps().to_vec());
    }
    Ok((hashes, deps))
}

fn load_space(connection: &Connection, space: &str) -> StorageResult<CachedSpace> {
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
        let index = SpaceIndex::from_graph(&graph)?;
        return Ok(CachedSpace {
            graph,
            index,
            last_used: 0,
        });
    }
    let (hashes, deps) = scan_space_headers(connection, space)?;
    let (order, has_orphans) = topo_order_lenient(&hashes, &deps);
    drop(deps);
    let mut fetch =
        connection.prepare("SELECT bytes FROM changes WHERE space = ?1 AND hash = ?2")?;
    let mut index = SpaceIndex::new();
    let mut batch = Vec::with_capacity(APPLY_BATCH_SIZE);
    for idx in order {
        let bytes: Vec<u8> = fetch.query_row((space, hashes[idx].as_ref()), |r| r.get(0))?;
        let change = Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
        if change.hash() != hashes[idx] {
            return Err(StorageError::InvalidDatabase);
        }
        batch.push(change);
        if batch.len() == APPLY_BATCH_SIZE {
            if !has_orphans {
                index.ingest_batch(&batch)?;
            }
            graph
                .apply_changes(std::mem::take(&mut batch))
                .map_err(|_| StorageError::InvalidDatabase)?;
        }
    }
    if !batch.is_empty() {
        if !has_orphans {
            index.ingest_batch(&batch)?;
        }
        graph
            .apply_changes(std::mem::take(&mut batch))
            .map_err(|_| StorageError::InvalidDatabase)?;
    }
    if has_orphans {
        index.sync_with_graph(&graph)?;
    } else {
        index.set_applied_heads(graph.get_heads());
    }
    Ok(CachedSpace {
        graph,
        index,
        last_used: 0,
    })
}

pub(crate) fn load_large_space_summary(
    connection: &Connection,
    space: &str,
) -> StorageResult<Option<(Automerge, SpaceIndex)>> {
    if !uses_compacted_summary(connection, space)? {
        return Ok(None);
    }
    load_compacted_space(connection, space)
}

pub(crate) fn uses_compacted_summary(connection: &Connection, space: &str) -> StorageResult<bool> {
    Ok(space_raw_bytes(connection, space)? > SUMMARY_COMPACT_THRESHOLD_BYTES)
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
        index.ingest_change(&change)?;
        let mut new_deps = Vec::with_capacity(change.deps().len());
        for dep in change.deps() {
            new_deps.push(*mapped.get(dep).ok_or(StorageError::InvalidDatabase)?);
        }
        let compact = compact_description_change(&change, new_deps);
        mapped.insert(hashes[idx], compact.hash());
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
            direct_written: BTreeSet::new(),
            expected_gen_bumps: 0,
        }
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
        let use_cache = if self.local.contains_key(space) || self.direct_written.contains(space) {
            false
        } else if let Some(cache) = self.cache.as_deref_mut() {
            if cache.can_serve(self.connection, self.expected_gen_bumps)? {
                cache.ensure_loaded(self.connection, space)?;
                true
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
            return Ok((&cached.graph, &cached.index));
        }
        if !self.local.contains_key(space) {
            let loaded = load_space(self.connection, space)?;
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
        Ok((&entry.space.graph, &entry.space.index))
    }

    pub fn document(&mut self, space: &str) -> StorageResult<&Automerge> {
        Ok(self.space(space)?.0)
    }

    fn ensure_local_mutable(&mut self, space: &str) -> StorageResult<()> {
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
        let loaded = load_space(self.connection, space)?;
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

    pub(crate) fn release_document(&mut self, space: &str) {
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
            self.read.local.insert(
                space.to_owned(),
                LocalSpace {
                    space: CachedSpace {
                        graph,
                        index: SpaceIndex::new(),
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
                document
                    .space
                    .index
                    .sync_with_graph(&document.space.graph)?;
                document.pending.push(change);
            }
            Ok(result)
        })();
        self.checked(result)
    }

    pub fn apply_changes(&mut self, space: &str, changes: Vec<Change>) -> StorageResult<()> {
        let result = (|| {
            self.read.ensure_local_mutable(space)?;
            let document = self.read.local.get_mut(space).expect("document loaded");
            document.space.graph.apply_changes(changes.clone())?;
            document
                .space
                .index
                .sync_with_graph(&document.space.graph)?;
            document.pending.extend(changes);
            Ok(())
        })();
        self.checked(result)
    }

    pub fn set_peer_state(&mut self, space: &str, peer: &[u8], state: &State) -> StorageResult<()> {
        let result = (|| {
            let graph = self.read.document(space)?;
            if state
                .shared_heads
                .iter()
                .any(|hash| graph.get_change_by_hash(hash).is_none())
            {
                return Err(StorageError::InvalidDatabase);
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
