import type { Instance } from "./api";

export type ReplyDraft = { text: string; generation: string; dispatchId: string; revision: string };
type Drafts = Record<string, ReplyDraft>;
const pending = new Map<string, Promise<void>>();
const volatile = new Map<string, { epoch: string; drafts: Drafts }>();
const revoked = new Set<string>();
type ReplyAuthority = { epoch: string; allowed: boolean };
const replyAuthority = new Map<string, ReplyAuthority>();
const undurableAuthority = new Set<string>();
const legacyAuthority: ReplyAuthority = { epoch: "0", allowed: true };
const name = (host: Instance) => JSON.stringify([host.endpoint, host.id, host.deviceId]);
const encode = (s: string) => new TextEncoder().encode(s);
const revokedKey = (id: string) => "orch.reply.revoked.v2:" + id;
const authorityKey = (id: string) => "orch.reply.authority.v2:" + id;
const epochPrefix = (id: string) => authorityKey(id) + ":";
const epochKey = (id: string, value: ReplyAuthority) => epochPrefix(id) + value.epoch + (value.allowed ? ":allow" : ":deny");
const validEpoch = (value: unknown): value is string => typeof value === "string" && /^(0|[1-9]\d{0,19})$/.test(value);
function parseEpochKey(id: string, key: string): ReplyAuthority | null {
  if (!key.startsWith(epochPrefix(id))) return null;
  const [epoch, decision, ...extra] = key.slice(epochPrefix(id).length).split(":");
  return validEpoch(epoch) && !extra.length && (decision === "allow" || decision === "deny")
    ? { epoch, allowed: decision === "allow" } : null;
}
function currentAuthority(id: string): ReplyAuthority {
  let newest = replyAuthority.get(id) ?? legacyAuthority;
  let durable: ReplyAuthority | null = null;
  const newer = (value: ReplyAuthority, other: ReplyAuthority) => BigInt(value.epoch) > BigInt(other.epoch) ||
    (value.epoch === other.epoch && !value.allowed);
  const consider = (value: ReplyAuthority) => {
    if (newer(value, newest)) newest = value;
    if (durable === null || newer(value, durable)) durable = value;
  };
  try {
    // Read the prior mutable marker for compatibility. New writes are
    // immutable per epoch/decision, so another tab's delayed older write
    // cannot replace the newest fence even across a cold restart.
    const legacy = localStorage.getItem(authorityKey(id));
    if (legacy) {
      try {
        const value = JSON.parse(legacy) as ReplyAuthority;
        if (validEpoch(value.epoch) && typeof value.allowed === "boolean") consider(value);
      } catch { /* An invalid legacy record must not hide valid epoch keys. */ }
    }
    for (let i = 0; i < localStorage.length; ++i) {
      const key = localStorage.key(i);
      if (!key) continue;
      const value = parseEpochKey(id, key);
      if (value && localStorage.getItem(key) === "1") consider(value);
    }
  } catch { /* Keep a live in-memory fence if storage is unavailable. */ }
  const committed = durable as ReplyAuthority | null;
  if (committed?.epoch === newest.epoch && committed.allowed === newest.allowed) undurableAuthority.delete(id);
  replyAuthority.set(id, newest);
  return newest;
}
function sameAuthority(id: string, expected: ReplyAuthority): boolean {
  const current = currentAuthority(id);
  return !undurableAuthority.has(id) && current.allowed && expected.allowed && current.epoch === expected.epoch;
}

// This notice is authenticated by the existing device WS or a fresh HTTP
// snapshot. A capability downgrade is not a permanent pairing revocation.
// Epoch changes fence late encryption and make regrant a new draft identity.
export function recordDraftReplyAuthority(host: Instance, epoch: string, allowed: boolean): boolean {
  if (!validEpoch(epoch) || isDraftPairingRevoked(host)) return false;
  const id = name(host);
  const previous = currentAuthority(id);
  // An older snapshot/socket in another tab must not overwrite a newer fence.
  if (BigInt(epoch) < BigInt(previous.epoch) ||
      (epoch === previous.epoch && !previous.allowed && allowed)) return false;
  const next = { epoch, allowed };
  replyAuthority.set(id, next);
  const key = epochKey(id, next);
  const persist = () => {
    if (localStorage.getItem(key) !== "1") localStorage.setItem(key, "1");
    if (localStorage.getItem(key) !== "1") throw new Error("authority fence was not persisted");
  };
  const clearObsoleteDraft = () => {
    const live = volatile.get(id);
    if (live && (BigInt(live.epoch) < BigInt(epoch) || (live.epoch === epoch && !allowed))) volatile.delete(id);
    try {
      const key = "orch.reply.v2:" + id;
      const entry = localStorage.getItem(key);
      if (!entry) return;
      let storedEpoch: string = "0";
      try {
        const value = JSON.parse(entry);
        if (validEpoch(value.replyEpoch)) storedEpoch = value.replyEpoch;
      } catch { /* Invalid ciphertext is obsolete. */ }
      // Do not intentionally delete a draft already written by the new epoch.
      if (BigInt(storedEpoch) < BigInt(epoch) || (storedEpoch === epoch && !allowed)) localStorage.removeItem(key);
    } catch { /* The epoch fence still prevents disclosure. */ }
  };
  try { persist(); }
  catch {
    // Quota can be exhausted by the old encrypted draft itself. Free only
    // this pairing's obsolete entry and retry (do not evict peer drafts).
    clearObsoleteDraft();
    try { persist(); }
    catch {
      // No durable fence: do not enable this epoch or offer persisted drafts.
      // The authenticated next snapshot can retry when storage is available.
      undurableAuthority.add(id);
      volatile.delete(id);
      return false;
    }
  }
  undurableAuthority.delete(id);
  try {
    // Persist first. Retire only strictly older epoch keys after this
    // marker exists; concurrent older writers cannot delete a newer key.
    const older: string[] = [];
    for (let i = 0; i < localStorage.length; ++i) {
      const oldKey = localStorage.key(i);
      const value = oldKey ? parseEpochKey(id, oldKey) : null;
      if (oldKey && value && BigInt(value.epoch) < BigInt(epoch)) older.push(oldKey);
    }
    for (const oldKey of older) localStorage.removeItem(oldKey);
  } catch { /* A successful newer marker still fences leftover older ones. */ }
  if (!allowed || previous.epoch !== epoch || !previous.allowed) clearObsoleteDraft();
  return true;
}

export function currentDraftReplyEpoch(host: Instance): string | null {
  const id = name(host);
  const authority = currentAuthority(id);
  return !isDraftPairingRevoked(host) && !undurableAuthority.has(id) && authority.allowed ? authority.epoch : null;
}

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

export function watchDraftReplyAuthority(host: Instance, onChanged: () => void): () => void {
  const changed = (event: StorageEvent) => {
    const id = name(host);
    if ((event.key === authorityKey(id) && event.newValue !== event.oldValue) ||
        (event.key?.startsWith(epochPrefix(id)) && event.newValue === "1" && event.oldValue !== "1")) onChanged();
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
  const authority = currentAuthority(id);
  await pending.get(id);
  if (isDraftPairingRevoked(host) || !sameAuthority(id, authority)) return {};
  const live = volatile.get(id);
  if (live?.epoch === authority.epoch) return live.drafts;
  // Older records had no device or endpoint ownership. Reading them into
  // the current account would disclose another pairing's private reply.
  const entry = localStorage.getItem("orch.reply.v2:" + id);
  if (!entry) return {};
  const { iv, data, replyEpoch } = JSON.parse(entry);
  // Existing v2 entries have no epoch and belong only to initial authority.
  if ((replyEpoch ?? "0") !== authority.epoch) return {};
  const clear = await crypto.subtle.decrypt({
    name: "AES-GCM", iv: new Uint8Array(iv), additionalData: encode(replyEpoch === undefined ? id : JSON.stringify([id, replyEpoch])),
  }, await getKey(id), new Uint8Array(data));
  return isDraftPairingRevoked(host) || !sameAuthority(id, authority) ? {} : JSON.parse(new TextDecoder().decode(clear));
}

export function saveDrafts(host: Instance, drafts: Drafts, expectedEpoch?: string): Promise<boolean> {
  const id = name(host);
  const authority = currentAuthority(id);
  if (isDraftPairingRevoked(host) || undurableAuthority.has(id) || !authority.allowed ||
      (expectedEpoch !== undefined && expectedEpoch !== authority.epoch)) return Promise.resolve(false);
  const key = "orch.reply.v2:" + id;
  const live = { epoch: authority.epoch, drafts };
  volatile.set(id, live);
  const save = (pending.get(id) ?? Promise.resolve()).then(async () => {
    try {
      if (isDraftPairingRevoked(host) || !sameAuthority(id, authority)) return false;
      if (Object.keys(drafts).length === 0) {
        localStorage.removeItem(key);
      } else {
        const iv = crypto.getRandomValues(new Uint8Array(12));
        const data = await crypto.subtle.encrypt({
          name: "AES-GCM", iv, additionalData: encode(JSON.stringify([id, authority.epoch])),
        }, await getKey(id), encode(JSON.stringify(drafts)));
        if (isDraftPairingRevoked(host) || !sameAuthority(id, authority)) return false;
        localStorage.setItem(key, JSON.stringify({ replyEpoch: authority.epoch, iv: [...iv], data: [...new Uint8Array(data)] }));
      }
      if (volatile.get(id) === live) volatile.delete(id);
      return true;
    } catch {
      try { if (sameAuthority(id, authority)) localStorage.removeItem(key); } catch { /* Storage disabled. */ }
      return false;
    }
  });
  const tail = save.then(() => {});
  pending.set(id, tail);
  void tail.then(() => { if (pending.get(id) === tail) pending.delete(id); });
  return save;
}
