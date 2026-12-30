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
const actions = () => commands().filter((op) => op.type === "retainedIndexV4").map((op) => op.action);
const id = (key: string) => screen.getByTestId("fleet-index-v4-" + key);
const query = (key: string) => screen.queryByTestId("fleet-index-v4-" + key);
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

async function launch(query = "&retainedIndexV4=1") {
  window.history.replaceState({}, "", fixture + query);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-staging-open");
}

async function open(query?: string) {
  await launch(query);
  await click("open");
  expect(id("cancel")).toHaveFocus();
  expect(id("inspect")).toBeDisabled();
}

async function inspect(n = 5) {
  select(n);
  await click("inspect");
  expect(id("cancel")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("compare")).toBeDisabled();
  expect(query("report")).toBeNull();
}

async function compare(n = 5) {
  await inspect(n);
  await click("consent");
  await click("compare");
}

const range = (value: string) => fireEvent.change(id("range"), { target: { value } });

it("adds no compressed entry point to a v2 or v3-only client", async () => {
  await launch("&retainedIndexV3=1");
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-staging-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-index-v3-open")).toBeEnabled();
  expect(actions()).toEqual([]);
});

it("preserves the v3 review while binding one separate v4 record to all original ordered entries", async () => {
  await open("&retainedIndexV3=1&retainedIndexV4=1");
  for (const key of ["checkout", "retained", "staging", "index-v3"]) {
    expect(screen.getByTestId("fleet-" + key + "-open")).toBeDisabled();
  }
  expect(id("modal")).toHaveTextContent("Git v4 staging evidence");
  await compare();
  expect(id("source")).toHaveTextContent("T-145");
  expect(id("evidence")).toHaveTextContent("Cleanup is blocked");
  expect(id("ordinary")).toHaveTextContent("Same bytes and executable flag · 2");
  expect(id("skipped")).toHaveTextContent("Different content only · 1");
  expect(id("uncovered")).toHaveTextContent("1 present on disk · 1 absent");
  expect(id("details")).toHaveTextContent("Individual comparisons · 8 entries");
  expect(id("items").children).toHaveLength(8);
  expect(id("items")).toHaveTextContent("1 · Ordinary · Content and mode match");
  expect(id("items")).toHaveTextContent("4 · Skip-worktree · Content differs");
  expect(id("items")).toHaveTextContent("5 · Skip-worktree · Staged copy only");
  expect(id("items")).toHaveTextContent("6 · Intent to add · Present on disk, no staged content");
  expect(id("items")).toHaveTextContent("7 · Intent to add · Absent on disk, no staged content");
  expect(id("items")).toHaveTextContent("8 · Disk only · No index entry");
  expect(id("cancel")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("save")).toBeDisabled();
  await click("consent");
  expect(id("save")).toBeEnabled();
  range("6");
  expect(id("save")).toBeDisabled();
  expect(id("consent")).not.toBeChecked();
  expect(id("items").children).toHaveLength(2);
  expect(id("items")).toHaveTextContent("8 · Disk only · No index entry");
  range("0");
  expect(id("items").children).toHaveLength(6);
  expect(id("items")).not.toHaveTextContent("Disk only");
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare"]);
  range("-1");
  await click("consent");
  await click("save");
  expect(query("modal")).toBeNull();
  expect(id("receipt")).toHaveTextContent("Local observation saved for T-145");
  expect(id("open")).toHaveFocus();
  expect(screen.getByTestId("fleet-index-v3-open")).toBeEnabled();
  const [first, compareAction, decision] = actions();
  expect(decision.type).toBe("keep");
  expect(decision.worktreeId).toBe(first.worktreeId);
  expect(decision.review).not.toBe(compareAction.review);
  const protectedRows = commands().at(-1).reviewedEntries;
  expect(protectedRows).toHaveLength(8);
  expect(protectedRows[7]).toEqual({ position: 8, role: "disk", state: "diskOnly" });
  for (const command of commands()) {
    expect(["list", "retainedIndexV4"]).toContain(command.type);
    if (command.type === "retainedIndexV4") expect(command.subscriptionId).toBe(fleet.getState().subscriptionId);
    if (command.action?.type !== "keep") expect(command.reviewedEntries).toBeUndefined();
  }
  await click("open");
  await compare();
  expect(id("history")).toHaveTextContent("matches the one saved here");
  expect(query("save")).toBeNull();
});

it("distinguishes an absent original from an unsupported encoding and a changed earlier observation", async () => {
  await open();
  await compare(6);
  expect(id("original")).toHaveTextContent("original staging state is unknown");
  expect(id("history")).toHaveTextContent("exact original v4 index");
  expect(query("save")).toBeNull();
  await click("back");
  await compare(8);
  expect(id("block")).toHaveTextContent("Cannot verify this Git v4 index");
  expect(query("details")).toBeNull();
  act(() => setLocale("zh-CN"));
  await compare(7);
  expect(id("original")).toHaveTextContent("与原暂存记录不同");
  expect(id("details")).toHaveTextContent("逐项核对 · 8 项");
  expect(id("items")).toHaveTextContent("第 4 项 · 跳过工作区检查 · 内容不同");
  expect(id("items")).toHaveTextContent("第 7 项 · 意向添加 · 磁盘缺失，无暂存内容");
  expect(query("save")).toBeNull();
  await click("back");
  await click("next");
  await compare(1);
  expect(id("history")).toHaveTextContent("原记录保持不变");
  expect(query("save")).toBeNull();
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});

it("after a lost response reopens only the v4 evidence and never attempts another write", async () => {
  await open("&retainedIndexV4=1&indexLoss=1");
  await compare();
  await click("consent");
  await click("save");
  expect(id("error")).toHaveTextContent("Could not confirm");
  expect(query("receipt")).toBeNull();
  await click("open");
  await compare();
  expect(id("history")).toHaveTextContent("matches the one saved here");
  expect(query("save")).toBeNull();
  expect(actions().filter((a) => a.type === "keep")).toHaveLength(1);
});

it("withdraws the original decision on capability loss, then removes new evidence on a Vault transition", async () => {
  await open();
  await compare();
  const original = fleet.getState().capabilities;
  const subscription = fleet.getState().subscriptionId;
  act(() => fleet.setState({ capabilities: original.filter((c) => c !== "worktree.retainedIndex") }));
  expect(query("open")).toBeNull();
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(commands().at(-1).subscriptionId).toBe(subscription);
  act(() => fleet.setState({ capabilities: original }));
  await click("open");
  await compare();
  await click("consent");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("details")).toBeNull();
  expect(query("source")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});

it("lets the original reader cancel in flight and rejects late details and stale owner approvals", async () => {
  await open();
  await inspect();
  await click("consent");
  let release!: () => void;
  const pending = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (command, args) => {
    await pending;
    return invokeOrchestration(command, args);
  });
  await click("compare");
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: actions()[1].review });
  await act(async () => release());
  expect(query("details")).toBeNull();
  expect(id("open")).toHaveFocus();
  await click("open");
  await compare();
  const sub = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(commands().at(-1).subscriptionId).toBe(sub);
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});

it("lets a comparison expire and never uses the initial consent to save an expired observation", async () => {
  await open();
  vi.useFakeTimers();
  await compare();
  await click("consent");
  act(() => { vi.advanceTimersByTime(61000); });
  expect(id("expired")).toBeVisible();
  expect(id("save")).toBeDisabled();
  expect(id("consent")).not.toBeChecked();
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});
