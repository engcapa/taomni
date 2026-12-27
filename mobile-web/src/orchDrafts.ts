import type { Instance } from "./api";

export type ReplyDraft = { text: string; generation: string; dispatchId: string; revision: string };
type Drafts = Record<string, ReplyDraft>;
const pending = new Map<string, Promise<void>>();
const volatile = new Map<string, Drafts>();
const revoked = new Set<string>();
const name = (host: Instance) => JSON.stringify([host.endpoint, host.id, host.deviceId]);
const encode = (s: string) => new TextEncoder().encode(s);
const revokedKey = (id: string) => "orch.reply.revoked.v2:" + id;

// A device ID is minted anew on pairing. A known revoked pairing must never
// resurrect its drafts, including after a cold restart or from another tab.
export function isDraftPairingRevoked(host: Instance): boolean {
  const id = name(host);
  if (revoked.has(id)) return true;
  try { return localStorage.getItem(revokedKey(id)) !== null; }
  catch { return false; }
}

export function revokeDraftPairing(host: Instance): void {
  const id = name(host);
  revoked.add(id);
  volatile.delete(id);
  try { localStorage.removeItem("orch.reply.v2:" + id); }
  catch { /* Storage unavailable; the in-memory fence remains. */ }
  try { localStorage.setItem(revokedKey(id), "1"); }
  catch { /* Do not introduce an insecure persistence fallback. */ }
}

export function watchDraftPairingRevoked(host: Instance, onRevoked: () => void): () => void {
  const changed = (event: StorageEvent) => {
    if (event.key === revokedKey(name(host)) && event.newValue !== null) onRevoked();
  };
  window.addEventListener("storage", changed);
  return () => window.removeEventListener("storage", changed);
}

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

export function hasUnboundLegacyDrafts(host: Instance): boolean {
  try {
    return localStorage.getItem("taomni.mobile.orchDrafts." + host.id) !== null;
  } catch {
    return false;
  }
}

export async function loadDrafts(host: Instance): Promise<Drafts> {
  const id = name(host);
  await pending.get(id);
  if (isDraftPairingRevoked(host)) return {};
  if (volatile.has(id)) return volatile.get(id)!;
  // Older records had no device or endpoint ownership. Reading them into
  // the current account would disclose another pairing's private reply.
  const entry = localStorage.getItem("orch.reply.v2:" + id);
  if (!entry) return {};
  const { iv, data } = JSON.parse(entry);
  const clear = await crypto.subtle.decrypt({
    name: "AES-GCM", iv: new Uint8Array(iv), additionalData: encode(id),
  }, await getKey(id), new Uint8Array(data));
  return isDraftPairingRevoked(host) ? {} : JSON.parse(new TextDecoder().decode(clear));
}

export function saveDrafts(host: Instance, drafts: Drafts): Promise<boolean> {
  const id = name(host);
  if (isDraftPairingRevoked(host)) return Promise.resolve(false);
  const key = "orch.reply.v2:" + id;
  volatile.set(id, drafts);
  const save = (pending.get(id) ?? Promise.resolve()).then(async () => {
    try {
      if (isDraftPairingRevoked(host)) return false;
      if (Object.keys(drafts).length === 0) {
        localStorage.removeItem(key);
      } else {
        const iv = crypto.getRandomValues(new Uint8Array(12));
        const data = await crypto.subtle.encrypt({
          name: "AES-GCM", iv, additionalData: encode(id),
        }, await getKey(id), encode(JSON.stringify(drafts)));
        if (isDraftPairingRevoked(host)) return false;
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
