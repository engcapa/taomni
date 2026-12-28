import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationRun, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetRunTools } from "../FleetRunTools";
import { FleetApproval } from "../FleetApproval";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => { cleanup(); vault.setState(vault.getInitialState(), true); });

it("only reads an explicitly scoped relative DOCX from the current dispatch, displays plain projected text, and drops stale results", async () => {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const run: OrchestrationRun = { ...snap.runs[0], state: "active" };
  const task: OrchestrationTask = { ...snap.tasks[0], dispatchState: "active", requestedScope: ["worktree:read", "viewer.read_docx"] };
  fleet.setState({ generation: snap.generation, windowLabel: "main", connected: true, tasks: [task], runs: [run] });
  const response = { ok: true, result: {
    runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId, path: "docs/report.docx",
    projection: "docx-direct-body-paragraph-text-v1", content: "Actual <b>document</b>\n",
    sourceSha256: "a".repeat(64), sourceBytes: 1234, paragraphs: 1, omittedParagraphs: 2, omittedBodyBlocks: 1,
  } };
  let calls = 0;
  let pending = false;
  let denied = false;
  let deferred: ((value: unknown) => void) | undefined;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "mobile_status") return { enabled: false, address: null, devices: [] };
    const req = args?.request as { command: string; params: Record<string, unknown> } | undefined;
    if (req?.command === "domain.execute" && req.params.action === "viewer.read_docx") {
      calls += 1;
      expect(req.params).toEqual({ action: "viewer.read_docx", runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId, path: "docs/report.docx" });
      if (denied) return { ok: false, error: { messageKey: "orch.error.docxInvalid" } };
      if (pending) return new Promise((resolve) => { deferred = resolve; });
      return response;
    }
    return invokeOrchestration(cmd, args);
  });
  const props = { run, task, onClose: vi.fn() };
  const view = render(<FleetRunTools {...props} />);
  const read = screen.getByTestId("fleet-docx-read");
  expect(read).toBeDisabled();
  const path = screen.getByTestId("fleet-docx-path");
  fireEvent.change(path, { target: { value: "../report.docx" } });
  expect(read).toBeDisabled();
  expect(calls).toBe(0);
  fireEvent.change(path, { target: { value: "docs/report.docx" } });
  fireEvent.click(read);
  const result = await screen.findByTestId("fleet-docx-result");
  expect(result).toHaveTextContent("Actual <b>document</b>");
  expect(result.querySelector("b")).toBeNull();
  expect(result).toHaveTextContent("a".repeat(64));
  expect(calls).toBe(1);
  act(() => vault.setState({ state: "locked", securityEpoch: 1, requiresUnlock: true }));
  expect(screen.queryByTestId("fleet-docx-result")).toBeNull();
  expect(read).toBeDisabled();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 2, requiresUnlock: false }));
  expect(screen.queryByTestId("fleet-docx-result")).toBeNull();
  pending = true;
  fireEvent.click(read);
  await waitFor(() => expect(deferred).toBeDefined());
  act(() => vault.setState({ state: "locked", securityEpoch: 3, requiresUnlock: true }));
  await act(async () => { deferred?.(response); });
  expect(screen.queryByTestId("fleet-docx-result")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 4, requiresUnlock: false }));
  expect(screen.queryByTestId("fleet-docx-result")).toBeNull();
  deferred = undefined;
  pending = false;
  denied = true;
  fireEvent.click(read);
  expect(await screen.findByTestId("fleet-docx-error")).toHaveTextContent(/invalid|无效/);
  expect(screen.queryByTestId("fleet-docx-result")).toBeNull();
  denied = false;
  pending = true;
  fireEvent.click(read);
  await waitFor(() => expect(deferred).toBeDefined());
  expect(path).toBeDisabled();
  const next = { ...task, activeDispatchId: "new-attempt" };
  act(() => fleet.setState({ tasks: [next] }));
  view.rerender(<FleetRunTools {...props} task={next} />);
  await act(async () => { deferred?.(response); });
  expect(screen.queryByTestId("fleet-docx-result")).toBeNull();
  expect(screen.getByTestId("fleet-docx-path")).toHaveValue("");
  view.rerender(<FleetRunTools {...props} task={{ ...next, requestedScope: ["worktree:read"] }} />);
  expect(screen.queryByTestId("fleet-docx-read")).toBeNull();
});

it("hides a stale main-only SQLite metadata approval preview on explicit Vault lock without hiding ordinary approvals", async () => {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  fleet.setState({ windowLabel: "main", connected: true });
  const approval = snap.approvals[0];
  expect(approval.preview).toBeDefined();
  const sqliteApproval = { ...approval, preview: { ...approval.preview!, scope: "sqlite.table.metadata.once" } };
  const props = { branch: String(approval.preview.branch), busy: null, decide: vi.fn() };
  const view = render(<FleetApproval {...props} approval={sqliteApproval} />);
  expect(screen.getByTestId("fleet-approval-card")).toBeInTheDocument();
  act(() => vault.setState({ state: "locked", securityEpoch: 1, requiresUnlock: true }));
  expect(screen.queryByTestId("fleet-approval-card")).toBeNull();
  view.rerender(<FleetApproval {...props} approval={approval} />);
  expect(screen.getByTestId("fleet-approval-card")).toBeInTheDocument();
});

it.each(["document.undo.once", "document.edit.once"])("requires a matching branch and unlocked main window for %s", async (scope) => {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  fleet.setState({ windowLabel: "main", connected: true });
  const source = snap.approvals[0];
  const approval = {
    ...source, personOnly: true, ownerLabel: "main", targetId: "review.md", state: "open" as const,
    expiresAtMs: Date.now() + 60_000,
    preview: { ...source.preview, target: "review.md", summary: "Confirm file digest", scope, branch: "work" },
  };
  const props = { approval, branch: "different", busy: null, decide: vi.fn() };
  const view = render(<FleetApproval {...props} />);
  expect(screen.getByTestId("fleet-approval-allow")).toBeDisabled();
  view.rerender(<FleetApproval {...props} branch="work" />);
  expect(screen.getByTestId("fleet-approval-allow")).toBeEnabled();
  expect(screen.getByTestId("fleet-approval-impact")).toHaveTextContent("Confirm file digest");
  act(() => fleet.setState({ windowLabel: "other" }));
  expect(screen.queryByTestId("fleet-approval-card")).toBeNull();
  act(() => fleet.setState({ windowLabel: "main", connected: false }));
  expect(screen.queryByTestId("fleet-approval-card")).toBeNull();
  act(() => {
    vault.setState({ state: "locked", requiresUnlock: true });
    fleet.setState({ connected: true });
  });
  expect(screen.queryByTestId("fleet-approval-card")).toBeNull();
});
