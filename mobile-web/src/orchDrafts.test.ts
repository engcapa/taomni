import { afterEach, expect, it, vi } from "vitest";
import type { Instance } from "./api";
import { hasUnboundLegacyDrafts, isDraftPairingRevoked, loadDrafts, recordDraftReplyAuthority, revokeDraftPairing, saveDrafts } from "./orchDrafts";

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
  expect(await loadDrafts(own)).toEqual({});
  expect(await saveDrafts(own, { q: draft })).toBe(true);
  recordDraftReplyAuthority(own, "1", false); // An old socket/snapshot cannot erase the newer epoch.
  expect(await loadDrafts(own)).toEqual({ q: draft });
  expect(await loadDrafts(peer)).toEqual({ q: draft });
  expect(isDraftPairingRevoked(own)).toBe(false);
});
