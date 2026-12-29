use std::{
    collections::BTreeSet,
    fmt, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use zedone_core::{replay::StateVersion, wire::request_limit};

pub const DEFAULT_MAX_STORE_BYTES: usize = 512 * 1024 * 1024;
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientStateError {
    InvalidScope,
    IdentityChanged,
    CorruptData,
    InvalidDraft,
    InvalidIntention,
    IntentionMismatch,
    DraftLocked,
    NotFound,
    PendingIntentionsExist,
    InsufficientSpace,
    Unavailable,
}

impl fmt::Display for ClientStateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ClientStateError {}

pub type ClientStateResult<T> = Result<T, ClientStateError>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientScope {
    pub installation: String,
    pub channel: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorDraft {
    pub id: String,
    pub subject: String,
    pub space: String,
    pub card: String,
    pub version: StateVersion,
    pub title: String,
    pub description: String,
    #[serde(rename = "savedTitle")]
    pub saved_title: String,
    #[serde(rename = "savedDescription")]
    pub saved_description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingIntention {
    pub namespace: String,
    pub id: String,
    pub subject: String,
    pub operation: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEnvelopeCheck {
    id: [u8; 16],
    operation: String,
    parameters: serde_json::Value,
}

struct DraftRow {
    id: String,
    subject: String,
    space: String,
    card: String,
    version: Vec<u8>,
    title: String,
    description: String,
    saved_title: String,
    saved_description: String,
}

impl DraftRow {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            subject: row.get(1)?,
            space: row.get(2)?,
            card: row.get(3)?,
            version: row.get(4)?,
            title: row.get(5)?,
            description: row.get(6)?,
            saved_title: row.get(7)?,
            saved_description: row.get(8)?,
        })
    }

    fn into_draft(self) -> ClientStateResult<EditorDraft> {
        let version: [u8; 32] = self
            .version
            .try_into()
            .map_err(|_| ClientStateError::CorruptData)?;
        Ok(EditorDraft {
            id: self.id,
            subject: self.subject,
            space: self.space,
            card: self.card,
            version: StateVersion(version),
            title: self.title,
            description: self.description,
            saved_title: self.saved_title,
            saved_description: self.saved_description,
        })
    }
}

pub fn path_for(database_path: &Path) -> PathBuf {
    crate::ownership::sibling(database_path, ".client-state")
}

fn known_operations() -> &'static BTreeSet<String> {
    static OPERATIONS: OnceLock<BTreeSet<String>> = OnceLock::new();
    OPERATIONS.get_or_init(|| {
        zedone_core::openapi_document()["paths"]
            .as_object()
            .expect("openapi paths")
            .keys()
            .filter_map(|path| path.strip_prefix("/v1/commands/").map(str::to_owned))
            .collect()
    })
}

fn is_lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_nonzero_id(value: &str) -> bool {
    is_lower_hex(value, 32) && value.bytes().any(|b| b != b'0')
}

fn valid_channel(channel: &str) -> bool {
    matches!(channel, "stable" | "nightly" | "development")
}

fn valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace.len() <= 64
        && namespace
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_lowercase)
        && namespace
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_holder(holder: &str) -> bool {
    !holder.is_empty() && holder.len() <= 128 && holder.bytes().all(|b| !b.is_ascii_control())
}

fn valid_epoch(epoch: &str) -> bool {
    !epoch.is_empty() && epoch.len() <= 128 && epoch.bytes().all(|b| !b.is_ascii_control())
}

fn validate_scope(scope: &ClientScope) -> ClientStateResult<()> {
    if !is_nonzero_id(&scope.installation)
        || !valid_channel(&scope.channel)
        || !is_nonzero_id(&scope.subject)
    {
        return Err(ClientStateError::InvalidScope);
    }
    Ok(())
}

fn validate_draft_for_scope(scope: &ClientScope, draft: &EditorDraft) -> ClientStateResult<()> {
    if !is_nonzero_id(&draft.id)
        || !is_nonzero_id(&draft.subject)
        || !is_nonzero_id(&draft.space)
        || !is_nonzero_id(&draft.card)
    {
        return Err(ClientStateError::InvalidDraft);
    }
    if draft.subject != scope.subject {
        return Err(ClientStateError::IdentityChanged);
    }
    Ok(())
}

fn decode_command_id_hex(id: &str) -> ClientStateResult<[u8; 16]> {
    if !is_nonzero_id(id) {
        return Err(ClientStateError::InvalidIntention);
    }
    let mut bytes = [0u8; 16];
    for (index, slot) in bytes.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&id[index * 2..index * 2 + 2], 16)
            .map_err(|_| ClientStateError::InvalidIntention)?;
    }
    Ok(bytes)
}

fn validate_intention_for_scope(
    scope: &ClientScope,
    intention: &PendingIntention,
) -> ClientStateResult<()> {
    if !valid_namespace(&intention.namespace)
        || !is_nonzero_id(&intention.id)
        || !is_nonzero_id(&intention.subject)
        || !known_operations().contains(&intention.operation)
    {
        return Err(ClientStateError::InvalidIntention);
    }
    if intention.subject != scope.subject {
        return Err(ClientStateError::IdentityChanged);
    }
    if intention.body.len() > request_limit(&intention.operation) {
        return Err(ClientStateError::InvalidIntention);
    }
    let id_bytes = decode_command_id_hex(&intention.id)?;
    let envelope: WireEnvelopeCheck =
        serde_json::from_str(&intention.body).map_err(|_| ClientStateError::InvalidIntention)?;
    if envelope.id != id_bytes || envelope.operation != intention.operation {
        return Err(ClientStateError::InvalidIntention);
    }
    Ok(())
}

fn now_unix_ms() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_millis(),
    )
    .unwrap_or(u64::MAX)
}

fn draft_bytes(draft: &EditorDraft) -> usize {
    draft.id.len()
        + draft.subject.len()
        + draft.space.len()
        + draft.card.len()
        + 32
        + draft.title.len()
        + draft.description.len()
        + draft.saved_title.len()
        + draft.saved_description.len()
}

fn intention_bytes(intention: &PendingIntention) -> usize {
    intention.namespace.len()
        + intention.id.len()
        + intention.subject.len()
        + intention.operation.len()
        + intention.body.len()
}

fn map_sqlite_error(error: rusqlite::Error) -> ClientStateError {
    if let rusqlite::Error::SqliteFailure(ffi, _) = &error
        && ffi.code == rusqlite::ErrorCode::DiskFull
    {
        return ClientStateError::InsufficientSpace;
    }
    ClientStateError::Unavailable
}

fn current_stored_bytes(tx: &rusqlite::Transaction<'_>) -> ClientStateResult<usize> {
    let drafts: i64 = tx
        .query_row(
            "SELECT coalesce(sum(
                length(id) + length(subject) + length(space) + length(card) +
                length(version) + length(title) + length(description) +
                length(saved_title) + length(saved_description)
            ), 0) FROM editor_drafts",
            [],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;
    let intentions: i64 = tx
        .query_row(
            "SELECT coalesce(sum(
                length(namespace) + length(id) + length(subject) +
                length(operation) + length(body)
            ), 0) FROM pending_intentions",
            [],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;
    let total = drafts
        .checked_add(intentions)
        .ok_or(ClientStateError::InsufficientSpace)?;
    usize::try_from(total).map_err(|_| ClientStateError::InsufficientSpace)
}

#[derive(Clone)]
pub struct ClientStateStore {
    path: PathBuf,
    max_bytes: usize,
}

impl ClientStateStore {
    pub fn open(path: impl Into<PathBuf>) -> ClientStateResult<Self> {
        Self::open_with_max_bytes(path, DEFAULT_MAX_STORE_BYTES)
    }

    pub fn open_for_database(database_path: &Path) -> ClientStateResult<Self> {
        Self::open(path_for(database_path))
    }

    pub fn open_with_max_bytes(
        path: impl Into<PathBuf>,
        max_bytes: usize,
    ) -> ClientStateResult<Self> {
        let path = path.into();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|_| ClientStateError::Unavailable)?;
        }
        let store = Self { path, max_bytes };
        store.initialize()?;
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connect(&self) -> ClientStateResult<Connection> {
        let connection = Connection::open(&self.path).map_err(map_sqlite_error)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(map_sqlite_error)?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(map_sqlite_error)?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(map_sqlite_error)?;
        connection
            .pragma_update(None, "foreign_keys", true)
            .map_err(map_sqlite_error)?;
        Ok(connection)
    }

    fn initialize(&self) -> ClientStateResult<()> {
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let version: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(map_sqlite_error)?;
        if version != 0 && version != SCHEMA_VERSION {
            return Err(ClientStateError::CorruptData);
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS editor_drafts (
                installation TEXT NOT NULL,
                channel TEXT NOT NULL,
                subject TEXT NOT NULL,
                id TEXT NOT NULL,
                space TEXT NOT NULL,
                card TEXT NOT NULL,
                version BLOB NOT NULL,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                saved_title TEXT NOT NULL,
                saved_description TEXT NOT NULL,
                revision INTEGER NOT NULL,
                PRIMARY KEY (installation, channel, subject, id)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS draft_locks (
                installation TEXT NOT NULL,
                channel TEXT NOT NULL,
                subject TEXT NOT NULL,
                draft_id TEXT NOT NULL,
                holder TEXT NOT NULL,
                acquired_at_unix_ms INTEGER NOT NULL,
                PRIMARY KEY (installation, channel, subject, draft_id)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS pending_intentions (
                installation TEXT NOT NULL,
                channel TEXT NOT NULL,
                subject TEXT NOT NULL,
                namespace TEXT NOT NULL,
                id TEXT NOT NULL,
                operation TEXT NOT NULL,
                body TEXT NOT NULL,
                PRIMARY KEY (installation, channel, subject, namespace, id)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS cleanup_epochs (
                installation TEXT NOT NULL,
                channel TEXT NOT NULL,
                epoch TEXT NOT NULL,
                applied_at_unix_ms INTEGER NOT NULL,
                PRIMARY KEY (installation, channel)
            ) STRICT;",
        )
        .map_err(map_sqlite_error)?;
        if version == 0 {
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(map_sqlite_error)?;
        }
        tx.commit().map_err(map_sqlite_error)?;
        Ok(())
    }

    pub fn acquire_draft_lock(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
    ) -> ClientStateResult<()> {
        validate_scope(scope)?;
        if !is_nonzero_id(draft_id) {
            return Err(ClientStateError::InvalidDraft);
        }
        if !valid_holder(holder) {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT holder FROM draft_locks
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND draft_id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        match existing {
            Some(current) if current == holder => {}
            Some(_) => return Err(ClientStateError::DraftLocked),
            None => {
                tx.execute(
                    "INSERT INTO draft_locks (installation, channel, subject, draft_id, holder, acquired_at_unix_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        scope.installation,
                        scope.channel,
                        scope.subject,
                        draft_id,
                        holder,
                        i64::try_from(now_unix_ms()).unwrap_or(i64::MAX),
                    ],
                )
                .map_err(map_sqlite_error)?;
            }
        }
        tx.commit().map_err(map_sqlite_error)?;
        Ok(())
    }

    pub fn release_draft_lock(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
    ) -> ClientStateResult<()> {
        validate_scope(scope)?;
        if !is_nonzero_id(draft_id) {
            return Err(ClientStateError::InvalidDraft);
        }
        if !valid_holder(holder) {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM draft_locks
             WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND draft_id = ?4 AND holder = ?5",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                draft_id,
                holder
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(())
    }

    pub fn save_draft(
        &self,
        scope: &ClientScope,
        draft: &EditorDraft,
        holder: Option<&str>,
    ) -> ClientStateResult<u64> {
        validate_scope(scope)?;
        validate_draft_for_scope(scope, draft)?;
        if let Some(h) = holder
            && !valid_holder(h)
        {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let foreign_owner: Option<String> = tx
            .query_row(
                "SELECT subject FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND id = ?3 AND subject != ?4",
                params![scope.installation, scope.channel, draft.id, scope.subject],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if foreign_owner.is_some() {
            return Err(ClientStateError::IdentityChanged);
        }
        let lock_holder: Option<String> = tx
            .query_row(
                "SELECT holder FROM draft_locks
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND draft_id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft.id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if let Some(active) = lock_holder
            && holder != Some(active.as_str())
        {
            return Err(ClientStateError::DraftLocked);
        }
        let existing: Option<(i64, usize)> = tx
            .query_row(
                "SELECT revision,
                    length(id) + length(subject) + length(space) + length(card) +
                    length(version) + length(title) + length(description) +
                    length(saved_title) + length(saved_description)
                 FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft.id],
                |row| {
                    Ok((
                        row.get(0)?,
                        usize::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                    ))
                },
            )
            .optional()
            .map_err(map_sqlite_error)?;
        let current_bytes = current_stored_bytes(&tx)?;
        let old_size = existing.map_or(0, |(_, size)| size);
        let new_size = draft_bytes(draft);
        let next_bytes = current_bytes
            .saturating_sub(old_size)
            .checked_add(new_size)
            .ok_or(ClientStateError::InsufficientSpace)?;
        if next_bytes > self.max_bytes {
            return Err(ClientStateError::InsufficientSpace);
        }
        let next_revision = existing.map_or(1i64, |(rev, _)| rev.saturating_add(1));
        tx.execute(
            "INSERT INTO editor_drafts (
                installation, channel, subject, id, space, card, version,
                title, description, saved_title, saved_description, revision
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(installation, channel, subject, id) DO UPDATE SET
                space = excluded.space,
                card = excluded.card,
                version = excluded.version,
                title = excluded.title,
                description = excluded.description,
                saved_title = excluded.saved_title,
                saved_description = excluded.saved_description,
                revision = excluded.revision",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                draft.id,
                draft.space,
                draft.card,
                draft.version.0.as_slice(),
                draft.title,
                draft.description,
                draft.saved_title,
                draft.saved_description,
                next_revision,
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(u64::try_from(next_revision).unwrap_or(1))
    }

    pub fn load_draft(
        &self,
        scope: &ClientScope,
        draft_id: &str,
    ) -> ClientStateResult<Option<EditorDraft>> {
        validate_scope(scope)?;
        if !is_nonzero_id(draft_id) {
            return Err(ClientStateError::InvalidDraft);
        }
        let conn = self.connect()?;
        let row = conn
            .query_row(
                "SELECT id, subject, space, card, version, title, description, saved_title, saved_description
                 FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft_id],
                DraftRow::from_row,
            )
            .optional()
            .map_err(map_sqlite_error)?;
        row.map(DraftRow::into_draft).transpose()
    }

    pub fn list_drafts(&self, scope: &ClientScope) -> ClientStateResult<Vec<EditorDraft>> {
        validate_scope(scope)?;
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, subject, space, card, version, title, description, saved_title, saved_description
                 FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3
                 ORDER BY id ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(
                params![scope.installation, scope.channel, scope.subject],
                DraftRow::from_row,
            )
            .map_err(map_sqlite_error)?;
        let mut drafts = Vec::new();
        for item in rows {
            drafts.push(item.map_err(map_sqlite_error)?.into_draft()?);
        }
        Ok(drafts)
    }

    pub fn resume_draft(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
    ) -> ClientStateResult<EditorDraft> {
        validate_scope(scope)?;
        if !is_nonzero_id(draft_id) {
            return Err(ClientStateError::InvalidDraft);
        }
        if !valid_holder(holder) {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let foreign: Option<String> = tx
            .query_row(
                "SELECT subject FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND id = ?3 AND subject != ?4",
                params![scope.installation, scope.channel, draft_id, scope.subject],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if foreign.is_some() {
            return Err(ClientStateError::IdentityChanged);
        }
        let existing_lock: Option<String> = tx
            .query_row(
                "SELECT holder FROM draft_locks
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND draft_id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if let Some(current) = existing_lock
            && current != holder
        {
            return Err(ClientStateError::DraftLocked);
        }
        let row = tx
            .query_row(
                "SELECT id, subject, space, card, version, title, description, saved_title, saved_description
                 FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft_id],
                DraftRow::from_row,
            )
            .optional()
            .map_err(map_sqlite_error)?;
        let Some(row) = row else {
            return Err(ClientStateError::NotFound);
        };
        let draft = row.into_draft()?;
        tx.execute(
            "INSERT INTO draft_locks (installation, channel, subject, draft_id, holder, acquired_at_unix_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(installation, channel, subject, draft_id) DO UPDATE SET
                holder = excluded.holder,
                acquired_at_unix_ms = excluded.acquired_at_unix_ms",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                draft_id,
                holder,
                i64::try_from(now_unix_ms()).unwrap_or(i64::MAX),
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(draft)
    }

    pub fn discard_draft(
        &self,
        scope: &ClientScope,
        draft_id: &str,
        holder: &str,
    ) -> ClientStateResult<bool> {
        validate_scope(scope)?;
        if !is_nonzero_id(draft_id) {
            return Err(ClientStateError::InvalidDraft);
        }
        if !valid_holder(holder) {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let existing_lock: Option<String> = tx
            .query_row(
                "SELECT holder FROM draft_locks
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND draft_id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if let Some(current) = existing_lock
            && current != holder
        {
            return Err(ClientStateError::DraftLocked);
        }
        let removed = tx
            .execute(
                "DELETE FROM editor_drafts
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND id = ?4",
                params![scope.installation, scope.channel, scope.subject, draft_id],
            )
            .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM draft_locks
             WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND draft_id = ?4",
            params![scope.installation, scope.channel, scope.subject, draft_id],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(removed > 0)
    }

    pub fn save_intention(
        &self,
        scope: &ClientScope,
        intention: &PendingIntention,
    ) -> ClientStateResult<()> {
        validate_scope(scope)?;
        validate_intention_for_scope(scope, intention)?;
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let foreign: Option<String> = tx
            .query_row(
                "SELECT subject FROM pending_intentions
                 WHERE installation = ?1 AND channel = ?2 AND namespace = ?3 AND id = ?4 AND subject != ?5",
                params![
                    scope.installation,
                    scope.channel,
                    intention.namespace,
                    intention.id,
                    scope.subject,
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if foreign.is_some() {
            return Err(ClientStateError::IdentityChanged);
        }
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT operation, body FROM pending_intentions
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND namespace = ?4 AND id = ?5",
                params![
                    scope.installation,
                    scope.channel,
                    scope.subject,
                    intention.namespace,
                    intention.id,
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if let Some((operation, body)) = existing {
            if operation == intention.operation && body == intention.body {
                return Ok(());
            }
            return Err(ClientStateError::IntentionMismatch);
        }
        let next_bytes = current_stored_bytes(&tx)?
            .checked_add(intention_bytes(intention))
            .ok_or(ClientStateError::InsufficientSpace)?;
        if next_bytes > self.max_bytes {
            return Err(ClientStateError::InsufficientSpace);
        }
        tx.execute(
            "INSERT INTO pending_intentions (installation, channel, subject, namespace, id, operation, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                intention.namespace,
                intention.id,
                intention.operation,
                intention.body,
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(())
    }

    pub fn load_intention(
        &self,
        scope: &ClientScope,
        namespace: &str,
        id: &str,
    ) -> ClientStateResult<Option<PendingIntention>> {
        validate_scope(scope)?;
        if !valid_namespace(namespace) || !is_nonzero_id(id) {
            return Err(ClientStateError::InvalidIntention);
        }
        let conn = self.connect()?;
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT subject, operation, body FROM pending_intentions
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND namespace = ?4 AND id = ?5",
                params![
                    scope.installation,
                    scope.channel,
                    scope.subject,
                    namespace,
                    id,
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        row.map(|(subject, operation, body)| {
            let intention = PendingIntention {
                namespace: namespace.to_owned(),
                id: id.to_owned(),
                subject,
                operation,
                body,
            };
            validate_intention_for_scope(scope, &intention)?;
            Ok(intention)
        })
        .transpose()
    }

    pub fn list_intentions(
        &self,
        scope: &ClientScope,
        namespace: Option<&str>,
    ) -> ClientStateResult<Vec<PendingIntention>> {
        validate_scope(scope)?;
        if let Some(ns) = namespace
            && !valid_namespace(ns)
        {
            return Err(ClientStateError::InvalidIntention);
        }
        let conn = self.connect()?;
        let mut results = Vec::new();
        if let Some(ns) = namespace {
            let mut stmt = conn
                .prepare(
                    "SELECT namespace, id, subject, operation, body FROM pending_intentions
                     WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND namespace = ?4
                     ORDER BY id ASC",
                )
                .map_err(map_sqlite_error)?;
            let rows = stmt
                .query_map(
                    params![scope.installation, scope.channel, scope.subject, ns],
                    |row| {
                        Ok(PendingIntention {
                            namespace: row.get(0)?,
                            id: row.get(1)?,
                            subject: row.get(2)?,
                            operation: row.get(3)?,
                            body: row.get(4)?,
                        })
                    },
                )
                .map_err(map_sqlite_error)?;
            for item in rows {
                let intention = item.map_err(map_sqlite_error)?;
                validate_intention_for_scope(scope, &intention)?;
                results.push(intention);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT namespace, id, subject, operation, body FROM pending_intentions
                     WHERE installation = ?1 AND channel = ?2 AND subject = ?3
                     ORDER BY namespace ASC, id ASC",
                )
                .map_err(map_sqlite_error)?;
            let rows = stmt
                .query_map(
                    params![scope.installation, scope.channel, scope.subject],
                    |row| {
                        Ok(PendingIntention {
                            namespace: row.get(0)?,
                            id: row.get(1)?,
                            subject: row.get(2)?,
                            operation: row.get(3)?,
                            body: row.get(4)?,
                        })
                    },
                )
                .map_err(map_sqlite_error)?;
            for item in rows {
                let intention = item.map_err(map_sqlite_error)?;
                validate_intention_for_scope(scope, &intention)?;
                results.push(intention);
            }
        }
        Ok(results)
    }

    pub fn remove_intention(
        &self,
        scope: &ClientScope,
        namespace: &str,
        id: &str,
    ) -> ClientStateResult<bool> {
        validate_scope(scope)?;
        if !valid_namespace(namespace) || !is_nonzero_id(id) {
            return Err(ClientStateError::InvalidIntention);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let removed = tx
            .execute(
                "DELETE FROM pending_intentions
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND namespace = ?4 AND id = ?5",
                params![
                    scope.installation,
                    scope.channel,
                    scope.subject,
                    namespace,
                    id,
                ],
            )
            .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(removed > 0)
    }

    pub fn apply_cleanup_epoch(
        &self,
        installation: &str,
        channel: &str,
        epoch: &str,
    ) -> ClientStateResult<bool> {
        if !is_nonzero_id(installation) || !valid_channel(channel) || !valid_epoch(epoch) {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let current: Option<String> = tx
            .query_row(
                "SELECT epoch FROM cleanup_epochs WHERE installation = ?1 AND channel = ?2",
                params![installation, channel],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if current.as_deref() == Some(epoch) {
            return Ok(false);
        }
        let pending_cleanup: i64 = tx
            .query_row(
                "SELECT count(*) FROM pending_intentions
                 WHERE installation = ?1 AND channel = ?2 AND namespace = 'installation-cleanup'",
                params![installation, channel],
                |row| row.get(0),
            )
            .map_err(map_sqlite_error)?;
        if pending_cleanup > 0 {
            return Err(ClientStateError::PendingIntentionsExist);
        }
        tx.execute(
            "DELETE FROM editor_drafts WHERE installation = ?1 AND channel = ?2",
            params![installation, channel],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM draft_locks WHERE installation = ?1 AND channel = ?2",
            params![installation, channel],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM pending_intentions WHERE installation = ?1 AND channel = ?2",
            params![installation, channel],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "INSERT INTO cleanup_epochs (installation, channel, epoch, applied_at_unix_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(installation, channel) DO UPDATE SET
                epoch = excluded.epoch,
                applied_at_unix_ms = excluded.applied_at_unix_ms",
            params![
                installation,
                channel,
                epoch,
                i64::try_from(now_unix_ms()).unwrap_or(i64::MAX),
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(true)
    }
}
