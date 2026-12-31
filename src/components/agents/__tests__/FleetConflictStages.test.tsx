import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1";
const url = location.href;
const locale = getLocale();
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_artifact_retirement")
  .map(([, args]) => args.request.command.operation);
const actions = () => commands().filter((op) => op.type === "retainedConflicts").map((op) => op.action);
const id = (key: string) => screen.getByTestId("fleet-conflict-" + key);
const query = (key: string) => screen.queryByTestId("fleet-conflict-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (n: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[n].value,
} });

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function launch(query = "&retainedConflicts=1&retainedIndexV3=1&retainedIndexV4=1&stageRecovery=1") {
  window.history.replaceState({}, "", fixture + query);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-staging-open");
}

async function open(query?: string) {
  await launch(query);
  await click("open");
  expect(id("dialog-cancel")).toHaveFocus();
  expect(id("inspect")).toBeDisabled();
}

async function inspect(n = 5) {
  select(n);
  await click("inspect");
  expect(id("dialog-cancel")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("dialog-confirm")).toBeDisabled();
  expect(query("report")).toBeNull();
}

async function compare(n = 5) {
  await inspect(n);
  await click("consent");
  await click("dialog-confirm");
}

it("requires its independent main capability and never derives it from existing staging or recovery rights", async () => {
  await launch("&retainedIndexV3=1&retainedIndexV4=1&stageRecovery=1");
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-staging-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-index-v4-open")).toBeEnabled();
  expect(actions()).toEqual([]);
});

it("binds the private original inspection, shares one approval slot and distinguishes sides from a missing disk file", async () => {
  await open();
  for (const entry of ["checkout", "retained", "staging", "index-v3", "index-v4", "stage-copy"]) {
    expect(screen.getByTestId("fleet-" + entry + "-open")).toBeDisabled();
  }
  await inspect();
  expect(id("source")).toHaveTextContent("T-145");
  expect(id("source")).toHaveTextContent("/disposable/trees/run-billing-1/d-05");
  expect(id("origin")).toHaveTextContent("Git v4 · 12 index entries · 4 conflicted paths · 7 distinct conflict blobs");
  expect(id("origin")).toHaveTextContent("AUTO_MERGE");
  expect(id("limits")).toHaveTextContent("16 KiB compressed");
  expect(actions().map((v) => v.type)).toEqual(["inspect"]);
  await click("consent");
  await click("dialog-confirm");
  expect(id("dialog-cancel")).toHaveFocus();
  expect(id("report")).toHaveTextContent("6 disk files · 1024 bytes · Missing working files at conflict paths · 1");
  expect(id("entries")).toHaveTextContent("1 · All three stages");
  expect(id("entries")).toHaveTextContent("2 · Both sides added a file");
  expect(id("entries")).toHaveTextContent("3 · Ours is absent");
  expect(id("entries")).toHaveTextContent("4 · Theirs is absent");
  expect(id("entries")).toHaveTextContent("No entry at this stage");
  expect(id("entries")).toHaveTextContent("Stage present, working file missing");
  expect(id("entries")).not.toHaveTextContent("/disposable");
  expect(query("dialog-confirm")).toBeNull();
  expect(query("consent")).toBeNull();
  expect(id("preserve")).toHaveTextContent("no resolution or permission to clean up");
  const command = actions().at(-1);
  expect(command).toEqual({ type: "compare", review: expect.any(String), confirmed: true, worktreeId: "wt-d-05" });
  expect(JSON.stringify(fleet.getState())).not.toContain("/disposable/trees/");
  await click("dialog-cancel");
  expect(id("open")).toHaveFocus();
  expect(query("source")).toBeNull();
  expect(actions().map((v) => v.type)).toEqual(["inspect", "compare"]);
});

it("paginates an already verified receipt without additional IPC and preserves ordinary, hidden and intent roles", async () => {
  await open();
  await compare();
  const calls = commands().length;
  fireEvent.change(id("range"), { target: { value: "4" } });
  expect(id("entries")).toHaveTextContent("5 · Ordinary");
  expect(id("entries")).toHaveTextContent("6 · Skip-worktree · Content differs");
  expect(id("entries")).toHaveTextContent("7 · Intent to add · Present on disk, no staged content");
  expect(id("entries")).toHaveTextContent("8 · Disk only · No index entry");
  expect(id("entries")).not.toHaveTextContent("No entry at this stage");
  act(() => setLocale("zh-CN"));
  expect(id("entries")).toHaveTextContent("在磁盘，无暂存内容");
  fireEvent.change(id("range"), { target: { value: "0" } });
  expect(id("entries")).toHaveTextContent("本侧未保留");
  expect(id("entries")).toHaveTextContent("阶段存在，工作文件缺失");
  expect(commands()).toHaveLength(calls);
  await click("back");
  expect(query("report")).toBeNull();
  await compare(9);
  expect(id("origin")).toHaveTextContent("Git v3");
  await click("back");
  await click("next");
  expect(id("inspect")).toBeDisabled();
  await compare(1);
  expect(id("origin")).toHaveTextContent("Git v2");
  expect(actions().some((v) => v.type === "keep")).toBe(false);
});

it("identifies missing originals, changed identities and unsupported formats without leaking earlier details", async () => {
  await open();
  select(6);
  await click("inspect");
  expect(id("block")).toHaveTextContent("An unresolved flag alone is insufficient");
  expect(query("source")).toBeNull();
  await compare(7);
  expect(id("block")).toHaveTextContent("no longer matches the original evidence");
  expect(query("report")).toBeNull();
  await compare(8);
  expect(id("block")).toHaveTextContent("Do not rewrite the index");
  expect(query("source")).toBeNull();
  expect(actions().filter((v) => v.type === "compare")).toHaveLength(2);
  await compare();
  expect(query("block")).toBeNull();
  expect(id("report")).toBeVisible();
});

it("keeps the original operation separate during composition, Escape, back and subscription turnover", async () => {
  await open();
  await inspect();
  await click("consent");
  fireEvent.keyDown(id("dialog-cancel"), { key: "Escape", keyCode: 229 });
  expect(id("dialog")).toBeVisible();
  expect(actions().map((v) => v.type)).toEqual(["inspect"]);
  await click("back");
  expect(actions().at(-1).type).toBe("dismiss");
  await inspect();
  fireEvent.keyDown(id("dialog-cancel"), { key: "Escape" });
  await act(async () => {});
  expect(query("dialog")).toBeNull();
  expect(id("open")).toHaveFocus();
  await click("open");
  await inspect();
  const owner = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(query("dialog")).toBeNull();
  expect(commands().at(-1).subscriptionId).toBe(owner);
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((v) => v.type === "compare")).toBe(false);
});

it("discards all grouped evidence on a vault transition", async () => {
  await open();
  await compare();
  expect(id("report")).toBeVisible();
  act(() => vault.setState({ transitionPending: true }));
  expect(query("dialog")).toBeNull();
  expect(query("report")).toBeNull();
  expect(query("open")).toBeNull();
  expect(screen.queryByText(/disposable\/trees/)).toBeNull();
});

it("stops an unconfirmed read when one prerequisite capability disappears", async () => {
  await open();
  await inspect();
  await click("consent");
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "worktree.retainedIndex") }));
  expect(query("open")).toBeNull();
  expect(query("dialog")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
});

it("expires both the original consent and an already completed projection", async () => {
  await open();
  vi.useFakeTimers();
  await inspect(10);
  await click("consent");
  act(() => { vi.advanceTimersByTime(3000); });
  expect(id("expired")).toBeVisible();
  expect(query("source")).toBeNull();
  expect(id("dialog-confirm")).toBeDisabled();
  await click("back");
  await compare();
  expect(id("report")).toBeVisible();
  act(() => { vi.advanceTimersByTime(61000); });
  expect(id("expired")).toBeVisible();
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
});

it("cancels an active comparison and ignores its delayed reply", async () => {
  await open();
  await inspect();
  await click("consent");
  let resume!: () => void;
  const pending = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await pending;
    return invokeOrchestration(cmd, args);
  });
  await click("dialog-confirm");
  expect(id("dialog-cancel")).toBeEnabled();
  await click("dialog-cancel");
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: actions()[1].review });
  await act(async () => resume());
  expect(query("dialog")).toBeNull();
  expect(query("report")).toBeNull();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
});

it("never accepts or displays a filename added to a stage projection", async () => {
  await open("&retainedConflicts=1&conflictsUnsafe=1");
  await compare();
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("dialog")).toBeNull();
  expect(screen.queryByText(/withheld\.txt/)).toBeNull();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
});

it("requires a fresh disclosure after a lost response without replaying the comparison", async () => {
  await open("&retainedConflicts=1&conflictsLost=1");
  await compare();
  expect(id("error")).toHaveTextContent("No changes were authorized");
  expect(query("dialog")).toBeNull();
  await click("open");
  await inspect();
  expect(id("consent")).not.toBeChecked();
  expect(actions().filter((v) => v.type === "compare")).toHaveLength(1);
});

it.each([
  ["cherryPick", "single cherry-pick marker", "单次拣选标记"],
  ["cherryPickAuto", "single cherry-pick marker", "单次拣选标记"],
  ["revert", "single revert marker", "单次还原标记"],
  ["revertAuto", "single revert marker", "单次还原标记"],
])("requires separate consent for the original %s and never continues Git", async (marker, english, chinese) => {
  await open("&retainedConflicts=1&replayMarker=" + marker);
  await inspect();
  expect(id("origin")).toHaveTextContent(english);
  expect(id("origin")).toHaveTextContent("cannot continue or abort");
  expect(id("origin").textContent?.includes("AUTO_MERGE")).toBe(marker.endsWith("Auto"));
  if (marker.startsWith("revert")) expect(id("origin")).toHaveTextContent("reverse change");
  act(() => setLocale("zh-CN"));
  expect(id("origin")).toHaveTextContent(chinese);
  expect(id("dialog-confirm")).toBeDisabled();
  await click("consent");
  await click("dialog-confirm");
  expect(id("entries")).toHaveTextContent("阶段存在，工作文件缺失");
  expect(query("dialog-confirm")).toBeNull();
  await click("dialog-cancel");
  expect(id("open")).toHaveFocus();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare"]);
});

it("refuses an operation change before exposing any staged entry or reusing the first consent", async () => {
  await open("&retainedConflicts=1&replayMarker=cherryPick&replayChanged=1");
  await compare();
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("entries")).toBeNull();
  expect(query("dialog")).toBeNull();
  await click("open");
  await inspect();
  expect(id("origin")).toHaveTextContent("single cherry-pick");
  expect(id("consent")).not.toBeChecked();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare", "dismiss", "inspect"]);
  expect(actions()[2]).toEqual({ type: "dismiss", review: actions()[1].review });
});

it.each(["multiMerge", "multiMergeAuto"])("shows the ordered %s count without assigning branches to stages", async (mode) => {
  await open("&retainedConflicts=1&replayMarker=" + mode);
  await inspect();
  expect(id("heads")).toHaveTextContent("Incoming heads · 3");
  expect(id("heads")).toHaveTextContent("cannot identify which incoming branch");
  expect(id("origin").textContent?.includes("AUTO_MERGE")).toBe(mode.endsWith("Auto"));
  expect(id("dialog-confirm")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(id("heads")).toHaveTextContent("合并目标 · 3 个");
  expect(id("origin")).toHaveTextContent("原始顺序");
  await click("consent");
  await click("dialog-confirm");
  expect(id("entries")).toHaveTextContent("阶段存在，工作文件缺失");
  expect(id("heads")).toHaveTextContent("合并目标 · 3 个");
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare"]);
  await click("dialog-cancel");
  expect(id("open")).toHaveFocus();
});

it("discards the complete report and all votes if one incoming head disappears", async () => {
  await open("&retainedConflicts=1&replayMarker=multiMerge&mergeChanged=1");
  await compare();
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("entries")).toBeNull();
  await click("open");
  await inspect();
  expect(id("consent")).not.toBeChecked();
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare", "dismiss", "inspect"]);
  expect(actions()[2].review).toBe(actions()[1].review);
});
