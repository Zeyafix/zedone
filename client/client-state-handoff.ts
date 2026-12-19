import { archiveByteLimit, operations, type Operation } from "../api/validate-response.js";
import { parseIntention, type CredentialMaterial, type Intention, type Invoke } from "./commands";

export const BUNDLE_FORMAT = "zedone.client-state-handoff.v1" as const;
export const DRAFT_KEY_PREFIX = "zedone.draft.v1.shell.";
export const LEGACY_PENDING_KEY_PREFIX = "zedone.pending.v1.";
export const CLEANUP_EPOCH_KEY = "zedone-cleanup-epoch";

const databaseName = "zedone.pending.v2";
const objectStore = "intentions";
const lockName = "zedone.pending.v2";

export type Channel = "stable" | "nightly" | "development";
export type HandoffSourceKind = "windows_browser" | "android_web_view" | "legacy_local_storage" | "user_export";
export type HandoffPhase = "not_attempted" | "source_unavailable" | "imported" | "explicitly_skipped";

export interface ClientScope {
  readonly installation: string;
  readonly channel: Channel;
  readonly subject: string;
}

export interface HandoffSource {
  readonly kind: HandoffSourceKind;
  readonly origin: string | null;
  readonly cleanup_epoch: string | null;
}

export interface EditorDraft {
  readonly id: string;
  readonly subject: string;
  readonly space: string;
  readonly card: string;
  readonly version: readonly number[];
  readonly title: string;
  readonly description: string;
  readonly savedTitle: string;
  readonly savedDescription: string;
}

export interface PendingIntention {
  readonly namespace: string;
  readonly id: string;
  readonly subject: string;
  readonly operation: Operation;
  readonly body: string;
}

export interface ClientStateBundle {
  readonly format: typeof BUNDLE_FORMAT;
  readonly scope: ClientScope;
  readonly source: HandoffSource;
  readonly drafts: readonly EditorDraft[];
  readonly intentions: readonly PendingIntention[];
  readonly sha256: string;
}

export interface HandoffStatus {
  readonly phase: HandoffPhase;
  readonly source_kind: HandoffSourceKind | null;
  readonly bundle_sha256: string | null;
  readonly reason: string | null;
  readonly drafts_imported: number;
  readonly intentions_imported: number;
  readonly source_cleaned: boolean;
  readonly updated_at_unix_ms: number;
}

export interface StatusReply {
  readonly scope: ClientScope;
  readonly handoff: HandoffStatus;
  readonly drafts: number;
  readonly intentions: number;
}

export interface ImportReceipt {
  readonly bundle_sha256: string;
  readonly drafts_imported: number;
  readonly intentions_imported: number;
  readonly replayed: boolean;
  readonly verified: boolean;
  readonly source_cleaned: boolean;
}

export interface ImportVerification {
  readonly bundle_sha256: string;
  readonly verified: boolean;
  readonly drafts_imported: number;
  readonly drafts_present: number;
  readonly drafts_modified_after_import: number;
  readonly intentions_imported: number;
  readonly intentions_present: number;
  readonly source_cleaned: boolean;
}

export type BridgeReply<T> = { status: "ok"; result: T } | { status: "error"; code: string };

export interface CleanupReport {
  readonly removedDrafts: readonly string[];
  readonly skippedModifiedDrafts: readonly string[];
  readonly removedIntentions: readonly string[];
  readonly removedLegacyIntentions: readonly string[];
}

export interface ClientStateBridge {
  status(): Promise<StatusReply>;
  importBundle(bundle: ClientStateBundle): Promise<ImportReceipt>;
  verify(bundleSha256: string): Promise<ImportVerification>;
  markCleaned(bundleSha256: string): Promise<ImportVerification>;
  recordUnavailable(sourceKind: HandoffSourceKind, reason: string): Promise<HandoffStatus>;
  recordSkip(reason: string): Promise<HandoffStatus>;
  exportBundle(sourceKind: HandoffSourceKind, origin: string | null): Promise<ClientStateBundle>;
}

export type HandoffOutcome =
  | {
      readonly status: "imported";
      readonly bundle: ClientStateBundle;
      readonly receipt: ImportReceipt;
      readonly verification: ImportVerification;
      readonly cleanup: CleanupReport;
    }
  | {
      readonly status: "source_unavailable";
      readonly handoff: HandoffStatus;
    };

export type KeyValueStorage = Pick<Storage, "getItem" | "setItem" | "removeItem" | "key" | "length">;

const isLowerHex = (value: unknown, length: number): value is string =>
  typeof value === "string" && value.length === length && /^[a-f0-9]+$/.test(value);

const isNonZeroId = (value: unknown): value is string =>
  isLowerHex(value, 32) && value !== "00000000000000000000000000000000";

const isValidChannel = (value: unknown): value is Channel =>
  value === "stable" || value === "nightly" || value === "development";

const isValidSourceKind = (value: unknown): value is HandoffSourceKind =>
  value === "windows_browser"
  || value === "android_web_view"
  || value === "legacy_local_storage"
  || value === "user_export";

const isValidNamespace = (value: unknown): value is string =>
  typeof value === "string" && value.length > 0 && value.length <= 64 && /^[a-z][a-z0-9-]*$/.test(value);

const isValidEpoch = (value: unknown): value is string =>
  typeof value === "string" && value.length > 0 && value.length <= 128 && !/[\x00-\x1f\x7f]/.test(value);

const asciiCompare = (left: string, right: string) => (left < right ? -1 : left > right ? 1 : 0);

function requestByteLimit(operation: Operation): number {
  if (
    operation === "space.import"
    || operation === "space.recovery.restore"
    || operation === "space.recovery.inspect_missing"
    || operation === "space.recovery.restore_missing"
  ) {
    return archiveByteLimit * 2 + 65536;
  }
  if (operation === "archive.upload.write") {
    return 2 * 1024 * 1024 + 65536;
  }
  return 65536;
}

function validateScope(scope: ClientScope): ClientScope {
  if (
    !scope
    || typeof scope !== "object"
    || !isNonZeroId(scope.installation)
    || !isValidChannel(scope.channel)
    || !isNonZeroId(scope.subject)
    || Object.keys(scope).sort().join(",") !== "channel,installation,subject"
  ) {
    throw new Error("invalid_scope");
  }
  return {
    installation: scope.installation,
    channel: scope.channel,
    subject: scope.subject,
  };
}

function validateSource(source: HandoffSource): HandoffSource {
  if (
    !source
    || typeof source !== "object"
    || !isValidSourceKind(source.kind)
    || (source.origin !== null && typeof source.origin !== "string")
    || (source.cleanup_epoch !== null && !isValidEpoch(source.cleanup_epoch))
    || Object.keys(source).sort().join(",") !== "cleanup_epoch,kind,origin"
  ) {
    throw new Error("corrupt_data");
  }
  return {
    kind: source.kind,
    origin: source.origin,
    cleanup_epoch: source.cleanup_epoch,
  };
}

function parseDraftRecord(expectedId: string, raw: unknown, scope: ClientScope): EditorDraft {
  if (!isNonZeroId(expectedId) || !raw || typeof raw !== "object") {
    throw new Error("invalid_draft");
  }
  const value = raw as Record<string, unknown>;
  if (
    Object.keys(value).sort().join(",")
      !== "card,description,id,savedDescription,savedTitle,space,subject,title,version"
    || value.id !== expectedId
    || !isNonZeroId(value.id)
    || !isNonZeroId(value.subject)
    || !isNonZeroId(value.space)
    || !isNonZeroId(value.card)
    || typeof value.title !== "string"
    || typeof value.description !== "string"
    || typeof value.savedTitle !== "string"
    || typeof value.savedDescription !== "string"
    || !Array.isArray(value.version)
    || value.version.length !== 32
    || !value.version.every((byte: unknown) => typeof byte === "number" && Number.isInteger(byte) && byte >= 0 && byte <= 255)
  ) {
    throw new Error("invalid_draft");
  }
  if (value.subject !== scope.subject) {
    throw new Error("identity_changed");
  }
  return {
    id: value.id,
    subject: value.subject,
    space: value.space,
    card: value.card,
    version: [...value.version],
    title: value.title,
    description: value.description,
    savedTitle: value.savedTitle,
    savedDescription: value.savedDescription,
  };
}

function validateIntentionRecord(
  namespace: string,
  id: string,
  value: unknown,
  scope: ClientScope,
): PendingIntention {
  if (!isValidNamespace(namespace) || !isNonZeroId(id)) {
    throw new Error("invalid_intention");
  }
  const parsed = parseIntention(id, value);
  if (parsed.subject !== scope.subject) {
    throw new Error("identity_changed");
  }
  if (!operations.includes(parsed.operation)) {
    throw new Error("invalid_intention");
  }
  const bodyBytes = new TextEncoder().encode(parsed.body).byteLength;
  if (bodyBytes > requestByteLimit(parsed.operation)) {
    throw new Error("invalid_intention");
  }
  const envelope = JSON.parse(parsed.body) as Record<string, unknown>;
  if (
    !envelope
    || typeof envelope !== "object"
    || Object.keys(envelope).sort().join(",") !== "id,operation,parameters"
  ) {
    throw new Error("invalid_intention");
  }
  return {
    namespace,
    id,
    subject: parsed.subject,
    operation: parsed.operation,
    body: parsed.body,
  };
}

function sameDraft(left: EditorDraft, right: EditorDraft): boolean {
  return (
    left.id === right.id
    && left.subject === right.subject
    && left.space === right.space
    && left.card === right.card
    && left.title === right.title
    && left.description === right.description
    && left.savedTitle === right.savedTitle
    && left.savedDescription === right.savedDescription
    && left.version.length === right.version.length
    && left.version.every((byte, index) => byte === right.version[index])
  );
}

function sameIntention(left: PendingIntention, right: PendingIntention): boolean {
  return (
    left.namespace === right.namespace
    && left.id === right.id
    && left.subject === right.subject
    && left.operation === right.operation
    && left.body === right.body
  );
}

function canonicalPayloadJson(
  scope: ClientScope,
  source: HandoffSource,
  drafts: readonly EditorDraft[],
  intentions: readonly PendingIntention[],
): string {
  return JSON.stringify({
    format: BUNDLE_FORMAT,
    scope: {
      installation: scope.installation,
      channel: scope.channel,
      subject: scope.subject,
    },
    source: {
      kind: source.kind,
      origin: source.origin,
      cleanup_epoch: source.cleanup_epoch,
    },
    drafts: drafts.map(draft => ({
      id: draft.id,
      subject: draft.subject,
      space: draft.space,
      card: draft.card,
      version: [...draft.version],
      title: draft.title,
      description: draft.description,
      savedTitle: draft.savedTitle,
      savedDescription: draft.savedDescription,
    })),
    intentions: intentions.map(intention => ({
      namespace: intention.namespace,
      id: intention.id,
      subject: intention.subject,
      operation: intention.operation,
      body: intention.body,
    })),
  });
}

export async function computeBundleSha256(
  scope: ClientScope,
  source: HandoffSource,
  drafts: readonly EditorDraft[],
  intentions: readonly PendingIntention[],
): Promise<string> {
  const bytes = new TextEncoder().encode(canonicalPayloadJson(scope, source, drafts, intentions));
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, "0")).join("");
}

export async function buildClientStateBundle(
  scopeInput: ClientScope,
  sourceInput: HandoffSource,
  draftsInput: readonly EditorDraft[],
  intentionsInput: readonly PendingIntention[],
): Promise<ClientStateBundle> {
  const scope = validateScope(scopeInput);
  const source = validateSource(sourceInput);
  const drafts = draftsInput
    .map(draft => parseDraftRecord(draft.id, draft, scope))
    .sort((left, right) => asciiCompare(left.id, right.id));
  const seenDrafts = new Set<string>();
  for (const draft of drafts) {
    if (seenDrafts.has(draft.id)) {
      throw new Error("draft_conflict");
    }
    seenDrafts.add(draft.id);
  }
  const intentions = intentionsInput
    .map(item =>
      validateIntentionRecord(
        item.namespace,
        item.id,
        { subject: item.subject, operation: item.operation, body: item.body },
        scope,
      ),
    )
    .sort((left, right) => asciiCompare(left.namespace, right.namespace) || asciiCompare(left.id, right.id));
  const seenIntentions = new Set<string>();
  for (const item of intentions) {
    const key = `${item.namespace}.${item.id}`;
    if (seenIntentions.has(key)) {
      throw new Error("intention_mismatch");
    }
    seenIntentions.add(key);
  }
  const sha256 = await computeBundleSha256(scope, source, drafts, intentions);
  return {
    format: BUNDLE_FORMAT,
    scope,
    source,
    drafts,
    intentions,
    sha256,
  };
}

export async function verifyClientStateBundle(bundle: ClientStateBundle): Promise<void> {
  if (
    !bundle
    || typeof bundle !== "object"
    || bundle.format !== BUNDLE_FORMAT
    || !isLowerHex(bundle.sha256, 64)
    || !Array.isArray(bundle.drafts)
    || !Array.isArray(bundle.intentions)
    || Object.keys(bundle).sort().join(",") !== "drafts,format,intentions,scope,sha256,source"
  ) {
    throw new Error("corrupt_data");
  }
  const scope = validateScope(bundle.scope);
  const source = validateSource(bundle.source);
  for (let index = 1; index < bundle.drafts.length; index++) {
    const prev = bundle.drafts[index - 1]!;
    const curr = bundle.drafts[index]!;
    if (asciiCompare(prev.id, curr.id) >= 0) {
      throw new Error("corrupt_data");
    }
  }
  const drafts = bundle.drafts.map(draft => parseDraftRecord(draft.id, draft, scope));
  for (let index = 1; index < bundle.intentions.length; index++) {
    const prev = bundle.intentions[index - 1]!;
    const curr = bundle.intentions[index]!;
    if ((asciiCompare(prev.namespace, curr.namespace) || asciiCompare(prev.id, curr.id)) >= 0) {
      throw new Error("corrupt_data");
    }
  }
  const intentions = bundle.intentions.map(item =>
    validateIntentionRecord(
      item.namespace,
      item.id,
      { subject: item.subject, operation: item.operation, body: item.body },
      scope,
    ),
  );
  const expectedSha = await computeBundleSha256(scope, source, drafts, intentions);
  if (expectedSha !== bundle.sha256) {
    throw new Error("corrupt_data");
  }
}

function openExistingDatabase(factory: IDBFactory): Promise<IDBDatabase | null> {
  return new Promise((resolve, reject) => {
    let upgraded = false;
    let finished = false;
    const fail = (cause?: unknown) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      reject(new Error("source_unavailable", { cause }));
    };
    const timer = setTimeout(() => fail(), 10_000);
    let request: IDBOpenDBRequest;
    try {
      request = factory.open(databaseName, 1);
    } catch (cause) {
      fail(cause);
      return;
    }
    request.onupgradeneeded = () => {
      upgraded = true;
      request.transaction?.abort();
    };
    request.onblocked = () => fail();
    request.onerror = () => {
      if (finished) return;
      clearTimeout(timer);
      if (upgraded && request.error?.name === "AbortError") {
        finished = true;
        resolve(null);
        return;
      }
      fail(request.error);
    };
    request.onsuccess = () => {
      clearTimeout(timer);
      const database = request.result;
      database.onversionchange = () => database.close();
      if (finished) {
        database.close();
      } else {
        finished = true;
        resolve(database);
      }
    };
  });
}

function openOrCreateDatabase(factory: IDBFactory): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    let finished = false;
    const fail = (cause?: unknown) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      reject(new Error("source_unavailable", { cause }));
    };
    const timer = setTimeout(() => fail(), 10_000);
    let request: IDBOpenDBRequest;
    try {
      request = factory.open(databaseName, 1);
    } catch (cause) {
      fail(cause);
      return;
    }
    request.onupgradeneeded = () => {
      if (finished) {
        request.transaction?.abort();
      } else if (!request.result.objectStoreNames.contains(objectStore)) {
        request.result.createObjectStore(objectStore);
      }
    };
    request.onblocked = () => fail();
    request.onerror = () => fail(request.error);
    request.onsuccess = () => {
      clearTimeout(timer);
      const database = request.result;
      database.onversionchange = () => database.close();
      if (finished) {
        database.close();
      } else {
        finished = true;
        resolve(database);
      }
    };
  });
}

function readAllIndexedDbEntries(database: IDBDatabase): Promise<Map<string, unknown>> {
  return new Promise((resolve, reject) => {
    if (!database.objectStoreNames.contains(objectStore)) {
      resolve(new Map());
      return;
    }
    const transaction = database.transaction(objectStore, "readonly");
    const store = transaction.objectStore(objectStore);
    const entries = new Map<string, unknown>();
    const cursorRequest = store.openCursor();
    cursorRequest.onerror = () => reject(new Error("source_unavailable", { cause: cursorRequest.error }));
    cursorRequest.onsuccess = () => {
      const cursor = cursorRequest.result;
      if (!cursor) return;
      entries.set(String(cursor.key), cursor.value);
      cursor.continue();
    };
    transaction.oncomplete = () => resolve(entries);
    transaction.onabort = () => reject(new Error("source_unavailable", { cause: transaction.error }));
  });
}

function readLocalStorageRecords(
  storage: KeyValueStorage,
  scope: ClientScope,
): {
  drafts: EditorDraft[];
  intentions: Map<string, PendingIntention>;
  cleanupEpoch: string | null;
} {
  let length: number;
  try {
    length = storage.length;
  } catch (cause) {
    throw new Error("source_unavailable", { cause });
  }
  const keys: string[] = [];
  for (let index = 0; index < length; index++) {
    let key: string | null;
    try {
      key = storage.key(index);
    } catch (cause) {
      throw new Error("source_unavailable", { cause });
    }
    if (key !== null) keys.push(key);
  }
  keys.sort(asciiCompare);

  const drafts: EditorDraft[] = [];
  const intentions = new Map<string, PendingIntention>();
  let cleanupEpoch: string | null = null;

  for (const key of keys) {
    let raw: string | null;
    try {
      raw = storage.getItem(key);
    } catch (cause) {
      throw new Error("source_unavailable", { cause });
    }
    if (raw === null) continue;
    if (key === CLEANUP_EPOCH_KEY) {
      if (!isValidEpoch(raw)) {
        throw new Error("corrupt_data");
      }
      cleanupEpoch = raw;
    } else if (key.startsWith(DRAFT_KEY_PREFIX)) {
      const draftId = key.slice(DRAFT_KEY_PREFIX.length);
      let parsed: unknown;
      try {
        parsed = JSON.parse(raw);
      } catch {
        throw new Error("corrupt_data");
      }
      drafts.push(parseDraftRecord(draftId, parsed, scope));
    } else if (key.startsWith(LEGACY_PENDING_KEY_PREFIX)) {
      const rest = key.slice(LEGACY_PENDING_KEY_PREFIX.length);
      const dot = rest.indexOf(".");
      if (dot <= 0 || dot === rest.length - 1 || rest.indexOf(".", dot + 1) !== -1) {
        throw new Error("corrupt_data");
      }
      const namespace = rest.slice(0, dot);
      const id = rest.slice(dot + 1);
      let parsed: unknown;
      try {
        parsed = JSON.parse(raw);
      } catch {
        throw new Error("corrupt_data");
      }
      const intention = validateIntentionRecord(namespace, id, parsed, scope);
      const mapKey = `${namespace}.${id}`;
      const existing = intentions.get(mapKey);
      if (existing && !sameIntention(existing, intention)) {
        throw new Error("intention_mismatch");
      }
      intentions.set(mapKey, intention);
    }
  }
  return { drafts, intentions, cleanupEpoch };
}

export async function exportClientStateBundle(
  scopeInput: ClientScope,
  sourceKind: HandoffSourceKind,
  origin: string | null,
  factory: IDBFactory | null | undefined,
  storage: KeyValueStorage | null | undefined,
  locks: LockManager | null | undefined,
): Promise<ClientStateBundle> {
  const scope = validateScope(scopeInput);
  if (!factory || !storage || !locks) {
    throw new Error("source_unavailable");
  }
  return locks.request(lockName, async () => {
    const database = await openExistingDatabase(factory);
    let indexedEntries = new Map<string, unknown>();
    if (database) {
      try {
        indexedEntries = await readAllIndexedDbEntries(database);
      } finally {
        database.close();
      }
    }
    const { drafts, intentions, cleanupEpoch } = readLocalStorageRecords(storage, scope);
    for (const [key, value] of indexedEntries.entries()) {
      const dot = key.indexOf(".");
      if (dot <= 0 || dot === key.length - 1 || key.indexOf(".", dot + 1) !== -1) {
        throw new Error("corrupt_data");
      }
      const namespace = key.slice(0, dot);
      const id = key.slice(dot + 1);
      const intention = validateIntentionRecord(namespace, id, value, scope);
      const existing = intentions.get(key);
      if (existing && !sameIntention(existing, intention)) {
        throw new Error("intention_mismatch");
      }
      intentions.set(key, intention);
    }
    return buildClientStateBundle(
      scope,
      { kind: sourceKind, origin, cleanup_epoch: cleanupEpoch },
      drafts,
      [...intentions.values()],
    );
  });
}

export async function exportLegacyLocalStorageBundle(
  scopeInput: ClientScope,
  origin: string | null,
  storage: KeyValueStorage | null | undefined,
): Promise<ClientStateBundle> {
  const scope = validateScope(scopeInput);
  if (!storage) {
    throw new Error("source_unavailable");
  }
  const { drafts, intentions, cleanupEpoch } = readLocalStorageRecords(storage, scope);
  return buildClientStateBundle(
    scope,
    { kind: "legacy_local_storage", origin, cleanup_epoch: cleanupEpoch },
    drafts,
    [...intentions.values()],
  );
}

export async function verifyAndCleanLegacySource(
  bundle: ClientStateBundle,
  verification: ImportVerification,
  factory: IDBFactory | null | undefined,
  storage: KeyValueStorage | null | undefined,
  locks: LockManager | null | undefined,
): Promise<CleanupReport> {
  if (!verification.verified || verification.bundle_sha256 !== bundle.sha256) {
    throw new Error("import_not_verified");
  }
  await verifyClientStateBundle(bundle);
  if (!storage || !locks) {
    throw new Error("source_unavailable");
  }
  return locks.request(lockName, async () => {
    const removedDrafts: string[] = [];
    const skippedModifiedDrafts: string[] = [];
    const removedIntentions: string[] = [];
    const removedLegacyIntentions: string[] = [];

    for (const draft of bundle.drafts) {
      await locks.request(`zedone.draft.${draft.id}`, { ifAvailable: true }, async lock => {
        if (!lock) {
          skippedModifiedDrafts.push(draft.id);
          return;
        }
        const key = DRAFT_KEY_PREFIX + draft.id;
        const liveRaw = storage.getItem(key);
        if (liveRaw === null) return;
        try {
          const live = parseDraftRecord(draft.id, JSON.parse(liveRaw), bundle.scope);
          if (sameDraft(live, draft)) {
            storage.removeItem(key);
            removedDrafts.push(draft.id);
          } else {
            skippedModifiedDrafts.push(draft.id);
          }
        } catch {
          skippedModifiedDrafts.push(draft.id);
        }
      });
    }

    if (factory && bundle.intentions.length > 0) {
      const database = await openExistingDatabase(factory);
      if (database) {
        try {
          if (database.objectStoreNames.contains(objectStore)) {
            await new Promise<void>((resolve, reject) => {
              const transaction = database.transaction(objectStore, "readwrite", { durability: "strict" });
              const store = transaction.objectStore(objectStore);
              for (const item of bundle.intentions) {
                const mapKey = `${item.namespace}.${item.id}`;
                const getRequest = store.get(mapKey);
                getRequest.onsuccess = () => {
                  if (getRequest.result === undefined) return;
                  try {
                    const live = validateIntentionRecord(item.namespace, item.id, getRequest.result, bundle.scope);
                    if (sameIntention(live, item)) {
                      store.delete(mapKey);
                      removedIntentions.push(mapKey);
                    }
                  } catch {
                    return;
                  }
                };
              }
              transaction.oncomplete = () => resolve();
              transaction.onabort = () => reject(new Error("source_unavailable", { cause: transaction.error }));
            });
          }
        } finally {
          database.close();
        }
      }
    }

    for (const item of bundle.intentions) {
      const legacyKey = `${LEGACY_PENDING_KEY_PREFIX}${item.namespace}.${item.id}`;
      const liveRaw = storage.getItem(legacyKey);
      if (liveRaw === null) continue;
      try {
        const live = validateIntentionRecord(item.namespace, item.id, JSON.parse(liveRaw), bundle.scope);
        if (sameIntention(live, item)) {
          storage.removeItem(legacyKey);
          removedLegacyIntentions.push(`${item.namespace}.${item.id}`);
        }
      } catch {
        continue;
      }
    }

    return {
      removedDrafts,
      skippedModifiedDrafts,
      removedIntentions,
      removedLegacyIntentions,
    };
  });
}

export async function restoreLegacyWebStoreFromBundle(
  bundle: ClientStateBundle,
  factory: IDBFactory | null | undefined,
  storage: KeyValueStorage | null | undefined,
  locks: LockManager | null | undefined,
  options: { overwrite?: boolean } = {},
): Promise<void> {
  await verifyClientStateBundle(bundle);
  if (!factory || !storage || !locks) {
    throw new Error("source_unavailable");
  }
  const overwrite = options.overwrite === true;
  await locks.request(lockName, async () => {
    for (const draft of bundle.drafts) {
      const key = DRAFT_KEY_PREFIX + draft.id;
      const existingRaw = storage.getItem(key);
      if (existingRaw !== null && !overwrite) {
        const existing = parseDraftRecord(draft.id, JSON.parse(existingRaw), bundle.scope);
        if (!sameDraft(existing, draft)) {
          throw new Error("draft_conflict");
        }
      }
    }

    const database = await openOrCreateDatabase(factory);
    try {
      await new Promise<void>((resolve, reject) => {
        const transaction = database.transaction(objectStore, "readwrite", { durability: "strict" });
        const store = transaction.objectStore(objectStore);
        let failure: unknown;
        const fail = (cause: unknown) => {
          failure = cause;
          transaction.abort();
        };
        for (const item of bundle.intentions) {
          const mapKey = `${item.namespace}.${item.id}`;
          const record: Intention = {
            subject: item.subject,
            operation: item.operation,
            body: item.body,
          };
          const getRequest = store.get(mapKey);
          getRequest.onsuccess = () => {
            try {
              if (getRequest.result === undefined) {
                store.add(record, mapKey);
              } else if (overwrite) {
                store.put(record, mapKey);
              } else {
                const live = validateIntentionRecord(item.namespace, item.id, getRequest.result, bundle.scope);
                if (!sameIntention(live, item)) {
                  throw new Error("intention_mismatch");
                }
              }
            } catch (cause) {
              fail(cause);
            }
          };
        }
        transaction.oncomplete = () => resolve();
        transaction.onabort = () => reject(failure ?? transaction.error ?? new Error("source_unavailable"));
      });
    } finally {
      database.close();
    }

    for (const draft of bundle.drafts) {
      storage.setItem(DRAFT_KEY_PREFIX + draft.id, JSON.stringify(draft));
    }
    if (bundle.source.cleanup_epoch !== null) {
      storage.setItem(CLEANUP_EPOCH_KEY, bundle.source.cleanup_epoch);
    }
  });
}

function unwrapBridgeReply<T>(reply: unknown): T {
  if (!reply || typeof reply !== "object" || !("status" in reply)) {
    throw new Error("unavailable");
  }
  const typed = reply as BridgeReply<T>;
  if (typed.status === "ok") {
    return typed.result;
  }
  throw new Error(typeof typed.code === "string" ? typed.code : "unavailable");
}

export function httpClientStateBridge(
  baseUrl: string,
  credential: () => Promise<CredentialMaterial>,
  fetcher: typeof fetch = fetch,
): ClientStateBridge {
  const url = new URL(baseUrl);
  if (url.username || url.password || url.search || url.hash || url.pathname !== "/") {
    throw new Error("invalid_endpoint");
  }
  if (url.protocol !== "https:" && !(url.protocol === "http:" && ["127.0.0.1", "[::1]"].includes(url.hostname))) {
    throw new Error("untrusted_endpoint");
  }
  async function call<T>(path: string, method: "GET" | "POST", body?: string): Promise<T> {
    const { key } = await credential();
    const headers: Record<string, string> = { Authorization: `Bearer ${key}` };
    if (method === "POST") {
      headers["Content-Type"] = "application/json";
    }
    const response = await fetcher(`${url.origin}${path}`, {
      method,
      headers,
      body,
      redirect: "error",
      credentials: "omit",
      cache: "no-store",
    });
    const parsed = await response.json();
    return unwrapBridgeReply<T>(parsed);
  }
  return {
    status: () => call<StatusReply>("/host/client-state/status", "GET"),
    importBundle: bundle => call<ImportReceipt>("/host/client-state/import", "POST", JSON.stringify(bundle)),
    verify: bundleSha256 => call<ImportVerification>("/host/client-state/verify", "POST", JSON.stringify({ bundle_sha256: bundleSha256 })),
    markCleaned: bundleSha256 => call<ImportVerification>("/host/client-state/cleaned", "POST", JSON.stringify({ bundle_sha256: bundleSha256 })),
    recordUnavailable: (sourceKind, reason) =>
      call<HandoffStatus>("/host/client-state/unavailable", "POST", JSON.stringify({ source_kind: sourceKind, reason })),
    recordSkip: reason =>
      call<HandoffStatus>("/host/client-state/skip", "POST", JSON.stringify({ reason })),
    exportBundle: (sourceKind, origin) =>
      call<ClientStateBundle>("/host/client-state/export", "POST", JSON.stringify({ source_kind: sourceKind, origin })),
  };
}

export function ipcClientStateBridge(
  invoke: Invoke,
  credential: () => Promise<CredentialMaterial>,
): ClientStateBridge {
  async function call<T>(command: string, args: Record<string, unknown>): Promise<T> {
    const { key } = await credential();
    const reply = await invoke(command, { ...args, credential: key });
    return unwrapBridgeReply<T>(reply);
  }
  return {
    status: () => call<StatusReply>("client_state_status", {}),
    importBundle: bundle => call<ImportReceipt>("client_state_import", { bundleJson: JSON.stringify(bundle) }),
    verify: bundleSha256 => call<ImportVerification>("client_state_verify", { request: { bundle_sha256: bundleSha256 } }),
    markCleaned: bundleSha256 => call<ImportVerification>("client_state_mark_cleaned", { request: { bundle_sha256: bundleSha256 } }),
    recordUnavailable: (sourceKind, reason) =>
      call<HandoffStatus>("client_state_record_unavailable", { request: { source_kind: sourceKind, reason } }),
    recordSkip: reason => call<HandoffStatus>("client_state_record_skip", { request: { reason } }),
    exportBundle: (sourceKind, origin) =>
      call<ClientStateBundle>("client_state_export", { request: { source_kind: sourceKind, origin } }),
  };
}

export async function performHandoff(
  bridge: ClientStateBridge,
  sourceKind: HandoffSourceKind,
  origin: string | null,
  factory: IDBFactory | null | undefined,
  storage: KeyValueStorage | null | undefined,
  locks: LockManager | null | undefined,
): Promise<HandoffOutcome> {
  const status = await bridge.status();
  let bundle: ClientStateBundle;
  try {
    bundle = await exportClientStateBundle(status.scope, sourceKind, origin, factory, storage, locks);
  } catch (error) {
    if (error instanceof Error && error.message === "source_unavailable") {
      const handoff = await bridge.recordUnavailable(sourceKind, "source_unavailable");
      return { status: "source_unavailable", handoff };
    }
    throw error;
  }
  const receipt = await bridge.importBundle(bundle);
  let verification = await bridge.verify(bundle.sha256);
  const cleanup = await verifyAndCleanLegacySource(bundle, verification, factory, storage, locks);
  if (cleanup.skippedModifiedDrafts.length === 0) {
    verification = await bridge.markCleaned(bundle.sha256);
  }
  return {
    status: "imported",
    bundle,
    receipt,
    verification,
    cleanup,
  };
}
