import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { BrowserApplyResult } from "../ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";
import { executeBrowserCommand } from "./browserCommands";
import { readyTabs, webTab } from "./closeTestSupport";
import { resetDiscardSettlementForTests } from "./closeDiscard";

const io = vi.hoisted(() => ({ apply: vi.fn(), read: vi.fn() }));
vi.mock("../ipc/browser", async original => ({
  ...await original<typeof import("../ipc/browser")>(),
  browserApply: io.apply,
  browserSnapshot: io.read,
}));

const pages = [webTab("first", 0), webTab("second", 1)];
const state = () => useBrowserStore.getState();
const choose = (tabId: string) => executeBrowserCommand("selectTab", { source: "tab-strip", tabId });
const move = () => executeBrowserCommand("moveGroup", { source: "tab-strip" });

function deferSelect() {
  let resolve!: (value: BrowserApplyResult) => void;
  io.apply.mockReturnValueOnce(new Promise<BrowserApplyResult>(reply => { resolve = reply; }));
  return (accepted: boolean) => resolve({ accepted, revision: 6 });
}

beforeEach(() => {
  resetDiscardSettlementForTests();
  readyTabs(pages, { activeTabId: "first", revision: 5 });
  io.apply.mockReset().mockResolvedValue({ accepted: false, revision: 5 });
  io.read.mockReset().mockImplementation(async () => state().snapshot);
});
afterEach(() => resetDiscardSettlementForTests());

it("rejects an unaccepted selection and never moves the previous active tab while the decision is in flight", async () => {
  const before = state().snapshot!;
  const finish = deferSelect();
  const selecting = choose("second");
  const moving = move();
  await new Promise(resolve => setTimeout(resolve, 0));
  const early = io.apply.mock.calls.map(([input]) => input.action.type);
  io.read.mockResolvedValueOnce({ ...before, revision: 6 });
  finish(false);
  const result = await Promise.all([selecting, moving]);
  expect(early).toEqual(["select"]);
  expect(result).toEqual([false, false]);
  expect(io.apply).toHaveBeenCalledTimes(1);
  expect(state().snapshot?.group.activeTabId).toBe("first");
});

it("prepares the move only after the originally selected tab has a confirmed revision", async () => {
  const finish = deferSelect();
  const selecting = choose("second");
  const moving = move();
  await new Promise(resolve => setTimeout(resolve, 0));
  const early = io.apply.mock.calls.length;
  const before = state().snapshot!;
  useBrowserStore.setState({
    revision: 6,
    snapshot: { ...before, revision: 6, group: { ...before.group, activeTabId: "second" } },
  });
  finish(true);
  expect(await selecting).toBe(true);
  expect(await moving).toBe(false);
  expect(early).toBe(1);
  expect(io.apply).toHaveBeenNthCalledWith(2, expect.objectContaining({
    baseRevision: 6, action: expect.objectContaining({ type: "transfer.prepare", tabIds: ["first", "second"] }),
  }));
});

it("cannot dispatch a waiting transfer on a replacement mount", async () => {
  const finish = deferSelect();
  const selecting = choose("second");
  const moving = move();
  useBrowserStore.setState({ leaseId: "new", mountId: "replacement", epoch: 8 });
  finish(true);
  expect(await Promise.all([selecting, moving])).toEqual([false, false]);
  expect(io.apply).toHaveBeenCalledTimes(1);
  expect(io.read).not.toHaveBeenCalled();
});

it("advances two rapid tab shortcuts in order and never gives the first result page focus", async () => {
  const before = state().snapshot!;
  const finish = deferSelect();
  const first = executeBrowserCommand("nextTab");
  const second = executeBrowserCommand("nextTab");
  const show = (id: string, revision: number) => ({
    ...before, revision, group: { ...before.group, activeTabId: id },
  });
  io.read.mockResolvedValueOnce(show("second", 6)).mockResolvedValueOnce(show("first", 7));
  io.apply.mockResolvedValueOnce({ accepted: true, revision: 7 });
  finish(true);
  expect(await Promise.all([first, second])).toEqual([false, true]);
  expect(io.apply.mock.calls.map(([input]) => [input.action.tabId, input.baseRevision]))
    .toEqual([["second", 5], ["first", 6]]);
  expect(state().snapshot?.group.activeTabId).toBe("first");
});

it("does not erase an intervening target change or manufacture a selection after a rejected revision", async () => {
  const before = state().snapshot!;
  io.apply.mockResolvedValueOnce({ accepted: false, revision: before.revision });
  expect(await choose("second")).toBe(false);
  expect(state().snapshot).toBe(before);
  expect(io.apply).toHaveBeenCalledTimes(1);
});

it("reconciles a deferred tab when its navigation advances past the selection before the IPC reply", async () => {
  const initial = readyTabs([pages[0], { ...pages[1], phase: "deferred" }], { activeTabId: "first" });
  const finish = deferSelect();
  const selecting = choose("second");
  const loading = { ...pages[1], navId: 2, phase: "loading" as const };
  const selected = {
    ...initial, revision: 6,
    group: { ...initial.group, activeTabId: "second", tabs: [pages[0], loading] },
  };
  const loaded = { ...pages[1], navId: 2, title: "Docs" };
  const latest = { ...selected, revision: 7, group: { ...selected.group, tabs: [pages[0], loaded] } };
  io.read.mockResolvedValue(latest);
  // Core queues the tab delta first, then the group at the same revision.
  // A fast local page can complete before browser_apply returns.
  const event = { groupId: initial.group.id, epoch: state().epoch };
  state().applyBrowserChange({ ...event, kind: "tab", revision: 6, delta: loading });
  state().applyBrowserChange({ ...event, kind: "snapshot", revision: 6, delta: selected });
  state().applyBrowserChange({ ...event, kind: "tab", revision: 7, delta: loaded });
  finish(true);
  expect(await selecting).toBe(true);
  expect(state().snapshot?.group.activeTabId).toBe("second");
  expect(state().snapshot?.group.tabs[1]).toMatchObject({ phase: "ready", title: "Docs" });
  expect(io.apply).toHaveBeenCalledTimes(1);
});

it("keeps a newer full selection even when an earlier selection is accepted late", async () => {
  const finish = deferSelect();
  const selecting = choose("second");
  const later = { ...state().snapshot!, revision: 7 };
  useBrowserStore.setState({ revision: 7, snapshot: later });
  finish(true);
  expect(await selecting).toBe(false);
  expect(state().snapshot).toBe(later);
  expect(io.read).not.toHaveBeenCalled();
});

it("re-reads only the group when a newer navigation races the first snapshot reply", async () => {
  const before = state().snapshot!;
  const group = { ...before.group, activeTabId: "second" };
  const loaded = { ...pages[1], navId: 2, title: "Docs" };
  io.apply.mockResolvedValueOnce({ accepted: true, revision: 6 });
  io.read.mockImplementationOnce(async () => {
    const event = { groupId: group.id, epoch: state().epoch, kind: "tab" };
    state().applyBrowserChange({ ...event, revision: 6, delta: { ...loaded, phase: "loading" } });
    state().applyBrowserChange({ ...event, revision: 7, delta: loaded });
    return { ...before, group, revision: 6 };
  }).mockResolvedValueOnce({ ...before, revision: 7, group: { ...group, tabs: [pages[0], loaded] } });
  expect(await choose("second")).toBe(true);
  expect(state().snapshot?.group.activeTabId).toBe("second");
  expect(state().snapshot?.group.tabs[1]).toEqual(loaded);
  expect(io.apply).toHaveBeenCalledTimes(1);
  expect(io.read).toHaveBeenCalledTimes(2);
});
