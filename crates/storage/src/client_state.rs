use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zedone_core::{replay::StateVersion, wire::request_limit};

pub const BUNDLE_FORMAT: &str = "zedone.client-state-handoff.v1";
pub const DRAFT_KEY_PREFIX: &str = "zedone.draft.v1.shell.";
pub const LEGACY_PENDING_KEY_PREFIX: &str = "zedone.pending.v1.";
pub const CLEANUP_EPOCH_KEY: &str = "zedone-cleanup-epoch";
pub const DEFAULT_MAX_STORE_BYTES: usize = 512 * 1024 * 1024;
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientStateError {
    InvalidScope,
    ScopeMismatch,
    IdentityChanged,
    CorruptData,
    InvalidDraft,
    InvalidIntention,
    IntentionMismatch,
    DraftConflict,
    DraftLocked,
    NotFound,
    PendingIntentionsExist,
    ImportNotVerified,
    InsufficientSpace,
    Interrupted,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffSourceKind {
    WindowsBrowser,
    AndroidWebView,
    LegacyLocalStorage,
    UserExport,
}

impl HandoffSourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::WindowsBrowser => "windows_browser",
            Self::AndroidWebView => "android_web_view",
            Self::LegacyLocalStorage => "legacy_local_storage",
            Self::UserExport => "user_export",
        }
    }

    fn parse(value: &str) -> ClientStateResult<Self> {
        match value {
            "windows_browser" => Ok(Self::WindowsBrowser),
            "android_web_view" => Ok(Self::AndroidWebView),
            "legacy_local_storage" => Ok(Self::LegacyLocalStorage),
            "user_export" => Ok(Self::UserExport),
            _ => Err(ClientStateError::CorruptData),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffSource {
    pub kind: HandoffSourceKind,
    pub origin: Option<String>,
    pub cleanup_epoch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientStateBundle {
    pub format: String,
    pub scope: ClientScope,
    pub source: HandoffSource,
    pub drafts: Vec<EditorDraft>,
    pub intentions: Vec<PendingIntention>,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyWebStoreSnapshot {
    pub local_storage: BTreeMap<String, String>,
    pub indexed_db: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffPhase {
    NotAttempted,
    SourceUnavailable,
    Imported,
    ExplicitlySkipped,
}

impl HandoffPhase {
    fn as_str(self) -> &'static str {
        match self {
            Self::NotAttempted => "not_attempted",
            Self::SourceUnavailable => "source_unavailable",
            Self::Imported => "imported",
            Self::ExplicitlySkipped => "explicitly_skipped",
        }
    }

    fn parse(value: &str) -> ClientStateResult<Self> {
        match value {
            "not_attempted" => Ok(Self::NotAttempted),
            "source_unavailable" => Ok(Self::SourceUnavailable),
            "imported" => Ok(Self::Imported),
            "explicitly_skipped" => Ok(Self::ExplicitlySkipped),
            _ => Err(ClientStateError::CorruptData),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffStatus {
    pub phase: HandoffPhase,
    pub source_kind: Option<HandoffSourceKind>,
    pub bundle_sha256: Option<String>,
    pub reason: Option<String>,
    pub drafts_imported: usize,
    pub intentions_imported: usize,
    pub source_cleaned: bool,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportReceipt {
    pub bundle_sha256: String,
    pub drafts_imported: usize,
    pub intentions_imported: usize,
    pub replayed: bool,
    pub verified: bool,
    pub source_cleaned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportVerification {
    pub bundle_sha256: String,
    pub verified: bool,
    pub drafts_imported: usize,
    pub drafts_present: usize,
    pub drafts_modified_after_import: usize,
    pub intentions_imported: usize,
    pub intentions_present: usize,
    pub source_cleaned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyIntentionRecord {
    subject: String,
    operation: String,
    body: String,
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

struct StatusRow {
    state: String,
    source_kind: Option<String>,
    bundle_sha256: Option<String>,
    reason: Option<String>,
    drafts_imported: i64,
    intentions_imported: i64,
    source_cleaned: i64,
    updated_at_unix_ms: i64,
}

#[derive(Serialize)]
struct CanonicalBundlePayload<'a> {
    format: &'a str,
    scope: &'a ClientScope,
    source: &'a HandoffSource,
    drafts: &'a [EditorDraft],
    intentions: &'a [PendingIntention],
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

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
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

impl ClientStateBundle {
    pub fn build(
        scope: ClientScope,
        source: HandoffSource,
        mut drafts: Vec<EditorDraft>,
        mut intentions: Vec<PendingIntention>,
    ) -> ClientStateResult<Self> {
        validate_scope(&scope)?;
        if let Some(epoch) = &source.cleanup_epoch
            && !valid_epoch(epoch)
        {
            return Err(ClientStateError::CorruptData);
        }
        drafts.sort_by(|a, b| a.id.cmp(&b.id));
        let mut seen_drafts = BTreeSet::new();
        for draft in &drafts {
            validate_draft_for_scope(&scope, draft)?;
            if !seen_drafts.insert(draft.id.as_str()) {
                return Err(ClientStateError::DraftConflict);
            }
        }
        intentions.sort_by(|a, b| a.namespace.cmp(&b.namespace).then(a.id.cmp(&b.id)));
        let mut seen_intentions = BTreeSet::new();
        for intention in &intentions {
            validate_intention_for_scope(&scope, intention)?;
            if !seen_intentions.insert((intention.namespace.as_str(), intention.id.as_str())) {
                return Err(ClientStateError::IntentionMismatch);
            }
        }
        let payload = CanonicalBundlePayload {
            format: BUNDLE_FORMAT,
            scope: &scope,
            source: &source,
            drafts: &drafts,
            intentions: &intentions,
        };
        let bytes = serde_json::to_vec(&payload).map_err(|_| ClientStateError::CorruptData)?;
        let sha256 = sha256_hex(&bytes);
        Ok(Self {
            format: BUNDLE_FORMAT.to_owned(),
            scope,
            source,
            drafts,
            intentions,
            sha256,
        })
    }

    pub fn verify_integrity(&self) -> ClientStateResult<()> {
        if self.format != BUNDLE_FORMAT || !is_lower_hex(&self.sha256, 64) {
            return Err(ClientStateError::CorruptData);
        }
        validate_scope(&self.scope)?;
        if let Some(epoch) = &self.source.cleanup_epoch
            && !valid_epoch(epoch)
        {
            return Err(ClientStateError::CorruptData);
        }
        let mut sorted_drafts = self.drafts.clone();
        sorted_drafts.sort_by(|a, b| a.id.cmp(&b.id));
        if sorted_drafts != self.drafts {
            return Err(ClientStateError::CorruptData);
        }
        let mut seen_drafts = BTreeSet::new();
        for draft in &self.drafts {
            validate_draft_for_scope(&self.scope, draft)?;
            if !seen_drafts.insert(draft.id.as_str()) {
                return Err(ClientStateError::CorruptData);
            }
        }
        let mut sorted_intentions = self.intentions.clone();
        sorted_intentions.sort_by(|a, b| a.namespace.cmp(&b.namespace).then(a.id.cmp(&b.id)));
        if sorted_intentions != self.intentions {
            return Err(ClientStateError::CorruptData);
        }
        let mut seen_intentions = BTreeSet::new();
        for intention in &self.intentions {
            validate_intention_for_scope(&self.scope, intention)?;
            if !seen_intentions.insert((intention.namespace.as_str(), intention.id.as_str())) {
                return Err(ClientStateError::CorruptData);
            }
        }
        let payload = CanonicalBundlePayload {
            format: &self.format,
            scope: &self.scope,
            source: &self.source,
            drafts: &self.drafts,
            intentions: &self.intentions,
        };
        let bytes = serde_json::to_vec(&payload).map_err(|_| ClientStateError::CorruptData)?;
        if sha256_hex(&bytes) != self.sha256 {
            return Err(ClientStateError::CorruptData);
        }
        Ok(())
    }

    pub fn from_json_bytes(bytes: &[u8]) -> ClientStateResult<Self> {
        let bundle: Self =
            serde_json::from_slice(bytes).map_err(|_| ClientStateError::CorruptData)?;
        bundle.verify_integrity()?;
        Ok(bundle)
    }

    pub fn to_json_bytes(&self) -> ClientStateResult<Vec<u8>> {
        self.verify_integrity()?;
        serde_json::to_vec(self).map_err(|_| ClientStateError::Unavailable)
    }

    pub fn from_legacy_snapshot(
        scope: ClientScope,
        kind: HandoffSourceKind,
        origin: Option<String>,
        snapshot: &LegacyWebStoreSnapshot,
    ) -> ClientStateResult<Self> {
        validate_scope(&scope)?;
        let mut drafts = Vec::new();
        let mut intentions_by_key: BTreeMap<(String, String), PendingIntention> = BTreeMap::new();
        let mut cleanup_epoch = None;

        for (key, raw) in &snapshot.local_storage {
            if key == CLEANUP_EPOCH_KEY {
                if !valid_epoch(raw) {
                    return Err(ClientStateError::CorruptData);
                }
                cleanup_epoch = Some(raw.clone());
            } else if let Some(draft_id) = key.strip_prefix(DRAFT_KEY_PREFIX) {
                if !is_nonzero_id(draft_id) {
                    return Err(ClientStateError::CorruptData);
                }
                let draft: EditorDraft =
                    serde_json::from_str(raw).map_err(|_| ClientStateError::CorruptData)?;
                if draft.id != draft_id {
                    return Err(ClientStateError::CorruptData);
                }
                validate_draft_for_scope(&scope, &draft)?;
                drafts.push(draft);
            } else if let Some(rest) = key.strip_prefix(LEGACY_PENDING_KEY_PREFIX) {
                let Some((namespace, cmd_id)) = rest.split_once('.') else {
                    return Err(ClientStateError::CorruptData);
                };
                if !valid_namespace(namespace) || !is_nonzero_id(cmd_id) {
                    return Err(ClientStateError::CorruptData);
                }
                let record: LegacyIntentionRecord =
                    serde_json::from_str(raw).map_err(|_| ClientStateError::CorruptData)?;
                let intention = PendingIntention {
                    namespace: namespace.to_owned(),
                    id: cmd_id.to_owned(),
                    subject: record.subject,
                    operation: record.operation,
                    body: record.body,
                };
                validate_intention_for_scope(&scope, &intention)?;
                let map_key = (intention.namespace.clone(), intention.id.clone());
                if let Some(existing) = intentions_by_key.get(&map_key) {
                    if existing != &intention {
                        return Err(ClientStateError::IntentionMismatch);
                    }
                } else {
                    intentions_by_key.insert(map_key, intention);
                }
            }
        }

        for (key, value) in &snapshot.indexed_db {
            let Some((namespace, cmd_id)) = key.split_once('.') else {
                return Err(ClientStateError::CorruptData);
            };
            if !valid_namespace(namespace) || !is_nonzero_id(cmd_id) {
                return Err(ClientStateError::CorruptData);
            }
            let record: LegacyIntentionRecord =
                serde_json::from_value(value.clone()).map_err(|_| ClientStateError::CorruptData)?;
            let intention = PendingIntention {
                namespace: namespace.to_owned(),
                id: cmd_id.to_owned(),
                subject: record.subject,
                operation: record.operation,
                body: record.body,
            };
            validate_intention_for_scope(&scope, &intention)?;
            let map_key = (intention.namespace.clone(), intention.id.clone());
            if let Some(existing) = intentions_by_key.get(&map_key) {
                if existing != &intention {
                    return Err(ClientStateError::IntentionMismatch);
                }
            } else {
                intentions_by_key.insert(map_key, intention);
            }
        }

        Self::build(
            scope,
            HandoffSource {
                kind,
                origin,
                cleanup_epoch,
            },
            drafts,
            intentions_by_key.into_values().collect(),
        )
    }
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
                imported_revision INTEGER,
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
            CREATE TABLE IF NOT EXISTS handoff_imports (
                installation TEXT NOT NULL,
                channel TEXT NOT NULL,
                subject TEXT NOT NULL,
                bundle_sha256 TEXT NOT NULL,
                source_kind TEXT NOT NULL,
                source_origin TEXT,
                drafts_imported INTEGER NOT NULL,
                intentions_imported INTEGER NOT NULL,
                draft_ids_json TEXT NOT NULL,
                intention_keys_json TEXT NOT NULL,
                imported_at_unix_ms INTEGER NOT NULL,
                source_cleaned INTEGER NOT NULL,
                PRIMARY KEY (installation, channel, subject, bundle_sha256)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS handoff_status (
                installation TEXT NOT NULL,
                channel TEXT NOT NULL,
                subject TEXT NOT NULL,
                state TEXT NOT NULL,
                source_kind TEXT,
                bundle_sha256 TEXT,
                reason TEXT,
                drafts_imported INTEGER NOT NULL,
                intentions_imported INTEGER NOT NULL,
                source_cleaned INTEGER NOT NULL,
                updated_at_unix_ms INTEGER NOT NULL,
                PRIMARY KEY (installation, channel, subject)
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
                title, description, saved_title, saved_description, revision, imported_revision
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL)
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

    pub fn import_bundle(
        &self,
        expected_scope: &ClientScope,
        bundle: &ClientStateBundle,
    ) -> ClientStateResult<ImportReceipt> {
        self.import_bundle_with_hooks(expected_scope, bundle, || Ok(()), || Ok(()))
    }

    pub fn import_bundle_with_hooks(
        &self,
        expected_scope: &ClientScope,
        bundle: &ClientStateBundle,
        before_commit: impl FnOnce() -> ClientStateResult<()>,
        after_commit: impl FnOnce() -> ClientStateResult<()>,
    ) -> ClientStateResult<ImportReceipt> {
        validate_scope(expected_scope)?;
        bundle.verify_integrity()?;
        if bundle.scope.installation != expected_scope.installation
            || bundle.scope.channel != expected_scope.channel
        {
            return Err(ClientStateError::ScopeMismatch);
        }
        if bundle.scope.subject != expected_scope.subject {
            return Err(ClientStateError::IdentityChanged);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;

        let existing_import: Option<(i64, i64, i64)> = tx
            .query_row(
                "SELECT drafts_imported, intentions_imported, source_cleaned
                 FROM handoff_imports
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND bundle_sha256 = ?4",
                params![
                    expected_scope.installation,
                    expected_scope.channel,
                    expected_scope.subject,
                    bundle.sha256,
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if let Some((drafts_imported, intentions_imported, source_cleaned)) = existing_import {
            return Ok(ImportReceipt {
                bundle_sha256: bundle.sha256.clone(),
                drafts_imported: usize::try_from(drafts_imported).unwrap_or(0),
                intentions_imported: usize::try_from(intentions_imported).unwrap_or(0),
                replayed: true,
                verified: true,
                source_cleaned: source_cleaned != 0,
            });
        }

        let mut added_bytes = 0usize;
        let current_bytes = current_stored_bytes(&tx)?;
        let mut draft_ids = Vec::with_capacity(bundle.drafts.len());
        let mut intention_keys = Vec::with_capacity(bundle.intentions.len());

        for draft in &bundle.drafts {
            let foreign: Option<String> = tx
                .query_row(
                    "SELECT subject FROM editor_drafts
                     WHERE installation = ?1 AND channel = ?2 AND id = ?3 AND subject != ?4",
                    params![
                        expected_scope.installation,
                        expected_scope.channel,
                        draft.id,
                        expected_scope.subject,
                    ],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if foreign.is_some() {
                return Err(ClientStateError::IdentityChanged);
            }
            let existing = tx
                .query_row(
                    "SELECT id, subject, space, card, version, title, description, saved_title, saved_description
                     FROM editor_drafts
                     WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND id = ?4",
                    params![
                        expected_scope.installation,
                        expected_scope.channel,
                        expected_scope.subject,
                        draft.id,
                    ],
                    DraftRow::from_row,
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if let Some(existing_row) = existing {
                if &existing_row.into_draft()? != draft {
                    return Err(ClientStateError::DraftConflict);
                }
            } else {
                added_bytes = added_bytes
                    .checked_add(draft_bytes(draft))
                    .ok_or(ClientStateError::InsufficientSpace)?;
                if current_bytes
                    .checked_add(added_bytes)
                    .is_none_or(|total| total > self.max_bytes)
                {
                    return Err(ClientStateError::InsufficientSpace);
                }
                tx.execute(
                    "INSERT INTO editor_drafts (
                        installation, channel, subject, id, space, card, version,
                        title, description, saved_title, saved_description, revision, imported_revision
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, 1)",
                    params![
                        expected_scope.installation,
                        expected_scope.channel,
                        expected_scope.subject,
                        draft.id,
                        draft.space,
                        draft.card,
                        draft.version.0.as_slice(),
                        draft.title,
                        draft.description,
                        draft.saved_title,
                        draft.saved_description,
                    ],
                )
                .map_err(map_sqlite_error)?;
            }
            draft_ids.push(draft.id.clone());
        }

        for intention in &bundle.intentions {
            let foreign: Option<String> = tx
                .query_row(
                    "SELECT subject FROM pending_intentions
                     WHERE installation = ?1 AND channel = ?2 AND namespace = ?3 AND id = ?4 AND subject != ?5",
                    params![
                        expected_scope.installation,
                        expected_scope.channel,
                        intention.namespace,
                        intention.id,
                        expected_scope.subject,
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
                        expected_scope.installation,
                        expected_scope.channel,
                        expected_scope.subject,
                        intention.namespace,
                        intention.id,
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if let Some((operation, body)) = existing {
                if operation != intention.operation || body != intention.body {
                    return Err(ClientStateError::IntentionMismatch);
                }
            } else {
                added_bytes = added_bytes
                    .checked_add(intention_bytes(intention))
                    .ok_or(ClientStateError::InsufficientSpace)?;
                if current_bytes
                    .checked_add(added_bytes)
                    .is_none_or(|total| total > self.max_bytes)
                {
                    return Err(ClientStateError::InsufficientSpace);
                }
                tx.execute(
                    "INSERT INTO pending_intentions (
                        installation, channel, subject, namespace, id, operation, body
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        expected_scope.installation,
                        expected_scope.channel,
                        expected_scope.subject,
                        intention.namespace,
                        intention.id,
                        intention.operation,
                        intention.body,
                    ],
                )
                .map_err(map_sqlite_error)?;
            }
            intention_keys.push((intention.namespace.clone(), intention.id.clone()));
        }

        let now = i64::try_from(now_unix_ms()).unwrap_or(i64::MAX);
        if let Some(epoch) = &bundle.source.cleanup_epoch {
            tx.execute(
                "INSERT INTO cleanup_epochs (installation, channel, epoch, applied_at_unix_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(installation, channel) DO NOTHING",
                params![
                    expected_scope.installation,
                    expected_scope.channel,
                    epoch,
                    now,
                ],
            )
            .map_err(map_sqlite_error)?;
        }

        let draft_ids_json =
            serde_json::to_string(&draft_ids).map_err(|_| ClientStateError::Unavailable)?;
        let intention_keys_json =
            serde_json::to_string(&intention_keys).map_err(|_| ClientStateError::Unavailable)?;
        let drafts_count = i64::try_from(bundle.drafts.len()).unwrap_or(i64::MAX);
        let intentions_count = i64::try_from(bundle.intentions.len()).unwrap_or(i64::MAX);

        tx.execute(
            "INSERT INTO handoff_imports (
                installation, channel, subject, bundle_sha256, source_kind, source_origin,
                drafts_imported, intentions_imported, draft_ids_json, intention_keys_json,
                imported_at_unix_ms, source_cleaned
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)",
            params![
                expected_scope.installation,
                expected_scope.channel,
                expected_scope.subject,
                bundle.sha256,
                bundle.source.kind.as_str(),
                bundle.source.origin,
                drafts_count,
                intentions_count,
                draft_ids_json,
                intention_keys_json,
                now,
            ],
        )
        .map_err(map_sqlite_error)?;

        tx.execute(
            "INSERT INTO handoff_status (
                installation, channel, subject, state, source_kind, bundle_sha256, reason,
                drafts_imported, intentions_imported, source_cleaned, updated_at_unix_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, 0, ?9)
             ON CONFLICT(installation, channel, subject) DO UPDATE SET
                state = excluded.state,
                source_kind = excluded.source_kind,
                bundle_sha256 = excluded.bundle_sha256,
                reason = NULL,
                drafts_imported = excluded.drafts_imported,
                intentions_imported = excluded.intentions_imported,
                source_cleaned = 0,
                updated_at_unix_ms = excluded.updated_at_unix_ms",
            params![
                expected_scope.installation,
                expected_scope.channel,
                expected_scope.subject,
                HandoffPhase::Imported.as_str(),
                bundle.source.kind.as_str(),
                bundle.sha256,
                drafts_count,
                intentions_count,
                now,
            ],
        )
        .map_err(map_sqlite_error)?;

        before_commit()?;
        tx.commit().map_err(map_sqlite_error)?;
        after_commit()?;

        Ok(ImportReceipt {
            bundle_sha256: bundle.sha256.clone(),
            drafts_imported: bundle.drafts.len(),
            intentions_imported: bundle.intentions.len(),
            replayed: false,
            verified: true,
            source_cleaned: false,
        })
    }

    pub fn verify_import(
        &self,
        scope: &ClientScope,
        bundle_sha256: &str,
    ) -> ClientStateResult<ImportVerification> {
        validate_scope(scope)?;
        if !is_lower_hex(bundle_sha256, 64) {
            return Err(ClientStateError::CorruptData);
        }
        let conn = self.connect()?;
        let row: Option<(i64, i64, String, String, i64)> = conn
            .query_row(
                "SELECT drafts_imported, intentions_imported, draft_ids_json, intention_keys_json, source_cleaned
                 FROM handoff_imports
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND bundle_sha256 = ?4",
                params![
                    scope.installation,
                    scope.channel,
                    scope.subject,
                    bundle_sha256,
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        let Some((
            drafts_imported,
            intentions_imported,
            draft_ids_json,
            intention_keys_json,
            source_cleaned,
        )) = row
        else {
            return Err(ClientStateError::ImportNotVerified);
        };
        let draft_ids: Vec<String> =
            serde_json::from_str(&draft_ids_json).map_err(|_| ClientStateError::CorruptData)?;
        let intention_keys: Vec<(String, String)> = serde_json::from_str(&intention_keys_json)
            .map_err(|_| ClientStateError::CorruptData)?;
        let mut drafts_present = 0usize;
        let mut drafts_modified_after_import = 0usize;
        for draft_id in &draft_ids {
            let state: Option<(i64, Option<i64>)> = conn
                .query_row(
                    "SELECT revision, imported_revision FROM editor_drafts
                     WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND id = ?4",
                    params![scope.installation, scope.channel, scope.subject, draft_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if let Some((revision, imported_revision)) = state {
                drafts_present += 1;
                if imported_revision.is_some_and(|base| revision > base) {
                    drafts_modified_after_import += 1;
                }
            }
        }
        let mut intentions_present = 0usize;
        for (namespace, cmd_id) in &intention_keys {
            let present: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM pending_intentions
                     WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND namespace = ?4 AND id = ?5",
                    params![
                        scope.installation,
                        scope.channel,
                        scope.subject,
                        namespace,
                        cmd_id,
                    ],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if present.is_some() {
                intentions_present += 1;
            }
        }
        Ok(ImportVerification {
            bundle_sha256: bundle_sha256.to_owned(),
            verified: true,
            drafts_imported: usize::try_from(drafts_imported).unwrap_or(0),
            drafts_present,
            drafts_modified_after_import,
            intentions_imported: usize::try_from(intentions_imported).unwrap_or(0),
            intentions_present,
            source_cleaned: source_cleaned != 0,
        })
    }

    pub fn mark_source_cleaned(
        &self,
        scope: &ClientScope,
        bundle_sha256: &str,
    ) -> ClientStateResult<()> {
        validate_scope(scope)?;
        if !is_lower_hex(bundle_sha256, 64) {
            return Err(ClientStateError::CorruptData);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let updated = tx
            .execute(
                "UPDATE handoff_imports SET source_cleaned = 1
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND bundle_sha256 = ?4",
                params![
                    scope.installation,
                    scope.channel,
                    scope.subject,
                    bundle_sha256,
                ],
            )
            .map_err(map_sqlite_error)?;
        if updated == 0 {
            return Err(ClientStateError::ImportNotVerified);
        }
        tx.execute(
            "UPDATE handoff_status SET source_cleaned = 1, updated_at_unix_ms = ?5
             WHERE installation = ?1 AND channel = ?2 AND subject = ?3 AND bundle_sha256 = ?4",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                bundle_sha256,
                i64::try_from(now_unix_ms()).unwrap_or(i64::MAX),
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(())
    }

    pub fn record_source_unavailable(
        &self,
        scope: &ClientScope,
        source_kind: HandoffSourceKind,
        reason: &str,
    ) -> ClientStateResult<HandoffStatus> {
        validate_scope(scope)?;
        if reason.is_empty() || reason.len() > 256 {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT state FROM handoff_status
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3",
                params![scope.installation, scope.channel, scope.subject],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if existing.as_deref() == Some(HandoffPhase::Imported.as_str()) {
            drop(tx);
            return self.handoff_status(scope);
        }
        let now = now_unix_ms();
        tx.execute(
            "INSERT INTO handoff_status (
                installation, channel, subject, state, source_kind, bundle_sha256, reason,
                drafts_imported, intentions_imported, source_cleaned, updated_at_unix_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, 0, 0, 0, ?7)
             ON CONFLICT(installation, channel, subject) DO UPDATE SET
                state = excluded.state,
                source_kind = excluded.source_kind,
                bundle_sha256 = NULL,
                reason = excluded.reason,
                updated_at_unix_ms = excluded.updated_at_unix_ms",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                HandoffPhase::SourceUnavailable.as_str(),
                source_kind.as_str(),
                reason,
                i64::try_from(now).unwrap_or(i64::MAX),
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(HandoffStatus {
            phase: HandoffPhase::SourceUnavailable,
            source_kind: Some(source_kind),
            bundle_sha256: None,
            reason: Some(reason.to_owned()),
            drafts_imported: 0,
            intentions_imported: 0,
            source_cleaned: false,
            updated_at_unix_ms: now,
        })
    }

    pub fn record_explicit_skip(
        &self,
        scope: &ClientScope,
        reason: &str,
    ) -> ClientStateResult<HandoffStatus> {
        validate_scope(scope)?;
        if reason.is_empty() || reason.len() > 256 {
            return Err(ClientStateError::InvalidScope);
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT state FROM handoff_status
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3",
                params![scope.installation, scope.channel, scope.subject],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if existing.as_deref() == Some(HandoffPhase::Imported.as_str()) {
            drop(tx);
            return self.handoff_status(scope);
        }
        let now = now_unix_ms();
        tx.execute(
            "INSERT INTO handoff_status (
                installation, channel, subject, state, source_kind, bundle_sha256, reason,
                drafts_imported, intentions_imported, source_cleaned, updated_at_unix_ms
             ) VALUES (?1, ?2, ?3, ?4, NULL, NULL, ?5, 0, 0, 0, ?6)
             ON CONFLICT(installation, channel, subject) DO UPDATE SET
                state = excluded.state,
                source_kind = NULL,
                bundle_sha256 = NULL,
                reason = excluded.reason,
                updated_at_unix_ms = excluded.updated_at_unix_ms",
            params![
                scope.installation,
                scope.channel,
                scope.subject,
                HandoffPhase::ExplicitlySkipped.as_str(),
                reason,
                i64::try_from(now).unwrap_or(i64::MAX),
            ],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(HandoffStatus {
            phase: HandoffPhase::ExplicitlySkipped,
            source_kind: None,
            bundle_sha256: None,
            reason: Some(reason.to_owned()),
            drafts_imported: 0,
            intentions_imported: 0,
            source_cleaned: false,
            updated_at_unix_ms: now,
        })
    }

    pub fn handoff_status(&self, scope: &ClientScope) -> ClientStateResult<HandoffStatus> {
        validate_scope(scope)?;
        let conn = self.connect()?;
        let row = conn
            .query_row(
                "SELECT state, source_kind, bundle_sha256, reason,
                        drafts_imported, intentions_imported, source_cleaned, updated_at_unix_ms
                 FROM handoff_status
                 WHERE installation = ?1 AND channel = ?2 AND subject = ?3",
                params![scope.installation, scope.channel, scope.subject],
                |row| {
                    Ok(StatusRow {
                        state: row.get(0)?,
                        source_kind: row.get(1)?,
                        bundle_sha256: row.get(2)?,
                        reason: row.get(3)?,
                        drafts_imported: row.get(4)?,
                        intentions_imported: row.get(5)?,
                        source_cleaned: row.get(6)?,
                        updated_at_unix_ms: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(map_sqlite_error)?;
        match row {
            None => Ok(HandoffStatus {
                phase: HandoffPhase::NotAttempted,
                source_kind: None,
                bundle_sha256: None,
                reason: None,
                drafts_imported: 0,
                intentions_imported: 0,
                source_cleaned: false,
                updated_at_unix_ms: 0,
            }),
            Some(row) => Ok(HandoffStatus {
                phase: HandoffPhase::parse(&row.state)?,
                source_kind: row
                    .source_kind
                    .as_deref()
                    .map(HandoffSourceKind::parse)
                    .transpose()?,
                bundle_sha256: row.bundle_sha256,
                reason: row.reason,
                drafts_imported: usize::try_from(row.drafts_imported).unwrap_or(0),
                intentions_imported: usize::try_from(row.intentions_imported).unwrap_or(0),
                source_cleaned: row.source_cleaned != 0,
                updated_at_unix_ms: u64::try_from(row.updated_at_unix_ms).unwrap_or(0),
            }),
        }
    }

    pub fn export_bundle(
        &self,
        scope: &ClientScope,
        source_kind: HandoffSourceKind,
        origin: Option<String>,
    ) -> ClientStateResult<ClientStateBundle> {
        validate_scope(scope)?;
        let drafts = self.list_drafts(scope)?;
        let intentions = self.list_intentions(scope, None)?;
        let conn = self.connect()?;
        let cleanup_epoch: Option<String> = conn
            .query_row(
                "SELECT epoch FROM cleanup_epochs WHERE installation = ?1 AND channel = ?2",
                params![scope.installation, scope.channel],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        ClientStateBundle::build(
            scope.clone(),
            HandoffSource {
                kind: source_kind,
                origin,
                cleanup_epoch,
            },
            drafts,
            intentions,
        )
    }

    pub fn export_legacy_web_store(
        &self,
        scope: &ClientScope,
    ) -> ClientStateResult<LegacyWebStoreSnapshot> {
        let bundle = self.export_bundle(scope, HandoffSourceKind::UserExport, None)?;
        let mut snapshot = LegacyWebStoreSnapshot::default();
        if let Some(epoch) = bundle.source.cleanup_epoch {
            snapshot
                .local_storage
                .insert(CLEANUP_EPOCH_KEY.to_owned(), epoch);
        }
        for draft in bundle.drafts {
            let key = format!("{DRAFT_KEY_PREFIX}{}", draft.id);
            let value = serde_json::to_string(&draft).map_err(|_| ClientStateError::Unavailable)?;
            snapshot.local_storage.insert(key, value);
        }
        for intention in bundle.intentions {
            let key = format!("{}.{}", intention.namespace, intention.id);
            let value = serde_json::to_value(LegacyIntentionRecord {
                subject: intention.subject,
                operation: intention.operation,
                body: intention.body,
            })
            .map_err(|_| ClientStateError::Unavailable)?;
            snapshot.indexed_db.insert(key, value);
        }
        Ok(snapshot)
    }

    pub fn export_bundle_file(
        &self,
        scope: &ClientScope,
        destination: &Path,
        source_kind: HandoffSourceKind,
        origin: Option<String>,
    ) -> ClientStateResult<ClientStateBundle> {
        let bundle = self.export_bundle(scope, source_kind, origin)?;
        let bytes = bundle.to_json_bytes()?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|_| ClientStateError::Unavailable)?;
        let mut temp = tempfile::Builder::new()
            .prefix(".zedone-handoff-")
            .tempfile_in(parent)
            .map_err(|_| ClientStateError::Unavailable)?;
        temp.write_all(&bytes)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| ClientStateError::InsufficientSpace)?;
        temp.persist(destination)
            .map_err(|_| ClientStateError::Unavailable)?;
        Ok(bundle)
    }

    pub fn import_bundle_file(
        &self,
        expected_scope: &ClientScope,
        source_path: &Path,
    ) -> ClientStateResult<ImportReceipt> {
        let file = fs::File::open(source_path).map_err(|_| ClientStateError::NotFound)?;
        let limit = self.max_bytes.saturating_add(1024 * 1024);
        let mut bytes = Vec::new();
        file.take(u64::try_from(limit + 1).unwrap_or(u64::MAX))
            .read_to_end(&mut bytes)
            .map_err(|_| ClientStateError::Unavailable)?;
        if bytes.len() > limit {
            return Err(ClientStateError::InsufficientSpace);
        }
        let bundle = ClientStateBundle::from_json_bytes(&bytes)?;
        self.import_bundle(expected_scope, &bundle)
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
            "DELETE FROM handoff_imports WHERE installation = ?1 AND channel = ?2",
            params![installation, channel],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM handoff_status WHERE installation = ?1 AND channel = ?2",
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
