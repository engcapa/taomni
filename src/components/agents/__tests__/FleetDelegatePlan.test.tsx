import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { catalogPins } from "../../../lib/orchestration/agentCatalog";
import { validDelegateBudget } from "../../../lib/orchestration/delegatePlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const control = (name: string) => screen.getByTestId("fleet-" + name);
const change = (name: string, value: string) => fireEvent.change(control(name), { target: { value } });
const calls = (cmd: string) => invoke.mock.calls.filter(([, args]) => args?.request?.command === cmd);
const delegateBudget = { limitNano: "2500000000", turnNano: "1250000000" };

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=delegate-plan");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Review fixture");
  change("new-run-project", "repo");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function plan() {
  change("new-run-agent", "Codex");
  fireEvent.click(control("request-delegate"));
  change("delegate-limit", "2.5");
  change("delegate-turn", "1.25");
  fireEvent.click(control("new-run-submit"));
  await screen.findByTestId("fleet-approve-delegate");
}

it("requires a budget for both holds and excludes write, domain and model scopes", async () => {
  expect(control("request-delegate")).not.toBeChecked();
  change("new-run-scope", "edit");
  expect(control("request-delegate")).toBeDisabled();
  change("new-run-scope", "read");
  fireEvent.click(control("request-model"));
  expect(control("request-delegate")).toBeDisabled();
  fireEvent.click(control("request-model"));
  fireEvent.click(control("request-delegate"));
  expect(control("request-model")).toBeDisabled();
  expect(control("new-run-scope")).toBeDisabled();
  expect(control("request-file-stat")).toBeDisabled();
  expect(control("plan-scope")).toHaveTextContent("delegate.task");
  const submit = control("new-run-submit");
  expect(submit).toBeDisabled();
  change("delegate-limit", "2.5");
  for (const amount of ["0", "-1", "1e-9", "1.2500000001", "1.250000001"]) {
    change("delegate-turn", amount);
    expect(control("delegate-invalid")).toHaveTextContent("at least one child");
    expect(submit).toBeDisabled();
  }
  change("delegate-turn", "1.250000000");
  expect(submit).toBeEnabled();
  change("new-run-agent", "Codex");
  expect(control("request-delegate")).not.toBeChecked();
  fireEvent.click(control("request-delegate"));
  expect(control("delegate-turn")).toHaveValue("");
  expect(submit).toBeDisabled();
  act(() => vault.setState({ requiresUnlock: true }));
  expect(submit).toBeDisabled();
  expect(screen.queryByTestId("fleet-delegate-limit")).toBeNull();
  expect(calls("run.plan")).toHaveLength(0);
});

it("sends exact nano-USD amounts and insists on the original approval receipt", async () => {
  await plan();
  expect(calls("run.plan")[0][1].request.params).toMatchObject({
    leadAgent: "Codex", delegateBudget, requestedScope: ["worktree:read", "delegate.task"],
  });
  const summary = control("delegate-summary");
  expect(summary).toHaveTextContent("Allow Codex");
  expect(summary).toHaveTextContent("Run budget USD 2.5, reserve USD 1.25");
  const approve = control("plan-approve");
  expect(approve).toBeDisabled();
  fireEvent.click(control("approve-delegate"));
  expect(approve).toBeEnabled();
  await act(async () => { fireEvent.click(approve); });
  expect(calls("run.approve")[0][1].request.params).toMatchObject({
    approvedScope: ["worktree:read", "delegate.task"], delegateReview: "d".repeat(64),
  });
  expect(control("error-banner")).toHaveTextContent("plan or its budget changed");
  expect(approve).toBeDisabled();
  expect(control("approve-delegate")).toBeDisabled();
  expect(control("approve-delegate")).not.toBeChecked();
  expect(control("plan-cancel")).toBeEnabled();
  act(() => setLocale("zh-CN"));
  expect(summary).toHaveTextContent("每回合预留 1.25 美元");
  expect(control("error-banner")).toHaveTextContent("委派计划或预算已变更");
  await act(async () => { fireEvent.click(control("reconnect")); });
  expect(control("approve-delegate")).toBeEnabled();
  expect(control("approve-delegate")).not.toBeChecked();
  expect(control("plan-approve")).toBeDisabled();
  await act(async () => { fireEvent.click(control("plan-cancel")); });
  expect(calls("run.approve").at(-1)?.[1].request.params.decision).toBe("cancel");
  expect(screen.queryByTestId("fleet-approve-delegate")).toBeNull();
});

it("drops earlier selection after a Vault transition, target change or malformed budget", async () => {
  await plan();
  const approve = control("plan-approve");
  fireEvent.click(control("approve-delegate"));
  act(() => vault.setState({ transitionPending: true }));
  expect(approve).toBeDisabled();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 3 }));
  expect(control("approve-delegate")).not.toBeChecked();
  fireEvent.click(control("approve-delegate"));
  const rows = fleet.getState().tasks;
  act(() => fleet.setState({ tasks: rows.map((t) => t.delegatePlan ? { ...t, revision: "2" } : t) }));
  expect(approve).toBeDisabled();
  fireEvent.click(control("approve-delegate"));
  act(() => fleet.setState({ tasks: rows.map((t) => t.delegatePlan
    ? { ...t, delegatePlan: { ...t.delegatePlan, review: "bad" } } : t) }));
  expect(approve).toBeDisabled();
  expect(control("plan-cancel")).toBeEnabled();
  act(() => fleet.setState({ tasks: rows, windowLabel: "detached" }));
  expect(approve).toBeDisabled();
  expect(calls("run.approve")).toHaveLength(0);
});

it("guards programmatic submissions and refuses a cross-run or partial approval receipt", async () => {
  const input = { delegateBudget, leadAgent: "Codex", projectId: "repo", objective: "review", baseRef: "main" };
  for (const change of [
    { allowWrite: true }, { requestModel: true }, { requestFileStat: true }, { leadAgent: "Taomni Built-in" },
    { leadAgent: "pty:aider" }, { delegateBudget: { ...delegateBudget, limitNano: "1" } },
    { delegateBudget: { ...delegateBudget, turnNano: "00001" } },
  ]) expect(await fleet.getState().createRunWithTasks({ ...input, ...change })).toBe(false);
  expect(calls("run.plan")).toHaveLength(0);
  expect(validDelegateBudget({ limitNano: "2", turnNano: "1" })).toBe(true);
  expect(validDelegateBudget({ limitNano: "1000000000000000000", turnNano: "1" })).toBe(false);
  await plan();
  const state = fleet.getState();
  const task = state.tasks.find((t) => t.delegatePlan)!;
  const scope = ["worktree:read", "delegate.task"];
  expect(await state.approvePlan(task.runId, "approve", "repo", "main", scope, "f".repeat(64))).toBe(false);
  expect(calls("run.approve")).toHaveLength(0);
  for (const change of [{ runId: "other" }, { affectedTasks: 2 }, { decision: "cancel" }]) {
    invoke.mockResolvedValueOnce({ ok: true, result: { runId: task.runId, decision: "approve", affectedTasks: 1, ...change } });
    await act(async () => {
      expect(await state.approvePlan(task.runId, "approve", "repo", "main", scope, task.delegatePlan!.review)).toBe(false);
    });
    expect(control("error-banner")).toHaveTextContent("receipt could not be verified");
    const count = calls("run.approve").length;
    expect(await state.approvePlan(task.runId, "approve", "repo", "main", scope, task.delegatePlan!.review)).toBe(false);
    expect(calls("run.approve")).toHaveLength(count);
    await act(async () => { fireEvent.click(control("reconnect")); });
  }
});

it("keeps the preset selector keyboard-accessible when many agents are configured", () => {
  const ptyPresets = [...catalogPins].filter(([, [, transport]]) => transport === "pty").map(([id, [name]], i) => ({
    id, name, version: "1.0", peerRef: (i + 1).toString(16).padStart(64, "0"),
  }));
  expect(ptyPresets).toHaveLength(37);
  act(() => fleet.setState({ ptyPresets }));
  expect(vault.getState().state).toBe("empty");
  expect(control("new-run-agent").querySelector("option[value^='pty:']")).toBeNull();
  expect(control("new-run-agent")).not.toHaveAttribute("role", "combobox");
  act(() => vault.setState({ state: "unlocked" }));
  const agent = control("new-run-agent");
  expect(agent).toHaveAttribute("role", "combobox");
  agent.focus();
  fireEvent.keyDown(agent, { key: "End" });
  expect(agent).toHaveAttribute("aria-expanded", "true");
  fireEvent.keyDown(agent, { key: "Enter" });
  expect(agent).toHaveAttribute("data-value", "pty:custom-pty");
  expect(screen.queryByTestId("fleet-request-delegate")).toBeNull();
  expect(control("plan-scope")).toHaveTextContent("pty.review");
});

async function statusPlan() {
  change("new-run-agent", "Codex");
  fireEvent.click(control("request-delegate"));
  expect(control("request-child-status")).not.toBeChecked();
  fireEvent.click(control("request-child-status"));
  expect(control("plan-scope")).toHaveTextContent("delegate.status");
  change("delegate-limit", "2.5");
  change("delegate-turn", "1.25");
  fireEvent.click(control("new-run-submit"));
  await screen.findByTestId("fleet-approve-child-status");
}

it("requires a separately approved status read for only the original direct child", async () => {
  await statusPlan();
  const requestedScope = ["worktree:read", "delegate.task", "delegate.status"];
  expect(calls("run.plan")[0][1].request.params).toMatchObject({
    requestedScope, delegateBudget: { ...delegateBudget, childStatus: true },
  });
  const primary = control("approve-delegate");
  const child = control("approve-child-status");
  const approve = control("plan-approve");
  expect(child).toBeDisabled();
  fireEvent.click(primary);
  expect(child).toBeEnabled();
  expect(approve).toBeDisabled();
  expect(control("child-status-summary")).toHaveTextContent("only the child tasks it created in this dispatch");
  fireEvent.click(child);
  expect(approve).toBeEnabled();
  fireEvent.click(primary);
  expect(child).not.toBeChecked();
  expect(approve).toBeDisabled();
  fireEvent.click(primary);
  fireEvent.click(child);
  await act(async () => { fireEvent.click(approve); });
  expect(calls("run.approve")).toHaveLength(1);
  expect(calls("run.approve")[0][1].request.params).toMatchObject({
    approvedScope: requestedScope, delegateReview: "d".repeat(64),
  });
  expect(control("error-banner")).toHaveTextContent("plan or its budget changed");
  expect(child).not.toBeChecked();
  expect(approve).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(control("child-status-summary")).toHaveTextContent("本次派发中自己直接创建的子任务");
  await act(async () => { fireEvent.click(control("reconnect")); });
  expect(control("approve-child-status")).not.toBeChecked();
  expect(control("approve-delegate")).not.toBeChecked();
  expect(control("plan-cancel")).toBeEnabled();
});

it("discards both status approvals on scope, owner, Vault, budget and capability changes", async () => {
  await statusPlan();
  const { tasks, capabilities } = fleet.getState();
  const old = tasks.find((t) => t.delegatePlan)!;
  const prepare = () => {
    fireEvent.click(control("approve-delegate"));
    fireEvent.click(control("approve-child-status"));
    expect(control("plan-approve")).toBeEnabled();
  };
  for (const change of [
    { tasks: tasks.map((t) => t !== old ? t : { ...t, requestedScope: ["worktree:read", "delegate.task"] }) },
    { windowLabel: "detached" }, { capabilities: capabilities.filter((c) => c !== "delegate.status") },
    { tasks: tasks.map((t) => t !== old ? t : { ...t, delegatePlan: { ...t.delegatePlan!, budget: delegateBudget } }) },
  ]) {
    prepare();
    act(() => fleet.setState(change));
    expect(control("plan-approve")).toBeDisabled();
    expect(screen.queryByTestId("fleet-approve-child-status")).toBeNull();
    act(() => fleet.setState({ tasks, capabilities, windowLabel: "main" }));
    expect(control("approve-delegate")).not.toBeChecked();
    expect(control("approve-child-status")).not.toBeChecked();
  }
  prepare();
  act(() => vault.setState({ transitionPending: true }));
  expect(control("plan-approve")).toBeDisabled();
  expect(await fleet.getState().approvePlan(old.runId, "approve", "repo", "main", old.requestedScope, old.delegatePlan!.review)).toBe(false);
  act(() => vault.setState({ transitionPending: false, securityEpoch: 12 }));
  expect(control("approve-delegate")).not.toBeChecked();
  expect(control("approve-child-status")).not.toBeChecked();
  expect(calls("run.approve")).toHaveLength(0);
});

it("does not silently add or drop status access in a direct store request", async () => {
  for (const childStatus of [false, null, "true", 1, undefined]) {
    expect(validDelegateBudget({ ...delegateBudget, childStatus })).toBe(false);
  }
  expect(validDelegateBudget({ ...delegateBudget, childStatus: true })).toBe(true);
  await statusPlan();
  const state = fleet.getState();
  const task = state.tasks.find((t) => t.delegatePlan)!;
  for (const scope of [
    [], ["worktree:read"], ["worktree:read", "delegate.task"], ["worktree:read", "delegate.status"],
    ["worktree:read", "delegate.task", "delegate.task"], [...task.requestedScope!, "worktree:write"],
  ]) {
    expect(await state.approvePlan(task.runId, "approve", "repo", "main", scope, task.delegatePlan!.review)).toBe(false);
  }
  expect(await state.approvePlan(task.runId, "approve", "other", "main", task.requestedScope, task.delegatePlan!.review)).toBe(false);
  expect(calls("run.approve")).toHaveLength(0);
});

it("keeps legacy provider capability and the default creation grant independent", async () => {
  const capabilities = fleet.getState().capabilities.filter((c) => c !== "delegate.status");
  act(() => fleet.setState({ capabilities }));
  const input = { delegateBudget: { ...delegateBudget, childStatus: true as const },
    leadAgent: "Codex", projectId: "repo", objective: "inspect", baseRef: "main" };
  expect(await fleet.getState().createRunWithTasks(input)).toBe(false);
  expect(calls("run.plan")).toHaveLength(0);
  await plan();
  expect(screen.queryByTestId("fleet-approve-child-status")).toBeNull();
  fireEvent.click(control("approve-delegate"));
  expect(control("plan-approve")).toBeEnabled();
  expect(calls("run.plan")[0][1].request.params.requestedScope).toEqual(["worktree:read", "delegate.task"]);
});
