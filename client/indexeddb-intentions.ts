import { parseIntention, type Intention, type IntentionStore } from "./commands";

type LegacyStorage = Pick<Storage, "getItem" | "setItem" | "removeItem" | "key" | "length" | "clear">;
const databaseName = "zedone.pending.v2";
const objectStore = "intentions";
const lockName = "zedone.pending.v2";

function openDatabase(factory: IDBFactory): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = factory.open(databaseName, 1);
    let finished = false;
    const fail = (cause?: unknown) => {
      finished = true;
      clearTimeout(timer);
      reject(new Error("intention_store_unavailable", { cause }));
    };
    const timer = setTimeout(() => fail(), 10_000);
    request.onupgradeneeded = () => {
      if (finished) request.transaction?.abort();
      else request.result.createObjectStore(objectStore);
    };
    request.onblocked = () => fail();
    request.onerror = () => fail(request.error);
    request.onsuccess = () => {
      clearTimeout(timer);
      const database = request.result;
      database.onversionchange = () => database.close();
      if (finished) database.close();
      else { finished = true; resolve(database); }
    };
  });
}

function transact<T>(database: IDBDatabase, mode: IDBTransactionMode, action: (store: IDBObjectStore, result: (value: T) => void, fail: (cause: unknown) => void) => void): Promise<T> {
  return new Promise((resolve, reject) => {
    const transaction = database.transaction(objectStore, mode, { durability: "strict" });
    let result: T;
    let failure: unknown;
    const fail = (cause: unknown) => { failure = cause; transaction.abort(); };
    transaction.oncomplete = () => resolve(result);
    transaction.onabort = () => reject(failure ?? transaction.error ?? new Error("intention_store_unavailable"));
    try { action(transaction.objectStore(objectStore), value => { result = value; }, fail); }
    catch (cause) { fail(cause); }
  });
}

async function locked<T>(factory: IDBFactory, locks: LockManager, action: (database: IDBDatabase) => Promise<T>): Promise<T> {
  try {
    if (!locks) throw new Error("intention_store_unavailable");
    return await locks.request(lockName, async () => {
      const database = await openDatabase(factory);
      try { return await action(database); }
      finally { database.close(); }
    });
  } catch (cause) {
    if (cause instanceof DOMException) throw cause;
    if (cause instanceof Error && ["invalid_intention", "intention_mismatch", "intention_store_unavailable"].includes(cause.message)) throw cause;
    throw new Error("intention_store_unavailable", { cause });
  }
}

const same = (left: Intention, right: Intention) => left.subject === right.subject && left.operation === right.operation && left.body === right.body;

export function indexedDbIntentionStore(factory: IDBFactory, storage: LegacyStorage, locks: LockManager, namespace: string): IntentionStore {
  if (!/^[a-z][a-z0-9-]*$/.test(namespace)) throw new Error("invalid_namespace");
  const prefix = `${namespace}.`;
  const legacyPrefix = `zedone.pending.v1.${namespace}.`;
  async function migrate(database: IDBDatabase) {
    const entries: { key: string; text: string; id: string; intention: Intention }[] = [];
    for (let index = 0; index < storage.length; index++) {
      const key = storage.key(index);
      if (!key?.startsWith(legacyPrefix)) continue;
      const text = storage.getItem(key);
      if (text === null) throw new Error("intention_store_unavailable");
      const id = key.slice(legacyPrefix.length);
      entries.push({ key, text, id, intention: parseIntention(id, JSON.parse(text)) });
    }
    if (!entries.length) return;
    await transact<void>(database, "readwrite", (saved, _result, fail) => {
      for (const entry of entries) {
        const request = saved.get(prefix + entry.id);
        request.onsuccess = () => {
          try {
            if (request.result === undefined) saved.add(entry.intention, prefix + entry.id);
            else if (!same(parseIntention(entry.id, request.result), entry.intention)) throw new Error("intention_mismatch");
          } catch (cause) { fail(cause); }
        };
      }
    });
    for (const entry of entries) {
      if (storage.getItem(entry.key) !== entry.text) throw new Error("intention_mismatch");
      storage.removeItem(entry.key);
    }
  }
  const use = <T>(action: (database: IDBDatabase) => Promise<T>) => locked(factory, locks, async database => {
    await migrate(database);
    return action(database);
  });
  return {
    save: (id, intention) => use(database => transact<void>(database, "readwrite", (saved, _result, fail) => {
      const request = saved.get(prefix + id);
      request.onsuccess = () => {
        try {
          if (request.result === undefined) saved.add(intention, prefix + id);
          else if (!same(parseIntention(id, request.result), intention)) throw new Error("intention_mismatch");
        } catch (cause) { fail(cause); }
      };
    })),
    load: id => use(async database => {
      const value = await transact<unknown>(database, "readonly", (saved, result) => {
        const request = saved.get(prefix + id);
        request.onsuccess = () => result(request.result);
      });
      return value === undefined ? undefined : parseIntention(id, value);
    }),
    remove: id => use(database => transact<void>(database, "readwrite", saved => { saved.delete(prefix + id); })),
    list: () => use(database => transact<string[]>(database, "readonly", (saved, result) => {
      const request = saved.getAllKeys(IDBKeyRange.bound(prefix, prefix + "\uffff"));
      request.onsuccess = () => result(request.result.map(key => String(key).slice(prefix.length)).sort());
    })),
  };
}

export function resetIndexedDbIntentions(factory: IDBFactory, storage: LegacyStorage, locks: LockManager, epoch: string): Promise<boolean> {
  return locked(factory, locks, async database => {
    if (storage.getItem("zedone-cleanup-epoch") === epoch) return false;
    storage.clear();
    await transact<void>(database, "readwrite", saved => { saved.clear(); });
    storage.setItem("zedone-cleanup-epoch", epoch);
    return true;
  });
}
