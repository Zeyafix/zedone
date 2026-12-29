use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use automerge::{
    Automerge, Change, ChangeHash, ObjId, ReadDoc, ScalarValue, Value,
    legacy::{Key, OpId, OpType},
    sync::State,
    transaction::{Transactable, Transaction},
};
use rusqlite::{Connection, OptionalExtension};
use zedone_core::replay::RecordedCommand;

use crate::{
    StorageError, StorageResult,
    recorded_blob::{decode_recorded_blob, encode_recorded_blob},
    space_index::SpaceIndex,
};

mod loader;

use loader::{
    APPLY_BATCH_SIZE, STREAM_LOAD_THRESHOLD_BYTES, SlimData, blank_description_change,
    load_full_graph, load_space_with_threshold,
};
pub(crate) use loader::{
    apply_changes_batched, compact_description_change, compact_description_text,
    load_compacted_space, scan_space_headers, topo_order_lenient,
};

#[cfg(test)]
thread_local! {
    static TEST_DOCUMENT_ACTOR: std::cell::Cell<Option<[u8; 16]>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_test_document_actor(actor: Option<[u8; 16]>) {
    TEST_DOCUMENT_ACTOR.with(|slot| slot.set(actor));
}

pub(crate) fn new_graph_with_actor(actor: automerge::ActorId) -> StorageResult<Automerge> {
    Automerge::new()
        .fork_with_options(automerge::ForkOptions::default().actor(actor))
        .map_err(|_| StorageError::InvalidDatabase)
}

pub(crate) fn fork_graph_with_actor(
    graph: &Automerge,
    actor: automerge::ActorId,
) -> StorageResult<Automerge> {
    graph
        .fork_with_options(automerge::ForkOptions::default().actor(actor))
        .map_err(|_| StorageError::InvalidDatabase)
}

#[cfg(test)]
fn new_document_graph() -> Automerge {
    match TEST_DOCUMENT_ACTOR.with(std::cell::Cell::get) {
        Some(bytes) => new_graph_with_actor(automerge::ActorId::from(bytes.as_slice())).unwrap(),
        None => Automerge::new(),
    }
}

#[cfg(not(test))]
fn new_document_graph() -> Automerge {
    Automerge::new()
}

const MAX_CACHED_SPACES: usize = 16;
const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;
const SUMMARY_CACHE_EAGER_BYTES: usize = 1024 * 1024;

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
