import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { storage, type StorageStatus } from "../lib/storage";
import { storageActivity } from "../lib/storageSignals";
import { deferred } from "../test/backupHarness";
import { useStorageProgress, useStorageStatus } from "./storageStatusStore";

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); });

function result(head: string, purpose?: "probe" | "transfer"): StorageStatus {
  return {
    active: purpose ? { id: "job", background: true, purpose, phase: "connecting", done: 0, total: null } : null,
    spaces: [{ id: "s", available: true, automatic: true, connection: "c", protection: "encrypted", folder: "f" }],
    connections: [], proxy: {} as StorageStatus["proxy"],
    health: { s: { checkedAt: 1, heads: [head], conflicts: 0, pending: 0, error: null } },
  };
}

it("shares one read and coalesces signals into one trailing read without publishing an older generation", async () => {
  const pending = deferred<StorageStatus>();
  const next = deferred<StorageStatus>();
  const read = vi.spyOn(storage, "status").mockReturnValueOnce(pending.promise).mockReturnValueOnce(next.promise);
  const wake = vi.spyOn(storage, "wake");
  const a = renderHook(useStorageStatus);
  const b = renderHook(useStorageStatus);
  for (let i = 0; i < 20; i++) storageActivity(false);
  expect(read).toHaveBeenCalledTimes(1);
  await act(async () => pending.resolve(result("old")));
  expect(read).toHaveBeenCalledTimes(2);
  expect(a.result.current.status).toBeUndefined();
  await act(async () => next.resolve(result("new")));
  expect(a.result.current.status?.health?.s.heads).toEqual(["new"]);
  expect(b.result.current.status).toBe(a.result.current.status);
  expect(wake).not.toHaveBeenCalled();
  a.unmount();
  b.unmount();
  storageActivity(false);
  expect(read).toHaveBeenCalledTimes(2);
});

it("retires a previous window lifecycle and restores the pinned status after a failed read", async () => {
  const old = deferred<StorageStatus>();
  const read = vi.spyOn(storage, "status").mockReturnValueOnce(old.promise).mockResolvedValue(result("current"));
  renderHook(useStorageStatus).unmount();
  const fresh = renderHook(useStorageStatus);
  await act(async () => old.resolve(result("old")));
  expect(fresh.result.current.status?.health?.s.heads).toEqual(["current"]);
  read.mockRejectedValueOnce("LOCAL_IO");
  await act(() => fresh.result.current.refresh());
  expect(fresh.result.current.failed).toBe(true);
  expect(fresh.result.current.status?.health?.s.heads).toEqual(["current"]);
  const updated = result("after");
  updated.health!.s.linkErrors = { file: "LINK_MISSING" };
  read.mockResolvedValueOnce(updated);
  await act(() => fresh.result.current.refresh());
  expect(fresh.result.current.status?.health?.s).toEqual(updated.health!.s);
  expect(fresh.result.current.failed).toBe(false);
});

it("polls only for a real active job with a visible consumer and stops immediately on completion or teardown", async () => {
  vi.useFakeTimers();
  const read = vi.spyOn(storage, "status").mockResolvedValue(result("a", "probe"));
  const view = renderHook((visible: boolean) => {
    useStorageProgress(visible);
    return useStorageStatus();
  }, { initialProps: true });
  const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  await advance(600000);
  expect(read).toHaveBeenCalledTimes(1);
  view.rerender(false);
  read.mockResolvedValue(result("a", "transfer"));
  await act(() => view.result.current.refresh());
  await advance(3000);
  expect(read).toHaveBeenCalledTimes(2);
  view.rerender(true);
  await advance(750);
  expect(read).toHaveBeenCalledTimes(3);
  read.mockResolvedValue(result("b"));
  await act(async () => storageActivity(false));
  await advance(3000);
  expect(read).toHaveBeenCalledTimes(4);
  read.mockResolvedValue(result("c", "transfer"));
  await act(() => view.result.current.refresh());
  view.unmount();
  await advance(3000);
  expect(read).toHaveBeenCalledTimes(5);
});
