import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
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

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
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
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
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
