import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { invokePlugin } from "./ipc/plugin";
import { browserDownloads } from "./browserDownloads";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("./ipc/plugin", () => ({ invokePlugin: vi.fn() }));

const owner = { identityId: "work", hostInstance: "signed" };
const target = { ...owner, id: "task", revision: 4 };
const state = { hostInstance: "signed", networkStatus: { identities: { work: { transfers: [] } } } };

beforeEach(() => {
  vi.useFakeTimers();
  vi.resetAllMocks();
});

afterEach(() => vi.useRealTimers());

it("stops observing on owner change or abort without stopping background transfers", async () => {
  const life = new AbortController();
  const service = browserDownloads(life.signal, () => true, () => "en");
  const update = vi.fn();
  const unavailable = vi.fn();
  vi.mocked(invokePlugin).mockResolvedValueOnce(state).mockResolvedValueOnce({ ...state, hostInstance: "new" });
  service.watch(owner, update, unavailable);
  await vi.advanceTimersByTimeAsync(0);
  expect(invokePlugin).toHaveBeenCalledExactlyOnceWith("tao-browser", "browser/state", {});
  expect(update).toHaveBeenCalledExactlyOnceWith({ ...owner, sequence: 1, tasks: [] });
  await vi.advanceTimersByTimeAsync(2500);
  expect(invokePlugin).toHaveBeenCalledTimes(2);
  expect(unavailable).toHaveBeenCalledOnce();
  vi.mocked(invokePlugin).mockResolvedValueOnce(state);
  service.watch(owner, update, unavailable);
  life.abort();
  await vi.advanceTimersByTimeAsync(2500);
  expect(update).toHaveBeenCalledTimes(1);
  expect(invoke).not.toHaveBeenCalled();
});

it("forwards only the versioned task and cancels the exact dialog on unload", async () => {
  const life = new AbortController();
  let finish!: (value: object) => void;
  const service = browserDownloads(life.signal, () => true, () => "zh-CN");
  vi.mocked(invoke).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }))
    .mockResolvedValue(undefined);
  const injected = { ...target, path: "/other", address: "https://example.org/private" };
  const pending = service.control(injected, "save");
  const { requestId } = (vi.mocked(invoke).mock.calls[0][1] as { request: { requestId: string } }).request;
  expect(requestId).toBeTruthy();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("core_browser_page", { request: {
    ...target, requestId, operation: "save", intent: "download", language: "zh",
  } });
  life.abort();
  expect(invoke).toHaveBeenLastCalledWith("core_browser_page", { request: { intent: "cancel", requestId } });
  finish({ acknowledged: true });
  await expect(pending).rejects.toThrow("download-stale");
  await expect(service.control(target, "resume")).rejects.toThrow("download-stale");
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("accepts cancellation only for the user-facing file picker", async () => {
  const service = browserDownloads(new AbortController().signal, () => true, () => "en-US");
  vi.mocked(invoke).mockResolvedValue({ cancelled: true });
  await expect(service.control(target, "save")).resolves.toBeUndefined();
  await expect(service.control(target, "pause")).rejects.toThrow("download-stale");
});
