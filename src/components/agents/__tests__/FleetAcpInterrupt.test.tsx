import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { interruptReview, interruptSent } from "../../../lib/orchestration/acpControl";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_acp_background";
const target = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const request = { ...target, foreground: true };
const review = "80000000-0000-4000-8000-000000000001";
const receipt = { ...target, status: "sent", ordinal: 1, kind: "foreground", review,
  operationId: "80000000-0000-4000-8000-000000000002" };
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === command).map(([, args]) => args.request);
const button = () => screen.getByTestId("fleet-acp-interrupt");
const notice = () => screen.getByTestId("fleet-acp-interrupt-notice");
const dialog = () => screen.queryByTestId("confirm-dialog-message");
const update = (patch: Partial<OrchestrationTask>) => act(() => fleet.setState((state) => ({
  tasks: state.tasks.map((item) => item.id === target.taskId ? { ...item, ...patch } : item),
})));

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-interrupt");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked" });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vi.restoreAllMocks();
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-acp-interrupt");
}

async function ask() {
  button().focus();
  fireEvent.click(button());
  await screen.findByTestId("confirm-dialog-message");
}

async function decide() {
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
}

it("requests an opaque one-shot review before interrupting and restores keyboard focus after dismissal", async () => {
  await open();
  expect(screen.queryByTestId("fleet-acp-inspect")).toBeNull();
  expect(calls()).toHaveLength(0);
  await ask();
  expect(calls()).toEqual([request]);
  expect(dialog()).toHaveTextContent("task T-141");
  expect(dialog()).toHaveTextContent("cannot undo earlier work");
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(button()).toHaveFocus();
  expect(notice()).toHaveTextContent("No interruption was requested");
  expect(calls()).toHaveLength(1);
  await ask();
  await decide();
  expect(calls()).toEqual([request, request, { ...request, answer: { ordinal: 1, review, confirmed: true } }]);
  expect(button()).toBeDisabled();
  expect(notice()).toHaveTextContent("could not be confirmed");
  expect(screen.getByTestId("fleet-acp-foreground")).toHaveFocus();
  fireEvent.click(button());
  expect(calls()).toHaveLength(3);
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  expect(notice()).toHaveTextContent("Delivery and exit are still unconfirmed");
  expect(calls()).toHaveLength(3);
});

it("does not present a sent notification as a verified exit or submit it twice", async () => {
  await open();
  await ask();
  invoke.mockResolvedValueOnce(receipt);
  await decide();
  expect(notice()).toHaveTextContent("may still be running");
  expect(button()).toBeDisabled();
  expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
  update({ acpInterruption: "idle" });
  expect(notice()).toHaveTextContent("became idle without confirming");
  update({ acpInterruption: "unconfirmed" });
  expect(notice()).toHaveTextContent("could not be confirmed");
  update({ acpInterruption: "stopped" });
  expect(notice()).toHaveTextContent("could not be confirmed");
  update({ state: "cancelled", slotHeld: false, failureReason: "INTERRUPTED", activeDispatchId: null, dispatchState: undefined });
  expect(notice()).toHaveTextContent("program exited");
  act(() => setLocale("zh-CN"));
  expect(notice()).toHaveTextContent("回合已中断，程序已退出");
  expect(calls()).toHaveLength(2);
});

it("withdraws existing decisions when the Vault, permission or physical prompt context changes", async () => {
  await open();
  await ask();
  const old = screen.getByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ transitionPending: true }));
  expect(dialog()).toBeNull();
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 8 }));
  await act(async () => { fireEvent.click(old); });
  await ask();
  update({ revision: "4" });
  expect(dialog()).toBeNull();
  await ask();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(dialog()).toBeNull();
  act(() => fleet.setState({ windowLabel: "main" }));
  await ask();
  act(() => fleet.setState({ capabilities: [] }));
  expect(dialog()).toBeNull();
  expect(calls()).toEqual([request, request, request, request]);
});

it("prevents stale late replies from reopening a dialog or authorizing a different worker", async () => {
  await open();
  let resolve!: (view: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  fireEvent.click(button());
  expect(button()).toBeDisabled();
  fireEvent.click(button());
  update({ activeDispatchId: "disp-replaced" });
  await act(async () => { resolve({ ...target, status: "running", review, expiresAtMs: Date.now() + 1000 }); });
  expect(dialog()).toBeNull();
  expect(calls()).toEqual([request]);
  update({ requestedScope: ["worktree:read", "worktree:write"] });
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  update({ requestedScope: ["worktree:read"], parentTaskId: "other" });
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
});

it("refuses an expired decision and never retries a malformed receipt", async () => {
  await open();
  const now = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(now);
  await ask();
  clock.mockReturnValue(now + 61_000);
  await decide();
  expect(notice()).toHaveTextContent("could not be verified");
  expect(calls()).toEqual([request]);
  clock.mockRestore();
  await ask();
  invoke.mockResolvedValueOnce({ ...receipt, kind: "subagent" });
  await decide();
  expect(notice()).toHaveTextContent("could not be confirmed");
  expect(button()).toBeDisabled();
});

it("requires a matching actual foreground notification receipt, target, lifetime and UUID", () => {
  const view = { ...target, status: "running" as const, review, expiresAtMs: 60_001 };
  expect(interruptReview(view, target, 1)).toEqual(view);
  for (const patch of [{ taskId: "other" }, { dispatchId: "old" }, { generation: "other" }, { status: "idle" },
    { review: "x" }, { expiresAtMs: 1 }, { expiresAtMs: 60_002 }, { expiresAtMs: 2.3 }, { sessionId: "hidden" }]) {
    expect(interruptReview({ ...view, ...patch }, target, 1)).toBeNull();
  }
  expect(interruptSent(receipt, view)).toBe(true);
  for (const patch of [{ ordinal: 2 }, { kind: "toolCall" }, { generation: "other" }, { dispatchId: "other" },
    { taskId: "other" }, { status: "accepted" }, { status: "stopped" }, { review: receipt.operationId },
    { operationId: review }, { operationId: "x" }, { sessionId: "private" }]) {
    expect(interruptSent({ ...receipt, ...patch }, view)).toBe(false);
  }
});

it("withdraws a pending interruption and requires a new review even if the reconnecting snapshot was skipped", async () => {
  await open();
  await ask();
  update({ acpRecovery: "reconnected" });
  expect(dialog()).toBeNull();
  expect(calls()).toEqual([request]);
  const status = screen.getByTestId("fleet-acp-recovery");
  expect(status).toHaveTextContent("without resending the prompt");
  expect(status).toHaveTextContent("separate task status");
  expect(button()).toBeEnabled();
  await ask();
  expect(calls()).toEqual([request, request]);
  update({ acpRecovery: "reconnecting" });
  expect(dialog()).toBeNull();
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  expect(status).toHaveTextContent("remain reserved");
  update({ slotHeld: false });
  expect(status).toHaveTextContent("Could not confirm");
  act(() => vault.setState({ state: "locked", securityEpoch: 7 }));
  expect(screen.queryByTestId("fleet-acp-recovery")).toBeNull();
  expect(calls()).toEqual([request, request]);
});

it("distinguishes pending, confirmed and unverified original turns without sending a command", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  const phase = () => screen.getByTestId("fleet-acp-recovery");
  expect(phase()).toHaveTextContent("Worker commands are paused");
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(phase()).toHaveTextContent("Reconnected to the original ACP turn");
  expect(button()).toBeEnabled();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-143"));
  expect(phase()).toHaveAttribute("role", "alert");
  expect(phase()).toHaveTextContent("The prompt was not resent");
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(phase()).toHaveTextContent("无法确认原 ACP 回合");
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(screen.queryByTestId("fleet-acp-recovery")).toBeNull();
  expect(calls()).toHaveLength(0);
});

it("never labels the last reconnect as current after an unverified exit fences the dispatch", async () => {
  await open();
  update({ acpRecovery: "reconnected", acpInterruption: undefined });
  expect(screen.getByTestId("fleet-acp-recovery")).toHaveTextContent("Reconnected");
  update({ state: "failed", dispatchState: "fenced", failureReason: "EXIT_UNVERIFIED", slotHeld: true, retryBlocked: true });
  expect(screen.getByTestId("fleet-acp-recovery")).toHaveTextContent("Could not confirm");
  expect(screen.queryByTestId("fleet-acp-background")).toBeNull();
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  expect(calls()).toEqual([]);
});

it("keeps last counts separate from live work and hides them outside the original unlocked view", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-recovery&fencedBackground=1");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-142"));
  const last = () => screen.queryByTestId("fleet-acp-last-background");
  expect(await screen.findByTestId("fleet-acp-last-background")).toHaveTextContent("Last report at");
  expect(last()).toHaveTextContent("Terminals 2, tool calls 1, child sessions 3, other 0");
  expect(last()).toHaveTextContent("cannot confirm what is still running");
  expect(last()).toHaveTextContent("The slot remains reserved");
  expect(screen.queryByTestId("fleet-acp-inspect")).toBeNull();
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  expect(screen.queryByTestId("fleet-acp-background")).toBeNull();
  expect(screen.getByTestId("fleet-acp-recovery")).toHaveAttribute("role", "alert");
  act(() => setLocale("zh-CN"));
  expect(last()).toHaveTextContent("终端 2，工具调用 1，子会话 3，其他 0");
  for (const flag of [{ requiresUnlock: true }, { transitionPending: true }, { state: "locked" as const }]) {
    act(() => vault.setState(flag));
    expect(last()).toBeNull();
    act(() => vault.setState(vault.getInitialState(), true));
    expect(last()).toHaveTextContent("执行槽仍保留");
  }
  act(() => fleet.setState({ generation: "restored" }));
  expect(last()).toBeNull();
  act(() => fleet.setState({ generation: target.generation, windowLabel: "detached" }));
  expect(last()).toBeNull();
  expect(calls()).toEqual([]);
});

it("rejects a historical count from any other attempt, clock, role or unbounded payload", async () => {
  await open();
  const current = fleet.getState().tasks.find((item) => item.id === target.taskId)!;
  const record = { ...target, runId: current.runId, revision: "9", attempt: 2,
    observedAtMs: 1700000000000, disconnectedAtMs: 1700000001000,
    root: { reported: true, terminals: 1, toolCalls: 2, subagents: 0, other: 1 },
  };
  const base: Partial<OrchestrationTask> = { state: "failed", failureReason: "EXIT_UNVERIFIED",
    activeDispatchId: target.dispatchId, slotHeld: true, dispatchState: "fenced", retryBlocked: true,
    acpInterruption: undefined, acpRecovery: "unverified", acpLastBackground: record, revision: "9",
    attemptCount: 2, createdAtMs: 1600000000000, updatedAtMs: record.disconnectedAtMs,
  };
  const last = () => screen.queryByTestId("fleet-acp-last-background");
  update(base);
  expect(last()).toHaveTextContent("Terminals 1");
  for (const patch of [
    { taskId: "other" }, { runId: "other" }, { generation: "prior" }, { dispatchId: "other" },
    { revision: "8" }, { attempt: 3 }, { observedAtMs: 0 }, { disconnectedAtMs: record.observedAtMs },
    { observedAtMs: record.disconnectedAtMs + 1 }, { secret: "private" },
    ...[{ reported: false }, { terminals: -1 }, { other: 0.5 }, { subagents: 1024 }, { id: "private" }]
      .map((change) => ({ root: { ...record.root, ...change } })),
  ]) {
    update({ acpLastBackground: { ...record, ...patch } });
    expect(last()).toBeNull();
  }
  update(base);
  for (const patch of [{ retryBlocked: false }, { slotHeld: false }, { dispatchState: "active" },
    { acpRecovery: "reconnected" }, { acpInterruption: "available" }] as const) {
    update(patch);
    expect(last()).toBeNull();
    update(base);
    expect(last()).toHaveTextContent("Terminals 1");
  }
  expect(calls()).toEqual([]);
});
