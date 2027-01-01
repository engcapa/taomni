import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationResponse, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const item = (name: string) => screen.getByTestId("fleet-handoff-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-handoff-" + name);
const press = (name: string) => fireEvent.click(item(name));
const pick = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });

function calls(kind: string) {
  return invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" &&
    args.request.command === "handoff." + kind ? [args.request.params] : []);
}

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", originalUrl);
  setLocale(originalLocale);
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-145"));
  await screen.findByTestId("fleet-handoff-card");
}

function choose() {
  pick("target", "T-147");
  pick("purpose", "diagnose");
  press("field-taskState");
  press("field-operation");
}

async function preview() {
  choose();
  press("review");
  return screen.findByTestId("fleet-handoff-preview");
}

function changeTask(id: string, patch: Partial<OrchestrationTask>) {
  act(() => fleet.setState((s) => ({
    tasks: s.tasks.map((t) => t.id === id ? { ...t, ...patch } : t),
  })));
}

it("starts from an ordinary source without stored metadata and requires explicit target, purpose and fields", async () => {
  await open();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-146"));
  expect(absent("card")).toBeNull();
  press("open");
  expect(item("review")).toBeDisabled();
  expect(item("field-operation")).toBeDisabled();
  expect(item("target")).toHaveValue("");
  expect(item("target")).not.toHaveTextContent("T-141");
  expect(item("target")).not.toHaveTextContent("T-146");
  pick("target", "T-147");
  expect(item("field-operation")).toBeDisabled();
  pick("purpose", "review");
  press("field-errorCategory");
  expect(item("review")).toBeEnabled();
  pick("purpose", "diagnose");
  expect(item("field-errorCategory")).not.toBeChecked();
  expect(item("review")).toBeDisabled();
  press("field-errorCategory");
  press("review");
  const panel = await screen.findByTestId("fleet-handoff-preview");
  expect(panel).toHaveFocus();
  expect(panel).toHaveTextContent("Unverified outcome");
  expect(panel).not.toHaveTextContent("release");
  expect(calls("prepare")[0].fields).toEqual(["errorCategory"]);
  expect(calls("confirm")).toEqual([]);
});

it("maintains a finite preview across a routine list refresh and never copies the source summary", async () => {
  await open();
  const panel = await preview();
  expect(panel).not.toHaveTextContent("Read-only production");
  expect(panel).toHaveTextContent("database");
  expect(panel).toHaveTextContent("waiting_input");
  expect(panel).not.toHaveTextContent("noneRecorded");
  expect(calls("prepare")[0].fields).toEqual(["operation", "taskState"]);
  await act(async () => { await fleet.getState().refresh(); });
  expect(item("preview")).toHaveTextContent("T-147");
  press("approve");
  await screen.findByTestId("fleet-handoff-confirmed");
  await waitFor(() => expect(item("status")).toBeEnabled());
  press("status");
  await waitFor(() => expect(item("status")).toBeEnabled());
  expect(item("confirmed")).toHaveTextContent("del-");
  expect(absent("injected")).toBeNull();
  expect(calls("confirm")).toHaveLength(1);
  expect(calls("ack")).toEqual([]);
});

it("distinguishes IME Escape, repeat and the deliberate withdrawal and returns focus", async () => {
  await open();
  const panel = await preview();
  fireEvent.keyDown(panel, { key: "Escape", isComposing: true });
  fireEvent.keyDown(panel, { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(panel, { key: "Escape", repeat: true });
  expect(calls("confirm")).toHaveLength(0);
  fireEvent.keyDown(panel, { key: "Escape" });
  await waitFor(() => expect(item("notice")).toHaveTextContent("withdrawn"));
  expect(calls("confirm")[0].deliveryMode).toBe("revoke");
  await waitFor(() => expect(item("notice")).toHaveFocus());
  expect(item("review")).toBeDisabled();
  expect(absent("confirmed")).toBeNull();
});

it.each(["source", "target", "provider", "frozen", "lock", "epoch", "window", "generation", "connection"])(
  "invalidates a live preview immediately on %s changes", async (reason) => {
    await open();
    await preview();
    if (reason === "source") changeTask("T-145", { revision: "2" });
    if (reason === "target") changeTask("T-147", { activeDispatchId: "replacement" });
    if (reason === "provider") changeTask("T-147", { agentId: "Claude Code" });
    if (reason === "frozen") act(() => fleet.setState((s) => ({
      runs: s.runs.map((r) => ({ ...r, state: "frozen" as const })),
    })));
    if (reason === "lock") act(() => vault.setState({ state: "locked" }));
    if (reason === "epoch") act(() => vault.setState({ securityEpoch: 2 }));
    if (reason === "window") act(() => fleet.setState({ windowLabel: "detached" }));
    if (reason === "generation") act(() => fleet.setState({ generation: "replacement" }));
    if (reason === "connection") act(() => fleet.setState({ connected: false }));
    expect(absent("approve")).toBeNull();
    expect(absent("preview")).toBeNull();
    expect(calls("confirm")).toEqual([]);
  });

it("refuses a click after the deadline even when the timer has not fired", async () => {
  await open();
  await preview();
  const now = Date.now();
  vi.spyOn(Date, "now").mockReturnValue(now + 121_000);
  press("approve");
  expect(item("notice")).toHaveTextContent("expired");
  expect(absent("approve")).toBeNull();
  expect(calls("confirm")).toHaveLength(0);
});

it("ignores a response delivered after switching task and never replays the original choice", async () => {
  await open();
  choose();
  let release!: (v: unknown) => void;
  const deferred = new Promise((resolve) => { release = resolve; });
  let result: unknown;
  invoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    const response = await invokeOrchestration(cmd, args);
    if ((args?.request as { command?: string })?.command === "handoff.prepare") {
      result = response;
      return deferred;
    }
    return response;
  });
  press("review");
  await waitFor(() => expect(result).toBeDefined());
  expect(item("review")).toBeDisabled();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-143"));
  await act(async () => { release(result); await deferred; });
  fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
  expect(absent("preview")).toBeNull();
  expect(item("target")).toHaveValue("");
  expect(calls("confirm")).toEqual([]);
});

it("rejects malformed receipts, keeps their text private and checks status without retrying", async () => {
  await open();
  await preview();
  invoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    const response = await invokeOrchestration<OrchestrationResponse>(cmd, args);
    if ((args?.request as { command?: string })?.command === "handoff.confirm") {
      return { ...response, result: { ...response.result, deliveryState: "injected", note: "untrusted detail" } };
    }
    return response;
  });
  press("approve");
  expect(await screen.findByTestId("fleet-handoff-notice")).toHaveTextContent("Outcome unknown");
  expect(item("card")).not.toHaveTextContent("untrusted detail");
  expect(absent("confirmed")).toBeNull();
  expect(absent("approve")).toBeNull();
  press("recheck");
  await screen.findByTestId("fleet-handoff-confirmed");
  expect(calls("confirm")).toHaveLength(1);
  expect(absent("injected")).toBeNull();
});

it("drops the original decision when a newer review replaces it", async () => {
  await open();
  await preview();
  changeTask("T-145", { handoff: {
    handoffId: "ho-" + "f".repeat(32), recipient: "T-147", fields: ["operation"],
    deliveryState: "awaiting_confirmation",
  } });
  expect(absent("approve")).toBeNull();
  expect(item("notice")).toHaveTextContent("changed");
  expect(calls("confirm")).toEqual([]);
});

it("keeps status available if the durable queue is observed before the command response", async () => {
  await open();
  await preview();
  let release!: (value: unknown) => void;
  const delayed = new Promise((resolve) => { release = resolve; });
  let receipt: unknown;
  invoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    if ((args?.request as { command?: string })?.command === "handoff.confirm") {
      receipt = result;
      return delayed;
    }
    return result;
  });
  press("approve");
  await waitFor(() => expect(receipt).toBeDefined());
  await act(async () => { await fleet.getState().refresh(); });
  expect(item("status")).toBeEnabled();
  await act(async () => { release(receipt); await delayed; });
  expect(item("confirmed")).toHaveTextContent("del-");
  expect(calls("confirm")).toHaveLength(1);
});

it("shows the selected recipient and values in Chinese and supports explicit withdrawal", async () => {
  setLocale("zh-CN");
  await open();
  const panel = await preview();
  expect(panel).toHaveTextContent("数据库");
  expect(panel).toHaveTextContent("等待输入");
  expect(panel).toHaveTextContent("T-147");
  press("revoke");
  await waitFor(() => expect(item("notice")).toHaveTextContent("已撤销预览"));
  expect(calls("confirm")[0].deliveryMode).toBe("revoke");
});

it("shares only the explicitly selected read category while keeping its receipt in the owner preview", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=read-handoff");
  await open();
  expect(absent("field-readIssue")).toBeNull();
  pick("target", "T-147");
  pick("purpose", "review");
  expect(absent("field-readIssue")).toBeNull();
  pick("purpose", "diagnose");
  expect(item("field-readIssue")).not.toBeChecked();
  press("field-readIssue");
  pick("purpose", "review");
  expect(item("review")).toBeDisabled();
  pick("purpose", "diagnose");
  expect(item("field-readIssue")).not.toBeChecked();
  press("field-readIssue");
  press("review");
  const panel = await screen.findByTestId("fleet-handoff-preview");
  expect(panel).toHaveFocus();
  expect(panel).toHaveTextContent("postgresRoute");
  expect(item("read-origin")).toHaveTextContent("disp-145");
  expect(item("read-origin")).toHaveTextContent("Only you");
  expect(calls("prepare")).toEqual([expect.objectContaining({ fields: ["readIssue"], purpose: "diagnose" })]);
  expect(JSON.stringify(calls("prepare"))).not.toContain("ba7e8d7a");
  press("approve");
  await screen.findByTestId("fleet-handoff-confirmed");
  expect(calls("confirm")).toEqual([expect.objectContaining({ deliveryMode: "native" })]);
  expect(JSON.stringify(calls("confirm"))).not.toMatch(/sourceRead|postgresRoute|ba7e8d7a/);
  expect(absent("read-origin")).toBeNull();
  expect(absent("injected")).toBeNull();
});

it("retires a diagnostic preview on scope replacement even if the dispatch name has not changed", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=read-handoff");
  setLocale("zh-CN");
  await open();
  pick("target", "T-147");
  pick("purpose", "diagnose");
  press("field-readIssue");
  press("review");
  expect(await screen.findByTestId("fleet-handoff-read-origin")).toHaveTextContent("仅本人可见");
  changeTask("T-145", { requestedScope: ["worktree:read", "db.mysql.describe"] });
  expect(absent("approve")).toBeNull();
  expect(absent("read-origin")).toBeNull();
  expect(absent("field-readIssue")).toBeNull();
  expect(calls("confirm")).toEqual([]);
});

function visibility() {
  const hidden = vi.spyOn(document, "hidden", "get");
  return (value: boolean) => {
    hidden.mockReturnValue(value);
    document.dispatchEvent(new Event("visibilitychange"));
  };
}

it.each(["hidden", "empty", "subscription", "error", "duplicate source", "duplicate target", "duplicate run",
  "source effect", "dispatch alias", "source authority", "target authority"])(
  "retires the preview even when %s is restored before the next render", async (reason) => {
    await open();
    await preview();
    const changeVisibility = visibility();
    const original = fleet.getState();
    const source = original.tasks.find((t) => t.id === "T-145")!;
    const target = original.tasks.find((t) => t.id === "T-147")!;
    const approve = item("approve");
    act(() => {
      if (reason === "hidden") { changeVisibility(true); changeVisibility(false); }
      if (reason === "empty") { vault.setState({ state: "empty" }); vault.setState({ state: "unlocked" }); }
      if (reason === "subscription") fleet.setState({ subscriptionId: null });
      if (reason === "error") fleet.setState({ error: "unavailable" });
      if (reason === "duplicate source") fleet.setState({ tasks: [...original.tasks, source] });
      if (reason === "duplicate target") fleet.setState({ tasks: [...original.tasks, target] });
      if (reason === "duplicate run") fleet.setState({ runs: [...original.runs, original.runs.find((r) => r.id === source.runId)!] });
      const patch = (row: OrchestrationTask, value: Partial<OrchestrationTask>) => {
        fleet.setState({ tasks: original.tasks.map((t) => t.id === row.id ? { ...t, ...value } : t) });
      };
      if (reason === "source effect") patch(source, { operationId: "changed" });
      if (reason === "dispatch alias") fleet.setState({ tasks: [...original.tasks, { ...target, id: "different", activeDispatchId: source.activeDispatchId }] });
      if (reason === "source authority") patch(source, { handoffSource: false });
      if (reason === "target authority") patch(target, { handoffTarget: false });
      fleet.setState(original);
      approve.click();
    });
    expect(calls("confirm")).toEqual([]);
    expect(absent("preview")).toBeNull();
    expect(item("target")).toHaveValue("");
    expect(item("purpose")).toHaveValue("");
    expect(item("field-operation")).not.toBeChecked();
  },
);

it("withholds a draft for an empty Vault and hides private diagnostic origins until a fresh selection", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=read-handoff");
  await open();
  act(() => vault.setState({ state: "empty" }));
  expect(absent("card")).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  await waitFor(() => expect(item("target")).toBeEnabled());
  pick("target", "T-147");
  expect(item("target")).toHaveValue("T-147");
  pick("purpose", "diagnose");
  press("field-readIssue");
  press("review");
  await screen.findByTestId("fleet-handoff-read-origin");
  const change = visibility();
  act(() => change(true));
  expect(absent("read-origin")).toBeNull();
  expect(absent("card")).toBeNull();
  act(() => change(false));
  expect(absent("read-origin")).toBeNull();
  expect(item("review")).toBeDisabled();
  expect(calls("confirm")).toEqual([]);
});

it.each(["fields", "source", "lost", "recipient", "state", "delivery", "omissions"])(
  "invalidates the same handoff id after the observed %s changes", async (field) => {
    await open();
    await preview();
    await act(async () => { await fleet.getState().refresh(); });
    expect(item("approve")).toBeEnabled();
    const original = fleet.getState().tasks.find((t) => t.id === "T-145")!.handoff!;
    const changed = {
      ...original,
      ...(field === "fields" ? { fields: [...original.fields].reverse() } : {}),
      ...(field === "source" ? { sourceTaskId: "T-146" } : {}),
      ...(field === "recipient" ? { recipient: "T-146" } : {}),
      ...(field === "state" ? { deliveryState: "rejected" } : {}),
      ...(field === "delivery" ? { deliveryId: "premature" } : {}),
      ...(field === "omissions" ? { omittedCount: 2 } : {}),
    };
    changeTask("T-145", { handoff: field === "lost" ? null : changed });
    expect(absent("approve")).toBeNull();
    expect(calls("confirm")).toEqual([]);
  },
);

it("suspends decisions while refreshing and requires the exact preview from a new subscription", async () => {
  await open();
  await preview();
  act(() => fleet.setState({ loading: true }));
  expect(item("approve")).toBeDisabled();
  press("approve");
  expect(calls("confirm")).toEqual([]);
  act(() => fleet.setState((s) => ({ loading: false, subscriptionId: "replacement",
    tasks: s.tasks.map((t) => t.id === "T-145" ? { ...t, handoff: null } : t) })));
  expect(absent("preview")).toBeNull();
  expect(calls("confirm")).toEqual([]);
});

it.each(["prepare", "confirm"])("withdraws a delayed %s on hide and never repeats a possible delivery", async (phase) => {
  await open();
  const change = visibility();
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  let sent = false;
  invoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    if ((args?.request as { command?: string })?.command === "handoff." + phase) {
      sent = true;
      await waiting;
    }
    return result;
  });
  choose();
  press("review");
  if (phase === "confirm") {
    await screen.findByTestId("fleet-handoff-preview");
    press("approve");
  }
  await waitFor(() => expect(sent).toBe(true));
  act(() => { change(true); change(false); });
  expect(absent("preview")).toBeNull();
  if (phase === "confirm") expect(item("recheck")).toBeDisabled();
  await act(async () => { release(); await waiting; });
  expect(absent("preview")).toBeNull();
  if (phase === "confirm") {
    expect(item("notice")).toHaveTextContent("Outcome unknown");
    expect(absent("review")).toBeNull();
    press("recheck");
    await screen.findByTestId("fleet-handoff-confirmed");
  } else {
    expect(item("target")).toHaveValue("");
    expect(item("review")).toBeDisabled();
  }
  expect(calls("prepare")).toHaveLength(1);
  expect(calls("confirm")).toHaveLength(phase === "confirm" ? 1 : 0);
  expect(calls("ack")).toEqual([]);
});

it.each(["source", "recipient", "review", "delivery", "fields", "order", "omitted"])(
  "never treats a mismatched %s as the outcome of this confirmation", async (problem) => {
    await open();
    await preview();
    await act(async () => { await fleet.getState().refresh(); });
    const initial = fleet.getState().tasks.find((t) => t.id === "T-145")!.handoff!;
    let release!: () => void;
    const wait = new Promise<void>((resolve) => { release = resolve; });
    invoke.mockImplementation(async (cmd: string, args?: Record<string, unknown>) => {
      const response = await invokeOrchestration(cmd, args);
      if ((args?.request as { command?: string })?.command === "handoff.confirm") await wait;
      return response;
    });
    press("approve");
    changeTask("T-145", { handoff: {
      ...initial, deliveryState: "pending", deliveryId: "del-" + "a".repeat(32),
      ...(problem === "source" ? { sourceTaskId: "T-146" } : {}),
      ...(problem === "recipient" ? { recipient: "T-143" } : {}),
      ...(problem === "review" ? { handoffId: "ho-" + "f".repeat(32) } : {}),
      ...(problem === "delivery" ? { deliveryId: "private-text" } : {}),
      ...(problem === "fields" ? { fields: ["errorCategory", "taskState"] } : {}),
      ...(problem === "order" ? { fields: [...initial.fields].reverse() } : {}),
      ...(problem === "omitted" ? { omittedCount: 1 } : {}),
    } });
    await act(async () => { release(); await wait; });
    expect(absent("confirmed")).toBeNull();
    expect(absent("injected")).toBeNull();
    expect(absent("review")).toBeNull();
    expect(item("notice")).toHaveTextContent("Outcome unknown");
    expect(item("card")).not.toHaveTextContent("private-text");
    press("recheck");
    await screen.findByTestId("fleet-handoff-confirmed");
    expect(item("confirmed")).toHaveTextContent("T-147");
    expect(calls("confirm")).toHaveLength(1);
    expect(calls("ack")).toEqual([]);
  },
);

it("withholds approval for a known category that disagrees with the original task even when byte totals match", async () => {
  window.history.replaceState({}, "", "/?handoffFactDrift=1");
  await open();
  choose();
  press("review");
  expect(await screen.findByTestId("fleet-handoff-notice")).toHaveTextContent("Could not verify the preview");
  expect(absent("preview")).toBeNull();
  expect(absent("approve")).toBeNull();
  expect(calls("prepare")).toHaveLength(1);
  expect(calls("confirm")).toHaveLength(0);
});

it.each(["unrelated", "malformed", "duplicate", "combined", "omitted"])(
  "never displays an unbound %s delivery as consumed", async (kind) => {
    await open();
    changeTask("T-145", { handoff: {
      sourceTaskId: "T-145", recipient: kind === "unrelated" ? "T-141" : "T-147",
      handoffId: "ho-" + "b".repeat(32), deliveryId: "del-" + "d".repeat(32), deliveryState: "injected",
      fields: kind === "combined" ? ["readIssue", "mysqlReadIssue"] : kind === "duplicate"
        ? ["operation", "operation"] : kind === "malformed" ? ["private-text"] : ["operation"],
      omittedCount: kind === "omitted" ? 1 : 0,
    } });
    expect(absent("injected")).toBeNull();
    expect(item("card")).not.toHaveTextContent("private-text");
    expect(calls("ack")).toHaveLength(0);
  }
);

it.each(["postgres", "mysql"] as const)("rechecks %s field ownership on a restored delivery without a local decision", async engine => {
  const mysql = engine === "mysql";
  const field = mysql ? "mysqlReadIssue" : "readIssue";
  const other = mysql ? "readIssue" : "mysqlReadIssue";
  window.history.replaceState({}, "", "/?fleetFixture=" + (mysql ? "mysql-read-handoff" : "read-handoff"));
  await open();
  const delivered = {
    sourceTaskId: "T-145", recipient: "T-147", handoffId: "ho-" + "b".repeat(32),
    deliveryId: "del-" + "d".repeat(32), deliveryState: "injected" as const, fields: [other],
  };
  changeTask("T-145", { handoff: delivered });
  expect(absent("injected")).toBeNull();
  changeTask("T-145", { handoff: { ...delivered, fields: [field] } });
  expect(item("injected")).toHaveTextContent("T-147");
  changeTask("T-147", { state: "completed", handoffTarget: false });
  expect(item("injected")).toHaveTextContent("T-147");
  changeTask("T-147", { requestedScope: ["db.mysql.describe"] });
  expect(absent("injected")).toBeNull();
  expect(calls("confirm")).toHaveLength(0);
  expect(calls("ack")).toHaveLength(0);
});

it.each([
  { parentTaskId: "other" }, { operationId: "private" }, { planOnly: true },
  { agentId: "unexpected" }, { requestedScope: ["db.postgres.describe"] },
])("does not present a restored delivery for an incompatible recipient %j", async patch => {
  await open();
  changeTask("T-147", patch);
  changeTask("T-145", { handoff: {
    sourceTaskId: "T-145", recipient: "T-147", handoffId: "ho-" + "b".repeat(32),
    deliveryId: "del-" + "d".repeat(32), deliveryState: "injected", fields: ["operation"],
  } });
  expect(absent("injected")).toBeNull();
  expect(calls("ack")).toHaveLength(0);
});

it("keeps a restored PostgreSQL task with a MySQL queue entry unconfirmed across refresh", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=read-handoff-mismatch");
  await open();
  const notice = await screen.findByTestId("fleet-handoff-notice");
  expect(notice).toHaveTextContent("Outcome unknown");
  expect(absent("confirmed")).toBeNull();
  expect(absent("approve")).toBeNull();
  press("recheck");
  await waitFor(() => expect(item("recheck")).toBeEnabled());
  expect(item("notice")).toHaveTextContent("Outcome unknown");
  expect(absent("confirmed")).toBeNull();
  expect(absent("injected")).toBeNull();
  expect(calls("prepare")).toHaveLength(0);
  expect(calls("confirm")).toHaveLength(0);
  expect(calls("ack")).toHaveLength(0);
});
