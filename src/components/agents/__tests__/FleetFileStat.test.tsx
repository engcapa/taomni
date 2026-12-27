import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationRun, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetRunTools } from "../FleetRunTools";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => { cleanup(); vault.setState(vault.getInitialState(), true); });

it("inspects only an explicitly scoped current worktree file and drops stale metadata without reading file contents", async () => {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const run: OrchestrationRun = { ...snap.runs[0], state: "active" };
  const task: OrchestrationTask = { ...snap.tasks[0], dispatchState: "active", requestedScope: ["worktree:read", "fs.stat"] };
  fleet.setState({ generation: snap.generation, windowLabel: "main", connected: true, tasks: [task], runs: [run] });
  const response = { ok: true, result: {
    action: "fs.stat", runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId,
    kind: "regular-file", sizeBytes: "9007199254740993", modifiedAtUnixMs: "1700000000000",
  } };
  let mode: "ok" | "denied" | "invalid" | "pending" = "ok";
  let calls = 0;
  let deferred: ((value: unknown) => void) | undefined;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "mobile_status") return { enabled: false, address: null, devices: [] };
    const req = args?.request as { command: string; params: Record<string, unknown> } | undefined;
    if (req?.command === "domain.execute" && req.params.action === "fs.stat") {
      calls += 1;
      expect(req.params).toEqual({ action: "fs.stat", runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId, path: "docs/report.md" });
      if (mode === "denied") return { ok: false, error: { messageKey: "orch.error.previewOnly" } };
      if (mode === "invalid") return { ok: true, result: { ...response.result, dispatchId: "foreign" } };
      if (mode === "pending") return new Promise((resolve) => { deferred = resolve; });
      return response;
    }
    return invokeOrchestration(cmd, args);
  });
  const props = { run, task, onClose: vi.fn() };
  const view = render(<FleetRunTools {...props} />);
  const read = screen.getByTestId("fleet-file-stat-read");
  const path = screen.getByTestId("fleet-file-stat-path");
  expect(read).toBeDisabled();
  for (const value of ["../report.md", "docs/.private", "/absolute", "docs//report.md"]) {
    fireEvent.change(path, { target: { value } });
    expect(read).toBeDisabled();
    expect(path).toHaveAttribute("aria-invalid", "true");
  }
  expect(calls).toBe(0);
  fireEvent.change(path, { target: { value: "docs/report.md" } });
  expect(path).toHaveAttribute("aria-invalid", "false");
  fireEvent.keyDown(path, { key: "Enter", isComposing: true, keyCode: 229 });
  expect(calls).toBe(0);
  fireEvent.keyDown(path, { key: "Enter" });
  expect(await screen.findByTestId("fleet-file-stat-result")).toHaveTextContent("9007199254740993");
  act(() => vault.setState({ state: "locked", securityEpoch: 1, requiresUnlock: true }));
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  expect(read).toBeDisabled();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 2, requiresUnlock: false }));
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  mode = "pending";
  fireEvent.click(read);
  await waitFor(() => expect(deferred).toBeDefined());
  act(() => vault.setState({ state: "locked", securityEpoch: 3, requiresUnlock: true }));
  await act(async () => { deferred?.(response); });
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 4, requiresUnlock: false }));
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  deferred = undefined;
  mode = "denied";
  fireEvent.click(read);
  expect(await screen.findByTestId("fleet-file-stat-error")).toHaveTextContent("orch.error.previewOnly");
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  mode = "invalid";
  fireEvent.click(read);
  expect(await screen.findByTestId("fleet-file-stat-error")).not.toHaveTextContent("orch.error.previewOnly");
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  mode = "pending";
  fireEvent.click(read);
  await waitFor(() => expect(deferred).toBeDefined());
  expect(path).toBeDisabled();
  const next = { ...task, activeDispatchId: "new-attempt" };
  act(() => fleet.setState({ tasks: [next] }));
  view.rerender(<FleetRunTools {...props} task={next} />);
  await act(async () => { deferred?.(response); });
  expect(screen.queryByTestId("fleet-file-stat-result")).toBeNull();
  expect(screen.getByTestId("fleet-file-stat-path")).toHaveValue("");
  view.rerender(<FleetRunTools {...props} task={{ ...next, requestedScope: ["fs.stat"] }} />);
  expect(screen.queryByTestId("fleet-file-stat-read")).toBeNull();
});

it("browser preview never returns fabricated metadata", async () => {
  const response = await invokeOrchestration<{ ok: boolean; result?: unknown; error?: { messageKey: string } }>(
    "orchestration_request", { request: { requestId: "read-file-stat", command: "domain.execute", params: { action: "fs.stat", path: "docs/report.md" } } }
  );
  expect(response.ok).toBe(false);
  expect(response.error?.messageKey).toBe("orch.error.previewOnly");
  expect(response.result).toBeUndefined();
});
