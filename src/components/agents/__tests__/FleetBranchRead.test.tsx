import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationRun, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetRunTools } from "../FleetRunTools";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(cleanup);

it("reads one selected dispatch, shows its real receipt, and hides an old response after ownership changes", async () => {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const run: OrchestrationRun = { ...snap.runs[0], state: "active" };
  const task: OrchestrationTask = { ...snap.tasks[0], dispatchState: "active" };
  fleet.setState({ generation: snap.generation, windowLabel: "main", connected: true, tasks: [task], runs: [run] });
  let deferred: ((value: unknown) => void) | undefined;
  const response = { ok: true, result: {
    runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId, branch: "taomni/task",
    headOid: "a".repeat(40), baseCommit: "b".repeat(40),
  } };
  let pending = false;
  let failNext = false;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "mobile_status") return { enabled: false, address: null, devices: [] };
    const request = args?.request as { command: string; params: Record<string, unknown> } | undefined;
    if (request?.command === "domain.execute" && request.params.action === "git.branch") {
      expect(request.params).toEqual({ action: "git.branch", runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId });
      if (failNext) return { ok: false, error: { messageKey: "orch.error.branchIdentityChanged" } };
      if (pending) return new Promise((resolve) => { deferred = resolve; });
      return response;
    }
    return invokeOrchestration(cmd, args);
  });
  const props = { run, task, onClose: vi.fn() };
  const view = render(<FleetRunTools {...props} />);
  const read = screen.getByTestId("fleet-branch-read");
  fireEvent.click(read);
  const receipt = await screen.findByTestId("fleet-tools-result");
  expect(receipt).toHaveTextContent("taomni/task");
  expect(receipt).toHaveTextContent("a".repeat(40));
  expect(receipt).toHaveTextContent("b".repeat(40));
  failNext = true;
  fireEvent.click(read);
  expect(await screen.findByRole("alert")).toHaveTextContent(/could not be verified|无法核实/);
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  failNext = false;
  pending = true;
  fireEvent.click(read);
  await waitFor(() => expect(deferred).toBeDefined());
  expect(read).toBeDisabled();
  const changed = { ...task, activeDispatchId: "new-attempt" };
  view.rerender(<FleetRunTools {...props} task={changed} />);
  await act(async () => { deferred?.(response); });
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  view.rerender(<FleetRunTools {...props} task={{ ...changed, dispatchState: "fenced" }} />);
  expect(screen.queryByTestId("fleet-branch-read")).toBeNull();
});
