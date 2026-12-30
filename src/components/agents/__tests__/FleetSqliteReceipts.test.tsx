import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { exampleSqliteId as id } from "../../../stubs/commands/orchestrationSqliteReceipt";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const get = (name: string) => screen.getByTestId("fleet-sqlite-" + name);
const find = (name: string) => screen.queryByTestId("fleet-sqlite-" + name);
const click = (name: string) => fireEvent.click(get(name));
const pick = (n: number) => fireEvent.change(get("choice"), { target: { value: n ? id(n) : "" } });
const status = (text: string) => waitFor(() => expect(get("receipt")).toHaveTextContent(text));
const sent = (action: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_database_session" && args.request.sqliteApproval?.type === action).map(([, args]) => args.request);
const confirm = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(mode = "") {
  window.history.replaceState({}, "", "/?fleetFixture=sqlite-receipts&failure=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(get("choice")).toBeEnabled());
}

async function consent(n = 2) {
  pick(n);
  await status("Unused at the last check");
  click("withdraw");
  return screen.findByTestId("confirm-dialog-message");
}

it("keeps old approval behavior and withdraws just one original table authorization by ID", async () => {
  await open();
  expect(get("choice")).toHaveValue("");
  expect(find("withdraw")).toBeNull();
  expect(get("position")).toHaveTextContent("1–10 of 11");
  expect(sent("status")).toHaveLength(0);
  expect(screen.getByTestId("fleet-approval-impact")).toHaveTextContent("No row values");
  fireEvent.click(screen.getByTestId("fleet-approval-allow"));
  await screen.findByTestId("fleet-approval-status");
  expect(get("position")).toHaveTextContent("1–10 of 12");
  expect(screen.getByTestId("fleet-approval-impact")).toHaveTextContent("This approval records your decision");
  const approval = fleet.getState().approvals.find((row) => row.id === id(1))!;
  const original = await consent(1);
  for (const value of [approval.runId, approval.taskId, "disp-141", "samples/public.db / items",
    approval.id, approval.previewHash, "task/fix-callback", "Other approvals stay in effect"]) {
    expect(original).toHaveTextContent(value);
  }
  expect(original).not.toHaveTextContent("primaryKeyOrder");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(get("withdraw")).toHaveFocus());
  expect(get("notice")).toHaveTextContent("No withdrawal was sent");
  expect(sent("withdraw")).toHaveLength(0);
  expect(sent("status")).toHaveLength(1);
  click("withdraw");
  await screen.findByTestId("confirm-dialog-message");
  confirm();
  await status("Approval withdrawn");
  expect(find("withdraw")).toBeNull();
  expect(get("refresh")).toHaveFocus();
  expect(sent("withdraw")).toEqual([{
    ...sent("status")[0], sqliteApproval: { type: "withdraw", confirmed: true, review: "d".repeat(64) },
  }]);
  expect(JSON.stringify(sent("status"))).not.toContain("primaryKeyOrder");
  expect(get("approvals")).not.toHaveTextContent("primaryKeyOrder");
  await act(async () => { await fleet.getState().refresh(); });
  await status("Approval withdrawn");
  expect(screen.getByTestId("fleet-approval-status")).toHaveTextContent("withdrawal was recorded");
  expect(sent("withdraw")).toHaveLength(1);
  expect(sent("status").at(-1)).toMatchObject({ approvalId: id(1), revision: "3" });
  pick(2);
  await status("Unused at the last check");
  expect(get("target")).toHaveTextContent("orders");
  expect(get("withdraw")).toBeEnabled();
});

it("paginates older attempts with no implicit action and separates inactive, expired and consumed approvals", async () => {
  await open();
  expect(within(get("choice")).getAllByRole("option")).toHaveLength(11);
  expect(get("prev")).toBeDisabled();
  click("next");
  expect(get("choice")).toHaveFocus();
  expect(get("position")).toHaveTextContent("11–11 of 11");
  expect(get("next")).toBeDisabled();
  expect(within(get("choice")).getAllByRole("option")).toHaveLength(2);
  pick(12);
  await status("Delivery is unconfirmed");
  expect(get("target")).toHaveTextContent("disp-old-11");
  expect(find("withdraw")).toBeNull();
  click("prev");
  expect(get("choice")).toHaveFocus();
  expect(find("target")).toBeNull();
  pick(4);
  await status("Original access could not be verified");
  expect(find("withdraw")).toBeNull();
  pick(5);
  await status("Approval expired without recorded use");
  expect(find("withdraw")).toBeNull();
  pick(3);
  await status("cannot be recalled or replayed");
  act(() => setLocale("zh-CN"));
  expect(get("receipt")).toHaveTextContent("无法确认结果是否送达");
  expect(find("withdraw")).toBeNull();
  pick(2);
  await status("上次核对时尚未使用");
  click("withdraw");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("其他授权不受影响");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(get("notice")).toHaveTextContent("未提交撤回"));
  pick(0);
  expect(find("receipt")).toBeNull();
  expect(sent("withdraw")).toHaveLength(0);
});

it.each(["lost", "consumed"])("requires readback after %s and never retries a withdrawal", async (mode) => {
  await open(mode);
  await consent();
  confirm();
  await waitFor(() => expect(get("notice")).toHaveTextContent("Withdrawal will not retry automatically"));
  expect(find("receipt")).toBeNull();
  expect(find("withdraw")).toBeNull();
  expect(sent("status")).toHaveLength(1);
  click("refresh");
  await status(mode === "lost" ? "Approval withdrawn" : "Delivery is unconfirmed");
  expect(find("withdraw")).toBeNull();
  expect(sent("withdraw")).toHaveLength(1);
  expect(sent("status")).toHaveLength(2);
});

it("rejects unknown response data without using the review proof or rendering a partial result", async () => {
  await open("extra");
  pick(2);
  await waitFor(() => expect(get("notice")).toHaveTextContent("Could not confirm the current status"));
  expect(find("withdraw")).toBeNull();
  expect(find("receipt")).toBeNull();
  expect(get("approvals")).not.toHaveTextContent("unrequested");
  expect(get("approvals")).not.toHaveTextContent("d".repeat(64));
  expect(sent("withdraw")).toHaveLength(0);
});

it.each(["vault", "window", "subscription", "scope", "dispatch", "target", "connection", "capability", "run", "task"])(
  "abandons a live confirmation when the original %s changes", async (change) => {
    await open();
    await consent();
    act(() => {
      if (change === "vault") vault.setState({ transitionPending: true });
      if (change === "window") fleet.setState({ windowLabel: "detached" });
      if (change === "subscription") fleet.setState({ subscriptionId: "different-owner" });
      if (change === "capability") fleet.setState({ capabilities: [] });
      if (change === "connection") fleet.setState({ connected: false });
      if (change === "run") fleet.setState({ runs: fleet.getState().runs.map((r) => ({ ...r, state: "archived" })) });
      if (change === "target") fleet.setState({ approvals: fleet.getState().approvals.map((r) => ({ ...r, previewHash: "e".repeat(64) })) });
      if (change === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((task) => ({ ...task, requestedScope: ["worktree:read"] })) });
      if (change === "task") fleet.getState().selectTask("T-142");
      if (change === "dispatch") fleet.setState({ tasks: fleet.getState().tasks.map((task) => ({ ...task, activeDispatchId: "new" })) });
    });
    await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
    expect(find("withdraw")).toBeNull();
    expect(sent("withdraw")).toHaveLength(0);
  },
);

it("will not apply a late status to the next table", async () => {
  await open();
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    if (cmd === "orchestration_database_session" && (args.request as { approvalId: string }).approvalId === id(2)) await waiting;
    return result;
  });
  pick(2);
  await waitFor(() => expect(sent("status")).toHaveLength(1));
  expect(get("refresh")).toBeDisabled();
  pick(3);
  await status("Delivery is unconfirmed");
  await act(async () => { release(); await waiting; });
  expect(get("target")).toHaveTextContent("reports");
  expect(get("receipt")).toHaveTextContent("Delivery is unconfirmed");
  expect(find("withdraw")).toBeNull();
  expect(sent("withdraw")).toHaveLength(0);
});

it("requires a new read if the authorization expires while the owner decides", async () => {
  await open();
  await consent();
  const future = Date.now() + 70000;
  vi.spyOn(Date, "now").mockReturnValue(future);
  confirm();
  await waitFor(() => expect(get("notice")).toHaveTextContent("The review ended"));
  expect(find("withdraw")).toBeNull();
  expect(sent("withdraw")).toHaveLength(0);
});

it("handles two fast confirmations once and discards a late committed reply after Vault lock", async () => {
  await open();
  let release!: () => void;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    if (cmd === "orchestration_database_session" && sent("withdraw").length) await pause;
    return result;
  });
  await consent();
  const button = screen.getByTestId("confirm-dialog-confirm");
  fireEvent.click(button);
  fireEvent.click(button);
  await waitFor(() => expect(sent("withdraw")).toHaveLength(1));
  expect(get("working")).toHaveTextContent("Withdrawing");
  act(() => vault.setState({ state: "locked" }));
  await act(async () => { release(); await pause; });
  expect(find("approvals")).toBeNull();
  expect(sent("withdraw")).toHaveLength(1);
});

it("leaves focus on the owner’s new control when a withdrawal finishes later", async () => {
  await open();
  let release!: () => void;
  const pause = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    if (cmd === "orchestration_database_session" && sent("withdraw").length) await pause;
    return result;
  });
  await consent();
  confirm();
  await waitFor(() => expect(sent("withdraw")).toHaveLength(1));
  expect(get("working")).toHaveTextContent("Withdrawing");
  get("choice").focus();
  expect(get("choice")).toHaveFocus();
  await act(async () => { release(); await pause; });
  await status("Approval withdrawn");
  expect(find("withdraw")).toBeNull();
  expect(get("refresh")).toBeEnabled();
  expect(get("choice")).toHaveFocus();
  expect(sent("withdraw")).toHaveLength(1);
});
