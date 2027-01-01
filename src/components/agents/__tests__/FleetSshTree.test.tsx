import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { treeTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const id = (name: string) => screen.getByTestId("fleet-" + name);
const query = (name: string) => screen.queryByTestId("fleet-" + name);
const click = (name: string) => act(async () => { fireEvent.click(id(name)); });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const operationId = "08e531c2-53ef-49d2-a628-26cf8a2e5313";
const other = "56c313b9-99ba-4266-80ad-421c341c8cee";
const endpoint = "orchestration_remote_session";
const calls = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === endpoint && args.request.command.type === type).map(([, args]) => args.request.command);

beforeEach(() => {
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

async function open(mode = "subtree") {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const task = await screen.findByTestId("fleet-task-item-T-141");
  await act(async () => { fireEvent.click(task); });
  expect(id("db-session")).toHaveTextContent("SSH project tree");
}

function sample(state: DatabaseRecord["state"] = "ready"): DatabaseRecord {
  const now = Date.now();
  return { operationId, dispatchId: binding.dispatchId, startedAtMs: now - 2000,
    updatedAtMs: now - 1000, expiresAtMs: now + 45000, state };
}

function history(...items: DatabaseRecord[]) {
  const view = { ...binding, status: "history", items };
  invoke.mockImplementation(async (cmd, args) => cmd === endpoint && args.request.command.type === "history"
    ? view : invokeOrchestration(cmd, args));
  return view;
}

function setSlot(slotHeld: boolean) {
  fleet.setState({ tasks: fleet.getState().tasks.map((task) => task.id === binding.taskId ? { ...task, slotHeld } : task) });
}

function uncertain() {
  expect(query("db-notice")?.textContent ?? "").toContain("Could not verify");
  expect(id("db-history")).toBeEmptyDOMElement();
  expect(id("db-list")).toBeDisabled();
  expect(query("db-cancel")).toBeNull();
  expect(query("remote-directory")).toBeNull();
  expect(query("remote-pin")).toBeNull();
}

it("rejects another ready snapshot after the SSH tree fixture confirms withdrawal", async () => {
  await open("withdrawConflict");
  expect(id("db-history")).toHaveTextContent("original approval");
  expect(id("db-history")).toHaveTextContent(binding.dispatchId + " · " + operationId);
  id("db-cancel").focus();
  expect(id("db-cancel")).toHaveTextContent("Withdraw result");
  await click("db-cancel");
  uncertain();
  expect(id("db-refresh")).toHaveFocus();
  await click("db-refresh");
  uncertain();
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId }]);
  expect(calls("start")).toHaveLength(0);
});

it.each(["start", "expiry", "dispatch", "missing", "reading again"])(
  "rejects contradictory restored tree history (%s) and accepts only the matching recovery", async (fault) => {
    const row = sample();
    const view = history(row);
    await open();
    expect(id("db-cancel")).toBeEnabled();
    view.items = fault === "missing" ? [] : [{ ...row, ...(fault === "start" ? { startedAtMs: row.startedAtMs - 1 }
      : fault === "expiry" ? { expiresAtMs: row.expiresAtMs - 1 }
      : fault === "dispatch" ? { dispatchId: "previous" }
      : { state: "reading" as const, updatedAtMs: row.updatedAtMs + 1 }) }];
    await click("db-refresh");
    uncertain();
    view.items = [{ ...row, state: "revoked" }];
    await click("db-refresh");
    expect(id("db-history")).toHaveTextContent("Access ended before release");
    expect(id("db-list")).toBeEnabled();
    expect(calls("cancel")).toHaveLength(0);
    expect(calls("start")).toHaveLength(0);
  },
);

it("keeps the tree history but closes the subtree approval and list on loss of the worker slot", async () => {
  await open();
  await click("db-list");
  fireEvent.change(id("db-target"), { target: { value: treeTarget().targetRef } });
  await click("db-review");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("trusted channel");
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("docs/guide");
  const stale = screen.getByTestId("confirm-dialog-confirm");
  await act(async () => { setSlot(false); });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(query("db-list")).toBeNull();
  expect(query("remote-directory")).toBeNull();
  expect(id("db-history")).toHaveTextContent("restricted account");
  expect(id("db-refresh")).toBeEnabled();
  fireEvent.click(stale);
  await act(async () => { setSlot(true); });
  expect(query("db-target")).toBeNull();
  expect(id("db-list")).toBeEnabled();
  expect(calls("start")).toHaveLength(0);
});

it("separates prior tree dispatches and refuses even withdrawal after the current slot closes", async () => {
  const row = sample();
  history(row, { ...row, dispatchId: "old", operationId: other });
  await open("1");
  expect(id("db-history")).not.toHaveTextContent(other);
  expect(id("db-history")).toHaveTextContent(operationId);
  expect(id("db-notice")).toHaveTextContent("another dispatch");
  expect(id("db-cancel")).toBeEnabled();
  await act(async () => { setSlot(false); });
  expect(query("db-cancel")).toBeNull();
  expect(id("db-history")).toHaveTextContent(operationId);
  expect(id("db-history")).not.toHaveTextContent("Available until");
  await click("db-refresh");
  expect(query("db-list")).toBeNull();
  expect(calls("cancel")).toHaveLength(0);
});

it.each(["reading", "ready"] as const)("closes a %s tree operation at its deadline even after clock rollback", async (state) => {
  const row = sample(state);
  history(row);
  await open();
  expect(id("db-cancel")).toBeEnabled();
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  vi.setSystemTime(row.expiresAtMs);
  await click("db-refresh");
  expect(query("db-cancel")).toBeNull();
  expect(query("db-list")).toBeNull();
  expect(id("db-history")).not.toHaveTextContent("Available until");
  expect(id("db-notice")).toHaveTextContent("deadline has passed");
  vi.setSystemTime(row.expiresAtMs - 3000);
  await click("db-refresh");
  expect(query("db-cancel")).toBeNull();
  expect(id("db-history")).not.toHaveTextContent("Available until");
  expect(calls("cancel")).toHaveLength(0);
});

it("requires a matching tree cancellation history before re-enabling review", async () => {
  const row = sample("reading");
  const view = history(row);
  await open();
  expect(id("db-cancel")).toHaveTextContent("Cancel read");
  invoke.mockResolvedValueOnce({ ...binding, operationId, status: "cancelling" });
  view.items = [{ ...row, state: "consumed" }];
  await click("db-cancel");
  uncertain();
  view.items = [{ ...row, state: "cancelling" }];
  await click("db-refresh");
  expect(id("db-history")).toHaveTextContent("Stopping the connection");
  expect(query("db-list")).toBeNull();
  expect(query("db-cancel")).toBeNull();
  view.items = [{ ...row, state: "unconfirmed" }];
  await click("db-refresh");
  expect(id("db-history")).toHaveTextContent("remote outcome is unknown");
  expect(id("db-list")).toBeEnabled();
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId }]);
  expect(calls("start")).toHaveLength(0);
});

it("does not turn a recorded tree claim into proof that the worker received the result", async () => {
  history(sample("consumed"));
  await open();
  expect(id("db-history")).toHaveTextContent("cannot confirm that the worker received");
  expect(id("db-history")).toHaveTextContent(binding.dispatchId);
  act(() => setLocale("zh-CN"));
  expect(id("db-history")).toHaveTextContent("无法证明执行者已收到核对结果");
  expect(calls("cancel")).toHaveLength(0);
});

const confirm = () => act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });

it.each(["1", "subtree"])("labels only the approved view until the original owner changes (%s)", async (mode) => {
  await open(mode);
  const subtree = mode === "subtree";
  const selected = treeTarget(subtree);
  await click("db-list");
  fireEvent.change(id("db-target"), { target: { value: selected.targetRef } });
  await click("db-review");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent(selected.ssh.hostKeySha256);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await confirm();
  const message = screen.getByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("Run run-billing-1 · Dispatch disp-141");
  expect(message).toHaveTextContent(subtree ? "subtree at docs/guide" : "tree at HEAD");
  expect(calls("start")).toHaveLength(0);
  let row: DatabaseRecord;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== endpoint) return invokeOrchestration(cmd, args);
    const command = args.request.command;
    if (command.type === "start") {
      const now = Date.now();
      row = { ...sample(), startedAtMs: now, updatedAtMs: now };
      return { ...binding, status: "started", review: command.review, operationId,
        treeTarget: selected.targetRef, expiresAtMs: row.expiresAtMs };
    }
    if (command.type === "history") return { ...binding, status: "history", items: [row] };
    throw new Error();
  });
  await confirm();
  expect(id("db-history")).toHaveTextContent(subtree ? "subtree comparison is ready" : "project tree comparison is ready");
  expect(id("db-history")).toHaveTextContent("Available until");
  expect(id("db-history")).not.toHaveTextContent("docs/guide");
  expect(id("db-history")).not.toHaveTextContent(selected.ssh.expectedTree);
  expect(query("db-selection")).toBeNull();
  expect(id("db-cancel")).toBeEnabled();
  await act(async () => { fleet.setState({ subscriptionId: "another-owner" }); });
  expect(id("db-history")).toHaveTextContent("cannot confirm current access");
  expect(query("db-cancel")).toBeNull();
  await click("db-refresh");
  expect(query("db-cancel")).toBeNull();
  expect(id("db-history")).toHaveTextContent(operationId);
  expect(id("db-history")).not.toHaveTextContent("comparison is ready");
  expect(id("db-history")).not.toHaveTextContent("Available until");
  expect(calls("start")).toHaveLength(1);
  expect(calls("cancel")).toHaveLength(0);
});

it("returns focus to review after either separate tree decision is declined", async () => {
  await open();
  await click("db-list");
  fireEvent.change(id("db-target"), { target: { value: treeTarget().targetRef } });
  for (const hostAccepted of [false, true]) {
    id("db-review").focus();
    await click("db-review");
    expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("trusted channel");
    if (hostAccepted) await confirm();
    expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
    await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
    expect(id("db-notice")).toHaveTextContent("No connection was opened");
    expect(id("db-review")).toHaveFocus();
  }
  expect(calls("review")).toHaveLength(2);
  expect(calls("dismiss")).toHaveLength(2);
  expect(calls("start")).toHaveLength(0);
});

it("ignores a late stop when a reconnected window sees a different tree operation", async () => {
  const view = history(sample("reading"));
  await open();
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async () => {
    await gate;
    return { ...binding, status: "cancelling", operationId };
  });
  fireEvent.click(id("db-cancel"));
  view.items = [{ ...sample(), operationId: other }];
  await act(async () => {
    fleet.setState({ connected: false });
    fleet.setState({ connected: true });
  });
  await act(async () => { finish(); await gate; });
  expect(id("db-history")).toHaveTextContent(other);
  expect(id("db-history")).not.toHaveTextContent(operationId);
  expect(id("db-cancel")).toHaveTextContent("Withdraw result");
  expect(query("db-notice")).toBeNull();
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId }]);
  expect(calls("start")).toHaveLength(0);
});

it("retires only the original operation after a transient subscription replacement", async () => {
  const row = sample("reading");
  const view = history(row);
  await open();
  const old = fleet.getState().subscriptionId;
  expect(id("db-cancel")).toBeEnabled();
  await act(async () => {
    fleet.setState({ subscriptionId: "temporary" });
    fleet.setState({ subscriptionId: old });
  });
  expect(query("db-cancel")).toBeNull();
  expect(id("db-history")).toHaveTextContent(operationId);
  expect(id("db-history")).toHaveTextContent("cannot confirm current access");
  view.items = [{ ...sample(), operationId: other }, { ...row, state: "revoked" }];
  await click("db-refresh");
  expect(id("db-cancel")).toHaveTextContent("Withdraw result");
  expect(id("db-history")).toHaveTextContent(other);
  view.items = view.items.map((item) => ({ ...item, state: "revoked" }));
  invoke.mockResolvedValueOnce({ ...binding, operationId: other, status: "revoked" });
  await click("db-cancel");
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: other }]);
  expect(id("db-list")).toBeEnabled();
  expect(query("db-notice")).toBeNull();
});

it("holds the original terminal tree receipt across a poll carrying a different operation", async () => {
  await open();
  const target = treeTarget();
  await click("db-list");
  fireEvent.change(id("db-target"), { target: { value: target.targetRef } });
  await click("db-review");
  await confirm();
  let row: DatabaseRecord;
  let reads = 0;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== endpoint) return invokeOrchestration(cmd, args);
    const command = args.request.command;
    if (command.type === "start") {
      const now = Date.now();
      row = { ...sample("permissions"), startedAtMs: now, updatedAtMs: now };
      return { ...binding, status: "started", review: command.review, operationId,
        treeTarget: target.targetRef, expiresAtMs: row.expiresAtMs };
    }
    if (command.type === "history") return { ...binding, status: "history",
      items: ++reads === 2 ? [{ ...row, operationId: other, state: "ready" }] : [row] };
    throw new Error();
  });
  await confirm();
  expect(reads).toBe(2);
  uncertain();
  await click("db-refresh");
  expect(id("db-history")).toHaveTextContent(operationId);
  expect(id("db-history")).not.toHaveTextContent(other);
  expect(id("db-list")).toBeEnabled();
  expect(calls("start")).toHaveLength(1);
  expect(calls("cancel")).toHaveLength(0);
});

it("closes a tree result while the history poll is still pending", async () => {
  const row = sample();
  const view = history(row);
  await open();
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  await click("db-refresh");
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async () => { await gate; return view; });
  const reads = calls("history").length;
  await act(async () => { await vi.advanceTimersByTimeAsync(row.expiresAtMs - Date.now() + 1); });
  expect(calls("history")).toHaveLength(reads + 1);
  expect(query("db-cancel")).toBeNull();
  expect(id("db-notice")).toHaveTextContent("deadline has passed");
  vi.setSystemTime(row.expiresAtMs - 1000);
  await act(async () => { finish(); await gate; });
  expect(query("db-cancel")).toBeNull();
  expect(id("db-notice")).toHaveTextContent("deadline has passed");
  expect(calls("cancel")).toHaveLength(0);
});
