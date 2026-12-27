import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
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
