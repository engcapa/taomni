import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseTask, sshTreeAction, type DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { remoteFixture, treeTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetDatabaseSession } from "../FleetDatabaseSession";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const href = window.location.href;
const endpoint = "orchestration_remote_session";
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const operationId = "08e531c2-53ef-49d2-a628-26cf8a2e5313";
const caps = ["run.plan", "run.approve", "ssh.tree"];
const withoutTree = caps.filter((cap) => cap !== "ssh.tree");
const db = (key: string) => screen.getByTestId("fleet-db-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-" + key);
const click = (key: string) => act(async () => { fireEvent.click(db(key)); });
const confirm = () => act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
const dialog = () => screen.queryByTestId("confirm-dialog-message");
const calls = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === endpoint && args.request.command.type === type).map(([, args]) => args.request);

const task: OrchestrationTask = {
  id: binding.taskId, runId: "run", agentId: "Codex", title: "Check tree", branch: "task/tree",
  requestedScope: ["worktree:read", sshTreeAction], state: "running", revision: "2", planOnly: false,
  activeDispatchId: binding.dispatchId, dispatchState: "active", slotHeld: true, attemptCount: 1,
  retryFailureStreak: 0, createdAtMs: 1, updatedAtMs: 2,
};

function Panel() {
  const state = fleet();
  const row = state.tasks[0];
  const readOnly = !databaseTask(row, state.capabilities);
  return <FleetDatabaseSession key={String(readOnly)} generation={binding.generation} epoch={1}
    task={row} readOnly={readOnly} />;
}

function sample(state: DatabaseRecord["state"] = "ready") {
  const now = Date.now();
  return { operationId, dispatchId: binding.dispatchId, startedAtMs: now - 1000,
    updatedAtMs: now - 500, expiresAtMs: now + 50000, state };
}

function history(...items: DatabaseRecord[]) {
  const reply = { ...binding, status: "history", items };
  invoke.mockImplementation(async (_cmd, args) => args.request.command.type === "history" ? reply
    : remoteFixture(args, binding.generation));
  return reply;
}

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=subtree");
  vault.setState({ ...vault.getInitialState(), state: "unlocked", securityEpoch: 1 }, true);
  fleet.setState({ ...fleet.getInitialState(), connected: true, subscriptionId: "first",
    generation: binding.generation, windowLabel: "main", selectedTaskId: task.id, page: "feed", tasks: [task],
    capabilities: caps, runs: [{ id: task.runId, state: "active", projectId: "project", baseRef: "main",
      objective: task.title, leadAgent: task.agentId, policyVersion: "v1", createdAtMs: 1 }] }, true);
  invoke.mockReset().mockImplementation(async (_cmd, args) => remoteFixture(args, binding.generation));
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", href);
});

async function open() {
  await act(async () => { render(<AppDialogProvider><Panel /></AppDialogProvider>); });
}

async function review() {
  await click("list");
  fireEvent.change(db("target"), { target: { value: treeTarget().targetRef } });
  await click("review");
  expect(dialog()).toHaveTextContent(treeTarget().ssh.hostKeySha256);
  await confirm();
  expect(dialog()).toHaveTextContent("docs/guide");
}

function readOnly() {
  expect(db("session")).toHaveTextContent("Only the task history is available");
  expect(db("refresh")).toBeEnabled();
  for (const name of ["db-list", "db-review", "db-cancel", "db-target", "db-selection", "remote-directory", "remote-pin"]) {
    expect(absent(name)).toBeNull();
  }
  expect(dialog()).toBeNull();
}

it("retains a read-only record after losing only tree access and requires a fresh decision on return", async () => {
  await open();
  await review();
  await act(async () => { fleet.setState({ capabilities: withoutTree }); });
  readOnly();
  expect(db("history")).toHaveTextContent("restricted account");
  const count = calls("history").length;
  await click("refresh");
  expect(calls("history").length).toBeGreaterThan(count);
  readOnly();
  await act(async () => { fleet.setState({ capabilities: caps }); });
  expect(db("list")).toBeEnabled();
  expect(absent("db-selection")).toBeNull();
  expect(calls("start")).toHaveLength(0);
  await review();
  expect(calls("review")).toHaveLength(2);
  expect(calls("start")).toHaveLength(0);
});

it("refuses to start after a transient sync error between the two tree decisions", async () => {
  await open();
  await review();
  const old = screen.getByTestId("confirm-dialog-confirm");
  await act(async () => {
    fleet.setState({ error: "orch.error.resyncRequired" });
    fleet.setState({ error: null });
    fireEvent.click(old);
  });
  expect(calls("start")).toHaveLength(0);
  expect(dialog()).toBeNull();
  expect(absent("remote-pin")).toBeNull();
  expect(db("list")).toBeEnabled();
});

it("exposes only a verified history in the browser example when its SSH catalog is unavailable", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=historyOnly");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const taskButton = await screen.findByTestId("fleet-task-item-T-141");
  await act(async () => { fireEvent.click(taskButton); });
  expect(fleet.getState().capabilities).not.toContain("ssh.tree");
  readOnly();
  expect(db("history")).toHaveTextContent("disp-141 · " + operationId);
  expect(db("history")).toHaveTextContent("cannot confirm current access");
  expect(db("history")).not.toHaveTextContent(/Available until|Recorded deadline|ready|release\.invalid|docs\/guide/);
  await click("refresh");
  readOnly();
  const requests = invoke.mock.calls.flatMap(([cmd, args]) => cmd === endpoint ? [args.request] : []);
  expect(requests.length).toBeGreaterThanOrEqual(2);
  for (const request of requests) expect(request).toEqual({ ...binding, command: { type: "history" } });
});

it.each(["reading", "ready"] as const)("cannot stop a %s tree after access loss and still observes final status", async (state) => {
  const row = sample(state);
  const view = history(row);
  await open();
  const cancel = db("cancel");
  expect(cancel).toBeEnabled();
  await act(async () => { fleet.setState({ capabilities: withoutTree }); fireEvent.click(cancel); });
  readOnly();
  expect(db("history")).toHaveTextContent("cannot confirm current access");
  expect(db("history")).not.toHaveTextContent(/Available until|Recorded deadline/);
  expect(calls("cancel")).toHaveLength(0);
  view.items = [{ ...row, state: "consumed", updatedAtMs: Date.now() }];
  await click("refresh");
  readOnly();
  expect(db("history")).toHaveTextContent("cannot confirm that the worker received");
  view.items = [row];
  await click("refresh");
  expect(db("notice")).toHaveTextContent("Could not verify");
  expect(db("history")).toBeEmptyDOMElement();
  expect(calls("cancel")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it.each(["main window", "subscription", "connection", "generation", "epoch", "locked", "empty", "transition",
  "unlock required", "selection", "settings", "new plan", "loading", "sync", "hidden", "invalid agent", "plan", "parent",
  "scope", "duplicate task", "other dispatch owner", "ambiguous run", "missing run"])(
  "will not load even read-only tree records without the original authority (%s)", async (loss) => {
    fleet.setState({ capabilities: withoutTree });
    const state = fleet.getState();
    const change = (patch: Partial<OrchestrationTask>) => fleet.setState({ tasks: [{ ...task, ...patch }] });
    switch (loss) {
      case "main window": fleet.setState({ windowLabel: "other" }); break;
      case "subscription": fleet.setState({ subscriptionId: null }); break;
      case "connection": fleet.setState({ connected: false }); break;
      case "generation": fleet.setState({ generation: "other" }); break;
      case "epoch": vault.setState({ securityEpoch: 2 }); break;
      case "locked": vault.setState({ state: "locked" }); break;
      case "empty": vault.setState({ state: "empty" }); break;
      case "transition": vault.setState({ transitionPending: true }); break;
      case "unlock required": vault.setState({ requiresUnlock: true }); break;
      case "selection": fleet.setState({ selectedTaskId: "other" }); break;
      case "settings": fleet.setState({ settingsOpen: true }); break;
      case "new plan": fleet.setState({ newRunOpen: true }); break;
      case "loading": fleet.setState({ loading: true }); break;
      case "sync": fleet.setState({ error: "orch.error.resyncRequired" }); break;
      case "hidden": vi.spyOn(document, "hidden", "get").mockReturnValue(true); break;
      case "invalid agent": change({ agentId: "unknown" }); break;
      case "plan": change({ planOnly: true }); break;
      case "parent": change({ parentTaskId: "ancestor" }); break;
      case "scope": change({ requestedScope: [...task.requestedScope!, "extra"] }); break;
      case "duplicate task": fleet.setState({ tasks: [task, { ...task }] }); break;
      case "other dispatch owner": fleet.setState({ tasks: [task, { ...task, id: "other" }] }); break;
      case "ambiguous run": fleet.setState({ runs: [...state.runs, ...state.runs] }); break;
      case "missing run": fleet.setState({ runs: [] }); break;
    }
    await open();
    if (absent("db-refresh")) await click("refresh");
    expect(calls("history")).toHaveLength(0);
    expect(calls("list")).toHaveLength(0);
    expect(calls("cancel")).toHaveLength(0);
  },
);

it.each(["dispatchId", "taskId", "generation", "extra"])("refuses a read-only history reply for %s", async (field) => {
  fleet.setState({ capabilities: withoutTree });
  const row = sample();
  const view = { ...binding, status: "history", items: [row] };
  invoke.mockResolvedValueOnce(field === "extra" ? { ...view, items: [{ ...row, content: "hidden sample" }] }
    : { ...view, [field]: "another" });
  await open();
  readOnly();
  expect(db("notice")).toHaveTextContent("Could not verify");
  expect(db("history")).toBeEmptyDOMElement();
  expect(screen.queryByText(/hidden sample/)).toBeNull();
  // A refresh resumes polling. Both the refresh and subsequent polls
  // must return the same operation until the fixture explicitly changes it.
  history(row);
  await click("refresh");
  expect(db("history")).toHaveTextContent(operationId);
  expect(absent("db-notice")).toBeNull();
  readOnly();
});

it.each(["slot", "operation", "catalog", "subscription", "loading", "Vault"])(
  "rejects original consent after a transient change of %s during review", async (loss) => {
    await open();
    await review();
    const state = fleet.getState();
    const security = vault.getState();
    const approve = screen.getByTestId("confirm-dialog-confirm");
    await act(async () => {
      switch (loss) {
        case "slot": fleet.setState({ tasks: [{ ...task, slotHeld: false }] }); break;
        case "operation": fleet.setState({ tasks: [{ ...task, operationId }] }); break;
        case "catalog": fleet.setState({ capabilities: withoutTree }); break;
        case "subscription": fleet.setState({ subscriptionId: "second" }); break;
        case "loading": fleet.setState({ loading: true }); break;
        case "Vault": vault.setState({ transitionPending: true }); break;
      }
      vault.setState(security, true);
      fleet.setState(state, true);
      fireEvent.click(approve);
    });
    expect(calls("start")).toHaveLength(0);
    expect(dialog()).toBeNull();
    expect(absent("remote-pin")).toBeNull();
    expect(db("list")).toBeEnabled();
  },
);

it("does not disclose a delayed read-only result after losing the unlocked Vault", async () => {
  fleet.setState({ capabilities: withoutTree });
  let finish!: (reply: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  await open();
  expect(calls("history")).toEqual([{ ...binding, command: { type: "history" } }]);
  await act(async () => { vault.setState({ state: "locked" }); });
  await act(async () => { finish({ ...binding, status: "history", items: [sample()] }); });
  expect(absent("db-session")).toBeNull();
  expect(screen.queryByText(new RegExp(operationId))).toBeNull();
  expect(calls("history")).toHaveLength(1);
});

it("keeps the read-only restriction and the unavailable comparison warning in Chinese", async () => {
  setLocale("zh-CN");
  fleet.setState({ capabilities: withoutTree });
  history(sample());
  await open();
  expect(db("session")).toHaveTextContent("当前只能查看任务记录");
  expect(db("history")).toHaveTextContent("无法确认当前仍可访问核对结果");
  expect(absent("db-cancel")).toBeNull();
});
