import { afterEach, expect, it, vi } from "vitest";
import { blockedBy, createFileReviews } from "./ownerFileReviews";

const first = "viewer.ownerWorkbook";
const other = "fs.ownerFilePair";
const owner = { subscriptionId: "slot", generation: "same", context: "context" };
const clear = () => vi.fn<(source: typeof owner, review?: string) => Promise<void>>().mockResolvedValue(undefined);

afterEach(() => { vi.useRealTimers(); });

it("reserves synchronously across formats and drops obsolete cleanup after a valid same-format replacement", async () => {
  vi.useFakeTimers();
  const group = createFileReviews("scope");
  const release = group.reserve(first, vi.fn())!;
  expect(group.reserve(first, vi.fn())).toBeUndefined();
  expect(group.reserve(other, vi.fn())).toBeUndefined();
  const finish = clear();
  release({ owner, review: "original", clear: finish });
  expect(finish).toHaveBeenCalledWith(owner, "original");
  expect(group.reserve(other, vi.fn())).toBeUndefined();
  const renewed = group.reserve(first, vi.fn());
  expect(renewed).toBeDefined();
  await vi.advanceTimersByTimeAsync(0);
  expect(group.read()).toMatchObject({ state: "active", action: first });
  group.reset();
});

it("makes a lost close receipt recoverable without automatically choosing, retrying or retaining file data", async () => {
  vi.useFakeTimers();
  const group = createFileReviews("scope");
  const release = group.reserve(first, vi.fn())!;
  let reply!: () => void;
  const hold = new Promise<void>((resolve) => { reply = resolve; });
  const finish = clear().mockReturnValueOnce(hold);
  release({ owner, review: "private-review", clear: finish });
  expect(group.read()).toMatchObject({ state: "closing" });
  await vi.advanceTimersByTimeAsync(2000);
  const unknown = group.read();
  if (unknown?.state !== "unconfirmed") throw new Error("Expected a manual retry");
  expect(JSON.stringify(unknown)).not.toMatch(/private-review|context|slot/);
  expect(blockedBy(unknown, other)).toBe(true);
  expect(finish).toHaveBeenCalledTimes(1);
  unknown.retry();
  unknown.retry();
  await vi.advanceTimersByTimeAsync(0);
  expect(group.read()).toBeUndefined();
  expect(finish.mock.calls[0]).toEqual(finish.mock.calls[1]);
  expect(finish).toHaveBeenCalledTimes(2);
  expect(group.reserve(other, vi.fn())).toBeDefined();
  reply();
  await vi.advanceTimersByTimeAsync(0);
  expect(group.read()).toMatchObject({ state: "active", action: other });
  group.reset();
});

it("holds both pickers while the native dialog is unresolved and frees them after the original response", async () => {
  vi.useFakeTimers();
  const group = createFileReviews("scope");
  const release = group.reserve(first, vi.fn())!;
  let finish!: () => void;
  const waiting = new Promise<void>((resolve) => { finish = resolve; });
  release({ owner, clear: clear() }, waiting, true);
  await vi.advanceTimersByTimeAsync(0);
  expect(group.read()).toMatchObject({ state: "closing", picker: true });
  expect(group.reserve(first, vi.fn())).toBeUndefined();
  expect(group.reserve(other, vi.fn())).toBeUndefined();
  finish();
  await vi.advanceTimersByTimeAsync(0);
  expect(group.reserve(other, vi.fn())).toBeDefined();
  group.reset();
});

it("still sends cleanup after scope loss without reviving a previous failed release", async () => {
  vi.useFakeTimers();
  const group = createFileReviews("scope");
  const close = group.reserve(first, vi.fn())!;
  group.reset();
  expect(group.reserve(other, vi.fn())).toBeDefined();
  const finish = clear().mockRejectedValueOnce(new Error("lost"));
  close({ owner, clear: finish });
  expect(finish).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(5000);
  expect(group.read()).toMatchObject({ state: "active", action: other });
  group.reset();
});
