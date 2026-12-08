import { afterEach, expect, it, vi } from "vitest";
import { acquireCraftRuntime } from "./craftRuntime.js";

const url = "https://tauri.localhost/signed/craft-editor.wasm";
const scope = "taoffice-word/0.6.51/1";

afterEach(() => vi.unstubAllGlobals());

it("shares one verified Blob with concurrent documents and reloads after the last release", async () => {
  const fetchRuntime = vi.fn(async () => new Response(Uint8Array.of(1, 2, 3)));
  vi.stubGlobal("fetch", fetchRuntime);
  const view = {};
  const first = acquireCraftRuntime(view, url, scope);
  const second = acquireCraftRuntime(view, url, scope);
  expect(await first.bytes).toBe(await second.bytes);
  expect(fetchRuntime).toHaveBeenCalledOnce();

  first.release();
  second.release();
  const reopened = acquireCraftRuntime(view, url, scope);
  expect(await reopened.bytes).not.toBe(await first.bytes);
  expect(fetchRuntime).toHaveBeenCalledTimes(2);
  reopened.release();
});

it("aborts a pending fetch after its last reader closes", async () => {
  let signal;
  vi.stubGlobal("fetch", vi.fn((_url, options) => {
    signal = options.signal;
    return new Promise((_resolve, reject) => {
      signal.addEventListener("abort", () => reject(signal.reason), { once: true });
    });
  }));
  const view = {};
  const first = acquireCraftRuntime(view, url, scope);
  const second = acquireCraftRuntime(view, url, scope);
  first.release();
  expect(signal.aborted).toBe(false);
  second.release();
  await expect(second.bytes).rejects.toMatchObject({ name: "AbortError" });
});

it("retries rejected resources and keeps windows and activation epochs independent", async () => {
  const fetchRuntime = vi.fn(async () => new Response(Uint8Array.of(1)))
    .mockResolvedValueOnce(new Response(null, { status: 403 }));
  vi.stubGlobal("fetch", fetchRuntime);
  const view = {};
  const failed = acquireCraftRuntime(view, url, scope);
  await expect(failed.bytes).rejects.toThrow("Could not read the signed Craft runtime");
  const retried = acquireCraftRuntime(view, url, scope);
  failed.release();
  const otherWindow = acquireCraftRuntime({}, url, scope);
  const otherEpoch = acquireCraftRuntime(view, url, "taoffice-word/0.6.51/2");
  expect(await retried.bytes).not.toBe(await otherWindow.bytes);
  expect(await retried.bytes).not.toBe(await otherEpoch.bytes);
  expect(fetchRuntime).toHaveBeenCalledTimes(4);
  retried.release();
  otherWindow.release();
  otherEpoch.release();
});
