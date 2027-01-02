import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const el = (name: string) => screen.getByTestId("fleet-" + name);
const get = (name: string) => el("dispatch-gate-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-dispatch-gate-" + name)).toBeNull();
const dialog = () => screen.queryByTestId("confirm-dialog-message");
const confirm = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const commands = () => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" ? [args.request] : []);
const submissions = () => commands().filter((request) => request.command.startsWith("gate."));
const reads = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe").length;

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=dispatch-gate");
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

const expected = {
  writer: "inst-" + "b".repeat(32), generation: "browser-stub-gen-1", vaultEpoch: "8",
  runId: "run-checkout-2", taskId: "T-147", taskRevision: "1", gateId: null, revision: null,
};
const gateId = "gate-main-" + "0".repeat(31) + "2";
const select = (id: string) => fireEvent.click(el("task-item-" + id));
async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-147");
  absent("pause");
  select("T-147");
  expect(fleet.getState().selectedTaskId).toBe("T-147");
}
async function review(name: "pause" | "allow" = "pause") {
  get(name).focus();
  fireEvent.click(get(name));
  await screen.findByTestId("confirm-dialog-message");
}
const result = () => screen.findByTestId("fleet-dispatch-gate-result");

async function expectPaused() {
  // The renewed subscription can publish the release button while the
  // previous command is still checking the pause receipt.
  await screen.findByTestId("fleet-dispatch-gate-allow");
  expect(await result()).toHaveTextContent("Scheduling paused");
  await waitFor(() => expect(get("allow")).toBeEnabled());
}

it("starts only from the selected unclaimed task and returns focus without sending on cancellation", async () => {
  await open();
  await review();
  expect(dialog()).toHaveTextContent("run-checkout-2");
  expect(dialog()).toHaveTextContent("T-147");
  expect(dialog()).toHaveTextContent("Pause scheduling");
  expect(dialog()).not.toHaveTextContent(expected.writer);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(submissions()).toHaveLength(0);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(get("pause")).toHaveFocus());
  absent("allow");
  absent("result");
  expect(submissions()).toHaveLength(0);
});

it("sends one pinned hold and requires independent confirmation before scheduling can resume", async () => {
  await open();
  const before = reads();
  await review();
  const approve = screen.getByTestId("confirm-dialog-confirm");
  fireEvent.click(approve);
  fireEvent.click(approve);
  expect(await result()).toHaveTextContent("Scheduling paused");
  expect(get("result")).toHaveFocus();
  expect(submissions()).toHaveLength(1);
  expect(submissions()[0]).toMatchObject({ command: "gate.create" });
  expect(submissions()[0].params).toEqual({ expected });
  expect(reads()).toBe(before + 1);
  absent("pause");
  await review("allow");
  expect(dialog()).toHaveTextContent(gateId);
  expect(dialog()).toHaveTextContent("No operation is approved");
  expect(submissions()).toHaveLength(1);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(get("allow")).toHaveFocus());
  expect(submissions()).toHaveLength(1);
  await review("allow");
  confirm();
  await waitFor(() => expect(get("result")).toHaveTextContent("Scheduling hold released"));
  expect(reads()).toBe(before + 2);
  expect(submissions()).toHaveLength(2);
  expect(submissions()[1]).toMatchObject({ command: "gate.resolve" });
  expect(submissions()[1].params).toEqual({
    expected: { ...expected, taskRevision: "2", gateId, revision: "1" },
    gateId, revision: "1", decision: "allow",
  });
  absent("allow");
  expect(get("pause")).toBeEnabled();
  expect(commands().filter((request) => /approv|grant|start|resume|claim/.test(request.command))).toEqual([]);
  select("T-141");
  absent("result");
  select("T-147");
  absent("result");
});

it("keeps a verified release visible if the same task starts before readback completes", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=dispatch-gate&gateStart=immediate");
  await open();
  await review();
  confirm();
  await expectPaused();
  await review("allow");
  confirm();
  await waitFor(() => expect(get("result")).toHaveTextContent("Scheduling hold released"));
  expect(fleet.getState().tasks.find((row) => row.id === "T-147")?.activeDispatchId).toBe("disp-checkout-1");
  absent("pause");
  absent("allow");
  act(() => fleet.setState({ page: "usage" }));
  absent("result");
});

it("does not trust the default main label when the signed subscription omits raw provenance", async () => {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  delete snap.windowLabel;
  invoke.mockResolvedValueOnce(snap);
  await open();
  expect(fleet.getState().capabilities).not.toContain("gate.create");
  absent("pause");
  absent("allow");
});

it("blocks replay on an unknown outcome even after leaving and returning to the same snapshot", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=dispatch-gate&gateReceipt=conflict");
  await open();
  await review();
  confirm();
  expect(await result()).toHaveTextContent("Could not verify");
  expect(get("result")).not.toHaveTextContent("T-elsewhere");
  expect(get("pause")).toBeDisabled();
  select("T-141");
  absent("result");
  select("T-147");
  expect(get("pause")).toBeDisabled();
  fireEvent.click(get("pause"));
  expect(dialog()).toBeNull();
  expect(submissions()).toHaveLength(1);
});

it("withdraws pending confirmation on transient role, subscription, view, task, Vault or writer changes", async () => {
  await open();
  const original = fleet.getState();
  const user = vault.getState();
  const stale = original.tasks.map((row) => row.id !== "T-147" ? row : {
    ...row, dispatchGate: { ...expected, vaultEpoch: "9" },
  });
  for (const change of [
    { windowLabel: "reader" }, { capabilities: [] }, { subscriptionId: "new" }, { generation: "replacement" },
    { page: "usage" as const }, { compactDetail: !original.compactDetail }, { selectedTaskId: "T-146" },
    { loading: true }, { settingsOpen: true }, { connected: false }, { tasks: stale },
    { tasks: original.tasks.map((row) => row.id === "T-147" ? { ...row, attemptCount: 1 } : row) },
    { runs: original.runs.map((row) => ({ ...row, state: "frozen" as const })) },
  ]) {
    await review();
    const button = screen.getByTestId("confirm-dialog-confirm");
    act(() => { fleet.setState(change); fleet.setState(original, true); });
    fireEvent.click(button);
    await waitFor(() => expect(dialog()).toBeNull());
    expect(get("pause")).toBeEnabled();
    absent("result");
  }
  for (const change of [{ state: "locked" as const }, { requiresUnlock: true }, { transitionPending: true },
    { securityEpoch: user.securityEpoch + 1 }]) {
    await review();
    act(() => { vault.setState(change); vault.setState(user, true); });
    await waitFor(() => expect(dialog()).toBeNull());
    expect(get("pause")).toBeEnabled();
  }
  expect(submissions()).toHaveLength(0);
});

it("does not apply a late response to a different task, and needs a fresh read before another action", async () => {
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.command === "gate.create") await hold;
    return invokeOrchestration(cmd, args);
  });
  await open();
  await review();
  const before = reads();
  confirm();
  await waitFor(() => expect(submissions()).toHaveLength(1));
  expect(get("pause")).toHaveAttribute("aria-busy", "true");
  expect(get("pause")).toBeDisabled();
  select("T-141");
  await act(async () => { finish(); await hold; });
  absent("result");
  expect(reads()).toBe(before);
  select("T-147");
  expect(get("pause")).toBeDisabled();
  absent("result");
  fireEvent.click(el("refresh-btn"));
  expect(await screen.findByTestId("fleet-dispatch-gate-allow")).toBeEnabled();
  expect(submissions()).toHaveLength(1);
});

it("requires the same writer and exact task revision during the confirming read", async () => {
  await open();
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== "orchestration_subscribe") return invokeOrchestration(cmd, args);
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    const gate = snap.tasks.find((row) => row.id === "T-147")!.dispatchGate!;
    gate.writer = "inst-" + "c".repeat(32);
    return snap;
  });
  await review();
  confirm();
  expect(await result()).toHaveTextContent("Could not verify");
  expect(get("result")).toHaveAttribute("role", "alert");
  expect(get("allow")).toBeDisabled();
  expect(submissions()).toHaveLength(1);
});

it("allows release with an independent upstream blocker but makes no claim that dispatch started", async () => {
  setLocale("zh-CN");
  await open();
  await review();
  expect(dialog()).toHaveTextContent("不会停止正在执行的工作");
  confirm();
  expect(await result()).toHaveTextContent("已暂停调度");
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== "orchestration_subscribe") return invokeOrchestration(cmd, args);
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    const task = snap.tasks.find((row) => row.id === "T-147")!;
    task.state = "blocked_dependency";
    delete task.dispatchGate;
    return snap;
  });
  await review("allow");
  expect(dialog()).toHaveTextContent("不批准任何操作，也不恢复旧权限");
  confirm();
  await waitFor(() => expect(get("result")).toHaveTextContent("其他依赖和审批条件仍然有效"));
  absent("pause");
  absent("allow");
  act(() => { vault.setState({ state: "locked" }); vault.setState({ state: "unlocked" }); });
  absent("result");
  expect(submissions()).toHaveLength(2);
});

it("does not restore a stale confirmation after Escape or issue a release on a mismatched gate", async () => {
  await open();
  await review();
  fireEvent.keyDown(screen.getByTestId("confirm-dialog-cancel"), { key: "Escape" });
  await waitFor(() => expect(get("pause")).toBeEnabled());
  expect(submissions()).toHaveLength(0);
  await review();
  confirm();
  await expectPaused();
  await review("allow");
  act(() => fleet.setState((state) => ({
    tasks: state.tasks.map((row) => row.dispatchGate ? { ...row, dispatchGate: { ...row.dispatchGate,
      gateId: "gate-main-" + "d".repeat(32) } } : row),
  })));
  await waitFor(() => expect(dialog()).toBeNull());
  expect(submissions()).toHaveLength(1);
  expect(get("allow")).toBeEnabled();
});

it("the gate fixture refuses stale actors, mismatched releases, cross-task requests and replay", async () => {
  const send = (command: string, params: object) => invokeOrchestration<{ ok: boolean }>("orchestration_request", {
    request: { command, requestId: "qa", params },
  });
  for (const patch of [{ taskId: "T-141" }, { generation: "old" }, { writer: "inst-x" }, { vaultEpoch: "9" },
    { revision: "1" }, { taskRevision: "2" }]) {
    expect((await send("gate.create", { expected: { ...expected, ...patch } })).ok).toBe(false);
  }
  expect((await send("gate.create", { expected })).ok).toBe(true);
  expect((await send("gate.create", { expected })).ok).toBe(false);
  const review = { expected: { ...expected, taskRevision: "2", gateId, revision: "1" }, gateId, decision: "allow", revision: "1" };
  for (const patch of [{ decision: "deny" }, { gateId: "other" }, { revision: "2" }, { expected }]) {
    expect((await send("gate.resolve", { ...review, ...patch })).ok).toBe(false);
  }
  expect((await send("gate.resolve", review)).ok).toBe(true);
  expect((await send("gate.resolve", review)).ok).toBe(false);
  expect((await send("gate.create", { expected })).ok).toBe(false);
});

it.each(["pause", "allow", "other hold", "lock"] as const)("checks %s when events.since refreshes before the reply", async (mode) => {
  if (mode === "allow") window.history.replaceState({}, "", "/?fleetFixture=dispatch-gate&gateStart=immediate");
  await open();
  if (mode === "allow") {
    await review();
    confirm();
    await expectPaused();
  }
  const opening = mode !== "allow";
  await review(opening ? "pause" : "allow");
  const before = fleet.getState();
  const count = reads();
  const seq = String(BigInt(before.watermarkSeq) + 1n);
  const eventGate = mode === "other hold" ? "gate-main-" + "f".repeat(32) : gateId;
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request;
    if (request?.command === "events.since") return {
      ok: true, requestId: request.requestId, seq, result: { events: [{
        generation: before.generation, seq, runId: expected.runId, entityId: eventGate, revision: opening ? "1" : "2",
        eventType: opening ? "gate.opened" : "gate.resolved", createdAtMs: Date.now(),
        projection: { gateId: eventGate, targetId: expected.taskId, state: opening ? "open" : "approved",
          ...(!opening && { decision: "allow" }) },
      }] },
    };
    const reply = await invokeOrchestration<Record<string, unknown>>(cmd, args);
    if (request?.command !== (opening ? "gate.create" : "gate.resolve")) return reply;
    await hold;
    return { ...reply, seq };
  });
  confirm();
  await waitFor(() => expect(submissions()).toHaveLength(opening ? 1 : 2));
  await act(async () => fleet.getState().syncEventsSince());
  expect(fleet.getState().subscriptionId).not.toBe(before.subscriptionId);
  absent("result");
  if (mode === "lock") act(() => {
    vault.setState({ state: "locked" });
    vault.setState({ state: "unlocked" });
  });
  await act(async () => { finish(); await hold; });
  if (mode === "lock") absent("result");
  else if (mode === "other hold") {
    expect(await result()).toHaveTextContent("Could not verify");
    expect(get("allow")).toBeDisabled();
  } else expect(await result()).toHaveTextContent(opening ? "Scheduling paused" : "Scheduling hold released");
  expect(reads()).toBe(count + 1);
  expect(submissions()).toHaveLength(opening ? 1 : 2);
});
