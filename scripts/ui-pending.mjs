export const readPending = (page, namespace) => page.evaluate(namespace => new Promise((resolve, reject) => {
  const request = indexedDB.open("zedone.pending.v2", 1);
  request.onerror = () => reject(request.error);
  request.onsuccess = () => {
    const database = request.result;
    const transaction = database.transaction("intentions", "readonly");
    const prefix = `${namespace}.`;
    const read = transaction.objectStore("intentions").getAll(IDBKeyRange.bound(prefix, prefix + "\uffff"));
    transaction.oncomplete = () => { database.close(); resolve(read.result); };
    transaction.onabort = () => { database.close(); reject(transaction.error); };
  };
}), namespace);

export function denyPendingWrites(page, onNavigation = false) {
  const deny = () => {
    window.zedonePendingAdd = IDBObjectStore.prototype.add;
    IDBObjectStore.prototype.add = function (...args) {
      if (this.name === "intentions") throw new DOMException("injected quota", "QuotaExceededError");
      return window.zedonePendingAdd.apply(this, args);
    };
  };
  return onNavigation ? page.addInitScript(deny) : page.evaluate(deny);
}

export const allowPendingWrites = page => page.evaluate(() => {
  IDBObjectStore.prototype.add = window.zedonePendingAdd;
  delete window.zedonePendingAdd;
});
