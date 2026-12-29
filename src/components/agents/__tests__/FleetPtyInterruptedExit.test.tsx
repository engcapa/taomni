import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const notice = () => screen.queryByTestId("fleet-pty-interrupted-exit");
const report = () => screen.queryByTestId("fleet-pty-interrupted-report");
const select = (id: string) => fireEvent.click(screen.getByTestId("fleet-task-item-" + id));

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-interrupted-exit");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-pty-interrupted-exit");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

it("distinguishes an unreported exit, an interrupted acceptance and a reported failure", () => {
  expect(notice()).toHaveTextContent("Terminal exit verified after restart · Exit code 0");
  expect(report()).toHaveTextContent("No result was confirmed");
  expect(screen.getByTestId("fleet-pty-interrupted-timing")).toHaveTextContent("Slot released");
  expect(notice()).toHaveTextContent("Lines written 1 · Bytes received 207");
  expect(notice()).toHaveAttribute("role", "status");
  select("T-142");
  expect(notice()).toHaveTextContent("Lines written 2 · Bytes received 207");
  expect(report()).toHaveTextContent("You accepted the result");
  expect(report()).toHaveTextContent("Task settlement did not finish");
  select("T-143");
  expect(notice()).toHaveTextContent("Exit code 9");
  expect(notice()).toHaveTextContent("Lines written 1 · Bytes received 89");
  expect(report()).toHaveTextContent("You reported a failure");
  act(() => setLocale("zh-CN"));
  expect(notice()).toHaveTextContent("未重放输入");
  expect(report()).toHaveTextContent("你在中断前已报告失败");
  select("T-142");
  expect(report()).toHaveTextContent("你在中断前已接受结果");
  select("T-141");
  expect(report()).toHaveTextContent("中断前尚未确认结果");
});

it("never issues terminal reads or offers completion, retries or new inputs", () => {
  for (const id of ["T-141", "T-142", "T-143"]) {
    select(id);
    expect(notice()).toHaveTextContent("The task remains fenced");
    expect(notice()).toHaveTextContent("Check outstanding charges separately");
    expect(within(notice()!).queryByRole("button")).toBeNull();
    for (const action of ["pty-read", "pty-review", "pty-send", "pty-accept", "pty-fail", "task-retry", "task-stop"]) {
      expect(screen.queryByTestId("fleet-" + action)).toBeNull();
    }
  }
  expect(invoke.mock.calls.some(([name]) => name === "orchestration_pty_review")).toBe(false);
});

it("revokes historical counts on a window, Vault or dispatch change", () => {
  const generation = fleet.getState().generation;
  for (const change of [{ connected: false }, { windowLabel: "detached" }, { generation: "restored" }]) {
    act(() => fleet.setState(change));
    expect(notice()).toBeNull();
    act(() => fleet.setState({ connected: true, windowLabel: "main", generation }));
    expect(notice()).not.toBeNull();
  }
  const original = fleet.getState().tasks;
  for (const replacement of [{ attemptCount: 2 }, { activeDispatchId: "another" }, { slotHeld: true }]) {
    act(() => fleet.setState({ tasks: original.map((row) => row.id === "T-141" ? { ...row, ...replacement } : row) }));
    expect(notice()).toBeNull();
  }
  act(() => fleet.setState({ tasks: original }));
  expect(notice()).not.toBeNull();
  act(() => vault.setState({ transitionPending: true }));
  expect(notice()).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "locked" }));
  expect(notice()).toBeNull();
});
