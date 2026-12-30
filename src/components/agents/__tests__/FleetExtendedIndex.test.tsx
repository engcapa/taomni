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
const actions = () => commands().filter((op) => op.type === "retainedIndexV3").map((op) => op.action);
const id = (key: string) => screen.getByTestId("fleet-index-v3-" + key);
const query = (key: string) => screen.queryByTestId("fleet-index-v3-" + key);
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

async function launch(query = "&retainedIndexV3=1") {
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

it("requires a separate v3 capability and never broadens the ordinary index button", async () => {
  await launch("");
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-staging-open")).toBeEnabled();
  expect(actions()).toEqual([]);
});

it("separates ordinary entries, hidden working files and intent placeholders before a second approval", async () => {
  await open();
  for (const control of ["checkout", "retained", "staging"]) expect(screen.getByTestId("fleet-" + control + "-open")).toBeDisabled();
  await inspect();
  expect(id("source")).toHaveTextContent("/disposable/trees/run-billing-1/d-05");
  expect(id("source")).toHaveTextContent("T-145");
  expect(id("evidence")).toHaveTextContent("Cleanup is blocked");
  expect(id("modal")).toHaveTextContent("128 KiB");
  await click("consent");
  await click("compare");
  expect(id("original")).toHaveTextContent("match the record from publication");
  expect(id("ordinary")).toHaveTextContent("Same bytes and executable flag · 2");
  expect(id("skipped")).toHaveTextContent("Different content only · 1");
  expect(id("skipped")).toHaveTextContent("Only in the index · 1");
  expect(id("uncovered")).toHaveTextContent("1 present on disk · 1 absent");
  expect(id("uncovered")).toHaveTextContent("matching bytes at the same location on disk · 2");
  expect(id("report")).toHaveTextContent("Cleanup remains blocked");
  expect(id("consent")).not.toBeChecked();
  expect(id("save")).toBeDisabled();
  expect(id("cancel")).toHaveFocus();
  expect(actions().map((action) => action.type)).toEqual(["inspect", "compare"]);
  await click("consent");
  await click("save");
  expect(query("modal")).toBeNull();
  expect(id("receipt")).toHaveTextContent("Local observation saved for T-145");
  expect(id("open")).toHaveFocus();
  const [first, second, third] = actions();
  expect(first.worktreeId).toEqual(second.worktreeId);
  expect(third.worktreeId).toEqual(second.worktreeId);
  expect(third.type).toEqual("keep");
  expect(third.review).not.toEqual(second.review);
  for (const op of commands()) {
    expect(["list", "retainedIndexV3"]).toContain(op.type);
    if (op.type === "retainedIndexV3") expect(op.subscriptionId).toBe(fleet.getState().subscriptionId);
  }
  await click("open");
  await compare();
  expect(id("evidence")).toHaveTextContent("Previous local observation");
  expect(id("history")).toHaveTextContent("matches the one saved here");
  expect(query("save")).toBeNull();
  expect(query("consent")).toBeNull();
});

it("withholds saving for missing or changed evidence, unsupported flags and paged prior observations", async () => {
  await open();
  select(3);
  await click("inspect");
  expect(id("block")).toHaveTextContent("missing or unreadable");
  await compare(6);
  expect(id("original")).toHaveTextContent("original staging state is unknown");
  expect(id("history")).toHaveTextContent("Saving requires the exact original");
  expect(query("save")).toBeNull();
  await click("back");
  await compare(8);
  expect(id("block")).toHaveTextContent("unsupported flags or extensions");
  expect(query("source")).toBeNull();
  act(() => setLocale("zh-CN"));
  await compare(7);
  expect(id("skipped")).toHaveTextContent("标记为跳过工作区的文件");
  expect(id("uncovered")).toHaveTextContent("意向添加仅记录名称");
  expect(id("original")).toHaveTextContent("与原暂存记录不同");
  expect(query("save")).toBeNull();
  await click("back");
  await click("next");
  await compare(1);
  expect(id("history")).toHaveTextContent("原记录保持不变");
  expect(query("save")).toBeNull();
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});

it("reconciles a lost receipt only by reopening the original check and never repeats the write", async () => {
  await open("&retainedIndexV3=1&indexLoss=1");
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

it("dismisses only the original v3 decision on back, cancel and subscription replacement", async () => {
  await open();
  await inspect();
  await click("back");
  const first = actions().at(-1);
  expect(first.type).toBe("dismiss");
  await compare();
  await click("consent");
  await click("cancel");
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().at(-1).review).not.toBe(first.review);
  expect(id("open")).toHaveFocus();
  await click("open");
  await compare();
  const previous = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replaced" }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(commands().at(-1).subscriptionId).toBe(previous);
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});

it("drops the second consent on Vault transition and never shows old paths to a new owner", async () => {
  await open();
  await compare();
  await click("consent");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((a) => a.type === "keep")).toBe(false);
  expect(screen.queryByText(/disposable\/trees/)).toBeNull();
});

it("removes the v3 review when even one original permission disappears", async () => {
  await open();
  await compare();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "worktree.retainedIndex") }));
  expect(query("open")).toBeNull();
  expect(query("report")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((a) => a.type === "keep")).toBe(false);
});

it("never displays a delayed comparison after cancellation or submits another decision", async () => {
  await open();
  await inspect();
  await click("consent");
  let resume!: () => void;
  const waiting = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await waiting;
    return invokeOrchestration(cmd, args);
  });
  await click("compare");
  expect(id("compare")).toBeDisabled();
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: actions()[1].review });
  await act(async () => resume());
  expect(query("report")).toBeNull();
  expect(query("modal")).toBeNull();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
});

it("expires the second decision without retaining the initially selected state", async () => {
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

it("clears all details on an invalidated source and returns focus to the v3 opener", async () => {
  await open();
  await compare(9);
  expect(id("error")).toHaveTextContent("original approval or evidence changed");
  expect(query("report")).toBeNull();
  expect(query("source")).toBeNull();
  expect(id("open")).toHaveFocus();
});
