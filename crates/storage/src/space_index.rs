use crate::{StorageError, StorageResult, columns::valid_id};
use automerge::{
    ActorId, Automerge, Change, ChangeHash, ObjId, ObjType, ScalarValue,
    legacy::{ElementId, Key, ObjectId, Op, OpId, OpType},
};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
};
use zedone_core::ordering::{Rank, RankPart};

fn invalid() -> StorageError {
    StorageError::InvalidDatabase
}

fn hash_bytes(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn hash_op_id(hasher: &mut Sha256, id: &OpId) {
    hasher.update(id.0.to_le_bytes());
    hash_bytes(hasher, id.1.to_bytes());
}

fn hash_object_id(hasher: &mut Sha256, obj: &ObjectId) {
    match obj {
        ObjectId::Root => hasher.update([0]),
        ObjectId::Id(id) => {
            hasher.update([1]);
            hash_op_id(hasher, id);
        }
    }
}

fn hash_key(hasher: &mut Sha256, key: &Key) {
    match key {
        Key::Map(name) => {
            hasher.update([0]);
            hash_bytes(hasher, name.as_bytes());
        }
        Key::Seq(ElementId::Head) => hasher.update([1]),
        Key::Seq(ElementId::Id(id)) => {
            hasher.update([2]);
            hash_op_id(hasher, id);
        }
    }
}

fn hash_scalar(hasher: &mut Sha256, value: &ScalarValue) {
    match value {
        ScalarValue::Bytes(bytes) => {
            hasher.update([0]);
            hash_bytes(hasher, bytes);
        }
        ScalarValue::Str(text) => {
            hasher.update([1]);
            hash_bytes(hasher, text.as_bytes());
        }
        ScalarValue::Int(n) => {
            hasher.update([2]);
            hasher.update(n.to_le_bytes());
        }
        ScalarValue::Uint(n) => {
            hasher.update([3]);
            hasher.update(n.to_le_bytes());
        }
        ScalarValue::F64(n) => {
            hasher.update([4]);
            hasher.update(n.to_bits().to_le_bytes());
        }
        ScalarValue::Counter(counter) => {
            hasher.update([5]);
            hasher.update(i64::from(counter).to_le_bytes());
        }
        ScalarValue::Timestamp(n) => {
            hasher.update([6]);
            hasher.update(n.to_le_bytes());
        }
        ScalarValue::Boolean(flag) => {
            hasher.update([7, u8::from(*flag)]);
        }
        ScalarValue::Unknown { type_code, bytes } => {
            hasher.update([8, *type_code]);
            hash_bytes(hasher, bytes);
        }
        ScalarValue::Null => hasher.update([9]),
    }
}

fn op_digest(op: &Op) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"zedone.op.v2");
    hasher.update([u8::from(op.insert)]);
    hash_object_id(&mut hasher, &op.obj);
    hash_key(&mut hasher, &op.key);
    match &op.action {
        OpType::Make(kind) => {
            let tag = match kind {
                ObjType::Map => 0,
                ObjType::Table => 1,
                ObjType::List => 2,
                ObjType::Text => 3,
            };
            hasher.update([0, tag]);
        }
        OpType::Delete => hasher.update([1]),
        OpType::Increment(delta) => {
            hasher.update([2]);
            hasher.update(delta.to_le_bytes());
        }
        OpType::Put(scalar) => {
            hasher.update([3]);
            hash_scalar(&mut hasher, scalar);
        }
        OpType::MarkBegin(data) => {
            hasher.update([4]);
            hash_bytes(&mut hasher, data.name.as_bytes());
            hash_scalar(&mut hasher, &data.value);
        }
        OpType::MarkEnd(expand) => {
            hasher.update([5, u8::from(*expand)]);
        }
    }
    hasher.update((op.pred.len() as u64).to_le_bytes());
    for pred in op.pred.iter() {
        hash_op_id(&mut hasher, pred);
    }
    hasher.finalize().into()
}

fn op_entry_bytes(id: &OpId, hash: [u8; 32]) -> [u8; 32] {
    let mut entry = Sha256::new();
    entry.update(b"zedone.op-entry.v2");
    hash_op_id(&mut entry, id);
    entry.update(hash);
    entry.finalize().into()
}

pub(crate) fn precompute_op_entries(decoded: &automerge::legacy::Change) -> Vec<[u8; 32]> {
    let start = decoded.start_op.get();
    let mut entries = Vec::with_capacity(decoded.operations.len());
    for (index, op) in decoded.operations.iter().enumerate() {
        let id = OpId::new(start + index as u64, &decoded.actor_id);
        entries.push(op_entry_bytes(&id, op_digest(op)));
    }
    entries
}

#[derive(Clone, Debug)]
pub(crate) struct RootOps {
    sum: [u64; 4],
    count: u64,
    digest: Cell<Option<[u8; 32]>>,
}

impl RootOps {
    fn new() -> Self {
        Self {
            sum: [0; 4],
            count: 0,
            digest: Cell::new(None),
        }
    }

    fn insert_precomputed(&mut self, bytes: [u8; 32]) {
        for (slot, chunk) in self.sum.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *slot = slot.wrapping_add(u64::from_le_bytes(*chunk));
        }
        self.count = self.count.wrapping_add(1);
        self.digest.set(None);
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        if let Some(cached) = self.digest.get() {
            return cached;
        }
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.root-ops.v2");
        hasher.update(self.count.to_le_bytes());
        for lane in self.sum {
            hasher.update(lane.to_le_bytes());
        }
        let result: [u8; 32] = hasher.finalize().into();
        self.digest.set(Some(result));
        result
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ColumnAppendState {
    pub(crate) all_legacy: bool,
    pub(crate) max_legacy: Option<u64>,
    pub(crate) max_key: Option<Vec<RankPart>>,
}

pub(crate) struct PendingIngest {
    change_idx: usize,
    tag_name_slots: Vec<(String, usize)>,
}

#[derive(Clone, Debug)]
pub(crate) struct SpaceIndex {
    applied_heads: Vec<ChangeHash>,
    ingested_hashes: HashSet<ChangeHash>,
    approx_bytes: usize,
    parents: HashMap<ObjectId, (ObjectId, Key)>,
    card_objects: HashMap<ObjectId, String>,
    card_tags_objects: HashMap<ObjectId, ObjectId>,
    tag_objects: HashMap<ObjectId, String>,
    domain_roots: BTreeMap<String, RootOps>,
    history_roots: BTreeMap<String, RootOps>,
    unknown_roots: BTreeSet<String>,
    tag_roots: BTreeSet<String>,
    column_roots: BTreeSet<String>,
    card_roots: BTreeSet<String>,
    column_memberships: BTreeMap<String, BTreeSet<String>>,
    membership_invalid: bool,
    max_history_seq: HashMap<String, u64>,
    card_tag_links: BTreeMap<String, BTreeMap<String, RootOps>>,
    tag_name_ops: BTreeMap<String, Vec<(String, ChangeHash)>>,
    has_purge_boundary: bool,
    has_recovery_conflict: bool,
    has_retired_tag: bool,
    unknown_digest: Cell<Option<[u8; 32]>>,
    all_tags_digest: Cell<Option<[u8; 32]>>,
    space_domain_digest: Cell<Option<[u8; 32]>>,
    actors: HashMap<ActorId, usize>,
    actor_max_seq: Vec<u64>,
    hash_to_idx: HashMap<ChangeHash, usize>,
    actor_of: Vec<usize>,
    seq_of: Vec<u64>,
    vector_clocks: Vec<Vec<u64>>,
    vc_exact: bool,
    card_edit_changes: HashMap<ObjectId, Vec<usize>>,
    column_append: RefCell<HashMap<String, ColumnAppendState>>,
    live_descriptions: HashMap<OpId, String>,
    live_description_bytes: usize,
}

impl SpaceIndex {
    pub(crate) fn new() -> Self {
        Self {
            applied_heads: Vec::new(),
            ingested_hashes: HashSet::new(),
            approx_bytes: 0,
            parents: HashMap::new(),
            card_objects: HashMap::new(),
            card_tags_objects: HashMap::new(),
            tag_objects: HashMap::new(),
            domain_roots: BTreeMap::new(),
            history_roots: BTreeMap::new(),
            unknown_roots: BTreeSet::new(),
            tag_roots: BTreeSet::new(),
            column_roots: BTreeSet::new(),
            card_roots: BTreeSet::new(),
            column_memberships: BTreeMap::new(),
            membership_invalid: false,
            max_history_seq: HashMap::new(),
            card_tag_links: BTreeMap::new(),
            tag_name_ops: BTreeMap::new(),
            has_purge_boundary: false,
            has_recovery_conflict: false,
            has_retired_tag: false,
            unknown_digest: Cell::new(None),
            all_tags_digest: Cell::new(None),
            space_domain_digest: Cell::new(None),
            actors: HashMap::new(),
            actor_max_seq: Vec::new(),
            hash_to_idx: HashMap::new(),
            actor_of: Vec::new(),
            seq_of: Vec::new(),
            vector_clocks: Vec::new(),
            vc_exact: true,
            card_edit_changes: HashMap::new(),
            column_append: RefCell::new(HashMap::new()),
            live_descriptions: HashMap::new(),
            live_description_bytes: 0,
        }
    }

    pub(crate) fn approx_bytes(&self) -> usize {
        self.approx_bytes
            .saturating_add(self.live_description_bytes)
    }

    pub(crate) fn live_description(&self, op_id: &ObjId) -> Option<&str> {
        if self.live_descriptions.is_empty() {
            return None;
        }
        let ObjId::Id(counter, actor, _) = op_id else {
            return None;
        };
        self.live_descriptions
            .get(&OpId::new(*counter, actor))
            .map(String::as_str)
    }

    pub(crate) fn insert_live_description(&mut self, op_id: OpId, text: String) {
        let added = text.len();
        if let Some(old) = self.live_descriptions.insert(op_id, text) {
            self.live_description_bytes = self.live_description_bytes.saturating_sub(old.len());
        }
        self.live_description_bytes = self.live_description_bytes.saturating_add(added);
    }

    pub(crate) fn remove_live_description(&mut self, op_id: &OpId) {
        if let Some(old) = self.live_descriptions.remove(op_id) {
            self.live_description_bytes = self.live_description_bytes.saturating_sub(old.len());
        }
    }

    pub(crate) fn from_graph(graph: &Automerge) -> StorageResult<Self> {
        let mut index = Self::new();
        index.sync_with_graph(graph)?;
        Ok(index)
    }

    pub(crate) fn sync_with_graph(&mut self, graph: &Automerge) -> StorageResult<()> {
        let heads = graph.get_heads();
        if heads == self.applied_heads {
            return Ok(());
        }
        let new_changes: Vec<Change> = graph.get_changes(&self.applied_heads);
        for change in new_changes {
            self.ingest_change(&change)?;
        }
        self.applied_heads = heads;
        Ok(())
    }

    pub(crate) fn set_applied_heads(&mut self, heads: Vec<ChangeHash>) {
        self.applied_heads = heads;
    }

    pub(crate) fn ingest_change(&mut self, raw: &Change) -> StorageResult<()> {
        let hash = raw.hash();
        if self.ingested_hashes.contains(&hash) {
            return Ok(());
        }
        let deps = raw.deps().to_vec();
        let decoded = raw.decode();
        self.ingest_decoded_with_hash(hash, &deps, &decoded, raw.raw_bytes().len())
    }

    fn materialize_single_actor_clocks(&mut self) {
        if !self.vector_clocks.is_empty() || self.seq_of.is_empty() {
            return;
        }
        self.vector_clocks.reserve(self.seq_of.len());
        for &seq in &self.seq_of {
            self.vector_clocks.push(vec![seq]);
        }
    }

    pub(crate) fn ingest_decoded_with_hash(
        &mut self,
        hash: ChangeHash,
        deps: &[ChangeHash],
        decoded: &automerge::legacy::Change,
        raw_len: usize,
    ) -> StorageResult<()> {
        if !self.ingested_hashes.insert(hash) {
            return Ok(());
        }
        self.approx_bytes = self.approx_bytes.saturating_add(raw_len);
        let _ = self.ingest_decoded_inner(Some(hash), deps, decoded, None)?;
        Ok(())
    }

    pub(crate) fn ingest_decoded_precomputed_begin(
        &mut self,
        deps: &[ChangeHash],
        decoded: &automerge::legacy::Change,
        precomputed: &[[u8; 32]],
    ) -> StorageResult<PendingIngest> {
        if precomputed.len() != decoded.operations.len() {
            return Err(invalid());
        }
        self.ingest_decoded_inner(None, deps, decoded, Some(precomputed))
    }

    pub(crate) fn ingest_decoded_precomputed_finish(
        &mut self,
        pending: PendingIngest,
        hash: ChangeHash,
        raw_len: usize,
    ) -> StorageResult<()> {
        if !self.ingested_hashes.insert(hash) {
            return Err(invalid());
        }
        self.approx_bytes = self.approx_bytes.saturating_add(raw_len);
        self.hash_to_idx.insert(hash, pending.change_idx);
        for (tag_id, slot) in pending.tag_name_slots {
            let list = self.tag_name_ops.get_mut(&tag_id).ok_or_else(invalid)?;
            list[slot].1 = hash;
        }
        Ok(())
    }

    fn ingest_decoded_inner(
        &mut self,
        hash: Option<ChangeHash>,
        deps: &[ChangeHash],
        decoded: &automerge::legacy::Change,
        precomputed: Option<&[[u8; 32]]>,
    ) -> StorageResult<PendingIngest> {
        let actor_idx = if let Some(&idx) = self.actors.get(&decoded.actor_id) {
            idx
        } else {
            let idx = self.actors.len();
            if idx == 1 && self.vc_exact {
                self.materialize_single_actor_clocks();
            }
            self.actors.insert(decoded.actor_id.clone(), idx);
            self.actor_max_seq.push(0);
            idx
        };

        let change_idx = self.actor_of.len();
        if self.actors.len() == 1 && self.vc_exact && self.vector_clocks.is_empty() {
            let mut dep_max = 0u64;
            for dep in deps {
                if let Some(&dep_idx) = self.hash_to_idx.get(dep) {
                    dep_max = dep_max.max(self.seq_of[dep_idx]);
                } else {
                    self.vc_exact = false;
                }
            }
            if decoded.seq == 0
                || decoded.seq != self.actor_max_seq[0] + 1
                || (decoded.seq > 1 && dep_max + 1 != decoded.seq)
            {
                self.vc_exact = false;
            }
            if decoded.seq > self.actor_max_seq[0] {
                self.actor_max_seq[0] = decoded.seq;
            }
            if let Some(h) = hash {
                self.hash_to_idx.insert(h, change_idx);
            }
            self.actor_of.push(0);
            self.seq_of.push(decoded.seq);
        } else {
            if self.vc_exact && self.vector_clocks.len() < self.seq_of.len() {
                self.materialize_single_actor_clocks();
            }
            let mut vc = if self.vc_exact {
                vec![0u64; self.actors.len()]
            } else {
                Vec::new()
            };
            if self.vc_exact {
                for dep in deps {
                    if let Some(&dep_idx) = self.hash_to_idx.get(dep) {
                        let dep_vc = &self.vector_clocks[dep_idx];
                        for (slot, &val) in dep_vc.iter().enumerate() {
                            if val > vc[slot] {
                                vc[slot] = val;
                            }
                        }
                    } else {
                        self.vc_exact = false;
                        break;
                    }
                }
                if self.vc_exact
                    && (decoded.seq == 0
                        || decoded.seq != self.actor_max_seq[actor_idx] + 1
                        || (decoded.seq > 1 && vc[actor_idx] + 1 != decoded.seq))
                {
                    self.vc_exact = false;
                }
                if self.vc_exact && decoded.seq > vc[actor_idx] {
                    vc[actor_idx] = decoded.seq;
                }
            }
            if decoded.seq > self.actor_max_seq[actor_idx] {
                self.actor_max_seq[actor_idx] = decoded.seq;
            }
            if let Some(h) = hash {
                self.hash_to_idx.insert(h, change_idx);
            }
            self.actor_of.push(actor_idx);
            self.seq_of.push(decoded.seq);
            if self.vc_exact {
                self.vector_clocks.push(vc);
            } else {
                self.vector_clocks.clear();
            }
        }

        let tag_deletion = decoded.operations.iter().any(|op| {
            matches!(&op.key, Key::Map(field) if field.as_str() == "deleted")
                && op.primitive_value() == Some(ScalarValue::Boolean(true))
        });

        let mut new_card_objs: HashMap<ObjectId, String> = HashMap::new();
        let mut ops = Vec::with_capacity(decoded.operations.len());
        for (index, op) in decoded.operations.iter().enumerate() {
            let id = OpId::new(decoded.start_op.get() + index as u64, &decoded.actor_id);
            if op.obj_type().is_some() {
                let obj_id = ObjectId::Id(id.clone());
                self.parents
                    .insert(obj_id.clone(), (op.obj.clone(), op.key.clone()));
                if op.obj == ObjectId::Root {
                    if let Key::Map(name) = &op.key {
                        if let Some(card_id) = name.strip_prefix("card:") {
                            if valid_id(card_id) {
                                self.card_objects.insert(obj_id.clone(), card_id.to_owned());
                                new_card_objs.insert(obj_id, card_id.to_owned());
                            }
                        } else if let Some(tag_id) = name.strip_prefix("tag:")
                            && valid_id(tag_id)
                        {
                            self.tag_objects.insert(obj_id, tag_id.to_owned());
                        }
                    }
                } else if self.card_objects.contains_key(&op.obj)
                    && matches!(&op.key, Key::Map(field) if field.as_str() == "tags")
                {
                    self.card_tags_objects.insert(obj_id, op.obj.clone());
                }
            }
            ops.push((index, id, op));
        }

        let mut invalidate_column_append = false;
        let mut new_card_col: HashMap<ObjectId, (Option<String>, Option<Rank>, bool)> =
            HashMap::new();
        let mut touched_cards = HashSet::new();
        let mut tag_name_slots = Vec::new();
        for (index, id, op) in ops {
            if let Key::Map(field) = &op.key {
                match field.as_str() {
                    crate::cards::deletion::PURGE_BOUNDARY => self.has_purge_boundary = true,
                    crate::recovery_flags::CONFLICT => self.has_recovery_conflict = true,
                    crate::recovery_flags::RETIRED_TAG => self.has_retired_tag = true,
                    _ => {}
                }
            }

            if self.card_objects.contains_key(&op.obj) {
                if let Key::Map(field) = &op.key {
                    match field.as_str() {
                        "title" | "description" | "completed" => {
                            touched_cards.insert(op.obj.clone());
                        }
                        "placement" => {
                            touched_cards.insert(op.obj.clone());
                            invalidate_column_append = true;
                        }
                        "column" => {
                            touched_cards.insert(op.obj.clone());
                            if new_card_objs.contains_key(&op.obj)
                                && !matches!(op.action, OpType::Delete)
                                && let Some(ScalarValue::Str(col)) = op.primitive_value()
                            {
                                let entry = new_card_col
                                    .entry(op.obj.clone())
                                    .or_insert((None, None, true));
                                if entry.0.is_some() {
                                    entry.2 = false;
                                } else {
                                    entry.0 = Some(col.to_string());
                                }
                            } else {
                                invalidate_column_append = true;
                            }
                        }
                        "position" => {
                            touched_cards.insert(op.obj.clone());
                            if new_card_objs.contains_key(&op.obj)
                                && !matches!(op.action, OpType::Delete)
                                && let Some(val) = op.primitive_value()
                            {
                                let rank = match val {
                                    ScalarValue::Uint(n) => Some(Rank::Legacy(n)),
                                    ScalarValue::Str(s) => serde_json::from_str::<Rank>(s.as_str())
                                        .ok()
                                        .filter(Rank::valid),
                                    _ => None,
                                };
                                let entry = new_card_col
                                    .entry(op.obj.clone())
                                    .or_insert((None, None, true));
                                if entry.1.is_some() || rank.is_none() {
                                    entry.2 = false;
                                } else {
                                    entry.1 = rank;
                                }
                            } else {
                                invalidate_column_append = true;
                            }
                        }
                        "lifecycle" => {
                            if matches!(op.primitive_value(), Some(ScalarValue::Str(s)) if s.as_str() == "purged")
                            {
                                invalidate_column_append = true;
                            }
                        }
                        _ => {}
                    }
                }
            } else if !tag_deletion && let Some(card_obj) = self.card_tags_objects.get(&op.obj) {
                touched_cards.insert(card_obj.clone());
            }

            let mut object = &op.obj;
            let mut key = &op.key;
            let mut root_child = None;
            while *object != ObjectId::Root {
                root_child = Some(key);
                let (parent, parent_key) = self.parents.get(object).ok_or_else(invalid)?;
                object = parent;
                key = parent_key;
            }
            if matches!(key, Key::Map(name) if name.as_str() == "history") {
                continue;
            }
            let Key::Map(name) = key else {
                return Err(invalid());
            };
            let root_name = name.as_str();
            let card_id_opt = root_name.strip_prefix("card:").filter(|id| valid_id(id));
            let is_history = card_id_opt.is_some()
                && matches!(root_child, Some(Key::Map(field)) if field.as_str() == "history");

            let entry_bytes = match precomputed {
                Some(entries) => entries[index],
                None => op_entry_bytes(&id, op_digest(op)),
            };

            if is_history {
                if let Some(card_id) = card_id_opt
                    && matches!(&op.key, Key::Map(field) if field.as_str() == "sequence")
                    && let Some(ScalarValue::Uint(seq)) = op.primitive_value()
                {
                    if let Some(entry) = self.max_history_seq.get_mut(card_id) {
                        if seq > *entry {
                            *entry = seq;
                        }
                    } else {
                        self.max_history_seq.insert(card_id.to_owned(), seq);
                    }
                }
                if let Some(root_ops) = self.history_roots.get_mut(root_name) {
                    root_ops.insert_precomputed(entry_bytes);
                } else {
                    let mut root_ops = RootOps::new();
                    root_ops.insert_precomputed(entry_bytes);
                    self.history_roots.insert(root_name.to_owned(), root_ops);
                }
            } else {
                if !crate::columns::known_root(root_name) {
                    if !self.unknown_roots.contains(root_name) {
                        self.unknown_roots.insert(root_name.to_owned());
                    }
                    self.unknown_digest.set(None);
                } else if let Some(tag_id) =
                    root_name.strip_prefix("tag:").filter(|id| valid_id(id))
                {
                    if !self.tag_roots.contains(root_name) {
                        self.tag_roots.insert(root_name.to_owned());
                    }
                    self.all_tags_digest.set(None);
                    if self.tag_objects.get(&op.obj).map(String::as_str) == Some(tag_id)
                        && matches!(&op.key, Key::Map(field) if field.as_str() == "name")
                        && let Some(ScalarValue::Str(val)) = op.primitive_value()
                    {
                        let list = self.tag_name_ops.entry(tag_id.to_owned()).or_default();
                        let slot = list.len();
                        list.push((val.to_string(), hash.unwrap_or(ChangeHash([0; 32]))));
                        if hash.is_none() {
                            tag_name_slots.push((tag_id.to_owned(), slot));
                        }
                    }
                } else if root_name.strip_prefix("column:").is_some_and(valid_id) {
                    if !self.column_roots.contains(root_name) {
                        self.column_roots.insert(root_name.to_owned());
                    }
                } else if card_id_opt.is_some() {
                    if !self.card_roots.contains(root_name) {
                        self.card_roots.insert(root_name.to_owned());
                    }
                    if !matches!(op.action, OpType::Delete) {
                        if matches!(&op.key, Key::Map(field) if field.as_str() == "column") {
                            if let Some(ScalarValue::Str(col)) = op.primitive_value() {
                                let col_str = col.as_str();
                                if valid_id(col_str) {
                                    if let Some(members) = self.column_memberships.get_mut(col_str)
                                    {
                                        if !members.contains(root_name) {
                                            members.insert(root_name.to_owned());
                                        }
                                    } else {
                                        let mut members = BTreeSet::new();
                                        members.insert(root_name.to_owned());
                                        self.column_memberships.insert(col_str.to_owned(), members);
                                    }
                                } else {
                                    self.membership_invalid = true;
                                }
                            }
                        } else if matches!(&op.key, Key::Map(field) if field.as_str() == "placement")
                        {
                            match op.primitive_value() {
                                Some(ScalarValue::Str(s)) => {
                                    if let Ok(place) = crate::ordering::decode_place(s.as_str())
                                        && valid_id(&place.column)
                                    {
                                        let members = self
                                            .column_memberships
                                            .entry(place.column)
                                            .or_default();
                                        if !members.contains(root_name) {
                                            members.insert(root_name.to_owned());
                                        }
                                    } else {
                                        self.membership_invalid = true;
                                    }
                                }
                                _ => {
                                    self.membership_invalid = true;
                                }
                            }
                        }
                    }
                    if self.card_tags_objects.contains_key(&op.obj)
                        && let Key::Map(tag_key) = &op.key
                    {
                        let tag_links = self.card_tag_links.entry(tag_key.to_string()).or_default();
                        if let Some(ops) = tag_links.get_mut(root_name) {
                            ops.insert_precomputed(entry_bytes);
                        } else {
                            let mut ops = RootOps::new();
                            ops.insert_precomputed(entry_bytes);
                            tag_links.insert(root_name.to_owned(), ops);
                        }
                    }
                }
                if let Some(root_ops) = self.domain_roots.get_mut(root_name) {
                    root_ops.insert_precomputed(entry_bytes);
                } else {
                    let mut root_ops = RootOps::new();
                    root_ops.insert_precomputed(entry_bytes);
                    self.domain_roots.insert(root_name.to_owned(), root_ops);
                }
                self.space_domain_digest.set(None);
            }
        }

        if invalidate_column_append {
            self.column_append.borrow_mut().clear();
        } else if !new_card_col.is_empty() {
            let mut cache = self.column_append.borrow_mut();
            if !cache.is_empty() {
                for (obj, (col, rank, ok)) in new_card_col {
                    let Some(card_id) = new_card_objs.get(&obj) else {
                        cache.clear();
                        break;
                    };
                    if !ok {
                        cache.clear();
                        break;
                    }
                    if let (Some(col), Some(rank)) = (col, rank) {
                        if let Some(state) = cache.get_mut(&col) {
                            match rank {
                                Rank::Legacy(n) => {
                                    if state.all_legacy {
                                        state.max_legacy =
                                            Some(state.max_legacy.map_or(n, |m| m.max(n)));
                                    }
                                }
                                Rank::Path(_) => {
                                    state.all_legacy = false;
                                }
                            }
                            let k = rank.key(card_id);
                            if state.max_key.as_ref().is_none_or(|m| k > *m) {
                                state.max_key = Some(k);
                            }
                        }
                    } else {
                        cache.clear();
                        break;
                    }
                }
            }
        }

        for card_obj in touched_cards {
            self.card_edit_changes
                .entry(card_obj)
                .or_default()
                .push(change_idx);
        }
        Ok(PendingIngest {
            change_idx,
            tag_name_slots,
        })
    }

    pub(crate) fn has_domain_root(&self, root: &str) -> bool {
        self.domain_roots.contains_key(root)
    }

    pub(crate) fn domain_root_digest(&self, root: &str) -> Option<[u8; 32]> {
        self.domain_roots.get(root).map(RootOps::digest)
    }

    pub(crate) fn history_root_digest(&self, root: &str) -> Option<[u8; 32]> {
        self.history_roots.get(root).map(RootOps::digest)
    }

    pub(crate) fn unknown_digest(&self) -> [u8; 32] {
        if let Some(cached) = self.unknown_digest.get() {
            return cached;
        }
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.unknown-roots.v1");
        hasher.update((self.unknown_roots.len() as u64).to_le_bytes());
        for key in &self.unknown_roots {
            hasher.update((key.len() as u64).to_le_bytes());
            hasher.update(key.as_bytes());
            hasher.update(self.domain_roots[key].digest());
        }
        let result: [u8; 32] = hasher.finalize().into();
        self.unknown_digest.set(Some(result));
        result
    }

    pub(crate) fn all_tags_digest(&self) -> [u8; 32] {
        if let Some(cached) = self.all_tags_digest.get() {
            return cached;
        }
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.all-tags.v1");
        hasher.update((self.tag_roots.len() as u64).to_le_bytes());
        for key in &self.tag_roots {
            hasher.update((key.len() as u64).to_le_bytes());
            hasher.update(key.as_bytes());
            hasher.update(self.domain_roots[key].digest());
        }
        let result: [u8; 32] = hasher.finalize().into();
        self.all_tags_digest.set(Some(result));
        result
    }

    pub(crate) fn space_domain_digest(&self) -> [u8; 32] {
        if let Some(cached) = self.space_domain_digest.get() {
            return cached;
        }
        let mut hasher = Sha256::new();
        hasher.update(b"zedone.space-domain.v1");
        hasher.update((self.domain_roots.len() as u64).to_le_bytes());
        for (key, ops) in &self.domain_roots {
            hasher.update((key.len() as u64).to_le_bytes());
            hasher.update(key.as_bytes());
            hasher.update(ops.digest());
        }
        let result: [u8; 32] = hasher.finalize().into();
        self.space_domain_digest.set(Some(result));
        result
    }

    pub(crate) fn domain_digests_map(&self) -> BTreeMap<String, [u8; 32]> {
        self.domain_roots
            .iter()
            .map(|(k, v)| (k.clone(), v.digest()))
            .collect()
    }

    pub(crate) fn check_memberships_valid(&self) -> StorageResult<()> {
        if self.membership_invalid {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn cached_column_append(&self, column: &str) -> Option<ColumnAppendState> {
        self.column_append.borrow().get(column).cloned()
    }

    pub(crate) fn set_column_append(&self, column: &str, state: ColumnAppendState) {
        self.column_append
            .borrow_mut()
            .insert(column.to_owned(), state);
    }

    pub(crate) fn column_membership_roots(&self, column: &str) -> Option<&BTreeSet<String>> {
        self.column_memberships.get(column)
    }

    pub(crate) fn has_unknown_roots(&self) -> bool {
        !self.unknown_roots.is_empty()
    }

    pub(crate) fn has_tags(&self) -> bool {
        !self.tag_roots.is_empty()
    }

    pub(crate) fn tag_roots(&self) -> &BTreeSet<String> {
        &self.tag_roots
    }

    pub(crate) fn column_roots(&self) -> &BTreeSet<String> {
        &self.column_roots
    }

    pub(crate) fn card_roots(&self) -> &BTreeSet<String> {
        &self.card_roots
    }

    pub(crate) fn card_tag_links(&self, tag_id: &str) -> Option<&BTreeMap<String, RootOps>> {
        self.card_tag_links.get(tag_id)
    }

    pub(crate) fn tag_name_ops(&self, tag_id: &str) -> &[(String, ChangeHash)] {
        self.tag_name_ops
            .get(tag_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub(crate) fn next_history_sequence(&self, card: &str) -> StorageResult<u64> {
        self.max_history_seq
            .get(card)
            .copied()
            .map_or(Some(0), |n| n.checked_add(1))
            .ok_or_else(invalid)
    }

    pub(crate) fn has_purge_boundary(&self) -> bool {
        self.has_purge_boundary
    }

    pub(crate) fn has_recovery_conflict(&self) -> bool {
        self.has_recovery_conflict
    }

    pub(crate) fn has_retired_tag(&self) -> bool {
        self.has_retired_tag
    }

    pub(crate) fn is_single_actor(&self) -> bool {
        self.actors.len() <= 1 && self.vc_exact
    }

    fn is_ancestor_idx(&self, a: usize, b: usize) -> bool {
        if self.actors.len() <= 1 && self.vector_clocks.is_empty() {
            return self.seq_of[a] <= self.seq_of[b];
        }
        let actor = self.actor_of[a];
        let seq = self.seq_of[a];
        self.vector_clocks[b].get(actor).copied().unwrap_or(0) >= seq
    }

    pub(crate) fn is_ancestor(&self, a: ChangeHash, b: ChangeHash) -> Option<bool> {
        if !self.vc_exact {
            return None;
        }
        let ai = *self.hash_to_idx.get(&a)?;
        let bi = *self.hash_to_idx.get(&b)?;
        Some(self.is_ancestor_idx(ai, bi))
    }

    pub(crate) fn are_concurrent(&self, graph: &Automerge, a: ChangeHash, b: ChangeHash) -> bool {
        if a == b {
            return false;
        }
        if self.vc_exact {
            if self.actors.len() <= 1 {
                return false;
            }
            if let (Some(&ai), Some(&bi)) = (self.hash_to_idx.get(&a), self.hash_to_idx.get(&b)) {
                return !self.is_ancestor_idx(ai, bi) && !self.is_ancestor_idx(bi, ai);
            }
        }
        graph.get_changes_meta(&[a]).iter().any(|c| c.hash == b)
            && graph.get_changes_meta(&[b]).iter().any(|c| c.hash == a)
    }

    pub(crate) fn has_independent_card_edit(
        &self,
        card_obj: &ObjectId,
        boundary: &[ChangeHash],
    ) -> Option<bool> {
        if boundary.is_empty() {
            return Some(false);
        }
        if !self.vc_exact {
            return None;
        }
        if self.actors.len() <= 1 {
            return Some(false);
        }
        let mut boundary_indices = Vec::with_capacity(boundary.len());
        for h in boundary {
            boundary_indices.push(*self.hash_to_idx.get(h)?);
        }
        let Some(candidates) = self.card_edit_changes.get(card_obj) else {
            return Some(false);
        };
        for &c_idx in candidates {
            let ancestor = boundary_indices
                .iter()
                .any(|&b_idx| self.is_ancestor_idx(c_idx, b_idx));
            if ancestor {
                continue;
            }
            let descendant = boundary_indices
                .iter()
                .any(|&b_idx| self.is_ancestor_idx(b_idx, c_idx));
            if !descendant {
                return Some(true);
            }
        }
        Some(false)
    }

    pub(crate) fn has_independent_in_set(
        &self,
        boundary: &[ChangeHash],
        candidates: &HashSet<ChangeHash>,
    ) -> Option<bool> {
        if boundary.is_empty() || candidates.is_empty() {
            return Some(false);
        }
        if !self.vc_exact {
            return None;
        }
        if self.actors.len() <= 1 {
            return Some(false);
        }
        let mut boundary_indices = Vec::with_capacity(boundary.len());
        for h in boundary {
            boundary_indices.push(*self.hash_to_idx.get(h)?);
        }
        for h in candidates {
            let c_idx = *self.hash_to_idx.get(h)?;
            let ancestor = boundary_indices
                .iter()
                .any(|&b_idx| self.is_ancestor_idx(c_idx, b_idx));
            if ancestor {
                continue;
            }
            let descendant = boundary_indices
                .iter()
                .any(|&b_idx| self.is_ancestor_idx(b_idx, c_idx));
            if !descendant {
                return Some(true);
            }
        }
        Some(false)
    }
}
