import { indexedDbIntentionStore, resetIndexedDbIntentions } from "../../client/indexeddb-intentions";

export const intentionStore = (namespace: string) => indexedDbIntentionStore(indexedDB, localStorage, navigator.locks, namespace);
export const resetIntentionStore = (epoch: string) => resetIndexedDbIntentions(indexedDB, localStorage, navigator.locks, epoch);
