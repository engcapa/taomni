import { afterEach, expect, it, vi } from "vitest";
import type { Instance } from "./api";
import { loadDrafts, saveDrafts } from "./orchDrafts";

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

it("migrates plaintext replies without silently binding them to a current question", async () => {
  await useDeviceStorage();
  const legacy = "taomni.mobile.orchDrafts." + host.id;
  localStorage.setItem(legacy, JSON.stringify({ q: draft.text }));
  const rows = await loadDrafts(host);
  expect(rows.q).toEqual({ text: draft.text, generation: "", dispatchId: "", revision: "" });
  expect(localStorage.getItem(legacy)).toBeNull();
  expect(await loadDrafts(host)).toEqual(rows);
});
