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
const panel = () => screen.queryByTestId("fleet-claude-resident");
const recovered = () => screen.queryByTestId("fleet-claude-resident-recovered");
const select = (id: string) => fireEvent.click(screen.getByTestId("fleet-task-item-" + id));

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=claude-resident");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-claude-resident");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

it("separates waiting, recorded, written and recovered replies, with no replay control", () => {
  expect(panel()).toHaveTextContent("Waiting for approval 1 · Decided, awaiting delivery 1 · Written to the original process 0");
  expect(panel()).toHaveTextContent("Claude Code · Approval delivery");
  expect(panel()).toHaveTextContent("only to the original process and accepted turn");
  expect(screen.queryByTestId("fleet-acp-resident")).toBeNull();
  expect(screen.queryByTestId("fleet-codex-resident")).toBeNull();
  expect(recovered()).toBeNull();
  select("T-142");
  expect(panel()).toHaveTextContent("Written to the original process 2");
  expect(recovered()).toHaveTextContent("the supervisor recovered 1 from saved decisions");
  expect(panel()).toHaveTextContent("Check task output for tool results");
  expect(screen.queryByTestId("fleet-acp-recovery")).toBeNull();
  expect(screen.queryByTestId("fleet-acp-interrupt")).toBeNull();
  expect(within(panel()!).queryByRole("button")).toBeNull();
  select("T-141");
  expect(recovered()).toBeNull();
});

it("renders uncertainty and blocked actions without implying that a tool ran", () => {
  select("T-143");
  expect(panel()).toHaveTextContent("Written to the original process 0");
  expect(screen.getByTestId("fleet-claude-resident-unknown")).toHaveTextContent("will not be sent again");
  expect(screen.getByTestId("fleet-claude-resident-blocked")).toHaveTextContent("Check the original request, process and permissions");
  expect(recovered()).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(panel()).toHaveTextContent("写入结果尚未确认");
  expect(panel()).toHaveTextContent("请核对原始请求、进程和权限");
  select("T-142");
  expect(recovered()).toHaveTextContent("补写了 1 条回复");
  expect(panel()).toHaveTextContent("已撤回的请求不能重新开启");
});

it("removes delivery counts when the owning profile, window or Vault changes", async () => {
  const generation = fleet.getState().generation;
  for (const change of [{ connected: false }, { windowLabel: "detached" }, { generation: "restored" }]) {
    act(() => fleet.setState(change));
    expect(panel()).toBeNull();
    act(() => fleet.setState({ connected: true, windowLabel: "main", generation }));
    expect(panel()).toBeNull();
    await act(async () => { await fleet.getState().refresh(); });
    expect(panel()).not.toBeNull();
  }
  act(() => vault.setState({ transitionPending: true }));
  expect(panel()).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "locked" }));
  expect(panel()).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  expect(panel()).toBeNull();
  await act(async () => { await fleet.getState().refresh(); });
  expect(panel()).toHaveTextContent("Current dispatch · Attempt 1");
});

it("replaces a missed-delivery state only with new host evidence for the same attempt", () => {
  const tasks = fleet.getState().tasks;
  const row = tasks.find((t) => t.id === "T-141")!;
  const claudeResident = { ...row.claudeResident!, waiting: 0, recorded: 0, written: 2, recovered: 1 };
  const publish = (attemptCount: number) => act(() => fleet.setState({
    tasks: tasks.map((t) => t.id === row.id ? { ...t, claudeResident, attemptCount } : t),
  }));
  act(() => fleet.setState({
    tasks: tasks.map((t) => t.id === row.id ? { ...t, acpResident: claudeResident } : t),
  }));
  expect(panel()).toBeNull();
  expect(screen.queryByTestId("fleet-acp-resident")).toBeNull();
  expect(screen.queryByTestId("fleet-codex-resident")).toBeNull();
  act(() => fleet.setState({
    tasks: tasks.map((t) => t.id === row.id ? { ...t, codexResident: claudeResident } : t),
  }));
  expect(panel()).toBeNull();
  expect(screen.queryByTestId("fleet-codex-resident")).toBeNull();
  publish(1);
  expect(recovered()).not.toBeNull();
  publish(2);
  expect(panel()).toBeNull();
});
