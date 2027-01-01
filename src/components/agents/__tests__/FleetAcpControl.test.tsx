import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { acpView } from "../../../lib/orchestration/acpControl";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { acpFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_acp_background";
const request = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const report = () => acpFixture({ request }, request.generation);
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === command);
const control = (name: string) => screen.getByTestId("fleet-acp-" + name);
const query = (name: string) => screen.queryByTestId("fleet-acp-" + name);

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-background");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked" });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-acp-inspect");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function read() {
  fireEvent.click(control("inspect"));
  await screen.findByTestId("fleet-acp-choice");
}

async function choose(ordinal: string) {
  fireEvent.change(control("choice"), { target: { value: ordinal } });
  control("cancel").focus();
  fireEvent.click(control("cancel"));
  return screen.findByTestId("confirm-dialog-message");
}

async function submit() {
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
}

function receipt(ordinal: number, kind: string, status: string) {
  return { ...request, ordinal, kind, status, review: report().review, operationId: "10000000-0000-4000-8000-000000000003" };
}

it("uses separate main-window inspection and a cancellable decision with stable keyboard return", async () => {
  expect(calls()).toHaveLength(0);
  expect(query("cancel")).toBeNull();
  await read();
  expect(calls()[0][1]).toEqual({ request });
  expect(control("cancel")).toBeDisabled();
  expect(screen.getByRole("option", { name: /Terminal #4/ })).toBeDisabled();
  expect(await choose("3")).toHaveTextContent("Tool call #3 in child session #2");
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(control("cancel")).toHaveFocus();
  expect(calls()).toHaveLength(1);
  expect(await choose("2")).toHaveTextContent("foreground work in Child session #2");
  await submit();
  expect(control("notice")).toHaveTextContent("Cancellation could not be confirmed");
  expect(calls().at(-1)?.[1]).toEqual({ request: { ...request, answer: {
    review: report().review, ordinal: 2, confirmed: true,
  } } });
  expect(query("choice")).toBeNull();
  expect(control("inspect")).toHaveFocus();
  expect(control("background")).toHaveTextContent("execution slot remains in use");
  expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(query("inspect")).toBeNull();
  expect(query("notice")).toBeNull();
});

it("does not confuse request acknowledgement with child notification or completion", async () => {
  for (const [ordinal, kind, status] of [[1, "terminal", "accepted"], [2, "subagent", "sent"], [3, "toolCall", "accepted"]] as const) {
    await read();
    await choose(String(ordinal));
    invoke.mockResolvedValueOnce(receipt(ordinal, kind, status));
    await submit();
    expect(control("notice")).toHaveTextContent(status === "sent" ? "sent to the child session" : "accepted the cancellation");
    expect(control("notice")).toHaveTextContent("may still be running");
    expect(control("background")).toHaveTextContent("execution slot remains in use");
    expect(query("cancel")).toBeNull();
  }
  act(() => setLocale("zh-CN"));
  expect(control("notice")).toHaveTextContent("仍在运行");
});

it("rejects stale, mismatched, unknown and fabricated cancellation outcomes", async () => {
  for (const change of [
    { generation: "other" }, { dispatchId: "other" }, { taskId: "other" }, { kind: "subagent" },
    { status: "sent" }, { ordinal: 3 }, { review: "other" }, { operationId: "bad" }, { status: "completed" },
    { terminalId: "should-never-display" },
  ]) {
    await read();
    await choose("1");
    invoke.mockResolvedValueOnce({ ...receipt(1, "terminal", "accepted"), ...change });
    await submit();
    expect(control("notice")).toHaveTextContent("could not be confirmed");
    expect(control("notice")).not.toHaveTextContent("should-never-display");
  }
});

it("blocks stale and out-of-context responses before displaying a target", async () => {
  const fixture = report();
  const item = fixture.items[0];
  for (const change of [
    { taskId: "T-142" }, { dispatchId: "disp-142" }, { review: "not-a-token" },
    { expiresAtMs: Date.now() + 240_000 }, { items: [item, item] }, { items: [{ ...item, ordinal: 5000 }] },
    { items: [{ ...item, native: "sensitive" }] }, { items: [{ ...item, kind: "other" }] },
    { items: [{ ...item, parent: 1 }] }, { items: [{ ...item, attempted: "yes" }] },
    { items: [{ ...item, kind: "subagent", parent: 2 }, { ...item, kind: "subagent", ordinal: 2, parent: 1 }] },
  ]) {
    expect(acpView({ ...fixture, ...change }, request)).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...fixture, items: [{ ...item, terminalId: "hidden" }] });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("notice")).toHaveTextContent("could not be verified");
  expect(query("choice")).toBeNull();
  invoke.mockResolvedValueOnce({ ...fixture, expiresAtMs: 1 });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(screen.getByText(/list expired/)).toBeVisible();
  expect(query("choice")).toBeNull();
  invoke.mockResolvedValueOnce({ ...fixture, items: [] });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(screen.getByText(/No current background item/)).toBeVisible();
  expect(query("choice")).toBeNull();
});

it("rechecks authority after dialog confirmation, revocation and selection changes", async () => {
  await read();
  await choose("1");
  const first = screen.getByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("inspect")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(first); });
  expect(calls()).toHaveLength(1);
  act(() => vault.setState({ transitionPending: false, securityEpoch: 3 }));
  expect(query("inspect")).toBeNull();
  await screen.findByTestId("fleet-acp-inspect");
  await read();
  await choose("2");
  const second = screen.getByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(second); });
  expect(query("inspect")).toBeNull();
  expect(calls()).toHaveLength(2);
  act(() => fleet.setState({ windowLabel: "main" }));
  await read();
  await choose("1");
  const third = screen.getByTestId("confirm-dialog-confirm");
  act(() => fleet.setState({ capabilities: [] }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(third); });
  expect(calls()).toHaveLength(3);
  expect(query("inspect")).toBeNull();
});

it("uses the shared keyboard combobox for long lists and skips unavailable choices", async () => {
  const items = Array.from({ length: 14 }, (_, i) => ({ kind: "terminal", ordinal: i + 1, parent: 0, attempted: i === 13 }));
  invoke.mockResolvedValueOnce({ ...report(), items });
  await read();
  const choice = control("choice");
  choice.focus();
  fireEvent.keyDown(choice, { key: "End" });
  expect(choice).toHaveAttribute("aria-expanded", "true");
  fireEvent.keyDown(choice, { key: "Enter" });
  expect(choice).toHaveAttribute("data-value", "13");
  expect(choice).toHaveFocus();
  expect(control("cancel")).toBeEnabled();
});

function recover(acpRecovery: "reconnecting" | "reconnected" | "unverified") {
  act(() => fleet.setState((s) => ({
    tasks: s.tasks.map((task) => task.id === request.taskId ? { ...task, acpRecovery } : task),
  })));
}

it("drops an old cancellation dialog even when a reconnect snapshot skips the transition and counts match", async () => {
  await read();
  await choose("1");
  const prior = screen.getByTestId("confirm-dialog-confirm");
  expect(query("background-recovered")).toBeNull();
  recover("reconnected");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(query("choice")).toBeNull();
  expect(control("background-recovered")).toHaveTextContent("check the cancellation options again");
  await act(async () => { fireEvent.click(prior); });
  expect(calls()).toHaveLength(1);
  await read();
  expect(calls()).toHaveLength(2);
  expect(control("cancel")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(control("background-recovered")).toHaveTextContent("重连后，请重新查看可取消的工作");
});

it("ignores the old inspection response after a handover and keeps unverified controls hidden", async () => {
  let finish!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(control("inspect"));
  expect(control("inspect")).toBeDisabled();
  recover("reconnecting");
  expect(query("inspect")).toBeNull();
  recover("reconnected");
  await act(async () => { finish(report()); });
  expect(query("choice")).toBeNull();
  expect(control("inspect")).toBeEnabled();
  recover("unverified");
  expect(query("inspect")).toBeNull();
  expect(query("background-recovered")).toBeNull();
  expect(calls()).toHaveLength(1);
});

const finished = { reported: true, terminals: 2, toolCalls: 1, subagents: 1, other: 0 };
function mixed(history = finished) {
  act(() => fleet.setState((s) => ({
    acpV2Peer: { ...s.acpV2Peer!, activeResume: true as const, backgroundResume: true as const, backgroundHistoryResume: true as const,
      peerRef: "6".repeat(64) },
    tasks: s.tasks.map((task) => task.id === request.taskId ? {
      ...task, acpRecovery: "reconnected" as const, acpRecoveredHistory: history,
      acpBackground: { reported: true, terminals: 1, toolCalls: 1, subagents: 1, other: 0 },
    } : task),
  })));
}

function liveOnly() {
  return { ...report(), items: [
    { kind: "terminal", ordinal: 1, parent: 0, attempted: false },
    { kind: "toolCall", ordinal: 2, parent: 0, attempted: false },
    { kind: "subagent", ordinal: 3, parent: 0, attempted: false },
  ] };
}

it("shows closed counts separately and only exposes the fresh direct controls", async () => {
  mixed();
  expect(control("background-history")).toHaveTextContent("Already finished at reconnection · Terminals 2");
  expect(control("background-recovered")).toHaveTextContent("execution slot stays reserved");
  expect(query("choice")).toBeNull();
  invoke.mockResolvedValueOnce(liveOnly());
  await read();
  expect(screen.getByRole("option", { name: "Tool call #2" })).toBeEnabled();
  expect(screen.queryByRole("option", { name: /Terminal #4/ })).toBeNull();
  expect(control("cancel")).toBeDisabled();
  await choose("1");
  const prior = screen.getByTestId("confirm-dialog-confirm");
  mixed({ ...finished, terminals: 3 });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(query("choice")).toBeNull();
  await act(async () => { fireEvent.click(prior); });
  expect(calls()).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  expect(control("background-history")).toHaveTextContent("重连时已结束 · 终端 3");
  expect(control("background-history")).toHaveTextContent("仍在运行的工作");
});

it("rejects unknown, oversized and ambiguous history even if the live list is unchanged", () => {
  for (const change of [
    { terminals: 30 }, { terminals: -1 }, { terminals: 1.5 }, { other: 1 }, { reported: false },
    { terminals: 0, toolCalls: 0, subagents: 0 }, { sessionId: "private-child" },
  ]) {
    mixed({ ...finished, ...change });
    expect(query("background-history")).toBeNull();
    expect(query("background-recovered")).toBeNull();
    expect(query("inspect")).toBeNull();
    expect(screen.queryByText(/private-child/)).toBeNull();
  }
});

it("refuses a nested or wrong-sized post-reconnect inspection, then permits a clean recheck", async () => {
  mixed();
  const { items } = liveOnly();
  for (const invalid of [
    items.slice(1), [...items.slice(0, 2), { ...items[2], kind: "terminal" }],
    [...items.slice(0, 2), { ...items[2], parent: 1 }],
    [...items.slice(0, 2), { ...items[2], ordinal: 33 }],
  ]) {
    invoke.mockResolvedValueOnce({ ...liveOnly(), items: invalid });
    await act(async () => { fireEvent.click(control("inspect")); });
    expect(control("notice")).toBeInTheDocument();
    expect(query("choice")).toBeNull();
  }
  invoke.mockResolvedValueOnce(liveOnly());
  await read();
  expect(control("cancel")).toBeDisabled();
  act(() => fleet.setState({ acpV2Peer: null }));
  expect(query("choice")).toBeNull();
  expect(query("inspect")).toBeNull();
});

const rootCounts = { reported: true, terminals: 1, toolCalls: 1, subagents: 1, other: 0 };
const treeCounts = { ...rootCounts, terminals: 2, toolCalls: 2, subagents: 2 };
function treeTask(levels = 2) {
  act(() => fleet.setState((s) => ({
    acpV2Peer: { name: "tree", version: "1", peerRef: "5".repeat(64),
      activeResume: true as const, backgroundResume: true as const, backgroundTreeResume: true as const },
    tasks: s.tasks.map((task) => task.id === request.taskId ? {
      ...task, acpRecovery: "reconnected" as const, acpBackground: rootCounts,
      acpRecoveredTree: { version: 1 as const, levels, root: rootCounts, total: treeCounts },
    } : task),
  })));
}

function treeReview() {
  const nodes = [
    { ordinal: 1, kind: "terminal", parent: 0, mode: "ready" },
    { ordinal: 2, kind: "toolCall", parent: 0, mode: "ready" },
    { ordinal: 3, kind: "subagent", parent: 0, mode: "ready" },
    { ordinal: 4, kind: "subagent", parent: 3, mode: "waiting" },
    { ordinal: 5, kind: "terminal", parent: 4, mode: "ready" },
    { ordinal: 6, kind: "toolCall", parent: 4, mode: "ready" },
  ];
  return { ...report(), tree: { version: 1, nodes }, items: nodes.filter((n) => n.mode === "ready")
    .map(({ kind, ordinal, parent }) => ({ kind, ordinal, parent, attempted: false })) };
}

it("describes the entire session path and requires a fresh cancellation without sending ancestry", async () => {
  treeTask();
  expect(control("background-tree")).toHaveTextContent("Verified at reconnection · 6 items · 2 child levels");
  expect(query("tree-review")).toBeNull();
  invoke.mockResolvedValueOnce(treeReview());
  await read();
  const path = "Child session #3 → Child session #4 → Terminal #5";
  expect(control("tree-review")).toHaveTextContent("Child session #3 → Child session #4 · Waiting for descendants");
  expect(control("tree-review")).toHaveTextContent(path);
  expect(screen.queryByRole("option", { name: "Child session #3 → Child session #4" })).toBeNull();
  expect(screen.getByRole("option", { name: path })).toBeEnabled();
  expect(await choose("5")).toHaveTextContent(path);
  await act(async () => { fireEvent.keyDown(screen.getByTestId("confirm-dialog-cancel"), { key: "Escape" }); });
  expect(control("cancel")).toHaveFocus();
  expect(calls()).toHaveLength(1);
  expect(await choose("5")).toHaveTextContent(path);
  invoke.mockResolvedValueOnce(receipt(5, "terminal", "accepted"));
  await submit();
  expect(calls().at(-1)?.[1]).toEqual({ request: { ...request, answer: { review: report().review, ordinal: 5, confirmed: true } } });
  expect(control("notice")).toHaveTextContent("item may still be running");
  expect(query("tree-review")).toBeNull();
  expect(control("background-tree")).toHaveTextContent("6 items");
});

it("invalidates a nested decision when the root, level count, permission or Vault owner changes", async () => {
  treeTask();
  invoke.mockResolvedValueOnce(treeReview());
  await read();
  act(() => setLocale("zh-CN"));
  expect(control("tree-review")).toHaveTextContent("等待下级工作结束");
  expect(await choose("6")).toHaveTextContent("子会话 #3 → 子会话 #4 → 工具调用 #6");
  const prior = screen.getByTestId("confirm-dialog-confirm");
  treeTask(1);
  expect(query("tree-review")).toBeNull();
  expect(query("inspect")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(prior); });
  expect(calls()).toHaveLength(1);
  treeTask();
  invoke.mockResolvedValueOnce(treeReview());
  await read();
  await choose("5");
  const locked = screen.getByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("inspect")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(locked); });
  expect(calls()).toHaveLength(2);
  act(() => vault.setState({ transitionPending: false, securityEpoch: 12 }));
  act(() => fleet.setState({ acpV2Peer: null }));
  expect(query("inspect")).toBeNull();
});

it("refuses a stale flat review or a leaf assigned to a terminal, then accepts a verified hierarchy", async () => {
  treeTask();
  const bad = treeReview();
  bad.tree.nodes[4].parent = 1;
  bad.items[3].parent = 1;
  for (const raw of [report(), bad]) {
    invoke.mockResolvedValueOnce(raw);
    await act(async () => { fireEvent.click(control("inspect")); });
    expect(control("notice")).toHaveTextContent("could not be verified");
    expect(query("choice")).toBeNull();
    expect(query("tree-review")).toBeNull();
  }
  invoke.mockResolvedValueOnce(treeReview());
  await read();
  expect(control("tree-review")).toHaveTextContent("Current session hierarchy");
  expect(control("cancel")).toBeDisabled();
});

const finishedTree = {
  originalLevels: 3, root: { ...rootCounts, subagents: 0, toolCalls: 0 },
  total: { ...rootCounts, terminals: 2 },
};
function archiveTask(authorized = true, closed = finishedTree) {
  act(() => fleet.setState((s) => ({
    acpV2Peer: { name: "tree", version: "1", peerRef: "cd".repeat(32), activeResume: true as const,
      backgroundResume: true as const, backgroundTreeResume: true as const,
      ...(authorized ? { backgroundTreeHistoryResume: true as const } : {}) },
    tasks: s.tasks.map((task) => task.id === request.taskId ? {
      ...task, acpRecovery: "reconnected" as const, acpBackground: rootCounts,
      acpRecoveredTree: { version: 2 as const, levels: 2, root: rootCounts, total: treeCounts, closed },
    } : task),
  })));
}

function archiveReview() {
  const live = treeReview();
  return { ...live, tree: { ...live.tree, version: 2, closed: finishedTree } };
}

it("separates prior descendant outcomes and binds a new decision to one surviving owner path", async () => {
  archiveTask();
  expect(control("tree-history")).toHaveTextContent("Terminals 2 · Tool calls 1 · Child sessions 1");
  expect(control("tree-history")).toHaveTextContent("Direct items 1");
  expect(control("background-tree")).toHaveTextContent("6 items · 2 child levels");
  expect(query("background-history")).toBeNull();
  invoke.mockResolvedValueOnce(archiveReview());
  await read();
  expect(control("tree-excluded")).toHaveTextContent("4 completed items are excluded");
  expect(control("tree-review")).toHaveTextContent("Current session hierarchy · 6 items");
  expect(control("choice").querySelectorAll("option")).toHaveLength(6);
  expect(screen.queryByRole("option", { name: /Terminal #7/ })).toBeNull();
  expect(await choose("6")).toHaveTextContent("Child session #3 → Child session #4 → Tool call #6");
  invoke.mockResolvedValueOnce(receipt(6, "toolCall", "accepted"));
  await submit();
  expect(calls().at(-1)?.[1]).toEqual({ request: { ...request, answer: { review: report().review, ordinal: 6, confirmed: true } } });
  expect(control("notice")).toHaveTextContent("may still be running");
  expect(query("tree-excluded")).toBeNull();
  expect(control("tree-history")).toBeVisible();
});

it("refuses a legacy review or another archive and clears the modal when authorization changes", async () => {
  archiveTask(false);
  expect(query("inspect")).toBeNull();
  archiveTask();
  for (const bad of [treeReview(), { ...archiveReview(), tree: { ...archiveReview().tree,
    closed: { ...finishedTree, originalLevels: 2 } } }]) {
    invoke.mockResolvedValueOnce(bad);
    await act(async () => { fireEvent.click(control("inspect")); });
    expect(control("notice")).toHaveTextContent("could not be verified");
    expect(query("choice")).toBeNull();
  }
  invoke.mockResolvedValueOnce(archiveReview());
  await read();
  act(() => setLocale("zh-CN"));
  expect(control("tree-excluded")).toHaveTextContent("已排除 4 项已结束工作");
  await choose("5");
  const stale = screen.getByTestId("confirm-dialog-confirm");
  archiveTask(false);
  expect(query("inspect")).toBeNull();
  expect(query("tree-review")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(stale); });
  expect(calls()).toHaveLength(3);
  archiveTask(true, { ...finishedTree, originalLevels: 4 });
  expect(query("inspect")).toBeNull();
  expect(query("tree-history")).toBeNull();
});

function reducedDirect() {
  const current = liveOnly();
  return { ...current, items: current.items.slice(1),
    unavailable: { reported: true, terminals: 1, toolCalls: 0, subagents: 0, other: 0 } };
}

it("reviews remaining direct controls after a terminal loses cancellation without promoting its history", async () => {
  mixed();
  invoke.mockResolvedValueOnce(reducedDirect());
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("direct-unavailable")).toHaveTextContent("Terminals 1 · Tool calls 0 · Child sessions 0");
  expect(control("direct-unavailable")).toHaveTextContent("does not confirm completion");
  expect(control("background-history")).toHaveTextContent("Already finished at reconnection · Terminals 2");
  expect(screen.queryByRole("option", { name: "Terminal #1" })).toBeNull();
  expect(screen.getByRole("option", { name: "Tool call #2" })).toBeEnabled();
  expect(control("cancel")).toBeDisabled();
  expect(await choose("2")).toHaveTextContent("Tool call #2");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  invoke.mockResolvedValueOnce(receipt(2, "toolCall", "accepted"));
  await submit();
  expect(control("notice")).toHaveTextContent("The item may still be running");
  expect(control("inspect")).toHaveFocus();
  expect(query("direct-unavailable")).toBeNull();
  expect(query("choice")).toBeNull();
  expect(calls()[1][1]).toEqual({ request: { ...request,
    answer: { review: report().review, ordinal: 2, confirmed: true } } });
  expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
  const checked = reducedDirect();
  checked.items[0].attempted = true;
  invoke.mockResolvedValueOnce(checked);
  await read();
  expect(screen.getByRole("option", { name: /Tool call #2/ })).toBeDisabled();
  expect(control("choice")).toHaveValue("");
  expect(control("cancel")).toBeDisabled();
  expect(calls().filter(([, args]) => args.request.answer)).toHaveLength(1);
});

it("distinguishes empty direct controls from a confirmed exit and requires a fresh personal choice", async () => {
  mixed();
  invoke.mockResolvedValueOnce({ ...liveOnly(), items: [], unavailable: rootCounts });
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("direct-unavailable")).toHaveTextContent("Terminals 1 · Tool calls 1 · Child sessions 1");
  expect(screen.getByText("No current background item has a verified cancellation option.")).toBeVisible();
  expect(control("background-recovered")).toHaveTextContent("execution slot stays reserved");
  expect(query("choice")).toBeNull();
  expect(query("cancel")).toBeNull();
  expect(query("notice")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(control("direct-unavailable")).toHaveTextContent("终端 1 · 工具调用 1 · 子会话 1");
  expect(control("direct-unavailable")).toHaveTextContent("无法据此确认工作已结束");
  invoke.mockResolvedValueOnce(liveOnly());
  await read();
  expect(query("direct-unavailable")).toBeNull();
  expect(control("choice")).toHaveValue("");
  expect(control("cancel")).toBeDisabled();
  expect(calls().map(([, args]) => args)).toEqual([{ request }, { request }]);
});

it("withdraws partial direct controls on transient authority loss and refuses a mismatched retry", async () => {
  mixed();
  invoke.mockResolvedValueOnce(reducedDirect());
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("direct-unavailable")).toBeInTheDocument();
  await choose("3");
  const old = screen.getByTestId("confirm-dialog-confirm");
  const access = fleet.getState().capabilities;
  await act(async () => {
    fleet.setState({ capabilities: access.filter((key) => key !== "acp.cancel") });
    fleet.setState({ capabilities: access });
    fireEvent.click(old);
  });
  expect(query("direct-unavailable")).toBeNull();
  expect(query("choice")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls()).toHaveLength(1);
  const stale = reducedDirect();
  stale.unavailable.terminals = 0;
  stale.unavailable.toolCalls = 1;
  invoke.mockResolvedValueOnce(stale);
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("notice")).toHaveTextContent("could not be verified");
  expect(query("direct-unavailable")).toBeNull();
  expect(query("choice")).toBeNull();
  invoke.mockResolvedValueOnce(reducedDirect());
  await read();
  expect(control("cancel")).toBeDisabled();
  expect(calls()).toHaveLength(3);
});
