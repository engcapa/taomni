import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const locale = getLocale();
const item = (name: string) => screen.getByTestId("fleet-handoff-" + name);
const query = (name: string) => screen.queryByTestId("fleet-handoff-" + name);
const press = (name: string) => act(async () => { fireEvent.click(item(name)); });
const pick = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const requests = (kind: string) => invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" &&
  args.request.command === "handoff." + kind ? [args.request.params] : []);
const database = "orchestration_database_session";
const reads = () => invoke.mock.calls.filter(([cmd]) => cmd === database).map(([, args]) => args.request);

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.history.replaceState({}, "", originalUrl);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
});

async function open(fixture = "") {
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  const task = await screen.findByTestId("fleet-task-item-T-145");
  await act(async () => { fireEvent.click(task); });
  expect(item("target")).toBeEnabled();
  invoke.mockClear();
}

async function preview(mysql = false, variant = "") {
  await open((mysql ? "mysql-read-handoff" : "read-handoff") + variant);
  pick("target", "T-147");
  pick("purpose", "diagnose");
  fireEvent.click(item("field-taskState"));
  fireEvent.click(item(mysql ? "field-mysqlReadIssue" : "field-readIssue"));
  await press("review");
}

function blocked() {
  expect(query("notice")?.textContent ?? "").toContain("Could not verify the original read");
  expect(query("preview")).toBeNull();
  expect(query("read-origin")).toBeNull();
  expect(query("approve")).toBeNull();
  expect(item("revoke")).toBeEnabled();
  expect(item("card")).not.toHaveTextContent(/ba7e8d7a|postgresRoute|mysqlPermissions|private-detail/);
  expect(requests("confirm")).toEqual([]);
  expect(requests("ack")).toEqual([]);
}

it.each([false, true])("rejects the wrong diagnostic category from a real-shaped history (mysql=%s)", async (mysql) => {
  await preview(mysql, "&handoffRead=category");
  blocked();
  expect(item("notice")).toHaveFocus();
  expect(reads()).toEqual([{ generation: "browser-stub-gen-1", taskId: "T-145", dispatchId: "disp-145", command: { type: "history" } }]);
  await press("revoke");
  expect(requests("confirm").map((p) => p.deliveryMode)).toEqual(["revoke"]);
  expect(item("notice")).toHaveTextContent("Preview withdrawn");
  expect(reads()).toHaveLength(1);
});

it.each([false, true])("checks the original read again before delivery after a new attempt (mysql=%s)", async (mysql) => {
  await preview(mysql, "&handoffRead=newer");
  expect(item("preview")).toHaveTextContent(mysql ? "mysqlPermissions" : "postgresRoute");
  expect(item("preview")).toHaveTextContent("running");
  expect(item("read-origin")).toHaveTextContent("disp-145");
  await press("approve");
  blocked();
  expect(reads()).toHaveLength(2);
  await act(async () => { fireEvent.keyDown(item("notice"), { key: "Escape" }); });
  expect(item("notice")).toHaveTextContent("Outcome unknown");
  expect(item("recheck")).toBeEnabled();
  await press("recheck");
  expect(item("notice")).toHaveTextContent("selection changed");
  expect(query("confirmed")).toBeNull();
  expect(query("injected")).toBeNull();
  expect(reads()).toHaveLength(2);
  expect(requests("confirm").map((p) => p.deliveryMode)).toEqual(["revoke"]);
});

it("keeps non-diagnostic facts independent of database history and sends no read reference", async () => {
  await open("read-handoff");
  pick("target", "T-147");
  pick("purpose", "diagnose");
  fireEvent.click(item("field-taskState"));
  await press("review");
  expect(item("preview")).toHaveTextContent("running");
  expect(query("read-origin")).toBeNull();
  await press("approve");
  expect(item("confirmed")).toHaveTextContent("Queued");
  expect(reads()).toHaveLength(0);
  expect(requests("confirm").map((p) => p.deliveryMode)).toEqual(["native"]);
  expect(requests("ack")).toHaveLength(0);
});

it.each(["preview", "approval"])("revokes once while the %s history read is delayed and ignores a late reply", async (phase) => {
  if (phase === "approval") await preview();
  else {
    await open("read-handoff");
    pick("target", "T-147");
    pick("purpose", "diagnose");
    fireEvent.click(item("field-readIssue"));
  }
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (cmd === database) await gate;
    return reply;
  });
  await press(phase === "approval" ? "approve" : "review");
  expect(reads()).toHaveLength(phase === "approval" ? 2 : 1);
  expect(query("preview")).toBeNull();
  expect(query("read-origin")).toBeNull();
  expect(query("approve")).toBeNull();
  expect(item("revoke")).toBeEnabled();
  const revoke = item("revoke");
  await act(async () => {
    fireEvent.click(revoke);
    fireEvent.keyDown(revoke, { key: "Escape" });
  });
  await act(async () => { finish(); await gate; });
  expect(item("notice")).toHaveTextContent("Preview withdrawn");
  expect(query("confirmed")).toBeNull();
  expect(requests("confirm").map((p) => p.deliveryMode)).toEqual(["revoke"]);
  expect(requests("ack")).toHaveLength(0);
});

it("closes a delayed diagnostic decision when the source slot briefly disappears", async () => {
  await preview(true);
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (cmd === database) await gate;
    return reply;
  });
  fireEvent.click(item("approve"));
  const before = fleet.getState().tasks;
  act(() => {
    fleet.setState({ tasks: before.map((row) => row.id === "T-145" ? { ...row, slotHeld: false } : row) });
    fleet.setState({ tasks: before });
  });
  await act(async () => { finish(); await gate; });
  expect(query("preview")).toBeNull();
  expect(query("read-origin")).toBeNull();
  expect(requests("confirm")).toHaveLength(0);
  expect(requests("ack")).toHaveLength(0);
});

type Summary = NonNullable<OrchestrationTask["handoff"]>;
const original = {
  sourceTaskId: "T-145", recipient: "T-147", fields: ["operation", "taskState"], omittedCount: 0,
  handoffId: "ho-" + "a".repeat(32), deliveryId: "del-" + "d".repeat(32), deliveryState: "injected",
};

function update(handoff: Summary) {
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map((task) => task.id === "T-145" ? { ...task, handoff } : task) })));
}

it.each([
  { deliveryId: "del-" + "c".repeat(32) }, { handoffId: "ho-" + "b".repeat(32) },
  { fields: ["operation"] }, { deliveryState: "pending" }, { recipient: "T-148" },
])("refuses to reassign an acknowledged delivery after a %j substitution", async (patch) => {
  await open();
  const recipient = fleet.getState().tasks.find((t) => t.id === "T-147")!;
  act(() => fleet.setState((s) => ({ tasks: [...s.tasks, { ...recipient, id: "T-148" }] })));
  update({ ...original, deliveryState: "pending" });
  expect(item("confirmed")).toHaveTextContent(original.deliveryId);
  update(original);
  expect(item("injected")).toHaveTextContent("T-147");
  update({ ...original, ...patch });
  expect(query("injected")).toBeNull();
  expect(query("confirmed")).toBeNull();
  expect(query("review")).toBeNull();
  expect(item("notice")).toHaveTextContent("Outcome unknown");
  update(original);
  expect(item("injected")).toHaveTextContent("T-147");
  expect(query("notice")).toBeNull();
  expect(requests("ack")).toHaveLength(0);
  expect(requests("confirm")).toHaveLength(0);
});

it("separates receipt from execution and accepts a different legitimate handoff after acknowledgment", async () => {
  await open();
  update(original);
  expect(item("injected")).toHaveTextContent(original.deliveryId);
  expect(item("injected")).toHaveTextContent("does not show that the worker acted");
  act(() => setLocale("zh-CN"));
  expect(item("injected")).toHaveTextContent("不能证明执行者已执行");
  const next = { ...original, handoffId: "ho-" + "e".repeat(32), deliveryId: "del-" + "f".repeat(32), fields: ["taskState"] };
  update({ ...next, deliveryState: "pending" });
  expect(item("confirmed")).toHaveTextContent(next.deliveryId);
  update(next);
  expect(item("injected")).toHaveTextContent(next.deliveryId);
  expect(item("injected")).not.toHaveTextContent(original.deliveryId);
  expect(requests("confirm")).toHaveLength(0);
  expect(requests("ack")).toHaveLength(0);
});

it.each(["same", "pending", "handoff", "delivery"])(
  "keeps an earlier receipt retired after a second delivery and an empty projection (%s)", async (variant) => {
    await open();
    update(original);
    const latest = { ...original, handoffId: "ho-" + "b".repeat(32), deliveryId: "del-" + "c".repeat(32) };
    update(latest);
    expect(item("injected")).toHaveTextContent(latest.deliveryId);
    act(() => fleet.setState((s) => ({
      tasks: s.tasks.map((task) => task.id === "T-145" ? { ...task, handoff: null } : task),
    })));
    expect(query("injected")).toBeNull();
    update({
      ...original,
      ...(variant === "pending" && { deliveryState: "pending" }),
      ...(variant === "handoff" && { deliveryId: "del-" + "f".repeat(32) }),
      ...(variant === "delivery" && { handoffId: "ho-" + "e".repeat(32) }),
    });
    expect(query("injected")).toBeNull();
    expect(query("confirmed")).toBeNull();
    expect(query("review")).toBeNull();
    expect(item("notice")).toHaveTextContent("Outcome unknown");
    update(latest);
    expect(item("injected")).toHaveTextContent(latest.deliveryId);
    expect(query("notice")).toBeNull();
    expect(requests("confirm")).toEqual([]);
    expect(requests("ack")).toEqual([]);
  },
);

it.each(["rejected", "awaiting_confirmation"])(
  "keeps a lost withdrawal unresolved when %s still has a delivery ID", async (state) => {
    await open("&handoffWithdrawal=" + state);
    pick("target", "T-147");
    pick("purpose", "review");
    fireEvent.click(item("field-taskState"));
    await press("review");
    await press("revoke");
    expect(item("notice")).toHaveTextContent("Outcome unknown");
    await press("recheck");
    expect(item("notice")).toHaveTextContent("Outcome unknown");
    expect(item("recheck")).toBeEnabled();
    expect(item("card")).not.toHaveTextContent("del-");
    expect(query("injected")).toBeNull();
    expect(query("confirmed")).toBeNull();
    expect(query("review")).toBeNull();
    expect(requests("confirm").map((p) => p.deliveryMode)).toEqual(["revoke"]);
    expect(requests("ack")).toEqual([]);
  },
);
