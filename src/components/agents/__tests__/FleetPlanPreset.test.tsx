import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const runId = "run-billing-1";
const field = (id: string) => screen.getByTestId("fleet-plan-" + id);
const missing = (id: string) => expect(screen.queryByTestId("fleet-plan-" + id)).toBeNull();
const decisions = () => invoke.mock.calls.filter(([command, args]) =>
  command === "orchestration_request" && args.request.command === "run.approve").map(([, args]) => args.request.params);

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function select(mode: string) {
  window.history.replaceState({}, "", "/?fleetFixture=catalog-review&savedPreset=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-plan-approval-card");
}

it.each([
  ["terminal", "separately configured PTY program", "独立配置的 PTY 程序"],
  ["preview", "separately configured ACP v2 connection", "独立配置的 ACP v2 连接"],
  ["local", "local inspection", "本地检查"],
  ["stage", "separately configured PTY program", "独立配置的 PTY 程序"],
])("prevents approving saved %s labels and keeps an explicit cancellation available", async (mode, en, zh) => {
  await select(mode);
  missing("approve");
  missing("grant");
  expect(field("preset-blocked")).toHaveTextContent(en);
  expect(field("cancel")).toBeEnabled();
  expect(await fleet.getState().approvePlan(runId, "approve", "billing-api", "main", ["worktree:read"])).toBe(false);
  expect(decisions()).toEqual([]);
  field("cancel").focus();
  act(() => setLocale("zh-CN"));
  expect(field("cancel")).toHaveFocus();
  expect(field("preset-blocked")).toHaveTextContent(zh);
  fireEvent.click(field("cancel"));
  await waitFor(() => missing("approval-card"));
  expect(decisions()).toEqual([{ runId, decision: "cancel", expectedProjectId: "billing-api", expectedBaseRef: "main" }]);
  expect(fleet.getState().tasks.filter((task) => task.runId === runId)
    .every((task) => task.failureReason === "PLAN_CANCELLED_UNAPPROVED")).toBe(true);
});

it("preserves a qualified model name and removes review actions as soon as the original plan changes", async () => {
  await select("qualified");
  missing("preset-blocked");
  expect(field("approve")).toBeEnabled();
  const original = fleet.getState();
  const other = original.tasks.map((row) => row.runId === runId ? row : {
    ...row, planOnly: true, state: "pending" as const, agentId: "aider",
  });
  act(() => fleet.setState({ tasks: other }));
  const oldApprove = field("approve");
  expect(oldApprove).toBeEnabled();
  act(() => fleet.setState({ runs: original.runs.map((run) => run.id === runId
    ? { ...run, leadAgent: "ＣＬＩＮＥ" } : run) }));
  missing("approve");
  fireEvent.click(oldApprove);
  expect(decisions()).toHaveLength(0);
  act(() => fleet.setState({ runs: original.runs }));
  missing("preset-blocked");
  expect(field("approve")).toBeEnabled();
  fireEvent.click(field("approve"));
  await waitFor(() => missing("approval-card"));
  expect(decisions()).toEqual([{ runId, decision: "approve", approvedScope: ["worktree:read"],
    expectedProjectId: "billing-api", expectedBaseRef: "main" }]);
});
