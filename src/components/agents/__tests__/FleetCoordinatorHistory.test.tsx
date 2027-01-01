import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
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
const prefix = "fleet-sub-history";
const toggle = () => screen.getByTestId(prefix + "-toggle");
const details = () => screen.getByTestId(prefix);
const rows = () => screen.getByTestId(prefix + "-branches").children;
const closed = () => expect(screen.queryByTestId(prefix)).toBeNull();

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
  expect(invoke.mock.calls.filter(([command, args]) =>
    command === "orchestration_request" && args.request.command === "task.create")).toHaveLength(0);
});

async function select(mode = "history") {
  window.history.replaceState({}, "", "/?fleetFixture=sub-coordinator&coordinators=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-task-detail");
  for (const suffix of ["title", "review", "branches", "agree", "checked-closed"]) {
    expect(screen.queryByTestId("fleet-sub-" + suffix)).toBeNull();
  }
  closed();
}

it("reveals the exact closed charges and remaining rows only on request in both locales", async () => {
  await select();
  expect(toggle()).toHaveTextContent("View coordinator history (2)");
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  fireEvent.click(toggle());
  expect(toggle()).toHaveAttribute("aria-expanded", "true");
  expect(toggle()).toHaveAttribute("aria-controls", details().id);
  expect(details()).toHaveTextContent("Read-only record of the current dispatch");
  expect(details()).toHaveTextContent("A read-only task settled after its coordinator");
  expect(details()).toHaveTextContent("Codex · Parent task T-141");
  expect(details()).toHaveTextContent("Committed USD 0.285000004");
  expect(rows()).toHaveLength(2);
  expect(rows()[0]).toHaveTextContent("Coordinator task-" + "a".repeat(32) + " (closed · Settled USD 0.020000003)");
  expect(rows()[0]).toHaveTextContent("Read-only task task-" + "b".repeat(32) + " completed · Settled USD 0.015000001");
  expect(rows()[0]).toHaveTextContent("The coordinator settled first.");
  expect(rows()[1]).toHaveTextContent("Read-only task not assigned yet");
  expect(details().querySelector("button,input")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(toggle()).toHaveTextContent("收起协调员历史（2）");
  expect(details()).toHaveTextContent("当前父任务无法继续追加协调员");
  expect(rows()[0]).toHaveTextContent("协调员先结算。");
  expect(rows()[1]).toHaveTextContent("尚未分配只读任务");
  fireEvent.keyDown(toggle(), { key: "Escape" });
  closed();
  expect(toggle()).toHaveFocus();
  expect(toggle()).toHaveTextContent("查看协调员历史（2）");
});

it("keeps the roster readable one nanodollar below the amount needed for a new branch", async () => {
  await select("historyBudget");
  fireEvent.click(toggle());
  expect(details()).toHaveTextContent("remaining budget cannot cover another coordinator");
  expect(details()).toHaveTextContent("Run limit USD 0.660000003");
  expect(rows()[0]).toHaveTextContent("The read-only task settled first.");
  fireEvent.click(toggle());
  closed();
});

it("shows every queued assignment when the roster is full", async () => {
  await select("historyFull");
  expect(toggle()).toHaveTextContent("View coordinator history (8)");
  fireEvent.click(toggle());
  expect(rows()).toHaveLength(8);
  expect(details()).toHaveTextContent("reached its coordinator limit");
  expect(rows()[7]).toHaveTextContent("8. Coordinator task-" + "7".repeat(32) + " (queued)");
});

it("hides both paths for a missing branch", async () => {
  await select("historyInvalid");
  expect(screen.queryByTestId(prefix + "-toggle")).toBeNull();
});

it("drops disclosed rows on a transient owner change, lock, refresh error or expired access", async () => {
  await select();
  const original = fleet.getState();
  const before = vault.getState();
  for (const change of [
    { generation: "new" }, { subscriptionId: "renewed" }, { windowLabel: "detached" },
    { capabilities: original.capabilities.filter((cap) => cap !== "delegate.status") },
    { tasks: original.tasks.map((task) => ({ ...task, activeDispatchId: "replacement" })) },
    { connected: false }, { loading: true }, { error: "orch.error.resyncRequired" },
  ]) {
    fireEvent.click(toggle());
    expect(details()).toBeVisible();
    act(() => {
      fleet.setState(change);
      fleet.setState(original, true);
    });
    closed();
  }
  fireEvent.click(toggle());
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState(before, true);
  });
  closed();
  fireEvent.click(toggle());
  vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  closed();
  fireEvent.click(toggle());
  closed();
  vi.restoreAllMocks();
  fireEvent.click(toggle());
  expect(details()).toBeVisible();
  const expires = original.tasks.find((task) => task.id === "T-141")!.coordinatorHistory!.expiresAtMs;
  vi.spyOn(Date, "now").mockReturnValue(expires);
  act(() => fleet.setState({ tasks: [...original.tasks] }));
  closed();
  expect(screen.queryByTestId(prefix + "-toggle")).toBeNull();
});
