import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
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
