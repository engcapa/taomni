import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", "/");
});

async function snapshot(frozen: boolean) {
  const data = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  data.windowLabel = "main";
  data.capabilities = ["run.tools"];
  if (frozen) {
    data.runs = data.runs.map((run) => run.id === "run-billing-1" ? { ...run, state: "frozen" as const } : run);
    data.tasks = data.tasks.map((task) => task.id === "T-141" ? { ...task, state: "failed" as const, dispatchState: "fenced", failureReason: "EXIT_UNVERIFIED" } : task);
  }
  return data;
}

it("keeps restored Run history visible while fencing stale action controls", async () => {
  invoke.mockResolvedValueOnce(await snapshot(true));
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
  expect(await screen.findByText(/This Run is frozen after restore/)).toBeVisible();
  expect(screen.queryByTestId("fleet-run-tools")).not.toBeInTheDocument();
  expect(screen.queryByTestId("fleet-task-retry")).not.toBeInTheDocument();
  expect(screen.getByTestId("fleet-approval-card")).toBeVisible();
  expect(screen.getByTestId("fleet-approval-allow")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-approval-allow"));
  fireEvent.click(screen.getByTestId("fleet-changes"));
  expect(screen.getByTestId("fleet-diff-review")).toBeVisible();
  expect(screen.getByTestId("fleet-diff-viewed-toggle")).toBeDisabled();
  expect(screen.getByTestId("fleet-diff-note-input")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-diff-viewed-toggle"));
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(screen.getByTestId("fleet-question-card")).toBeVisible();
  expect(screen.getByTestId("fleet-question-submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-task-stop")).toBeVisible();
  fireEvent.click(screen.getByTestId("fleet-question-submit"));
  const commands = invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" ? [(args?.request as Request).command] : []);
  expect(commands.filter((command) => /approve|approval\.decide|question\.answer|review\.viewed|task\.retry/.test(command))).toEqual([]);
});

it("closes an already-open tools dialog when a live Run becomes frozen", async () => {
  invoke.mockResolvedValueOnce(await snapshot(false));
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-task-item-T-141"));
  fireEvent.click(screen.getByTestId("fleet-run-tools"));
  expect(await screen.findByTestId("fleet-tools-modal")).toBeVisible();
  act(() => fleet.setState((state) => ({ runs: state.runs.map((run) => run.id === "run-billing-1" ? { ...run, state: "frozen" as const } : run) })));
  await waitFor(() => expect(screen.queryByTestId("fleet-tools-modal")).not.toBeInTheDocument());
  expect(screen.queryByTestId("fleet-run-tools")).not.toBeInTheDocument();
  expect(screen.getByText(/This Run is frozen after restore/)).toBeVisible();
});

it("explicitly reopens a settled Run via retry, without reopening archived history", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=settled-retry");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  const retry = await screen.findByTestId("fleet-task-retry");
  expect(retry).toHaveTextContent("Reopen Run and retry");
  fireEvent.click(retry);
  await waitFor(() => expect(fleet.getState().runs.find((run) => run.id === "run-billing-1")?.state).toBe("active"));
  expect(fleet.getState().tasks.find((task) => task.id === "T-143")?.state).toBe("ready");
  expect(screen.queryByTestId("fleet-task-retry")).not.toBeInTheDocument();
  act(() => fleet.setState((state) => ({
    runs: state.runs.map((run) => run.id === "run-billing-1" ? { ...run, state: "archived" as const } : run),
    tasks: state.tasks.map((task) => task.id === "T-143" ? { ...task, state: "failed" as const } : task),
  })));
  expect(await screen.findByText(/This Run is archived/)).toBeVisible();
  expect(screen.queryByTestId("fleet-task-retry")).not.toBeInTheDocument();
  expect(screen.getByTestId("fleet-diff-note-input")).toBeDisabled();
});

it("displays a cancelled preview as unapproved history without retry authority", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=cancelled-plan");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  expect(await screen.findByText(/This cancelled plan is not approved for further execution/)).toBeVisible();
  expect(screen.queryByTestId("fleet-task-retry")).not.toBeInTheDocument();
  expect(screen.queryByTestId("fleet-plan-approve")).not.toBeInTheDocument();
  expect(fleet.getState().runs.find((run) => run.id === "run-billing-1")?.state).toBe("settled");
});

it("creates an independent read-only draft from just the frozen objective with no automatic execution", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=frozen-run");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-continue-frozen"));
  expect(await screen.findByTestId("fleet-new-run-objective")).toHaveValue("Fix payment callback idempotency");
  expect(screen.getByTestId("fleet-new-run-project")).toHaveValue("");
  expect(screen.getByTestId("fleet-new-run-submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-new-run-scope")).toHaveValue("read");
  fireEvent.change(screen.getByTestId("fleet-new-run-project"), { target: { value: "reviewed-project" } });
  fireEvent.click(screen.getByTestId("fleet-new-run-submit"));
  expect(await screen.findByTestId("fleet-plan-approve")).toBeVisible();
  const requests = invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" ? [args?.request as Request] : []);
  expect(requests.filter((r) => ["run.plan", "run.approve", "task.create", "run.create"].includes(r.command)))
    .toMatchObject([{ command: "run.plan", params: { projectId: "reviewed-project", requestedScope: ["worktree:read"],
      continuationOf: { runId: "run-billing-1", generation: fleet.getState().generation } } }]);
  expect(fleet.getState().runs.find((r) => r.id === "run-billing-1")?.state).toBe("frozen");
  expect(fleet.getState().runs.find((r) => r.projectId === "reviewed-project")?.id).not.toBe("run-billing-1");
});

it("discards the recovery dialog on authority change without falling back to ordinary creation", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=frozen-run");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-continue-frozen"));
  await screen.findByTestId("fleet-new-run-modal");
  act(() => fleet.setState({ generation: "replacement" }));
  expect(screen.queryByTestId("fleet-new-run-modal")).toBeNull();
  act(() => fleet.setState({ capabilities: ["run.tools"] }));
  expect(screen.queryByTestId("fleet-continue-frozen")).toBeNull();
  expect(await fleet.getState().createRunWithTasks({ continuationOf: { generation: "replacement", runId: "run-billing-1", createdAtMs: 1 },
    projectId: "another", baseRef: "main", objective: "test", leadAgent: "Codex" })).toBe(false);
  expect(invoke.mock.calls.some(([, args]) => (args?.request as Request)?.command === "run.create")).toBe(false);
});

it("requires fresh confirmation after cancel and operation changes, then rechecks the expired batch", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  const review = await screen.findByTestId("fleet-retention-preview");
  fireEvent.click(review);
  expect(await screen.findByTestId("fleet-retention-impact")).toHaveTextContent("Eligible items: 1");
  expect(screen.getByTestId("fleet-retention-apply")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-retention-confirm"));
  fireEvent.change(screen.getByTestId("fleet-retention-mode"), { target: { value: "annual" } });
  expect(screen.getByTestId("fleet-retention-confirm")).not.toBeChecked();
  fireEvent.click(screen.getByTestId("fleet-retention-cancel"));
  await waitFor(() => expect(screen.queryByTestId("fleet-retention-modal")).toBeNull());
  fireEvent.click(review);
  expect(await screen.findByTestId("fleet-retention-confirm")).not.toBeChecked();
  fireEvent.click(screen.getByTestId("fleet-retention-confirm"));
  fireEvent.click(screen.getByTestId("fleet-retention-apply"));
  expect(await screen.findByTestId("fleet-retention-status")).toHaveTextContent("Items removed: 1");
  fireEvent.click(review);
  expect(await screen.findByTestId("fleet-retention-impact")).toHaveTextContent("Eligible items: 0");
  expect(screen.getByTestId("fleet-retention-confirm")).toBeDisabled();
  const modes = invoke.mock.calls.flatMap(([, args]) => {
    const request = args?.request as Request | undefined;
    return request?.command === "run.retention" ? [request.params.mode] : [];
  });
  expect(modes).toEqual(["preview", "preview", "apply", "preview"]);
});

it("identifies managed transcripts and scan cursors separately before confirmation", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&managedHistory=1");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  fireEvent.click(await screen.findByTestId("fleet-retention-preview"));
  const dialog = await screen.findByTestId("fleet-retention-modal");
  expect(dialog).toHaveTextContent("Unverified transcripts skipped in this review: 2");
  expect(dialog).toHaveTextContent("Managed transcript and its usage scan cursor");
  expect(dialog).toHaveTextContent("refs/taomni/artifacts/archived");
  expect(screen.getByTestId("fleet-retention-apply")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-retention-cancel"));
  await waitFor(() => expect(screen.queryByTestId("fleet-retention-modal")).toBeNull());
  expect(screen.queryByTestId("fleet-retention-status")).toBeNull();
});
