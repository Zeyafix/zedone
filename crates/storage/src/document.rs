use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

use automerge::{ActorId, Automerge, Change, ReadDoc, sync::State, transaction::Transaction};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rusqlite::{Connection, OptionalExtension};
use zedone_core::replay::RecordedCommand;

use crate::{StorageError, StorageResult};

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

struct Document {
    graph: Automerge,
    pending: Vec<Change>,
}

pub type RecordedResult = RecordedCommand;

pub struct ReadContext<'a> {
    connection: &'a Connection,
    documents: BTreeMap<String, Document>,
}

impl<'a> ReadContext<'a> {
    pub(crate) fn connection(&self) -> &'a Connection {
        self.connection
    }

    pub(crate) fn new(connection: &'a Connection) -> Self {
        Self {
            connection,
            documents: BTreeMap::new(),
        }
    }

    pub fn document(&mut self, space: &str) -> StorageResult<&Automerge> {
        if !self.documents.contains_key(space) {
            let actor: Vec<u8> = self
                .connection
                .query_row(
                    "SELECT actor FROM documents WHERE space = ?1",
                    [space],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(StorageError::Rejected(zedone_core::error::CommandError {
                    code: zedone_core::error::ErrorCode::NotFound,
                }))?;
            let mut graph = Automerge::new().with_actor(ActorId::from(actor));
            let mut statement = self
                .connection
                .prepare("SELECT hash, bytes FROM changes WHERE space = ?1")?;
            let rows = statement.query_map([space], |r| {
                Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
            })?;
            let mut changes = Vec::new();
            for row in rows {
                let (hash, bytes) = row?;
                let change =
                    Change::from_bytes(bytes).map_err(|_| StorageError::InvalidDatabase)?;
                if change.hash().as_ref() != hash {
                    return Err(StorageError::InvalidDatabase);
                }
                changes.push(change);
            }
            graph
                .apply_changes(changes)
                .map_err(|_| StorageError::InvalidDatabase)?;
            self.documents.insert(
                space.to_owned(),
                Document {
                    graph,
                    pending: Vec::new(),
                },
            );
        }
        Ok(&self.documents.get(space).expect("document loaded").graph)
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
            .documents
            .get(space)
            .is_some_and(|doc| doc.pending.is_empty())
        {
            self.documents.remove(space);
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
}

impl<'a> WriteContext<'a> {
    pub(crate) fn connection(&self) -> &'a Connection {
        self.read.connection
    }

    pub(crate) fn new(connection: &'a Connection) -> Self {
        Self {
            read: ReadContext::new(connection),
            failed: false,
        }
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

    pub fn create_document(&mut self, space: &str) -> StorageResult<()> {
        let result = (|| {
            let graph = Automerge::new();
            self.read.connection.execute(
                "INSERT INTO documents(space, actor) VALUES (?1, ?2)",
                (space, graph.get_actor().to_bytes()),
            )?;
            self.read.documents.insert(
                space.to_owned(),
                Document {
                    graph,
                    pending: Vec::new(),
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
            self.read.document(space)?;
            let document = self.read.documents.get_mut(space).expect("document loaded");
            let mut tx = document.graph.transaction();
            let result = work(&mut tx)?;
            let (hash, _) = tx.commit();
            if let Some(hash) = hash {
                document.pending.push(
                    document
                        .graph
                        .get_change_by_hash(&hash)
                        .ok_or(StorageError::InvalidDatabase)?,
                );
            }
            Ok(result)
        })();
        self.checked(result)
    }

    pub fn apply_changes(&mut self, space: &str, changes: Vec<Change>) -> StorageResult<()> {
        let result = (|| {
            self.read.document(space)?;
            let document = self.read.documents.get_mut(space).expect("document loaded");
            document.graph.apply_changes(changes.clone())?;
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
            if let Some(document) = self.read.documents.remove(space) {
                let mut insert = self.read.connection.prepare(
                    "INSERT INTO changes(space, hash, bytes) VALUES (?1, ?2, ?3) ON CONFLICT(space, hash) DO NOTHING",
                )?;
                for change in document.pending {
                    insert.execute((space, change.hash().as_ref(), change.raw_bytes()))?;
                }
            }
            Ok(())
        })();
        self.checked(result)
    }

    pub(crate) fn flush(mut self) -> StorageResult<()> {
        if self.failed {
            return Err(StorageError::Unavailable);
        }
        let spaces: Vec<_> = self.read.documents.keys().cloned().collect();
        for space in spaces {
            self.flush_document(&space)?;
        }
        Ok(())
    }
}
