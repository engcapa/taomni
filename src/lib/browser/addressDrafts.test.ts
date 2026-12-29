import { afterEach, expect, it, vi } from "vitest";
import { acknowledgeTransfer, pendingAddressTransfer, pendingHandoffs, previewMailbox, takeTransfer } from "../../stubs/commands/browserStubHandoff";
import { stubTransferTerminals } from "../../stubs/commands/browserStubClose";
import type { BrowserStubState } from "../../stubs/commands/browserStubState";
import { receiveAddressDrafts } from "./addressDrafts";
import { useBrowserStore } from "../../stores/browserStore";

const take = vi.hoisted(() => vi.fn());
vi.mock("../ipc/browser", async (original) => ({
  ...await original<typeof import("../ipc/browser")>(),
  browserTransferTake: take,
}));

const source = { transferId: "tx", leaseId: "a", epoch: 1 };
const target = { transferId: "tx", leaseId: "b", epoch: 2 };
const drafts = { w: "未提交的输入" };

function fixture() {
  stubTransferTerminals.set("tx", {
    status: "committed", committed: true, confirmed: true, transferId: "tx",
    sourceWindow: "main", sourceGroupId: "g", sourceLeaseId: "a", sourceEpoch: 1,
    targetWindow: "browser-x", targetGroupId: "other", movedTabIds: ["w"], stayTabIds: ["stay"],
  });
  return {
    leases: { main: { ...source, groupId: "g" } },
    groups: { "browser-x": { id: "other", activeTabId: "w", tabs: [{ id: "w", kind: "web" }] } },
  } as unknown as BrowserStubState;
}

afterEach(() => {
  previewMailbox(window).clear();
  stubTransferTerminals.clear();
  vi.useRealTimers();
});

it("hands off only moved tabs and keeps rejected drafts out of persistent storage", () => {
  const state = fixture();
  expect(acknowledgeTransfer(state, "main", { ...source, drafts: { stay: drafts.w } })).toBe(false);
  expect(acknowledgeTransfer(state, "main", { ...source, drafts })).toBe(true);
  expect(acknowledgeTransfer(state, "main", { ...source, drafts })).toBe(false);
  expect(JSON.stringify(localStorage)).not.toContain(drafts.w);
  expect(pendingHandoffs("main", "g", "a")).toEqual([]);
  expect(pendingHandoffs("browser-x", "other", "b")).toEqual(["tx"]);
  state.leases["browser-x"] = { ...target, groupId: "other", label: "browser-x" };
  expect(takeTransfer(state, "browser-x", source)).toBeNull();
  expect(takeTransfer(state, "browser-x", target)).toEqual(drafts);
  expect(takeTransfer(state, "browser-x", target)).toBeNull();
});

it("D1 uses an explicit opener between independent popup globals and expires unclaimed drafts", () => {
  vi.useFakeTimers();
  const state = fixture();
  const popup = { opener: window } as Window;
  expect(acknowledgeTransfer(state, "main", { ...source, drafts })).toBe(true);
  expect(previewMailbox({} as Window).size).toBe(0);
  expect(previewMailbox(popup).get("tx")?.drafts).toEqual(drafts);
  vi.advanceTimersByTime(30_001);
  expect(previewMailbox(popup).size).toBe(0);
});

it("rediscovers only an acknowledged, unexpired ID for the original active web tab", () => {
  vi.useFakeTimers();
  const state = fixture();
  const destination = "browser-x";
  const args = { leaseId: target.leaseId, epoch: target.epoch, groupId: "other", tabId: "w" };
  const pending = () => pendingAddressTransfer(state, destination, args);
  expect(acknowledgeTransfer(state, "main", { ...source, drafts })).toBe(true);
  expect(pending()).toBeNull();
  state.leases[destination] = { ...target, groupId: "other", label: destination };
  expect(pending()).toBeNull();
  expect(pendingHandoffs(destination, "other", target.leaseId)).toEqual(["tx"]);
  expect(pending()).toBe("tx");
  expect(pendingAddressTransfer(state, "main", args)).toBeNull();
  for (const wrong of [{ leaseId: "later" }, { epoch: 3 }, { groupId: "different" }, { tabId: "other" }]) {
    expect(pendingAddressTransfer(state, destination, { ...args, ...wrong })).toBeNull();
  }
  state.groups[destination].activeTabId = null;
  expect(pending()).toBeNull();
  state.groups[destination].activeTabId = "w";
  state.groups[destination].tabs[0].kind = "local";
  expect(pending()).toBeNull();
  state.groups[destination].tabs[0].kind = "web";
  expect(pending()).toBe("tx");
  vi.advanceTimersByTime(30_001);
  expect(pending()).toBeNull();
  expect(takeTransfer(state, destination, target)).toBeNull();
});

it("a cancelled transfer cannot publish a draft", () => {
  const state = fixture();
  stubTransferTerminals.clear();
  expect(acknowledgeTransfer(state, "main", { ...source, drafts })).toBe(false);
  expect(previewMailbox(window).size).toBe(0);
});

it("keeps newer target input and ignores a response for a remounted window", async () => {
  useBrowserStore.setState({ leaseId: "b", epoch: 2, groupId: "other", addressDrafts: { w: "new" } });
  take.mockResolvedValue(drafts);
  await receiveAddressDrafts(useBrowserStore.getState, "tx");
  expect(useBrowserStore.getState().addressDrafts.w).toBe("new");
  const pending = receiveAddressDrafts(useBrowserStore.getState, "tx");
  useBrowserStore.setState({ leaseId: "c", addressDrafts: {} });
  await pending;
  expect(useBrowserStore.getState().addressDrafts).toEqual({});
});
