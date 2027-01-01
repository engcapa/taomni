import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationRun, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetTaskDetail } from "../FleetTaskDetail";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const source = location.href;
const agents = ["Claude Code", "Codex", "ACP · Gemini", "DeepSeek API"];
const capabilities = ["run.plan", "run.approve", "run.tools", "model.review", "model.responses", "model.gemini", "model.deepseekChat"];
const model = () => screen.getByTestId("fleet-approve-model");
const approve = () => screen.getByTestId("fleet-plan-approve");
const cancel = () => screen.getByTestId("fleet-plan-cancel");
const status = () => screen.getByTestId("fleet-model-plan-status");
const recheck = () => screen.getByTestId("fleet-model-plan-recheck");
const approvals = () => invoke.mock.calls.filter(([, args]) => args?.request?.command === "run.approve");

function snapshot(agentId = "Claude Code") {
  const run: OrchestrationRun = { id: "run", state: "active", leadAgent: agentId, projectId: "/safe",
    baseRef: "main", objective: "Review a public file", policyVersion: "v1", createdAtMs: 12 };
  const task: OrchestrationTask = { id: "task", runId: run.id, title: "Review", branch: "branch", agentId,
    attemptCount: 0, retryFailureStreak: 0, revision: "1", state: "ready", planOnly: true, createdAtMs: 13,
    updatedAtMs: 13, requestedScope: ["worktree:read", "model.request"], dependsOn: [] };
  return { generation: "profile", subscriptionId: "first", windowLabel: "main", watermarkSeq: "13", capabilities,
    tasks: [task], runs: [run], approvals: [], questions: [], settings: { activeSlots: 0, maxConcurrentSlots: 2 } };
}

function Detail() {
  const task = fleet((s) => s.tasks[0]);
  return <AppDialogProvider><FleetTaskDetail task={task} annotations={[]} approvals={[]} question={undefined}
    reconciled={false} onDecideApproval={vi.fn()} onAnswerQuestion={vi.fn()} onReconcileUnknown={vi.fn()}
    onStopTask={vi.fn()} onRetryTask={vi.fn()} onAddAnnotation={vi.fn()} onResolveAnnotation={vi.fn()}
    onSendAnnotations={vi.fn()} /></AppDialogProvider>;
}

function mount(agent?: string) {
  fleet.setState({ ...snapshot(agent), connected: true, selectedTaskId: "task" });
  render(<Detail />);
  fireEvent.click(model());
  expect(approve()).toBeEnabled();
}

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockResolvedValue(true);
});

afterEach(() => {
  cleanup();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  vi.restoreAllMocks();
  setLocale(locale);
  history.replaceState({}, "", source);
});

it.each(agents)("requires fresh confirmation for %s after resubscription, with ordinary cancel intact", (agent) => {
  mount(agent);
  act(() => fleet.setState({ subscriptionId: "second" }));
  expect(model()).not.toBeChecked();
  expect(approve()).toBeDisabled();
  expect(cancel()).toBeEnabled();
  fireEvent.click(model());
  expect(approve()).toBeEnabled();
  act(() => fleet.setState({ syncedAt: 123, tasks: structuredClone(fleet.getState().tasks) }));
  expect(model()).toBeChecked();
  expect(approvals()).toHaveLength(0);
});

it.each(["subscription", "window", "vault", "transition", "approval", "broker", "project", "base", "commit",
  "objective", "revision", "visibility", "selection", "duplicate", "agent", "scope", "error"])(
  "invalidates the checkbox immediately across transient %s loss before the next render", (change) => {
    mount("Codex");
    const state = fleet.getState();
    const task = state.tasks[0];
    const run = state.runs[0];
    const hidden = vi.spyOn(document, "hidden", "get");
    act(() => {
      if (change === "subscription") fleet.setState({ subscriptionId: "replacement" });
      if (change === "window") fleet.setState({ windowLabel: "secondary" });
      if (change === "vault") vault.setState({ state: "locked" });
      if (change === "transition") vault.setState({ transitionPending: true });
      if (change === "approval") fleet.setState({ capabilities: capabilities.filter((v) => v !== "run.approve") });
      if (change === "error") fleet.setState({ error: "orch.error.resyncRequired" });
      if (change === "broker") fleet.setState({ capabilities: capabilities.filter((v) => v !== "model.responses") });
      if (change === "project") fleet.setState({ runs: [{ ...run, projectId: "/other" }] });
      if (change === "base") fleet.setState({ runs: [{ ...run, baseRef: "release" }] });
      if (change === "commit") fleet.setState({ tasks: [{ ...task, baseCommit: "b".repeat(40) }] });
      if (change === "objective") fleet.setState({ runs: [{ ...run, objective: "Other question" }] });
      if (change === "revision") fleet.setState({ tasks: [{ ...task, revision: "2" }] });
      if (change === "selection") fleet.setState({ selectedTaskId: "other" });
      if (change === "duplicate") fleet.setState({ tasks: [task, { ...task, id: "extra" }] });
      if (change === "agent") fleet.setState({ tasks: [{ ...task, agentId: "Claude Code" }] });
      if (change === "scope") fleet.setState({ tasks: [{ ...task, requestedScope: [...task.requestedScope!, "worktree:write"] }] });
      if (change === "visibility") {
        hidden.mockReturnValue(true);
        document.dispatchEvent(new Event("visibilitychange"));
        hidden.mockReturnValue(false);
        document.dispatchEvent(new Event("visibilitychange"));
      }
      fleet.setState(state);
      vault.setState({ state: "unlocked", transitionPending: false });
      fireEvent.click(approve());
    });
    expect(approvals()).toHaveLength(0);
    expect(approve()).toBeDisabled();
    expect(model()).not.toBeChecked();
    expect(cancel()).toBeEnabled();
  },
);

it("cannot carry approval to another project or objective with an unchanged revision", () => {
  mount("ACP · Gemini");
  const run = fleet.getState().runs[0];
  act(() => fleet.setState({ runs: [{ ...run, projectId: "/another", objective: "Replacement question" }] }));
  expect(model()).not.toBeChecked();
  expect(approve()).toBeDisabled();
  fireEvent.click(model());
  expect(approve()).toBeEnabled();
  act(() => fleet.setState({ capabilities: capabilities.filter((c) => c !== "run.approve") }));
  expect(screen.queryByTestId("fleet-approve-model")).toBeNull();
  expect(approve()).toBeDisabled();
  expect(cancel()).toBeEnabled();
});

it.each([
  ["model-review", "Claude Code", "unknown"],
  ["responses-review", "Codex", "rejected"],
  ["gemini-review", "ACP · Gemini", "unknown"],
  ["deepseek-review", "DeepSeek API", "rejected"],
])("reads back %s after a %s plan decision is %s without resending", async (mode, agent, outcome) => {
  history.replaceState({}, "", "/?fleetFixture=" + mode + "&modelPlanReply=" + outcome);
  invoke.mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
  expect(await fleet.getState().createRunWithTasks({ objective: "Review public material", projectId: "/safe",
    baseRef: "main", leadAgent: agent, requestModel: true })).toBe(true);
  render(<Detail />);
  fireEvent.click(model());
  fireEvent.click(approve());
  const message = await screen.findByTestId("fleet-model-plan-status");
  await waitFor(() => expect(message).toHaveTextContent(outcome === "unknown" ? "Could not confirm" : "was rejected"));
  expect(approvals()).toHaveLength(1);
  expect(model()).not.toBeChecked();
  expect(model()).toBeDisabled();
  expect(approve()).toBeDisabled();
  expect(cancel()).toBeEnabled();
  expect(within(message).queryByRole("button")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(status()).toHaveTextContent(outcome === "unknown" ? "未能确认" : "已拒绝");
  fireEvent.click(recheck());
  await waitFor(() => expect(model()).toBeEnabled());
  expect(approvals()).toHaveLength(1);
  expect(model()).not.toBeChecked();
  expect(approve()).toBeDisabled();
  expect(screen.queryByTestId("fleet-model-plan-recheck")).toBeNull();
  expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_model_review")).toBe(false);
});

it("keeps the approval pending across remount, then waits for a distinct execution snapshot", async () => {
  mount();
  let finish!: (reply: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }))
    .mockResolvedValueOnce({ ...snapshot(), watermarkSeq: "14" });
  fireEvent.click(approve());
  expect(status()).toHaveTextContent("Waiting for a plan approval receipt");
  cleanup();
  render(<Detail />);
  expect(model()).toBeDisabled();
  expect(approve()).toBeDisabled();
  expect(cancel()).toBeDisabled();
  expect(screen.queryByTestId("fleet-model-plan-recheck")).toBeNull();
  const { requestId } = approvals()[0][1].request;
  await act(async () => finish({ requestId, ok: true, seq: "14", next: "observe_run",
    result: { runId: "run", decision: "approve", affectedTasks: 1 } }));
  expect(status()).toHaveTextContent("Core received the plan approval");
  expect(status()).toHaveTextContent("Each model request still needs your review");
  expect(approve()).toBeDisabled();
  expect(cancel()).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(status()).toHaveTextContent("请查看任务状态确认执行情况");
  invoke.mockResolvedValueOnce({ ...snapshot(), watermarkSeq: "15",
    tasks: [{ ...snapshot().tasks[0], revision: "2", planOnly: false }] });
  fireEvent.click(recheck());
  await waitFor(() => expect(fleet.getState().tasks[0].planOnly).toBe(false));
  expect(screen.queryByTestId("fleet-model-plan-status")).toBeNull();
  expect(screen.queryByTestId("fleet-model-review")).toBeNull();
  expect(approvals()).toHaveLength(1);
});

it("clears consent through a failed refresh and keeps the next choice independent", async () => {
  mount();
  invoke.mockRejectedValueOnce(new Error("private diagnostic"));
  await act(async () => fleet.getState().refresh());
  expect(screen.queryByTestId("fleet-approve-model")).toBeNull();
  expect(document.body).not.toHaveTextContent("private diagnostic");
  invoke.mockResolvedValueOnce(snapshot());
  await act(async () => fleet.getState().refresh());
  expect(model()).not.toBeChecked();
  expect(approve()).toBeDisabled();
  fireEvent.click(model());
  expect(approve()).toBeEnabled();
  expect(approvals()).toHaveLength(0);
});
