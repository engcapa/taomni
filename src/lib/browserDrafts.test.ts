import { afterEach, expect, it, vi } from "vitest";
import type { DraftBatch, DraftChild } from "../../src-tauri/crates/taomni-plugin-api/frontend/browserDrafts";
import { useAppStore } from "../stores/appStore";
import { isDraftWindow, joinBrowserDrafts, openBrowserDrafts, validDrafts } from "./browserDrafts";

const mock = vi.hoisted(() => ({ create: vi.fn(), invoke: vi.fn(), native: false }));
vi.mock("./runtime", () => ({ isTauriRuntime: () => mock.native }));
vi.mock("./detachWindowing", () => ({ openDetachedWindow: mock.create }));
vi.mock("@tauri-apps/api/core", async (original) => ({ ...await original<object>(), invoke: mock.invoke }));

const source = {
  id: "plugin-" + crypto.randomUUID(), type: "plugin" as const, title: "Tao Browser", closable: true,
  plugin: { slug: "tao-browser", kind: "tao-browser" },
};
const id = crypto.randomUUID();
const batch: DraftBatch = {
  host: crypto.randomUUID(), identity: crypto.randomUUID(), selected: id,
  tabs: [{ id, draft: "https://original.example.test/secret?never-save", pinned: true }],
};
afterEach(() => {
  useAppStore.setState({ tabs: [], activeTabId: null });
  localStorage.clear();
  sessionStorage.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  vi.useRealTimers();
  mock.native = false;
});

it("accepts only a bounded set of plain ordered address drafts and an exact locator", () => {
  expect(validDrafts(batch)).toBe(true);
  expect(isDraftWindow("plugin-drafts-" + id)).toBe(true);
  expect(isDraftWindow("plugin-drafts-" + id + "/more")).toBe(false);
  const first = batch.tabs[0];
  for (const value of [
    { ...batch, password: "not allowed" }, { ...batch, identity: "private" },
    { ...batch, selected: crypto.randomUUID() }, { ...batch, tabs: [first, first] },
    { ...batch, tabs: [{ ...first, surfaceId: "not allowed" }] },
    { ...batch, tabs: [{ ...first, draft: "abc\n" }] },
    { ...batch, tabs: [{ ...first, draft: "x".repeat(8193) }] },
    { ...batch, tabs: [{ ...first, pinned: false }, { ...first, id: crypto.randomUUID() }] },
    { ...batch, tabs: [first, ...Array.from({ length: 32 }, () => ({ ...first, id: crypto.randomUUID() }))] },
  ]) expect(validDrafts(value)).toBe(false);
});

it("never writes draft bytes to the preview handoff or responds to another window or origin", async () => {
  useAppStore.setState({ tabs: [source], activeTabId: source.id });
  const peer = { postMessage: vi.fn() } as unknown as Window;
  const launch = vi.spyOn(window, "open").mockReturnValue(peer);
  const adopt = vi.fn(() => true);
  const restore = vi.fn(() => true);
  const controller = new AbortController();
  const job = openBrowserDrafts(source.id, () => true, controller.signal)(batch, adopt, restore, controller.signal);
  await Promise.resolve();
  const tag = launch.mock.calls[0][1];
  expect(JSON.stringify([localStorage, sessionStorage, launch.mock.calls])).not.toContain("never-save");
  const send = (message: unknown, origin = location.origin, from = peer) => {
    window.dispatchEvent(new MessageEvent("message", { source: from, origin, data: { draftWindow: tag, message } }));
  };
  send("ready", "https://other.invalid");
  send("ready", location.origin, window);
  expect(peer.postMessage).not.toHaveBeenCalled();
  send("ready");
  expect(peer.postMessage).toHaveBeenCalledWith({ draftWindow: tag, message: { offer: batch } }, location.origin);
  expect(adopt).not.toHaveBeenCalled();
  send("mounted"); send("mounted");
  expect(adopt).toHaveBeenCalledTimes(1);
  send({ back: { ...batch, identity: crypto.randomUUID() } });
  expect(restore).not.toHaveBeenCalled();
  send({ back: batch });
  await job;
  expect(restore).toHaveBeenCalledExactlyOnceWith(batch);
  send({ back: batch });
  expect(restore).toHaveBeenCalledTimes(1);
});

it("stops the handoff even when the window still sends heartbeats without mounting", async () => {
  vi.useFakeTimers();
  useAppStore.setState({ tabs: [source], activeTabId: source.id });
  const peer = { postMessage: vi.fn() } as unknown as Window;
  const launch = vi.spyOn(window, "open").mockReturnValue(peer);
  const abort = new AbortController();
  const adopt = vi.fn(() => true);
  const restore = vi.fn(() => true);
  const outcome = openBrowserDrafts(source.id, () => true, abort.signal)(batch, adopt, restore, abort.signal);
  const rejected = expect(outcome).rejects.toThrow("unavailable");
  await Promise.resolve();
  for (let seconds = 0; seconds < 50; seconds += 5) {
    window.dispatchEvent(new MessageEvent("message", { source: peer, origin: location.origin,
      data: { draftWindow: launch.mock.calls[0][1], message: "present" } }));
    await vi.advanceTimersByTimeAsync(5000);
  }
  await rejected;
  expect(adopt).not.toHaveBeenCalled();
  expect(restore).not.toHaveBeenCalled();
  expect(vi.getTimerCount()).toBe(0);
});

it("uses a paired native channel, acknowledges a mounted receiver and returns only its latest edits", async () => {
  mock.native = true;
  const listeners = new Set<Channel>();
  class Channel {
    onmessage?: (e: { data: unknown }) => void;
    name: string;
    constructor(name: string) { this.name = name; listeners.add(this); }
    postMessage(data: unknown) {
      for (const other of listeners) if (other !== this && other.name === this.name) {
        queueMicrotask(() => { if (listeners.has(other)) other.onmessage?.({ data: structuredClone(data) }); });
      }
    }
    close() { listeners.delete(this); }
  }
  vi.stubGlobal("BroadcastChannel", Channel);
  mock.invoke.mockResolvedValue("7".repeat(64));
  mock.create.mockResolvedValue(undefined);
  useAppStore.setState({ tabs: [source], activeTabId: source.id });
  const abort = new AbortController();
  const adopt = vi.fn(() => true);
  const restore = vi.fn(() => true);
  const job = openBrowserDrafts(source.id, () => true, abort.signal)(batch, adopt, restore, abort.signal);
  const tag = mock.create.mock.calls[0][0].sessionId;
  const unavailable = vi.fn();
  let view: DraftChild | undefined;
  const peer = joinBrowserDrafts(tag, (ready) => { view = ready; }, unavailable);
  await vi.waitFor(() => expect(view?.initial).toEqual(batch));
  expect(adopt).not.toHaveBeenCalled();
  expect(await peer.returnToOwner()).toBe(false);
  const edited = { ...batch, tabs: [{ ...batch.tabs[0], draft: "updated" }] };
  const stop = view!.subscribe(() => edited);
  await vi.waitFor(() => expect(adopt).toHaveBeenCalledTimes(1));
  expect(await peer.returnToOwner()).toBe(true);
  await job;
  expect(restore).toHaveBeenCalledExactlyOnceWith(edited);
  expect(mock.invoke).toHaveBeenCalledTimes(2);
  expect(JSON.stringify([mock.invoke.mock.calls, mock.create.mock.calls, localStorage])).not.toContain("never-save");
  expect(listeners.size).toBe(0);
  expect(unavailable).not.toHaveBeenCalled();
  stop();
  peer.dispose();
});
