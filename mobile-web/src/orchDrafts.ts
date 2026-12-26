import type { Instance } from "./api";

export type ReplyDraft = { text: string; generation: string; dispatchId: string; revision: string };
type Drafts = Record<string, ReplyDraft>;
const pending = new Map<string, Promise<void>>();
const volatile = new Map<string, Drafts>();
const name = (host: Instance) => JSON.stringify([host.endpoint, host.id, host.deviceId]);
const encode = (s: string) => new TextEncoder().encode(s);

// Non-exportable key stays in device-local IndexedDB. Never persist plaintext on fallback.
async function getKey(identity: string): Promise<CryptoKey> {
  const proposed = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  return new Promise((resolve, reject) => {
    const open = indexedDB.open("taomni-mobile-drafts", 1);
    open.onupgradeneeded = () => open.result.createObjectStore("keys");
    open.onerror = () => reject(open.error);
    open.onblocked = () => reject(new Error("storage blocked"));
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction("keys", "readwrite");
      const keys = tx.objectStore("keys");
      const read = keys.get(identity);
      read.onsuccess = () => { if (!read.result) keys.add(proposed, identity); };
      tx.oncomplete = () => { db.close(); resolve(read.result ?? proposed); };
      tx.onabort = () => { db.close(); reject(tx.error); };
    };
  });
}

export async function loadDrafts(host: Instance): Promise<Drafts> {
  const id = name(host);
  await pending.get(id);
  if (volatile.has(id)) return volatile.get(id)!;
  const oldKey = "taomni.mobile.orchDrafts." + host.id;
  const legacy = localStorage.getItem(oldKey);
  if (legacy) {
    // Legacy entries have no dispatch or generation. Require explicit review before reuse.
    const rows = Object.entries(JSON.parse(legacy)).filter(([, text]) => typeof text === "string");
    const drafts = Object.fromEntries(rows.map(([k, text]) => [k, {
      text: String(text), generation: "", dispatchId: "", revision: "",
    }]));
    const saved = saveDrafts(host, drafts);
    localStorage.removeItem(oldKey);
    await saved;
    return drafts;
  }
  const entry = localStorage.getItem("orch.reply.v2:" + id);
  if (!entry) return {};
  const { iv, data } = JSON.parse(entry);
  const clear = await crypto.subtle.decrypt({
    name: "AES-GCM", iv: new Uint8Array(iv), additionalData: encode(id),
  }, await getKey(id), new Uint8Array(data));
  return JSON.parse(new TextDecoder().decode(clear));
}

export function saveDrafts(host: Instance, drafts: Drafts): Promise<boolean> {
  const id = name(host);
  const key = "orch.reply.v2:" + id;
  volatile.set(id, drafts);
  const save = (pending.get(id) ?? Promise.resolve()).then(async () => {
    try {
      if (Object.keys(drafts).length === 0) {
        localStorage.removeItem(key);
      } else {
        const iv = crypto.getRandomValues(new Uint8Array(12));
        const data = await crypto.subtle.encrypt({
          name: "AES-GCM", iv, additionalData: encode(id),
        }, await getKey(id), encode(JSON.stringify(drafts)));
        localStorage.setItem(key, JSON.stringify({ iv: [...iv], data: [...new Uint8Array(data)] }));
      }
      if (volatile.get(id) === drafts) volatile.delete(id);
      return true;
    } catch {
      try { localStorage.removeItem(key); } catch { /* Storage disabled. */ }
      return false;
    }
  });
  const tail = save.then(() => {});
  pending.set(id, tail);
  void tail.then(() => { if (pending.get(id) === tail) pending.delete(id); });
  return save;
}
