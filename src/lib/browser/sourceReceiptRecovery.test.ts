import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useBrowserStore } from "../../stores/browserStore";
import { executeBrowserCommand } from "./browserCommands";
import { handleBrowserTransferReceipt, resetDiscardSettlementForTests, watchTransferSettlement } from "./closeDiscard";
import { readyTabs, webTab } from "./closeTestSupport";

const io = vi.hoisted(() => ({ prepare: vi.fn(), read: vi.fn(), ack: vi.fn() }));
vi.mock("../ipc/browser", async (load) => ({
  ...await load<typeof import("../ipc/browser")>(),
  browserApply: io.prepare,
  browserTransferCloseReceipt: io.read,
  browserTransferAck: io.ack,
}));
vi.mock("../runtime", async (load) => ({ ...await load<typeof import("../runtime")>(), isTauriRuntime: () => true }));
vi.mock("../ipc/browserIdentity", async (load) => ({
  ...await load<typeof import("../ipc/browserIdentity")>(), browserIdentityDraft: vi.fn(async () => undefined),
}));

const owner = { transferId: "xfer-local", leaseId: "original-lease", epoch: 7 };
const source = "browser-original";
const group = "group-original";
const commit = {
  ...owner, status: "committed", sourceWindow: source, sourceGroupId: group, sourceLeaseId: owner.leaseId,
  sourceEpoch: owner.epoch, movedTabIds: ["one", "two"], stayTabIds: [],
};
function scopedState() {
  const snap = readyTabs([webTab("one", 0), webTab("two", 1)], { leaseId: owner.leaseId, epoch: owner.epoch });
  useBrowserStore.setState({ windowLabel: source, groupId: group, snapshot: {
    ...snap, group: { ...snap.group, id: group, windowLabel: source },
  }, addressDrafts: { two: "local-only" } });
}
beforeEach(() => {
  vi.useFakeTimers();
  resetDiscardSettlementForTests();
  scopedState();
  io.read.mockReset();
  io.ack.mockReset().mockResolvedValue(true);
  io.prepare.mockReset().mockResolvedValue({ accepted: true, revision: 5,
    result: { transferId: owner.transferId, status: "preparing" } });
});
afterEach(() => { resetDiscardSettlementForTests(); vi.clearAllTimers(); vi.useRealTimers(); });

it("retains the source until its original Core commit is read and acknowledged, without a second move", async () => {
  io.read.mockResolvedValueOnce(null).mockResolvedValueOnce(commit);
  expect(await executeBrowserCommand("reattach", { source: "tab-strip" })).toBe(true);
  await vi.advanceTimersByTimeAsync(1200);
  const firstRead = [...io.read.mock.calls];
  expect(io.ack).not.toHaveBeenCalled();
  expect(useBrowserStore.getState().addressDrafts.two).toBe("local-only");
  await vi.advanceTimersByTimeAsync(9799);
  const readsBeforeSecond = io.read.mock.calls.length;
  await vi.advanceTimersByTimeAsync(1);
  expect(io.ack).toHaveBeenCalledExactlyOnceWith(owner, { two: "local-only" });
  expect(firstRead).toEqual([[owner, group]]);
  expect(readsBeforeSecond).toBe(1);
  expect(io.read).toHaveBeenCalledTimes(2);
  expect(io.prepare).toHaveBeenCalledTimes(1);
  expect(useBrowserStore.getState().addressDrafts.two).toBeUndefined();
});

it("does not take a read result after the source lease changes, even with the same tabs", async () => {
  let release!: (v: unknown) => void;
  io.read.mockReturnValue(new Promise((resolve) => { release = resolve; }));
  await executeBrowserCommand("reattach", { source: "tab-strip" });
  await vi.advanceTimersByTimeAsync(1200);
  useBrowserStore.setState({ leaseId: "replacement-lease", addressDrafts: { two: "replacement draft" } });
  release(commit);
  await vi.advanceTimersByTimeAsync(15_000);
  expect(io.read).toHaveBeenCalledTimes(1);
  expect(io.ack).not.toHaveBeenCalled();
  expect(useBrowserStore.getState().addressDrafts.two).toBe("replacement draft");
});

it("requires the complete original receipt and never turns timeout, refusal or wrong tab sets into a close", async () => {
  io.read.mockRejectedValueOnce(new Error("no receipt available")).mockResolvedValueOnce({ ...commit, movedTabIds: ["one"] });
  await executeBrowserCommand("reattach", { source: "tab-strip" });
  await vi.advanceTimersByTimeAsync(16_000);
  expect(io.prepare).toHaveBeenCalledTimes(1);
  expect(io.read).toHaveBeenCalledTimes(2);
  expect(io.ack).not.toHaveBeenCalled();
  expect(useBrowserStore.getState().addressDrafts.two).toBe("local-only");
});

it("uses the normal event immediately and does not poll a settled source", async () => {
  await executeBrowserCommand("reattach", { source: "tab-strip" });
  handleBrowserTransferReceipt(commit, { sourceWindow: source, groupId: group, epoch: owner.epoch });
  await vi.advanceTimersByTimeAsync(16_000);
  expect(io.read).not.toHaveBeenCalled();
  expect(io.ack).toHaveBeenCalledTimes(1);
  expect(io.prepare).toHaveBeenCalledTimes(1);
});

it("cannot settle another transfer in the same source or cache a receipt for a future transfer", async () => {
  const other = vi.fn();
  const later = vi.fn();
  const watch = (transferId: string, onSettled: typeof other) => watchTransferSettlement({
    transferId, onSettled, sourceWindow: source, sourceGroupId: group, sourceLeaseId: owner.leaseId,
    sourceEpoch: owner.epoch, tabIds: ["one", "two"], intents: [],
  });
  io.read.mockResolvedValueOnce({ ...commit, transferId: "another-active-move" })
    .mockResolvedValueOnce({ ...commit, transferId: "future-move" });
  await executeBrowserCommand("reattach", { source: "tab-strip" });
  watch("another-active-move", other);
  await vi.advanceTimersByTimeAsync(11_001);
  watch("future-move", later);
  expect(other).not.toHaveBeenCalled();
  expect(later).not.toHaveBeenCalled();
  expect(io.ack).not.toHaveBeenCalled();
  expect(useBrowserStore.getState().addressDrafts.two).toBe("local-only");
});
