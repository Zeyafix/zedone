import { CommandClient, httpTransport, prepare, webIntentionStore } from "../client/commands";
import { indexedDbIntentionStore, resetIndexedDbIntentions } from "../client/indexeddb-intentions";

const subject = "2".repeat(32);
const databaseName = "zedone.pending.v2.check";
const factory = { open: (_name: string, version?: number) => indexedDB.open(databaseName, version) } as IDBFactory;
const physicalPrefix = "zedone.store-checks.";
const keys = () => Object.keys(localStorage).filter(key => key.startsWith(physicalPrefix));
const storage: Storage = {
  get length() { return keys().length; },
  key: index => keys()[index]?.slice(physicalPrefix.length) ?? null,
  getItem: key => localStorage.getItem(physicalPrefix + key),
  setItem: (key, value) => localStorage.setItem(physicalPrefix + key, value),
  removeItem: key => localStorage.removeItem(physicalPrefix + key),
  clear: () => { for (const key of keys()) localStorage.removeItem(key); },
};
const store = (namespace = "shell", legacy = storage) => indexedDbIntentionStore(factory, legacy, navigator.locks, namespace);
const check = (condition: unknown, message: string): void => { if (!condition) throw new Error(message); };
const hash = async (body: string) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(body)))).join(",");
async function fails(action: () => Promise<unknown>, message: string) {
  try { await action(); } catch { return; }
  throw new Error(message);
}
async function abortAdd(action: () => Promise<unknown>, quota = false) {
  const original = IDBObjectStore.prototype.add;
  IDBObjectStore.prototype.add = function (...args) {
    if (quota) throw new DOMException("injected quota", "QuotaExceededError");
    const request = original.apply(this, args);
    request.addEventListener("success", () => this.transaction.abort());
    return request;
  };
  try { await fails(action, "A failed/aborted transaction must reject"); }
  finally { IDBObjectStore.prototype.add = original; }
}

export async function checkStore() {
  const passed: string[] = [];
  await resetIndexedDbIntentions(factory, storage, navigator.locks, crypto.randomUUID());
  for (const namespace of ["shell", "updates", "maintenance", "installation-cleanup", "installation-setup"]) {
    const legacy = webIntentionStore(storage, namespace);
    const id = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Точный текст 😀\n\"\\" }, legacy);
    const original = (await legacy.load(id))!;
    const [left, right] = await Promise.all([store(namespace).load(id), store(namespace).load(id)]);
    check(left?.body === original.body && right?.body === original.body && left?.subject === subject, "Concurrent migration must preserve exact bytes and subject");
    check((await legacy.list()).length === 0, "Legacy is removed only after commit");
    await fails(() => store(namespace).save(id, { ...original, body: original.body + " " }), "Existing bytes cannot be overwritten");
    await store(namespace).remove(id);
    check((await store(namespace).list()).length === 0, "Removed legacy cannot resurrect");
  }
  passed.push("five namespaces, concurrent migration, immutable exact bytes, remove/reopen");

  const legacy = webIntentionStore(storage, "shell");
  const id = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Interrupted migration" }, legacy);
  const original = (await legacy.load(id))!;
  await abortAdd(() => store().list());
  check((await legacy.load(id))?.body === original.body, "Aborted migration retains its only durable source");
  const blockedRemoval = { ...storage, removeItem: () => { throw new Error("injected remove failure"); } };
  await fails(() => store("shell", blockedRemoval).load(id), "Failed legacy removal stops delivery");
  check((await legacy.load(id))?.body === original.body, "Copy remains after failed cleanup");
  check((await store().load(id))?.body === original.body, "Retry after committed copy deduplicates exactly");
  await store().remove(id);
  check((await store().list()).length === 0, "Retry then remove cannot reimport an old source");
  passed.push("abort before commit and interruption after commit retain the original and retry safely");

  const conflictId = await prepare(subject, "space.create", { space: "3".repeat(32), name: "IndexedDB original" }, store());
  const conflict = (await store().load(conflictId))!;
  const altered = { ...conflict, body: conflict.body + " " };
  await legacy.save(conflictId, altered);
  await fails(() => store().load(conflictId), "Differing legacy and IndexedDB copies must block");
  check((await legacy.load(conflictId))?.body === altered.body, "Conflict retains legacy");
  await legacy.remove(conflictId);
  check((await store().load(conflictId))?.body === conflict.body, "Conflict retains IndexedDB");
  await store().remove(conflictId);
  const validId = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Valid next to damaged source" }, legacy);
  const damagedKey = "zedone.pending.v1.shell." + "f".repeat(32);
  storage.setItem(damagedKey, "{broken");
  await fails(() => store().list(), "Damaged legacy must not be discarded or partly migrated");
  check((await legacy.list()).includes(validId) && storage.getItem(damagedKey) === "{broken", "All legacy sources survive validation failure");
  storage.removeItem(damagedKey);
  await store().remove(validId);
  passed.push("conflicting and corrupt legacy fail closed and preserve both sources");

  let sent = 0;
  for (const quota of [false, true]) {
    await abortAdd(async () => {
      const next = await prepare(subject, "space.import", { archive: "00".repeat(1024) }, store());
      await new CommandClient(store(), async () => { sent++; return {}; }).deliver(next);
    }, quota);
    check((await store().list()).length === 0 && sent === 0, "Request success without transaction commit cannot authorize transport");
  }
  await fails(() => indexedDbIntentionStore({ open() { throw new DOMException("blocked", "SecurityError"); } } as unknown as IDBFactory, storage, navigator.locks, "shell").list(), "Unavailable IDB must not fall back to memory");
  const blockedFactory = { open() {
    const request = {} as IDBOpenDBRequest;
    queueMicrotask(() => request.onblocked?.call(request, new Event("blocked") as IDBVersionChangeEvent));
    return request;
  } } as unknown as IDBFactory;
  await fails(() => indexedDbIntentionStore(blockedFactory, storage, navigator.locks, "shell").list(), "Blocked schema open must reject without sending");
  await fails(() => indexedDbIntentionStore(factory, storage, undefined as unknown as LockManager, "shell").list(), "Unavailable cross-tab lock must fail closed");
  passed.push("quota, transaction abort, blocked open and missing lock prevent sending");

  const cleanupId = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Clear IndexedDB" }, store());
  const legacyId = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Clear legacy" }, legacy);
  const epoch = crypto.randomUUID();
  check(await resetIndexedDbIntentions(factory, storage, navigator.locks, epoch), "First reset clears both stores");
  check(!(await store().load(cleanupId)) && !(await legacy.load(legacyId)), "Reset cannot leave old commands");
  const afterReset = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Survives repeated epoch" }, store("updates"));
  check(!(await resetIndexedDbIntentions(factory, storage, navigator.locks, epoch)), "Same epoch does not repeat deletion");
  check(!!await store("updates").load(afterReset) && (await store().list()).length === 0, "New data survives, namespaces stay separate");
  await store("updates").remove(afterReset);
  passed.push("confirmed reset clears both stores once and preserves commands of the new installation");
  return passed;
}

export async function prepareConcurrentLegacy() {
  const id = await prepare(subject, "space.create", { space: "3".repeat(32), name: "Между вкладками 😀" }, webIntentionStore(storage, "concurrent"));
  return { id, hash: await hash((await webIntentionStore(storage, "concurrent").load(id))!.body) };
}
export async function readConcurrentLegacy(id: string) {
  return hash((await store("concurrent").load(id))!.body);
}
export const removeConcurrentLegacy = (id: string) => store("concurrent").remove(id);

export async function prepareRestart(bytes = 8 * 1024 * 1024, operation: "space.import" | "space.recovery.restore_missing" = "space.import") {
  const archive = "00".repeat(bytes);
  await fails(() => prepare(subject, "space.import", { archive }, webIntentionStore(storage, "quota")), "Large baseline must exceed real localStorage quota");
  const id = operation === "space.import"
    ? await prepare(subject, operation, { archive }, store())
    : await prepare(subject, operation, { archive, space: "3".repeat(32), expected: Array(32).fill(1) }, store());
  const intention = (await store().load(id))!;
  let sent = 0;
  const result = await new CommandClient(store(), async original => {
    check(original.body === intention.body, "Lost replies keep exact bytes");
    sent++;
    throw new Error("injected lost reply");
  }).deliver(id);
  check(result.status === "pending" && sent === 3, "Unknown outcome keeps one intention");
  return { id, hash: await hash(intention.body), bytes, operation };
}

export async function finishRestart(saved: Awaited<ReturnType<typeof prepareRestart>>) {
  const intention = (await store().load(saved.id))!;
  check(await hash(intention.body) === saved.hash, "Reopened browser must load exact original bytes");
  let sent = 0;
  const denied = await new CommandClient(store(), async () => { sent++; return { status: "error", error: { code: "access_denied" } }; }).deliver(saved.id);
  check(denied.status === "pending" && sent === 1, "Revoked access stays pending");
  const changed = httpTransport("http://127.0.0.1/", async () => ({ subject: "4".repeat(32), key: "unused" }), async () => { throw new Error("Identity change must not send"); });
  const switched = await new CommandClient(store(), changed).deliver(saved.id);
  check(switched.status === "pending" && switched.reason === "identity_changed", "Identity switch must not adopt an old intention");
  if (saved.operation === "space.import") {
    const completed = await new CommandClient(store(), async original => {
      check(await hash(original.body) === saved.hash, "Replay sends original bytes");
      return { status: "ok", replayed: true, result: { space: "3".repeat(32) } };
    }).deliver(saved.id);
    check(completed.status === "completed", "Known success removes intention");
  } else await store().remove(saved.id);
  check((await store().list()).length === 0 && storage.getItem("zedone.pending.v1.shell." + saved.id) === null, "Completion/forget removes large data");
  return "large save, three lost replies, restart, access denial, identity switch, exact replay/forget passed";
}

export async function dispose() {
  storage.clear();
  await new Promise<void>((resolve, reject) => {
    const request = indexedDB.deleteDatabase(databaseName);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error("test cleanup blocked"));
  });
  check(keys().length === 0, "Test cleanup must remove its legacy namespace");
}
