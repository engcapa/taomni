import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const panel = () => screen.queryByTestId("fleet-acp-background");

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-background");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-acp-background");
});

afterEach(() => {
  cleanup();
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

it("distinguishes active background work, unreported status and unrelated tasks", () => {
  expect(panel()).toHaveTextContent("Terminals 2 · Tool calls 3 · Child sessions 1 · Other 1");
  expect(panel()).toHaveTextContent("closure of the entire session");
  expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  expect(panel()).toHaveTextContent("Background work has not been verified");
  expect(panel()).not.toHaveTextContent("Terminals 0");
  act(() => setLocale("zh-CN"));
  expect(panel()).toHaveTextContent("后台工作状态尚未核实");
  fireEvent.click(screen.getByTestId("fleet-task-item-T-143"));
  expect(panel()).toBeNull();
});

it("does not display stale, malformed or arbitrary child data as trusted activity", () => {
  const rows = fleet.getState().tasks;
  const item = rows.find((t) => t.id === "T-141")!;
  const replace = (change: Partial<OrchestrationTask>) => act(() => fleet.setState({
    tasks: rows.map((task) => task.id === item.id ? { ...item, ...change } : task),
  }));
  for (const count of [1025, -1, Number.NaN, 1.5, "not-a-command" as unknown as number]) {
    replace({ acpBackground: { ...item.acpBackground!, terminals: count } });
    expect(panel()).toHaveTextContent("has not been verified");
    expect(panel()).not.toHaveTextContent("not-a-command");
  }
  for (const change of [
    { slotHeld: false }, { activeDispatchId: null }, { agentId: "acp" }, { dispatchState: "stopping" as const },
    { acpBackground: null },
  ]) {
    replace(change);
    expect(panel()).toBeNull();
  }
});
