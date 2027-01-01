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
const panel = () => screen.queryByTestId("fleet-acp-resident");
const recovered = () => screen.queryByTestId("fleet-acp-resident-recovered");
const select = (id: string) => fireEvent.click(screen.getByTestId("fleet-task-item-" + id));

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-resident");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-acp-resident");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

it("separates waiting, recorded, written and recovered replies, with no replay control", () => {
  expect(panel()).toHaveTextContent("Waiting for approval 1 · Decided, awaiting delivery 1 · Written to the original process 0");
  expect(panel()).toHaveTextContent("cannot reopen after disconnection");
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
  expect(screen.getByTestId("fleet-acp-resident-unknown")).toHaveTextContent("will not be sent again");
  expect(screen.getByTestId("fleet-acp-resident-blocked")).toHaveTextContent("Check the original request, process and permissions");
  expect(recovered()).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(panel()).toHaveTextContent("写入结果尚未确认");
  expect(panel()).toHaveTextContent("请核对原始请求、进程和权限");
  select("T-142");
  expect(recovered()).toHaveTextContent("补写了 1 条回复");
  expect(panel()).toHaveTextContent("不会重发提示词");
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
  const acpResident = { ...row.acpResident!, waiting: 0, recorded: 0, written: 2, recovered: 1 };
  const publish = (attemptCount: number) => act(() => fleet.setState({
    tasks: tasks.map((t) => t.id === row.id ? { ...t, acpResident, attemptCount } : t),
  }));
  publish(1);
  expect(recovered()).not.toBeNull();
  publish(2);
  expect(panel()).toBeNull();
});

it.each([
  ["acpResident", "Gemini : project/model:2", "fleet-acp-resident"],
  ["codexResident", "openai-codex:GPT-5", "fleet-codex-resident"],
  ["claudeResident", "Claude Code:sonnet", "fleet-claude-resident"],
] as const)("keeps %s receipts visibly historical through retry and removes them on claim", async (field, agentId, id) => {
  window.history.replaceState({}, "", "/?fleetFixture=" + id.slice("fleet-".length) + "&residentHistory=1");
  await act(async () => { await fleet.getState().refresh(); });
  select("T-142");
  expect(screen.getByTestId(id)).toHaveTextContent("Read-only history · Attempt 2");
  expect(screen.getByTestId(id)).toHaveTextContent("Replies written to the original process 2");
  expect(screen.getByTestId(id + "-recovered")).toBeInTheDocument();
  expect(screen.queryByTestId("fleet-task-stop")).toBeNull();
  select("T-143");
  expect(screen.getByTestId(id)).toHaveTextContent("Read-only history · Attempt 2");
  expect(screen.getByTestId(id + "-unknown")).toBeInTheDocument();
  expect(screen.getByTestId(id + "-blocked")).toBeInTheDocument();
  expect(screen.queryByTestId("fleet-task-stop")).toBeNull();
  select("T-141");
  expect(screen.getByTestId(id)).toHaveTextContent("Current dispatch · Attempt 1");
  const tasks = fleet.getState().tasks;
  const source = tasks.find((t) => t.id === "T-141")!;
  expect(source.agentId).toBe(agentId);
  const previous = { ...source[field]!, waiting: 0, recorded: 0, written: 2, recovered: 1,
    uncertain: 1, blocked: 1 };
  const finished = { ...source, agentId, acpResident: undefined, [field]: previous,
    state: "failed" as const, activeDispatchId: null, dispatchState: null, slotHeld: null };
  const publish = (row: typeof source) => act(() => fleet.setState({
    tasks: tasks.map((task) => task === source ? row : task),
  }));
  publish(finished);
  const history = screen.getByTestId(id);
  expect(history).toHaveTextContent("Read-only history · Attempt 1");
  expect(history).toHaveTextContent("Replies written to the original process 2");
  expect(history).toHaveTextContent("the supervisor recovered 1 from saved decisions");
  expect(history).toHaveTextContent("Unconfirmed writes 1");
  expect(history).toHaveTextContent("Blocked replies 1");
  expect(history).not.toHaveTextContent(/Resident session|Waiting for approval|awaiting delivery/);
  expect(history).not.toHaveTextContent(previous.dispatchId);
  expect(within(history).queryByRole("button")).toBeNull();
  publish({ ...finished, state: "ready" });
  expect(screen.getByTestId(id)).toHaveTextContent("Approvals do not carry over to a retry");
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId(id)).toHaveTextContent("只读历史 · 第 1 次尝试");
  expect(screen.getByTestId(id)).toHaveTextContent("重试时不会沿用原审批");
  const next = { ...source, agentId, acpResident: undefined, [field]: previous,
    attemptCount: 2, activeDispatchId: "replacement" };
  publish(next);
  expect(screen.queryByTestId(id)).toBeNull();
  publish({ ...next, [field]: { ...source[field]!, attempt: 2, dispatchId: "replacement" } });
  expect(screen.getByTestId(id)).toHaveTextContent("当前派发 · 第 2 次尝试");
  expect(screen.queryByTestId(id + "-recovered")).toBeNull();
  expect(screen.queryByTestId(id + "-unknown")).toBeNull();
  expect(screen.queryByTestId(id + "-blocked")).toBeNull();
});
