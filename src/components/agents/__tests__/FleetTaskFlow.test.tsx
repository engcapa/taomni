import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useWorkspacePlatformStore as workspace } from "../../../stores/workspacePlatformStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const workspaceId = workspace.getState().activeWorkspaceId;
const originalVault = vault.getState();
const field = (id: string) => screen.getByTestId("fleet-" + id);
const missing = (id: string) => expect(screen.queryByTestId("fleet-" + id)).toBeNull();
const task = (id: number) => field("task-item-T-" + id);
const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
const refresh = () => act(async () => { await fleet.getState().refresh(); });

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked", requiresUnlock: false, transitionPending: false });
  window.history.replaceState({}, "", "/?fleetFixture=task-flow");
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  workspace.setState({ activeWorkspaceId: workspaceId });
  vault.setState(originalVault);
});

async function open() {
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
}

it("keeps all direct dependents in the snapshot when filters hide them and preserves the actual pending action", async () => {
  await open();
  expect(field("flow-summary-T-141")).toHaveTextContent("Downstream waiting 1");
  expect(field("flow-summary-T-141")).toHaveTextContent("Review the approval request");
  expect(field("flow-next")).toHaveAttribute("aria-live", "polite");
  expect(field("flow-next")).toHaveTextContent("Review the approval request");
  expect(field("flow-gates")).toHaveTextContent("Pending1");
  expect(fleet.getState().tasks.every((row) => !Object.hasOwn(row, "flow"))).toBe(true);
  invoke.mockClear();
  fireEvent.click(field("filter-action"));
  missing("task-item-T-149");
  expect(field("flow-summary-T-141")).toHaveTextContent("Downstream waiting 1");
  act(() => task(141).focus());
  fireEvent.keyDown(task(141), { key: "ArrowDown" });
  expect(task(142)).toHaveFocus();
  expect(field("flow-next")).toHaveTextContent("Review the approval request");
  fireEvent.click(task(142));
  expect(field("flow-next")).toHaveTextContent("Review the question");
  fireEvent.change(field("question-input"), { target: { value: "local draft" } });
  fireEvent.click(field("filter-blocked"));
  missing("task-item-T-141");
  expect(field("question-input")).toHaveValue("local draft");
  expect(field("flow-summary-T-149")).toHaveTextContent("Waiting on 2");
  fireEvent.click(task(149));
  expect(field("flow-next")).toHaveTextContent("Wait for the prerequisites");
  fireEvent.click(task(148));
  expect(field("flow-dependencies")).toHaveTextContent("Waiting on2");
  expect(field("flow-dependencies")).toHaveTextContent("Failed, cancelled or circuit broken (included)1");
  expect(field("flow-next")).toHaveTextContent("Check the failed or interrupted prerequisites");
  fireEvent.click(task(146));
  expect(field("flow-next")).toHaveTextContent("Verify the unresolved outcome");
  expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_request")).toBe(false);
});

it("keeps Ready intact in the blocked filter, counts all four gate states and never infers a grant", async () => {
  await open();
  fireEvent.click(field("filter-blocked"));
  missing("task-item-T-141");
  fireEvent.click(task(147));
  expect(task(147)).toHaveTextContent("Ready");
  expect(field("flow-summary-T-147")).toHaveTextContent("Blocking gates 6");
  const gates = field("flow-gates");
  for (const count of ["Pending1", "Denied2", "Expired3", "Approved4"]) expect(gates).toHaveTextContent(count);
  expect(field("flow-next")).toHaveTextContent("Review the blocking gates");
  expect(field("task-flow")).toHaveTextContent("Actions already issued are unaffected");
  const next = await snapshot();
  next.tasks.find((task) => task.id === "T-147")!.flow!.gates = { open: 0, denied: 0, expired: 0, approved: 5 };
  invoke.mockResolvedValueOnce(next);
  await refresh();
  missing("task-item-T-147");
  expect(field("flow-gates")).toHaveTextContent("Approved5");
  expect(field("flow-next")).toHaveTextContent("Check scheduling");
  expect(fleet.getState().tasks.find((row) => row.id === "T-147")?.state).toBe("ready");
  expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_request")).toBe(false);
});

it("labels a missing projection as unknown and exposes the same snapshot in Chinese in the narrow layout", async () => {
  await open();
  fireEvent.click(task(143));
  missing("flow-summary-T-143");
  expect(field("flow-unavailable")).toHaveTextContent("Counts unavailable");
  missing("flow-dependencies");
  fireEvent.click(task(148));
  act(() => setLocale("zh-CN"));
  fireEvent.click(field("run-details"));
  const panel = within(field("run-modal"));
  expect(panel.getByTestId("fleet-flow-next")).toHaveTextContent("核对失败或中断的前置任务");
  expect(panel.getByTestId("fleet-flow-dependencies")).toHaveTextContent("等待前置任务2");
  expect(panel.getByTestId("fleet-flow-gates")).toHaveTextContent("已过期0");
  fireEvent.click(field("run-close"));
  expect(field("flow-summary-T-145")).toHaveTextContent("直接受阻下游 1");
});

it.each(["window", "subscription", "generation", "disconnect", "vault", "securityEpoch", "workspace", "tasks", "identity"])(
  "requires a new trusted snapshot after a transient %s change and rejects the old projection", async (kind) => {
    await open();
    const { taskFlows, connected, windowLabel, generation, subscriptionId, tasks } = fleet.getState();
    expect(taskFlows?.size).toBe(7);
    act(() => {
      if (kind === "vault") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      } else if (kind === "securityEpoch") {
        vault.setState((state) => ({ securityEpoch: state.securityEpoch + 1 }));
      } else if (kind === "workspace") {
        workspace.setState({ activeWorkspaceId: "other-workspace" });
        workspace.setState({ activeWorkspaceId: workspaceId });
      } else {
        if (kind === "window") fleet.setState({ windowLabel: "detached" });
        if (kind === "subscription") fleet.setState({ subscriptionId: null });
        if (kind === "generation") fleet.setState({ generation: "next-generation" });
        if (kind === "disconnect") fleet.setState({ connected: false });
        if (kind === "identity") fleet.setState({ tasks: tasks.map((row) => ({ ...row, createdAtMs: row.createdAtMs + 1 })) });
        if (kind === "tasks") fleet.setState({ tasks: tasks.map((row) => ({ ...row, revision: "2" })) });
        fleet.setState({ connected, windowLabel, generation, subscriptionId, tasks });
      }
      fleet.setState({ taskFlows });
    });
    expect(fleet.getState().taskFlows).toBeNull();
    missing("task-flow");
    missing("flow-summary-T-141");
    fireEvent.click(field("filter-blocked"));
    missing("task-item-T-147");
    await refresh();
    expect(task(147)).toBeVisible();
    expect(field("task-flow")).toBeVisible();
  },
);

it("accepts the initial empty Vault and prioritizes a new owner subscription over the prior reply", async () => {
  vault.setState({ state: "empty" });
  await open();
  expect(field("flow-gates")).toBeVisible();
  const prior = fleet.getState().subscriptionId;
  const old = await snapshot();
  old.tasks[0].title = "Superseded task";
  old.tasks[0].flow!.gates.open = 42;
  let finish!: (value: OrchestrationSubscriptionSnapshot) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  let inFlight!: Promise<void>;
  act(() => {
    inFlight = fleet.getState().refresh();
    // Initial unlock triggers a fresh private-registry subscription.
    vault.setState({ state: "unlocked" });
  });
  await waitFor(() => {
    expect(fleet.getState().subscriptionId).not.toBe(prior);
    expect(field("flow-gates")).toHaveTextContent("Pending1");
  }, { timeout: 5000 });
  const newer = fleet.getState().subscriptionId;
  await act(async () => { finish(old); await inFlight; });
  expect(fleet.getState().subscriptionId).toBe(newer);
  expect(task(141)).not.toHaveTextContent("Superseded task");
  expect(field("flow-gates")).toHaveTextContent("Pending1");
});

it("keeps ordinary refreshes usable but strips counts on late, legacy and failed snapshots", async () => {
  await open();
  expect(field("flow-gates")).toBeVisible();
  const original = fleet.getState();
  await refresh();
  expect(fleet.getState().subscriptionId).not.toBe(original.subscriptionId);
  expect(field("flow-gates")).toBeVisible();
  const next = await snapshot();
  next.tasks[0].title = "Updated task";
  let finish!: (value: OrchestrationSubscriptionSnapshot) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  let inFlight!: Promise<void>;
  act(() => {
    inFlight = fleet.getState().refresh();
    vault.setState({ state: "locked", requiresUnlock: true });
    vault.setState({ state: "unlocked", requiresUnlock: false });
  });
  await act(async () => { finish(next); await inFlight; });
  expect(task(141)).toHaveTextContent("Updated task");
  missing("task-flow");
  expect(fleet.getState().tasks.every((row) => !Object.hasOwn(row, "flow"))).toBe(true);
  const legacy = await snapshot();
  delete legacy.windowLabel;
  invoke.mockResolvedValueOnce(legacy);
  await refresh();
  expect(fleet.getState().windowLabel).toBe("main");
  missing("flow-summary-T-141");
  const previous = await snapshot();
  previous.tasks.forEach((task) => { delete task.flow; });
  invoke.mockResolvedValueOnce(previous);
  await refresh();
  missing("task-flow");
  expect(task(141)).toBeVisible();
  await refresh();
  expect(field("task-flow")).toBeVisible();
  invoke.mockRejectedValueOnce(new Error("disconnected"));
  await refresh();
  missing("task-flow");
  expect(fleet.getState().taskFlows).toBeNull();
  await refresh();
  expect(field("flow-summary-T-141")).toBeVisible();
  cleanup();
  expect(fleet.getState().taskFlows).toBeNull();
});
