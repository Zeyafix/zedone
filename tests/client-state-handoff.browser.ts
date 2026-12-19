import { prepare, webIntentionStore } from "../client/commands";
import { indexedDbIntentionStore } from "../client/indexeddb-intentions";
import {
  CLEANUP_EPOCH_KEY,
  DRAFT_KEY_PREFIX,
  LEGACY_PENDING_KEY_PREFIX,
  exportClientStateBundle,
  performHandoff,
  restoreLegacyWebStoreFromBundle,
  verifyAndCleanLegacySource,
  type ClientScope,
  type ClientStateBridge,
  type ClientStateBundle,
  type EditorDraft,
  type HandoffStatus,
  type ImportReceipt,
  type ImportVerification,
} from "../client/client-state-handoff";

const check = (condition: unknown, message: string): void => {
  if (!condition) throw new Error(message);
};

function readRawIdbKey(mapKey: string): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open("zedone.pending.v2", 1);
    req.onerror = () => reject(req.error);
    req.onsuccess = () => {
      const db = req.result;
      const tx = db.transaction("intentions", "readonly");
      const get = tx.objectStore("intentions").get(mapKey);
      let value: unknown;
      get.onsuccess = () => { value = get.result; };
      tx.oncomplete = () => { db.close(); resolve(value); };
      tx.onabort = () => { db.close(); reject(tx.error); };
    };
  });
}

async function expectReject(action: () => Promise<unknown>, expectedMessage: string) {
  try {
    await action();
  } catch (error) {
    check(error instanceof Error && error.message === expectedMessage, `expected ${expectedMessage}, got ${String(error)}`);
    return;
  }
  throw new Error(`expected rejection ${expectedMessage}`);
}

export async function runSkippedReleaseBrowserCheck(scope: ClientScope): Promise<ClientStateBundle> {
  localStorage.clear();
  localStorage.setItem("unrelated-setting", "keep-me");
  const draft: EditorDraft = {
    id: "11".repeat(16),
    subject: scope.subject,
    space: "22".repeat(16),
    card: "33".repeat(16),
    version: Array.from({ length: 32 }, (_, i) => i),
    title: "Skipped release draft 🚀",
    description: "From v1 localStorage only",
    savedTitle: "Base",
    savedDescription: "Base desc",
  };
  localStorage.setItem(DRAFT_KEY_PREFIX + draft.id, JSON.stringify(draft));
  const legacyStore = webIntentionStore(localStorage, "shell");
  const cmdId = await prepare(scope.subject, "space.create", { space: "44".repeat(16), name: "Legacy v1" }, legacyStore);

  const beforeLocal = Object.fromEntries(Object.entries(localStorage).sort());
  const bundle = await exportClientStateBundle(
    scope,
    "windows_browser",
    location.origin,
    indexedDB,
    localStorage,
    navigator.locks,
  );
  const afterLocal = Object.fromEntries(Object.entries(localStorage).sort());
  check(JSON.stringify(beforeLocal) === JSON.stringify(afterLocal), "export must preserve localStorage untouched");
  check(bundle.drafts.length === 1 && bundle.drafts[0]?.id === draft.id, "expected 1 draft");
  check(bundle.intentions.length === 1 && bundle.intentions[0]?.id === cmdId, "expected 1 legacy intention");

  if (typeof indexedDB.databases === "function") {
    const dbs = await indexedDB.databases();
    check(!dbs.some(db => db.name === "zedone.pending.v2"), "export must not create v2 IndexedDB on skipped release");
  }
  return bundle;
}

export async function runFullBrowserHandoffAndRollbackCheck(scope: ClientScope) {
  localStorage.clear();
  localStorage.setItem("unrelated-setting", "keep-me");
  localStorage.setItem(CLEANUP_EPOCH_KEY, "epoch-browser-1");

  const draftKeep: EditorDraft = {
    id: "aa".repeat(16),
    subject: scope.subject,
    space: "22".repeat(16),
    card: "33".repeat(16),
    version: Array.from({ length: 32 }, () => 5),
    title: "Draft modified during handoff",
    description: "Initial",
    savedTitle: "Base",
    savedDescription: "Base",
  };
  const draftClean: EditorDraft = {
    id: "bb".repeat(16),
    subject: scope.subject,
    space: "22".repeat(16),
    card: "34".repeat(16),
    version: Array.from({ length: 32 }, () => 6),
    title: "Draft cleaned after verify",
    description: "Unmodified",
    savedTitle: "Base 2",
    savedDescription: "Base 2",
  };
  localStorage.setItem(DRAFT_KEY_PREFIX + draftKeep.id, JSON.stringify(draftKeep));
  localStorage.setItem(DRAFT_KEY_PREFIX + draftClean.id, JSON.stringify(draftClean));

  const idbStore = indexedDbIntentionStore(indexedDB, localStorage, navigator.locks, "shell");
  const idbCmdId = await prepare(scope.subject, "space.create", { space: "55".repeat(16), name: "IDB Space" }, idbStore);
  const idbRecord = (await idbStore.load(idbCmdId))!;
  localStorage.setItem(`${LEGACY_PENDING_KEY_PREFIX}shell.${idbCmdId}`, JSON.stringify(idbRecord));

  const bundle = await exportClientStateBundle(
    scope,
    "windows_browser",
    location.origin,
    indexedDB,
    localStorage,
    navigator.locks,
  );
  check(bundle.drafts.length === 2, "expected 2 drafts");
  check(bundle.intentions.length === 1 && bundle.intentions[0]?.id === idbCmdId, "expected deduplicated v1+v2 intention");
  check(localStorage.getItem(DRAFT_KEY_PREFIX + draftClean.id) !== null, "source preserved after export");
  check(localStorage.getItem(`${LEGACY_PENDING_KEY_PREFIX}shell.${idbCmdId}`) !== null, "legacy v1 preserved after export");
  check((await readRawIdbKey(`shell.${idbCmdId}`)) !== undefined, "IndexedDB entry preserved after export");

  await expectReject(
    () =>
      verifyAndCleanLegacySource(
        bundle,
        {
          bundle_sha256: bundle.sha256,
          verified: false,
          drafts_imported: 2,
          drafts_present: 2,
          drafts_modified_after_import: 0,
          intentions_imported: 1,
          intentions_present: 1,
          source_cleaned: false,
        },
        indexedDB,
        localStorage,
        navigator.locks,
      ),
    "import_not_verified",
  );
  check(localStorage.getItem(DRAFT_KEY_PREFIX + draftClean.id) !== null, "unverified cleanup must not delete drafts");

  localStorage.setItem(
    DRAFT_KEY_PREFIX + draftKeep.id,
    JSON.stringify({ ...draftKeep, title: "Edited concurrently after export" }),
  );
  const report = await verifyAndCleanLegacySource(
    bundle,
    {
      bundle_sha256: bundle.sha256,
      verified: true,
      drafts_imported: 2,
      drafts_present: 2,
      drafts_modified_after_import: 0,
      intentions_imported: 1,
      intentions_present: 1,
      source_cleaned: false,
    },
    indexedDB,
    localStorage,
    navigator.locks,
  );
  check(report.removedDrafts.length === 1 && report.removedDrafts[0] === draftClean.id, "unmodified draft removed");
  check(
    report.skippedModifiedDrafts.length === 1 && report.skippedModifiedDrafts[0] === draftKeep.id,
    "concurrently modified draft must be skipped during cleanup",
  );
  check(report.removedIntentions.length === 1, "IndexedDB intention cleaned");
  check(report.removedLegacyIntentions.length === 1, "legacy v1 intention cleaned");
  check(localStorage.getItem(DRAFT_KEY_PREFIX + draftClean.id) === null, "cleaned draft gone");
  check(localStorage.getItem(DRAFT_KEY_PREFIX + draftKeep.id) !== null, "modified draft retained");
  check(localStorage.getItem("unrelated-setting") === "keep-me", "unrelated localStorage preserved");
  check(localStorage.getItem(CLEANUP_EPOCH_KEY) === "epoch-browser-1", "cleanup epoch preserved");
  check((await idbStore.list()).length === 0, "IndexedDB cleaned");

  await expectReject(
    () => restoreLegacyWebStoreFromBundle(bundle, indexedDB, localStorage, navigator.locks),
    "draft_conflict",
  );
  await restoreLegacyWebStoreFromBundle(bundle, indexedDB, localStorage, navigator.locks, { overwrite: true });
  check(JSON.parse(localStorage.getItem(DRAFT_KEY_PREFIX + draftClean.id)!).title === draftClean.title, "rollback restored draft");
  check((await idbStore.load(idbCmdId))?.body === idbRecord.body, "rollback restored IndexedDB intention");
  check(localStorage.getItem("unrelated-setting") === "keep-me", "rollback preserved unrelated keys");

  localStorage.setItem(
    `${LEGACY_PENDING_KEY_PREFIX}shell.${idbCmdId}`,
    JSON.stringify({ ...idbRecord, body: idbRecord.body + " " }),
  );
  await expectReject(
    () =>
      exportClientStateBundle(
        scope,
        "windows_browser",
        location.origin,
        indexedDB,
        localStorage,
        navigator.locks,
      ),
    "intention_mismatch",
  );
  localStorage.removeItem(`${LEGACY_PENDING_KEY_PREFIX}shell.${idbCmdId}`);

  const unavailableCalls: Array<{ kind: string; reason: string }> = [];
  const fakeBridge: ClientStateBridge = {
    async status() {
      return {
        scope,
        handoff: {
          phase: "not_attempted",
          source_kind: null,
          bundle_sha256: null,
          reason: null,
          drafts_imported: 0,
          intentions_imported: 0,
          source_cleaned: false,
          updated_at_unix_ms: 0,
        },
        drafts: 0,
        intentions: 0,
      };
    },
    async importBundle(): Promise<ImportReceipt> {
      throw new Error("must not import when source unavailable");
    },
    async verify(): Promise<ImportVerification> {
      throw new Error("must not verify when source unavailable");
    },
    async markCleaned(): Promise<ImportVerification> {
      throw new Error("must not mark cleaned");
    },
    async recordUnavailable(kind, reason): Promise<HandoffStatus> {
      unavailableCalls.push({ kind, reason });
      return {
        phase: "source_unavailable",
        source_kind: kind,
        bundle_sha256: null,
        reason,
        drafts_imported: 0,
        intentions_imported: 0,
        source_cleaned: false,
        updated_at_unix_ms: 1,
      };
    },
    async recordSkip(): Promise<HandoffStatus> {
      throw new Error("unused");
    },
    async exportBundle(): Promise<ClientStateBundle> {
      throw new Error("unused");
    },
  };
  const outcome = await performHandoff(fakeBridge, "android_web_view", location.origin, null, localStorage, navigator.locks);
  check(outcome.status === "source_unavailable", "unavailable source must not silently succeed");
  check(unavailableCalls.length === 1 && unavailableCalls[0]?.kind === "android_web_view", "must record unavailable status");

  const brokenFactory = {
    open() {
      throw new DOMException("profile inaccessible", "SecurityError");
    },
  } as unknown as IDBFactory;
  const brokenOutcome = await performHandoff(
    fakeBridge,
    "windows_browser",
    location.origin,
    brokenFactory,
    localStorage,
    navigator.locks,
  );
  check(brokenOutcome.status === "source_unavailable", "SecurityError from profile must not silently succeed");
  check(unavailableCalls.length === 2 && unavailableCalls[1]?.kind === "windows_browser", "must record broken profile unavailable");

  const lockDraftId = draftClean.id;
  await navigator.locks.request(`zedone.draft.${lockDraftId}`, async () => {
    const lockedReport = await verifyAndCleanLegacySource(
      bundle,
      {
        bundle_sha256: bundle.sha256,
        verified: true,
        drafts_imported: 2,
        drafts_present: 2,
        drafts_modified_after_import: 0,
        intentions_imported: 1,
        intentions_present: 1,
        source_cleaned: false,
      },
      indexedDB,
      localStorage,
      navigator.locks,
    );
    check(
      lockedReport.skippedModifiedDrafts.includes(lockDraftId),
      "actively locked draft must never be deleted during cleanup",
    );
    check(localStorage.getItem(DRAFT_KEY_PREFIX + lockDraftId) !== null, "locked draft stays in localStorage");
  });

  return {
    sha256: bundle.sha256,
    drafts: bundle.drafts.length,
    intentions: bundle.intentions.length,
  };
}
