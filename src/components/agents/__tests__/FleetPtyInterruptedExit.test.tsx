import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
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
const recheck = () => screen.getByTestId("fleet-pty-interrupted-refresh");
const missing = () => screen.queryByTestId("fleet-pty-interrupted-unavailable");
const renew = () => act(async () => fleet.getState().refresh());
const reads = () => invoke.mock.calls.filter(([name]) => name === "orchestration_subscribe").length;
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

it("revokes historical counts on a window, Vault or dispatch change", async () => {
  const generation = fleet.getState().generation;
  for (const change of [{ connected: false }, { windowLabel: "detached" }, { generation: "restored" }]) {
    act(() => fleet.setState(change));
    expect(notice()).toBeNull();
    act(() => fleet.setState({ connected: true, windowLabel: "main", generation }));
    expect(notice()).toBeNull();
    await renew();
    expect(notice()).not.toBeNull();
  }
  const original = fleet.getState().tasks;
  for (const replacement of [{ attemptCount: 2 }, { activeDispatchId: "another" }, { slotHeld: true }]) {
    act(() => fleet.setState({ tasks: original.map((row) => row.id === "T-141" ? { ...row, ...replacement } : row) }));
    expect(notice()).toBeNull();
  }
  act(() => fleet.setState({ tasks: original }));
  expect(notice()).toBeNull();
  await renew();
  expect(notice()).not.toBeNull();
  act(() => vault.setState({ transitionPending: true }));
  expect(notice()).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "locked" }));
  expect(notice()).toBeNull();
  // Unlocking also renews the private module registry. Hold every read
  // until we check that no previous report survives while it is in flight.
  const before = reads();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  window.history.replaceState({}, "", "/?fleetFixture=pty-interrupted-exit&receipt=missing");
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") await gate;
    return invokeOrchestration(cmd, args);
  });
  act(() => vault.setState({ state: "unlocked" }));
  expect(reads()).toBeGreaterThan(before);
  expect(notice()).toBeNull();
  expect(report()).toBeNull();
  expect(missing()).toHaveTextContent("Checking the exit record");
  expect(recheck()).toBeDisabled();
  await act(async () => release());
  expect(notice()).toBeNull();
  expect(recheck()).toBeEnabled();
  expect(missing()).toHaveTextContent("No verified exit record");
  expect(report()).toBeNull();
  expect(fleet.getState().tasks.every((item) => !("ptyInterruptedExit" in item))).toBe(true);
});

it("rechecks one task list without replaying an input and restores the historical report only on fresh evidence", async () => {
  select("T-142");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(notice()).toBeNull();
  expect(recheck()).toHaveAccessibleDescription(/only refreshes the task list.*does not read the terminal or retry/i);
  const count = reads();
  let complete!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    complete = () => resolve(invokeOrchestration(cmd, args));
  }));
  recheck().focus();
  fireEvent.click(recheck());
  expect(recheck()).toBeDisabled();
  expect(recheck()).toHaveAttribute("aria-busy", "true");
  fireEvent.click(recheck());
  expect(reads()).toBe(count + 1);
  expect(report()).toBeNull();
  await act(async () => complete());
  expect(await screen.findByTestId("fleet-pty-interrupted-report")).toHaveTextContent("You accepted the result");
  expect(recheck()).toHaveFocus();
  expect(missing()).toBeNull();
  expect(notice()).toHaveTextContent("Task settlement did not finish");
  expect(invoke.mock.calls.some(([name]) => name === "orchestration_pty_review" || name === "orchestration_request")).toBe(false);
  expect(screen.queryByTestId("fleet-task-retry")).toBeNull();
});

it("leaves focus on a newly selected task and never carries the previous report across the list refresh", async () => {
  select("T-142");
  expect(report()).toHaveTextContent("You accepted the result");
  let finish!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(cmd, args));
  }));
  recheck().focus();
  fireEvent.click(recheck());
  expect(report()).toBeNull();
  act(() => screen.getByTestId("fleet-task-item-T-143").focus());
  select("T-143");
  expect(report()).toBeNull();
  await act(async () => finish());
  expect(await screen.findByTestId("fleet-pty-interrupted-report")).toHaveTextContent("You reported a failure");
  expect(notice()).toHaveTextContent("Exit code 9");
  expect(notice()).not.toHaveTextContent(/207|accepted the result/);
  expect(recheck()).not.toHaveFocus();
  expect(screen.getByTestId("fleet-task-item-T-143")).toHaveFocus();
});

it("shows a neutral Chinese explanation for absent evidence and hides the whole view on an unspecified window", async () => {
  act(() => setLocale("zh-CN"));
  invoke.mockImplementationOnce(async (cmd, args) => {
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    return { ...snap, tasks: snap.tasks.map(({ ptyInterruptedExit: _, ...rest }) => rest) };
  });
  await renew();
  expect(missing()).toHaveTextContent("没有可核实的退出记录");
  expect(missing()).not.toHaveTextContent(/207|退出码|接受结果|报告失败/);
  expect(recheck()).toHaveTextContent("重新核对退出记录");
  expect(recheck()).toHaveAccessibleDescription(/只刷新任务列表.*不会读取终端或重试任务/);
  invoke.mockImplementationOnce(async (cmd, args) => {
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>(cmd, args);
    return { ...snap, windowLabel: undefined };
  });
  await renew();
  expect(notice()).toBeNull();
  expect(missing()).toBeNull();
  expect(screen.queryByTestId("fleet-pty-interrupted-refresh")).toBeNull();
  await renew();
  expect(notice()).toHaveTextContent("重启后已核实终端退出");
});
