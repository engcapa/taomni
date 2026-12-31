import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { catalogPins } from "../../../lib/orchestration/agentCatalog";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { ptyTaskOwner } from "../../../stores/ptyOwner";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { ptyPreset } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const id = (name: string) => screen.getByTestId("fleet-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-" + name)).toBeNull();
const calls = (name: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === name || (cmd === "orchestration_request" && args.request.command === name));
let hidden = false;
function hide() {
  hidden = true;
  document.dispatchEvent(new Event("visibilitychange"));
  hidden = false;
  document.dispatchEvent(new Event("visibilitychange"));
}
beforeEach(async () => {
  hidden = false;
  vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
  window.history.replaceState({}, "", "/?fleetFixture=pty-review");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-pty-read");
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
});

async function openReview() {
  fireEvent.click(id("pty-read"));
  await screen.findByTestId("fleet-pty-tail");
  fireEvent.click(id("pty-send"));
  return screen.findByTestId("confirm-dialog-confirm");
}

function revoke(reason: string) {
  const { ptyPresets, connected, subscriptionId, selectedTaskId, tasks, runs } = fleet.getState();
  const state = { ptyPresets, connected, subscriptionId, selectedTaskId, tasks, runs };
  const source = tasks.find((row) => row.id === selectedTaskId)!;
  if (reason === "hidden") hide();
  if (reason === "empty") { vault.setState({ state: "empty" }); vault.setState({ state: "unlocked" }); }
  if (reason === "disconnected") fleet.setState({ connected: false });
  if (reason === "subscription") fleet.setState({ subscriptionId: null });
  if (reason === "preset") fleet.setState({ ptyPresets: [] });
  if (reason === "selection") fleet.setState({ selectedTaskId: null });
  if (reason === "revision") fleet.setState({ tasks: tasks.map((t) => t === source ? { ...t, revision: "other" } : t) });
  if (reason === "dispatch") fleet.setState({ tasks: tasks.map((t) => t === source ? { ...t, activeDispatchId: "other" } : t) });
  if (reason === "ambiguous") fleet.setState({ tasks: [...tasks, { ...source, id: "other" }] });
  if (reason === "run") fleet.setState({ runs: runs.map((r) => r.id === source.runId ? { ...r, state: "frozen" } : r) });
  fleet.setState(state);
}

it.each(["hidden", "empty", "disconnected", "subscription", "preset", "selection", "revision", "dispatch", "ambiguous", "run"])(
  "discards the prompt and confirmation across same-turn %s loss", async (reason) => {
    const confirm = await openReview();
    await act(async () => { revoke(reason); confirm.click(); });
    expect(calls("orchestration_pty_review")).toHaveLength(1);
    expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
    absent("pty-tail");
    absent("pty-prompt");
    expect(id("pty-read")).toBeEnabled();
  },
);

it("cannot redisplay a late frame when its task revision is restored", async () => {
  let finish!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(cmd, args));
  }));
  fireEvent.click(id("pty-read"));
  await act(async () => { revoke("revision"); finish(); });
  absent("pty-tail");
  expect(id("pty-read")).toBeEnabled();
});

it("never shows interactive content with an empty Vault, a duplicate task or an ambiguous catalog", () => {
  const { tasks, ptyPresets } = fleet.getState();
  act(() => vault.setState({ state: "empty" }));
  absent("pty-review");
  act(() => vault.setState({ state: "unlocked" }));
  expect(ptyTaskOwner({ ...fleet.getState(), tasks: [...tasks, tasks[0]] }, tasks[0].id)).toBeNull();
  act(() => fleet.setState({ tasks, ptyPresets: [...ptyPresets, ...ptyPresets] }));
  absent("pty-review");
});

it("does not retire a reviewed frame for an unrelated refresh", async () => {
  await openReview();
  act(() => fleet.setState({ subscriptionId: "another", tasks: structuredClone(fleet.getState().tasks) }));
  expect(screen.getByTestId("confirm-dialog-cancel")).toBeInTheDocument();
  expect(id("pty-tail")).toBeInTheDocument();
});

async function plan() {
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  for (const [field, value] of [["project", "sample"], ["objective", "Summarize"], ["agent", "pty:aider"]]) {
    fireEvent.change(id("new-run-" + field), { target: { value } });
  }
  fireEvent.click(id("new-run-submit"));
  fireEvent.click(await screen.findByTestId("fleet-approve-pty"));
  expect(id("plan-approve")).toBeEnabled();
}
it.each(["hidden", "preset", "revision", "run", "subscription"])(
  "revokes the checked PTY permission across %s recovery", async (reason) => {
    await plan();
    const approve = id("plan-approve");
    await act(async () => { revoke(reason); approve.click(); });
    expect(calls("run.approve")).toHaveLength(0);
    expect(id("approve-pty")).not.toBeChecked();
    expect(id("plan-approve")).toBeDisabled();
  },
);

it.each([{ maxInputs: 2 }, { version: "2.0" }, { viewport: true as const }])(
  "resets approval on a changed descriptor with the same reference %o", async (change) => {
    await plan();
    act(() => fleet.setState({ ptyPresets: [{ ...ptyPreset, ...change }] }));
    expect(id("plan-approve")).toBeDisabled();
    act(() => fleet.setState({ ptyPresets: [ptyPreset] }));
    expect(id("approve-pty")).not.toBeChecked();
  },
);

it("binds each terminal preset to a single independent run and an exact read-only task", () => {
  const state = fleet.getState();
  const source = state.tasks.find((t) => t.id === "T-141")!;
  const run = state.runs.find((r) => r.id === source.runId)!;
  const terminals = [...catalogPins].filter(([, [, transport]]) => transport === "pty");
  expect(terminals).toHaveLength(37);
  const ptyPresets = terminals.map(([id, [name]], i) =>
    ({ id, name, version: "1.0", peerRef: (i + 1).toString(16).padStart(64, "0") }));
  for (const preset of ptyPresets) {
    const agentId = "pty:" + preset.id;
    const task = { ...source, agentId };
    const only = { ...run, leadAgent: agentId };
    const owned = { ...state, ptyPresets, tasks: [task], runs: [only] };
    expect(ptyTaskOwner(owned, task.id)).toBeTruthy();
    for (const changed of [
      { runs: [only, only] }, { runs: [{ ...only, leadAgent: "Codex" }] },
      { tasks: [{ ...task, parentTaskId: "parent" }] },
      { tasks: [{ ...task, requestedScope: ["worktree:write", "pty.review"] }] },
      { tasks: [task, { ...task, id: "other", activeDispatchId: "d2" }] },
    ]) expect(ptyTaskOwner({ ...owned, ...changed }, task.id)).toBeNull();
  }
});

interface FixtureReply {
  requestId: string;
  result: { taskId?: string; runId: string; affectedTasks: number };
  runs: { objective: string }[];
}

const launch = { projectId: "sample", objective: "Describe public files", baseRef: "main",
  leadAgent: "pty:aider", ptyPeerRef: ptyPreset.peerRef };

it.each(["hidden", "empty", "preset", "crossed", "wrong-task", "missing-task", "refresh", "changed-terms"])(
  "does not select a stale terminal plan on %s", async (reason) => {
    const previous = fleet.getState().selectedTaskId;
    invoke.mockImplementation(async (cmd, args) => {
      const result = await invokeOrchestration<FixtureReply>(cmd, args);
      if (args?.request?.command === "run.plan") {
        if (reason === "crossed") return { ...result, requestId: "other" };
        if (reason === "wrong-task") result.result.taskId = "T-142";
        if (reason === "missing-task") delete result.result.taskId;
        if (["hidden", "empty", "preset"].includes(reason)) revoke(reason);
      }
      if (cmd === "orchestration_subscribe") {
        if (reason === "refresh") revoke("hidden");
        if (reason === "changed-terms") {
          const inserted = result.runs.find((row) => row.objective === launch.objective);
          if (inserted) inserted.objective = "different";
        }
      }
      return result;
    });
    await act(async () => { expect(await fleet.getState().createRunWithTasks(launch)).toBe(false); });
    expect(fleet.getState().selectedTaskId).toBe(previous);
  },
);

it.each(["ok", "crossed", "count", "wrong-run", "permission", "scope", "late"])(
  "checks the original single-task approval and its receipt (%s)", async (reason) => {
    await plan();
    const current = fleet.getState();
    const run = current.runs.find((r) => r.id === current.tasks.find((t) => t.id === current.selectedTaskId)?.runId)!;
    if (reason === "permission") act(() => fleet.setState({ capabilities: ["run.plan"] }));
    invoke.mockImplementation(async (cmd, args) => {
      const result = await invokeOrchestration<FixtureReply>(cmd, args);
      if (args?.request?.command !== "run.approve") return result;
      if (reason === "crossed") return { ...result, requestId: "other" };
      if (reason === "count") result.result.affectedTasks = 2;
      if (reason === "wrong-run") result.result.runId = "wrong";
      if (reason === "late") revoke("hidden");
      return result;
    });
    const scope = ["worktree:read", "pty.review"];
    if (reason === "scope") scope.push("worktree:write");
    await act(async () => {
      expect(await current.approvePlan(run.id, "approve", run.projectId, run.baseRef, scope)).toBe(reason === "ok");
    });
    expect(calls("run.approve")).toHaveLength(["permission", "scope"].includes(reason) ? 0 : 1);
  },
);

it("requires an explicit second choice when returning from Usage to a checked plan", async () => {
  await plan();
  fireEvent.click(id("tab-usage"));
  absent("approve-pty");
  fireEvent.click(id("tab-feed"));
  expect(await screen.findByTestId("fleet-approve-pty")).not.toBeChecked();
  expect(id("plan-approve")).toBeDisabled();
  expect(id("plan-cancel")).toBeEnabled();
  expect(calls("run.approve")).toHaveLength(0);
});
