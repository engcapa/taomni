import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetDocumentHistory } from "../FleetDocumentHistory";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const target = { taskId: "T-141", generation: "browser-stub-gen-1" };
const toggle = () => fireEvent.click(screen.getByTestId("fleet-document-history"));

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  fleet.setState({
    connected: true, generation: snap.generation, subscriptionId: snap.subscriptionId, windowLabel: "main",
    selectedTaskId: target.taskId, tasks: snap.tasks, runs: snap.runs, capabilities: snap.capabilities ?? [],
  });
  setLocale("en");
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", original);
});

it("checks linked worker edits from the main task and never requests a write", async () => {
  fleet.setState(fleet.getInitialState(), true);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-document-history");
  invoke.mockClear();
  toggle();
  const report = await screen.findByTestId("fleet-document-report");
  expect(report).toHaveTextContent("Undo interrupted before publication");
  expect(report).toHaveTextContent("without a completion receipt");
  expect(report).toHaveTextContent("Undo confirmed");
  expect(report).toHaveTextContent("Undo still requires approval");
  expect(report).toHaveTextContent("Do not retry automatically");
  expect(invoke.mock.calls).toEqual([["orchestration_document_history", target]]);
  act(() => setLocale("zh-CN"));
  expect(report).toHaveTextContent("撤销在发布前中断");
  toggle();
  expect(screen.queryByTestId("fleet-document-report")).toBeNull();
  act(() => fleet.setState({ windowLabel: "other" }));
  expect(screen.queryByTestId("fleet-document-history")).toBeNull();
});

it("rejects a wrong task, unsafe path or unrecognized state without exposing the response", async () => {
  render(<FleetDocumentHistory {...target} />);
  const report = await invokeOrchestration<{items: object[]}>("orchestration_document_history", target);
  for (const changed of [
    { taskId: "other" }, { readOnly: false }, { generation: "wrong" },
    { items: [{ ...report.items[0], path: "/private" }] },
    { items: [{ ...report.items[0], state: "constructor" }] },
  ]) {
    invoke.mockResolvedValueOnce({ ...report, ...changed });
    toggle();
    await screen.findByRole("alert");
    expect(screen.queryByTestId("fleet-document-report")).toBeNull();
  }
  toggle();
  await screen.findByTestId("fleet-document-report");
});

it("drops late checks across Vault lock and unlock", async () => {
  let finish!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  render(<FleetDocumentHistory {...target} />);
  toggle();
  expect(screen.getByTestId("fleet-document-history")).toBeDisabled();
  act(() => vault.setState({ requiresUnlock: true }));
  expect(screen.queryByTestId("fleet-document-history")).toBeNull();
  act(() => vault.setState({ requiresUnlock: false, securityEpoch: 5 }));
  await act(async () => finish(await invokeOrchestration("orchestration_document_history", target)));
  expect(screen.queryByTestId("fleet-document-report")).toBeNull();
});

it("requires a window-local decision, cancels without IPC and correlates a reviewed receipt", async () => {
  render(<AppDialogProvider><FleetDocumentHistory {...target} /></AppDialogProvider>);
  toggle();
  const cancel = await screen.findByTestId("fleet-undo-cancel-stage");
  cancel.focus();
  fireEvent.click(cancel);
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("notes/preview-0.md");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await act(async () => {});
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(cancel).toHaveFocus();
  screen.getByTestId("fleet-undo-record").focus();
  fireEvent.click(screen.getByTestId("fleet-undo-record"));
  const id = "12345678-1234-4123-8123-123456789011";
  invoke.mockResolvedValueOnce({ ...target, id, previous: "published_unrecorded", state: "restored" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  await screen.findByText(/Restoration recorded/);
  expect(screen.getByTestId("fleet-document-history")).toHaveFocus();
  expect(invoke).toHaveBeenLastCalledWith("orchestration_document_recover", {
    decision: { ...target, id, state: "published_unrecorded", confirmed: true, review: "a".repeat(64) },
  });
  expect(screen.queryByTestId("fleet-document-report")).toBeNull();
});

it("treats a mismatched receipt as unknown and requires a fresh review", async () => {
  render(<AppDialogProvider><FleetDocumentHistory {...target} /></AppDialogProvider>);
  toggle();
  fireEvent.click(await screen.findByTestId("fleet-undo-cancel-stage"));
  invoke.mockResolvedValueOnce({ ...target, id: "wrong", previous: "staged", state: "ready" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByRole("alert")).toHaveTextContent("Recovery not confirmed");
  expect(screen.queryByTestId("fleet-undo-cancel-stage")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("drops an old confirmation after navigating to another task", async () => {
  const renderTarget = (taskId: string) => <AppDialogProvider>
    <FleetDocumentHistory {...target} taskId={taskId} />
  </AppDialogProvider>;
  const { rerender } = render(renderTarget(target.taskId));
  toggle();
  fireEvent.click(await screen.findByTestId("fleet-undo-record"));
  await screen.findByTestId("confirm-dialog-confirm");
  rerender(renderTarget("other"));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  await act(async () => {});
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(screen.queryByTestId("fleet-document-report")).toBeNull();
});

it("keeps the user's new focus while an earlier recovery is being recorded", async () => {
  render(<AppDialogProvider>
    <FleetDocumentHistory {...target} />
    <input aria-label="another field" />
  </AppDialogProvider>);
  toggle();
  const row = await screen.findByTestId("fleet-undo-record");
  row.focus();
  fireEvent.click(row);
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { fireEvent.click(confirm); });
  expect(screen.getByTestId("fleet-document-history")).toBeDisabled();
  const field = screen.getByLabelText("another field");
  field.focus();
  await act(async () => resolve({ ...target, id: "12345678-1234-4123-8123-123456789011",
    previous: "published_unrecorded", state: "restored" }));
  expect(await screen.findByText(/Restoration recorded/)).toBeVisible();
  expect(field).toHaveFocus();
  expect(screen.getByTestId("fleet-document-history")).toBeEnabled();
});

function interrupt(which: string) {
  const before = fleet.getState();
  const security = vault.getState();
  const hide = (value: boolean) => {
    Object.defineProperty(document, "hidden", { configurable: true, value });
    document.dispatchEvent(new Event("visibilitychange"));
  };
  if (which === "subscription") fleet.setState({ subscriptionId: "another" });
  if (which === "page") fleet.setState({ page: "usage" });
  if (which === "duplicate task") fleet.setState({ tasks: before.tasks.concat(before.tasks) });
  if (which === "duplicate run") fleet.setState({ runs: before.runs.concat(before.runs) });
  if (which === "window") fleet.setState({ windowLabel: "another" });
  if (which === "task") fleet.setState({ selectedTaskId: null });
  if (which === "connection") fleet.setState({ connected: false });
  if (which === "generation") fleet.setState({ generation: "another" });
  if (which === "permission") fleet.setState({ capabilities: [] });
  if (which === "scope") fleet.setState({ tasks: before.tasks.map((row) => ({ ...row, requestedScope: [] })) });
  if (which === "plan") fleet.setState({ tasks: before.tasks.map((row) => ({ ...row, planOnly: true })) });
  if (which === "dispatch") fleet.setState({ tasks: before.tasks.map((row) => ({ ...row, activeDispatchId: "new" })) });
  if (which === "attempt") fleet.setState({ tasks: before.tasks.map((row) => ({ ...row, attemptCount: row.attemptCount + 1 })) });
  if (which === "run") fleet.setState({ runs: before.runs.map((row) => ({ ...row, createdAtMs: row.createdAtMs + 1 })) });
  if (which === "freeze") fleet.setState({ runs: before.runs.map((row) => ({ ...row, state: "frozen" })) });
  if (which === "vault") vault.setState({ transitionPending: true });
  if (which === "hidden") {
    hide(true);
    hide(false);
    Reflect.deleteProperty(document, "hidden");
  }
  fleet.setState(before, true);
  vault.setState(security, true);
}

it.each(["subscription", "window", "task", "connection", "generation", "permission", "scope", "plan", "dispatch",
  "attempt", "run", "freeze", "vault", "hidden", "page", "duplicate task", "duplicate run"])("withdraws a decision on transient loss of %s", async (which) => {
  render(<AppDialogProvider><FleetDocumentHistory {...target} /></AppDialogProvider>);
  toggle();
  fireEvent.click(await screen.findByTestId("fleet-undo-record"));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => {
    interrupt(which);
    // A decision in the same event loop turn must already be obsolete.
    fireEvent.click(confirm);
  });
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  expect(screen.queryByTestId("fleet-document-report")).toBeNull();
  toggle();
  expect(await screen.findByTestId("fleet-undo-record")).toBeEnabled();
});

it("lets the new owner read first and never restores the older report over it", async () => {
  let resolve!: (value: unknown) => void;
  const report = await invokeOrchestration("orchestration_document_history", target);
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  render(<FleetDocumentHistory {...target} />);
  toggle();
  act(() => interrupt("subscription"));
  expect(screen.getByTestId("fleet-document-history")).toBeEnabled();
  invoke.mockResolvedValueOnce({ ...target, items: [], more: false, readOnly: true });
  toggle();
  await screen.findByTestId("fleet-document-report");
  await act(async () => resolve(report));
  expect(screen.queryByTestId("fleet-undo-record")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("separates actionable rows locally, names the exact edit and resets after closing", async () => {
  render(<AppDialogProvider><FleetDocumentHistory {...target} /></AppDialogProvider>);
  toggle();
  const filter = await screen.findByTestId("fleet-document-decisions");
  expect(filter).toHaveTextContent("decisions (2)");
  filter.focus();
  fireEvent.click(filter);
  expect(filter).toHaveFocus();
  expect(filter).toHaveAttribute("aria-pressed", "true");
  expect(screen.getAllByRole("listitem")).toHaveLength(2);
  expect(screen.queryByText("notes/preview-4.md")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-undo-record"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent(new Date(1795999999999).toISOString());
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await act(async () => {});
  expect(screen.getAllByRole("listitem")).toHaveLength(2);
  act(() => setLocale("zh-CN"));
  expect(filter).toHaveTextContent("查看全部近期变更（5）");
  fireEvent.click(filter);
  expect(screen.getAllByRole("listitem")).toHaveLength(5);
  fireEvent.click(filter);
  expect(invoke).toHaveBeenCalledTimes(1);
  toggle();
  toggle();
  expect(await screen.findByTestId("fleet-document-decisions")).toHaveAttribute("aria-pressed", "false");
  expect(invoke).toHaveBeenCalledTimes(2);
});

it.each(["settled", "archived"] as const)("keeps %s history read-only even with leaked review tokens", async (state) => {
  fleet.setState({ runs: fleet.getState().runs.map((row) => ({ ...row, state })) });
  render(<FleetDocumentHistory {...target} />);
  toggle();
  await screen.findByTestId("fleet-document-report");
  expect(screen.getAllByRole("listitem")).toHaveLength(5);
  expect(screen.queryByTestId("fleet-document-decisions")).toBeNull();
  expect(screen.queryByTestId("fleet-undo-cancel-stage")).toBeNull();
  expect(screen.queryByTestId("fleet-undo-record")).toBeNull();
});

it("rejects swapped ordering, reused tickets, misleading paths and malformed identifiers", async () => {
  const report = await invokeOrchestration<{ items: { id: string; createdAtMs: number; review: string }[] }>(
    "orchestration_document_history", target);
  const [first, second] = report.items;
  render(<FleetDocumentHistory {...target} />);
  for (const items of [
    [second, first], [second, { ...first, createdAtMs: second.createdAtMs }],
    [first, { ...second, review: first.review }], [{ ...first, id: "-".repeat(36) }],
    [{ ...first, path: "notes/name\u202emd.txt" }], [{ ...first, path: "notes/no\u0085line.md" }],
  ]) {
    invoke.mockResolvedValueOnce({ ...report, items });
    toggle();
    await screen.findByRole("alert");
    expect(screen.queryByTestId("fleet-document-report")).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...report, items: [first, { ...second, createdAtMs: first.createdAtMs }] });
  toggle();
  expect(await screen.findByTestId("fleet-undo-record")).toBeEnabled();
});

it("does not present a receipt, take focus or resubmit after losing ownership during a write", async () => {
  render(<AppDialogProvider><FleetDocumentHistory {...target} /><input aria-label="elsewhere" /></AppDialogProvider>);
  toggle();
  fireEvent.click(await screen.findByTestId("fleet-undo-record"));
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => fireEvent.click(confirm));
  expect(invoke).toHaveBeenCalledTimes(2);
  act(() => interrupt("hidden"));
  const field = screen.getByLabelText("elsewhere");
  field.focus();
  await act(async () => resolve({ ...target, id: "12345678-1234-4123-8123-123456789011",
    previous: "published_unrecorded", state: "restored" }));
  expect(field).toHaveFocus();
  expect(screen.queryByTestId("fleet-document-outcome")).toBeNull();
  expect(screen.queryByTestId("fleet-document-report")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(2);
});
