import { afterEach, expect, it, vi } from "vitest";
import type { Instance } from "./api";
import { currentDraftReplyEpoch, hasUnboundLegacyDrafts, isDraftPairingRevoked, loadDrafts, recordDraftReplyAuthority, revokeDraftPairing, saveDrafts } from "./orchDrafts";

const host: Instance = {
  id: "draft-test", label: "Dev", deviceId: "phone-a", token: "auth-token", endpoint: "https://example.invalid",
};
const draft = { text: "reply with a private detail", dispatchId: "d", generation: "g", revision: "1" };

// Minimal async IndexedDB transaction double. Key generation and AES-GCM use real Web Crypto.
async function useDeviceStorage() {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const keys = new Map<string, CryptoKey>();
  vi.stubGlobal("indexedDB", {
    open() {
      const result = {
        close() {},
        transaction() {
          const tx = {
            oncomplete: () => {},
            objectStore: () => ({
              get(id: string) {
                const read = { result: keys.get(id), onsuccess: () => {} };
                queueMicrotask(() => { read.onsuccess(); tx.oncomplete(); });
                return read;
              },
              add(key: CryptoKey, id: string) { keys.set(id, key); },
            }),
          };
          return tx;
        },
      };
      const open = { result, onsuccess: () => {} };
      queueMicrotask(() => open.onsuccess());
      return open;
    },
  });
  return keys;
}

afterEach(() => {
  localStorage.clear();
  vi.unstubAllGlobals();
});

it("encrypts queued edits under a non-extractable device key and refuses altered ciphertext", async () => {
  const keys = await useDeviceStorage();
  const earlier = saveDrafts(host, { q: { ...draft, text: "first version" } });
  const latest = saveDrafts(host, { q: draft });
  expect(await Promise.all([earlier, latest])).toEqual([true, true]);
  expect([...keys.values()][0].extractable).toBe(false);
  expect(JSON.stringify(localStorage)).not.toContain(draft.text);
  expect(JSON.stringify(localStorage)).not.toContain(host.token);
  expect(await loadDrafts(host)).toEqual({ q: draft });
  expect(await loadDrafts({ ...host, deviceId: "phone-b" })).toEqual({});
  const entry = localStorage.key(0)!;
  const encrypted = JSON.parse(localStorage.getItem(entry)!);
  encrypted.data[0] ^= 1;
  localStorage.setItem(entry, JSON.stringify(encrypted));
  await expect(loadDrafts(host)).rejects.toBeDefined();
  expect(await saveDrafts(host, {})).toBe(true);
  expect(localStorage.length).toBe(0);
});

it("does not disclose or delete device-unbound legacy plaintext drafts", async () => {
  await useDeviceStorage();
  const legacy = "taomni.mobile.orchDrafts." + host.id;
  const original = JSON.stringify({ q: draft.text });
  localStorage.setItem(legacy, original);
  const other = { ...host, deviceId: "phone-b" };
  expect(hasUnboundLegacyDrafts(other)).toBe(true);
  expect(await loadDrafts(other)).toEqual({});
  expect(await loadDrafts(host)).toEqual({});
  expect(await saveDrafts(host, { q: { ...draft, text: "new paired reply" } })).toBe(true);
  expect(await loadDrafts(other)).toEqual({});
  expect((await loadDrafts(host)).q.text).toBe("new paired reply");
  expect(localStorage.getItem(legacy)).toBe(original);
});

it("fences a revoked pairing against in-flight and later writes without blocking a new pairing", async () => {
  await useDeviceStorage();
  const paired = { ...host, deviceId: "previous-pairing" };
  expect(await saveDrafts(paired, { q: draft })).toBe(true);
  const inFlight = saveDrafts(paired, { q: { ...draft, text: "late edit" } });
  revokeDraftPairing(paired);
  expect(await inFlight).toBe(false);
  expect(isDraftPairingRevoked(paired)).toBe(true);
  expect(await loadDrafts(paired)).toEqual({});
  expect(await saveDrafts(paired, { q: draft })).toBe(false);
  expect(Object.keys(localStorage).filter(key => key.startsWith("orch.reply.v2:"))).toEqual([]);
  const repaired = { ...paired, deviceId: "new-pairing" };
  expect(isDraftPairingRevoked(repaired)).toBe(false);
  expect(await saveDrafts(repaired, { q: draft })).toBe(true);
  expect(await loadDrafts(repaired)).toEqual({ q: draft });
});

it("reply loss and regrant fence pending encrypted edits without revoking the pairing or peer drafts", async () => {
  await useDeviceStorage();
  const own = { ...host, deviceId: "scope-changed" };
  const peer = { ...host, deviceId: "scope-unchanged" };
  expect(await saveDrafts(own, { q: draft })).toBe(true);
  expect(await saveDrafts(peer, { q: draft })).toBe(true);
  const late = saveDrafts(own, { q: { ...draft, text: "late old-authority edit" } });
  recordDraftReplyAuthority(own, "1", false);
  expect(await saveDrafts(own, { q: draft })).toBe(false);
  recordDraftReplyAuthority(own, "2", true);
  expect(await late).toBe(false);
  // A stale view may invoke save *after* regrant, before its storage-event
  // callback runs; that view still carries the epoch used to render its draft.
  expect(await saveDrafts(own, { q: draft }, "0")).toBe(false);
  expect(await loadDrafts(own)).toEqual({});
  expect(await saveDrafts(own, { q: draft })).toBe(true);
  recordDraftReplyAuthority(own, "1", false); // An old socket/snapshot cannot erase the newer epoch.
  expect(await loadDrafts(own)).toEqual({ q: draft });
  expect(await loadDrafts(peer)).toEqual({ q: draft });
  expect(isDraftPairingRevoked(own)).toBe(false);
});

it("reconciles a newer durable denial after a tab could not persist its own marker", async () => {
  const own = { ...host, deviceId: "marker-write-failed" };
  const key = "orch.reply.authority.v2:" + JSON.stringify([own.endpoint, own.id, own.deviceId]);
  const failedWrite = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("storage temporarily unavailable");
  });
  try {
    expect(recordDraftReplyAuthority(own, "1", true)).toBe(false);
    expect(currentDraftReplyEpoch(own)).toBeNull();
    expect(await saveDrafts(own, { q: draft })).toBe(false);
  } finally { failedWrite.mockRestore(); }
  // Another tab committed a newer denial while this tab had only a memory fence.
  localStorage.setItem(key, JSON.stringify({ epoch: "2", allowed: false }));
  expect(currentDraftReplyEpoch(own)).toBeNull();
  expect(await saveDrafts(own, { q: draft }, "1")).toBe(false);
  expect(await loadDrafts(own)).toEqual({});
  // A late lower marker cannot reverse the denial already learned by this tab.
  localStorage.setItem(key, JSON.stringify({ epoch: "1", allowed: true }));
  expect(currentDraftReplyEpoch(own)).toBeNull();
});

it("retains the newest immutable fence across a racing older writer and cold module restart", async () => {
  await useDeviceStorage();
  const own = { ...host, deviceId: "immutable-epoch" };
  const id = JSON.stringify([own.endpoint, own.id, own.deviceId]);
  const marker = "orch.reply.authority.v2:" + id;
  const entry = "orch.reply.v2:" + id;
  expect(recordDraftReplyAuthority(own, "0", true)).toBe(true);
  expect(await saveDrafts(own, { q: draft }, "0")).toBe(true);
  const oldCiphertext = localStorage.getItem(entry)!;
  recordDraftReplyAuthority(own, "1", false);
  recordDraftReplyAuthority(own, "2", true);

  // An independent old writer obtained epoch 0 before loss/regrant, then
  // committed its delayed marker and ciphertext after the newer marker.
  localStorage.setItem(marker + ":0:allow", "1");
  localStorage.setItem(marker, JSON.stringify({ epoch: "0", allowed: true }));
  localStorage.setItem(entry, oldCiphertext);
  vi.resetModules();
  const cold = await import("./orchDrafts");
  expect(cold.currentDraftReplyEpoch(own)).toBe("2");
  expect(await cold.loadDrafts(own)).toEqual({});
  expect(await cold.saveDrafts(own, { q: draft }, "0")).toBe(false);
});

it("reclaims only the affected obsolete ciphertext on quota exhaustion and bounds epoch markers", async () => {
  await useDeviceStorage();
  const own = { ...host, deviceId: "quota-owner" };
  const peer = { ...host, deviceId: "quota-peer" };
  const id = JSON.stringify([own.endpoint, own.id, own.deviceId]);
  const entry = "orch.reply.v2:" + id;
  const prefix = "orch.reply.authority.v2:" + id + ":";
  recordDraftReplyAuthority(own, "0", true);
  expect(await saveDrafts(own, { q: draft }, "0")).toBe(true);
  expect(await saveDrafts(peer, { q: draft })).toBe(true);
  const write = Storage.prototype.setItem;
  const quota = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key.startsWith(prefix) && this.getItem(entry)) throw new DOMException("quota exceeded", "QuotaExceededError");
    write.call(this, key, value);
  });
  try {
    expect(recordDraftReplyAuthority(own, "1", false)).toBe(true);
    expect(localStorage.getItem(entry)).toBeNull();
    expect(currentDraftReplyEpoch(own)).toBeNull();
    expect(await loadDrafts(peer)).toEqual({ q: draft });
  } finally { quota.mockRestore(); }
  for (let epoch = 2; epoch < 12; ++epoch) {
    expect(recordDraftReplyAuthority(own, String(epoch), epoch % 2 === 0)).toBe(true);
  }
  expect(Object.keys(localStorage).filter(key => key.startsWith(prefix))).toEqual([prefix + "11:deny"]);
});
