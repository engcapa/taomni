import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const get = (name: string) => screen.getByTestId("fleet-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-" + name)).toBeNull();
const click = (name: string) => act(async () => { fireEvent.click(get(name)); });
const endpoint = "orchestration_remote_session";
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const original = "08e531c2-53ef-49d2-a628-26cf8a2e5313";
const other = "a8e531c2-53ef-49d2-a628-26cf8a2e53a5";
const calls = (type: string) => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === endpoint && args.request.command.type === type ? [args.request.command] : []);

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=withdrawConflict");
  resetOrchestrationStub();
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

function row(state: DatabaseRecord["state"], operationId = original): DatabaseRecord {
  const now = Date.now();
  return { operationId, state, dispatchId: binding.dispatchId, startedAtMs: now - 3000,
    updatedAtMs: now - 1000, expiresAtMs: now + 45000 };
}

async function open(items?: DatabaseRecord[]) {
  const history = { ...binding, status: "history", items: items ?? [] };
  if (items) invoke.mockImplementation(async (cmd, args) =>
    cmd === endpoint && args.request.command.type === "history" ? history : invokeOrchestration(cmd, args));
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  await click("task-item-T-141");
  expect(get("db-history")).toHaveTextContent(original);
  return history;
}

// Force the actual platform subscription to stay in flight for a render.
// A same-batch subscription replacement alone never unmounts the tree panel.
async function replaceSubscription(mode: "loading" | "offline" | "same" = "loading") {
  const originalOwner = fleet.getState().subscriptionId!;
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  snapshot.subscriptionId = mode === "same" ? originalOwner : originalOwner + "-replacement";
  if (mode === "offline") act(() => fleet.setState({ connected: false, error: "orch.error.resyncRequired" }));
  let release!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { release = () => resolve(snapshot); }));
  fireEvent.click(get(mode === "offline" ? "reconnect" : "refresh-btn"));
  expect(fleet.getState().loading).toBe(true);
  absent("db-session");
  await act(async () => release());
  expect(fleet.getState().subscriptionId).toBe(snapshot.subscriptionId);
  expect(get("db-session")).toHaveTextContent("SSH project tree");
}

it.each(["loading", "offline"] as const)("does not grant the replacement subscriber a stop or withdrawal after %s", async (mode) => {
  const before = row(mode === "loading" ? "reading" : "ready");
  const history = await open([before]);
  const stale = get("db-cancel");
  expect(stale).toBeEnabled();
  await replaceSubscription(mode);
  expect(get("db-history")).toHaveTextContent(original);
  expect(get("db-history")).toHaveTextContent("cannot confirm current access");
  absent("db-cancel");
  fireEvent.click(stale);
  await click("db-refresh");
  absent("db-cancel");
  expect(calls("cancel")).toHaveLength(0);
  history.items = [row("ready", other), { ...before, state: "revoked" }];
  await click("db-refresh");
  expect(get("db-history")).toHaveTextContent(other);
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  history.items = history.items.map((item) => ({ ...item, state: "revoked" }));
  invoke.mockResolvedValueOnce({ ...binding, operationId: other, status: "revoked" });
  await click("db-cancel");
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: other }]);
  expect(get("db-list")).toBeEnabled();
  expect(calls("start")).toHaveLength(0);
});

it.each(["consumed", "revoked"] as const)("rejects a %s receipt returning ready after an empty page and subscription change", async (state) => {
  const terminal = row(state);
  const history = await open([terminal]);
  expect(get("db-list")).toBeEnabled();
  history.items = [];
  await click("db-refresh");
  history.items = [{ ...terminal, state: "ready" }];
  await replaceSubscription();
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  expect(get("db-history")).toBeEmptyDOMElement();
  absent("db-cancel");
  expect(get("db-list")).toBeDisabled();
  history.items = [terminal];
  await click("db-refresh");
  expect(get("db-list")).toBeEnabled();
  expect(get("db-history")).toHaveTextContent(original);
  absent("db-notice");
  expect(calls("cancel")).toHaveLength(0);
});

it("keeps the accepted withdrawal across a contradictory first read and a new subscription", async () => {
  await open();
  await click("db-cancel");
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  await replaceSubscription();
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  absent("db-cancel");
  await click("db-refresh");
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: original }]);
});

it("does not revoke a read on the same subscription when the original facts still agree", async () => {
  const before = row("reading");
  const history = await open([before]);
  await replaceSubscription("same");
  expect(get("db-cancel")).toHaveTextContent("Cancel read");
  history.items = [{ ...before, state: "ready", updatedAtMs: before.updatedAtMs + 1 }];
  await click("db-refresh");
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  expect(get("db-history")).toHaveTextContent("original approval");
  expect(get("db-history")).not.toHaveTextContent("comparison is ready");
  expect(calls("start")).toHaveLength(0);
});

it("remembers an elapsed collection window across a same-owner refresh and local clock rollback", async () => {
  const pending = row("ready");
  await open([pending]);
  const clock = vi.spyOn(Date, "now").mockReturnValue(pending.expiresAtMs);
  await click("db-cancel");
  expect(get("db-notice")).toHaveTextContent("deadline has passed");
  clock.mockReturnValue(pending.expiresAtMs - 1000);
  await replaceSubscription("same");
  absent("db-cancel");
  expect(get("db-notice")).toHaveTextContent("deadline has passed");
  expect(calls("cancel")).toHaveLength(0);
});

it("can follow a confirmed stop to cancellation while a replacement subscription cannot reverse it into consumption", async () => {
  const before = row("reading");
  const history = await open([before]);
  invoke.mockResolvedValueOnce({ ...binding, operationId: original, status: "cancelling" });
  history.items = [{ ...before, state: "consumed" }];
  await click("db-cancel");
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  await replaceSubscription();
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  history.items = [{ ...before, state: "cancelling" }];
  await click("db-refresh");
  expect(get("db-history")).toHaveTextContent(original);
  absent("db-cancel");
  history.items = [{ ...before, state: "cancelled", updatedAtMs: before.updatedAtMs + 1 }];
  await click("db-refresh");
  expect(get("db-list")).toBeEnabled();
  absent("db-notice");
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: original }]);
});

it("requires a returning record to preserve the original window without blocking another operation", async () => {
  const pending = row("ready");
  const history = await open([pending]);
  history.items = [{ ...pending, expiresAtMs: pending.expiresAtMs + 1 }];
  await replaceSubscription();
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  absent("db-cancel");
  history.items = [row("reading", other)];
  await click("db-refresh");
  expect(get("db-cancel")).toHaveTextContent("Cancel read");
  absent("db-notice");
  expect(calls("start")).toHaveLength(0);
});

it("does not attribute a late stop to the newly authorized operation on a replacement subscription", async () => {
  const before = row("reading");
  const history = await open([before]);
  let release!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => {
    release = () => resolve({ ...binding, operationId: original, status: "cancelling" });
  }));
  fireEvent.click(get("db-cancel"));
  history.items = [row("ready", other), { ...before, state: "consumed" }];
  await replaceSubscription();
  await act(async () => release());
  await click("db-refresh");
  expect(get("db-history")).toHaveTextContent(original);
  expect(get("db-history")).toHaveTextContent(other);
  absent("db-notice");
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: original }]);
});

function holdCancel(status: "cancelling" | "revoked") {
  let release!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => {
    release = () => resolve({ ...binding, operationId: original, status });
  }));
  const control = get("db-cancel");
  control.focus();
  fireEvent.click(control);
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: original }]);
  return async () => { await act(async () => release()); };
}

it.each(["reading", "ready"] as const)(
  "R2881 keeps a pending %s cancellation read-only through a same-subscriber refresh and verifies the late reply",
  async (state) => {
    const before = row(state);
    const history = await open([before]);
    const release = holdCancel(state === "ready" ? "revoked" : "cancelling");
    await replaceSubscription("same");
    absent("db-cancel");
    expect(get("db-notice")).toHaveTextContent("Waiting for the stop or withdrawal receipt");
    expect(get("db-history")).not.toHaveTextContent("Recorded deadline");
    expect(get("db-refresh")).toBeEnabled();
    await click("db-refresh");
    absent("db-cancel");
    await release();
    expect(get("db-notice")).toHaveTextContent("Could not verify");
    expect(get("db-history")).toBeEmptyDOMElement();
    absent("db-cancel");
    history.items = [{ ...before, state: state === "ready" ? "revoked" : "cancelled" }];
    await click("db-refresh");
    expect(get("db-list")).toBeEnabled();
    absent("db-notice");
    expect(calls("cancel")).toHaveLength(1);
    expect(calls("start")).toHaveLength(0);
  },
);

it("R2881 lets the operator check history during a delayed withdrawal without losing the original reply", async () => {
  const before = row("ready");
  const history = await open([before]);
  const release = holdCancel("revoked");
  expect(get("db-refresh")).toBeEnabled();
  expect(get("db-refresh")).toHaveFocus();
  absent("db-cancel");
  const prior = calls("history").length;
  await click("db-refresh");
  expect(calls("history").length).toBeGreaterThan(prior);
  expect(get("db-notice")).toHaveTextContent("Waiting for the stop or withdrawal receipt");
  history.items = [{ ...before, state: "revoked" }];
  await release();
  expect(get("db-list")).toBeEnabled();
  absent("db-notice");
  expect(calls("cancel")).toHaveLength(1);
});

it.each(["failed", "another operation", "changed binding", "extra field"])(
  "R2882 treats withdrawal as unknown after %s and allows a passive check without resend", async (fault) => {
    const before = row("ready");
    const history = await open([before]);
    if (fault === "failed") invoke.mockRejectedValueOnce("orch.error.sessionReadUnavailable");
    else invoke.mockResolvedValueOnce({
      ...binding, operationId: fault === "another operation" ? other : original,
      dispatchId: fault === "changed binding" ? "previous" : binding.dispatchId,
      status: "revoked", ...(fault === "extra field" ? { unexpected: true } : {}),
    });
    await click("db-cancel");
    await click("db-refresh");
    absent("db-cancel");
    expect(get("db-notice")).toHaveTextContent("The stop or withdrawal is unconfirmed");
    expect(get("db-history")).toHaveTextContent(original);
    expect(get("db-history")).not.toHaveTextContent("Recorded deadline");
    await replaceSubscription("same");
    absent("db-cancel");
    history.items = [{ ...before, state: "consumed" }];
    await click("db-refresh");
    expect(get("db-history")).toHaveTextContent("cannot confirm that the worker received");
    absent("db-notice");
    expect(calls("cancel")).toHaveLength(1);
  },
);

it("R2882 permits a separate withdrawal only on a newly published result after the stop failed", async () => {
  const before = row("reading");
  const history = await open([before]);
  invoke.mockRejectedValueOnce("orch.error.sessionReadUnavailable");
  await click("db-cancel");
  await click("db-refresh");
  absent("db-cancel");
  const now = Date.now() + 20;
  vi.spyOn(Date, "now").mockReturnValue(now);
  history.items = [{ ...before, state: "ready", updatedAtMs: now }];
  await click("db-refresh");
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  expect(calls("cancel")).toHaveLength(1);
  history.items = [{ ...before, state: "revoked", updatedAtMs: now }];
  invoke.mockResolvedValueOnce({ ...binding, operationId: original, status: "revoked" });
  await click("db-cancel");
  expect(get("db-list")).toBeEnabled();
  expect(calls("cancel")).toHaveLength(2);
});

it("R2883 never lets a late old withdrawal replace a verified terminal receipt under another subscription", async () => {
  const before = row("ready");
  const history = await open([before]);
  const release = holdCancel("revoked");
  history.items = [{ ...before, state: "consumed" }];
  await replaceSubscription();
  await release();
  await click("db-refresh");
  expect(get("db-history")).toHaveTextContent("cannot confirm that the worker received");
  absent("db-notice");
  expect(get("db-list")).toBeEnabled();
  expect(calls("cancel")).toHaveLength(1);
});

it("R2883 allows a local unsent cancellation after the slot is explicitly restored", async () => {
  const before = row("ready");
  const history = await open([before]);
  const old = get("db-cancel");
  const tasks = fleet.getState().tasks;
  await act(async () => {
    fleet.setState({ tasks: tasks.map((item) => ({ ...item, slotHeld: false })) });
    fireEvent.click(old);
  });
  expect(calls("cancel")).toHaveLength(0);
  await act(async () => { fleet.setState({ tasks }); });
  expect(get("db-cancel")).toBeEnabled();
  history.items = [{ ...before, state: "revoked" }];
  invoke.mockResolvedValueOnce({ ...binding, operationId: original, status: "revoked" });
  await click("db-cancel");
  expect(calls("cancel")).toHaveLength(1);
  expect(get("db-list")).toBeEnabled();
});

it("R2883 closes a remounted cancellation at the original deadline, even after clock rollback", async () => {
  const before = row("ready");
  const history = await open([before]);
  const clock = vi.spyOn(Date, "now").mockReturnValue(before.expiresAtMs - 1000);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const release = holdCancel("revoked");
  await replaceSubscription("same");
  clock.mockReturnValue(before.expiresAtMs - 2000);
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(get("db-notice")).toHaveTextContent("deadline has passed");
  absent("db-cancel");
  history.items = [{ ...before, state: "consumed" }];
  await click("db-refresh");
  await release();
  expect(get("db-history")).toHaveTextContent("cannot confirm that the worker received");
  absent("db-notice");
  expect(get("db-list")).toBeEnabled();
  expect(calls("cancel")).toHaveLength(1);
});

it("R2883 does not transfer a late accepted withdrawal to the same number in a new Vault epoch", async () => {
  const before = row("ready");
  const history = await open([before]);
  const release = holdCancel("revoked");
  const epoch = vault.getState().securityEpoch;
  await act(async () => { vault.setState({ state: "locked", securityEpoch: epoch + 1 }); });
  absent("db-session");
  history.items = [{ ...before, startedAtMs: before.startedAtMs + 100 }];
  await act(async () => { vault.setState({ state: "unlocked", securityEpoch: epoch + 2 }); });
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  await release();
  await click("db-refresh");
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  absent("db-notice");
  expect(calls("cancel")).toHaveLength(1);
});

it("R2884 shows a missing receipt in Chinese without a deadline, automatic retry or new connection", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshTree=withdrawUnknown");
  await open();
  await act(async () => { setLocale("zh-CN"); });
  get("db-cancel").focus();
  await click("db-cancel");
  expect(get("db-notice")).toHaveTextContent("暂时无法确认是否已停止读取或撤回结果");
  expect(get("db-notice")).toHaveAttribute("role", "alert");
  expect(get("db-refresh")).toHaveFocus();
  await click("db-refresh");
  expect(get("db-history")).toHaveTextContent(original);
  expect(get("db-history")).not.toHaveTextContent("记录的截止时间");
  absent("db-list");
  absent("db-cancel");
  absent("remote-pin");
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});

it("R2883 does not require a displaced receipt after an independent withdrawal has settled", async () => {
  const history = await open([row("reading")]);
  const release = holdCancel("cancelling");
  const fresh = row("ready", other);
  history.items = [fresh];
  await replaceSubscription();
  await release();
  expect(get("db-cancel")).toHaveTextContent("Withdraw result");
  history.items = [{ ...fresh, state: "revoked" }];
  invoke.mockResolvedValueOnce({ ...binding, operationId: other, status: "revoked" });
  await click("db-cancel");
  expect(get("db-history")).toHaveTextContent(other);
  expect(get("db-list")).toBeEnabled();
  absent("db-notice");
  expect(calls("cancel")).toEqual([
    { type: "cancel", operationId: original }, { type: "cancel", operationId: other },
  ]);
});

it("R2883 does not infer a successful withdrawal from an empty history during a slot change", async () => {
  const before = row("ready");
  const history = await open([before]);
  const release = holdCancel("revoked");
  const tasks = fleet.getState().tasks;
  await act(async () => { fleet.setState({ tasks: tasks.map((task) => ({ ...task, slotHeld: false })) }); });
  history.items = [];
  await act(async () => { fleet.setState({ tasks }); });
  expect(get("db-notice")).toHaveTextContent("Could not verify");
  expect(get("db-list")).toBeDisabled();
  absent("db-cancel");
  history.items = [before];
  await click("db-refresh");
  expect(get("db-notice")).toHaveTextContent("Waiting for the stop or withdrawal receipt");
  absent("db-cancel");
  history.items = [{ ...before, state: "revoked" }];
  await release();
  expect(get("db-list")).toBeEnabled();
  expect(calls("cancel")).toHaveLength(1);
});

it.each(["equal", "earlier", "unverified"] as const)(
  "R2883 refuses an independent withdrawal when a new publication is %s", async (mode) => {
    const before = row("reading");
    const history = await open([before]);
    const now = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(now);
    invoke.mockRejectedValueOnce(mode === "unverified" ? new Error() : "orch.error.sessionReadUnavailable");
    await click("db-cancel");
    clock.mockReturnValue(now + 10);
    const delta = mode === "unverified" ? 1 : mode === "earlier" ? -1 : 0;
    history.items = [{ ...before, state: "ready", updatedAtMs: now + delta }];
    await click("db-refresh");
    expect(get("db-notice")).toHaveTextContent("The stop or withdrawal is unconfirmed");
    absent("db-cancel");
    expect(calls("cancel")).toHaveLength(1);
  },
);
