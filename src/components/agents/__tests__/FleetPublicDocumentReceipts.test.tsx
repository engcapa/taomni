import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const endpoint = "orchestration_browser_session";
const locale = getLocale();
const original = location.href;
const busy = { timeout: 8000 };
const id = (name: string) => screen.getByTestId("fleet-web-" + name);
const query = (name: string) => screen.queryByTestId("fleet-web-" + name);
const click = (key: string) => act(async () => { fireEvent.click(id(key)); });
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === endpoint && args?.request?.command?.type === type).map(([, args]) => args.request);
const old = "52198f2a-7e58-44b7-a13a-e26d508e3606";
let edit: (items: DatabaseRecord[]) => DatabaseRecord[];
let recent: DatabaseRecord[];

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  recent = [];
  edit = (rows) => rows;
  invoke.mockReset().mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration<{ items: DatabaseRecord[] }>(cmd, args);
    if (cmd !== endpoint || args?.request?.command?.type !== "history") return value;
    recent = value.items;
    return { ...value, items: edit(value.items) };
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", original);
});

async function open(linked = false, options = "") {
  window.history.replaceState({}, "", "/?fleetFixture=" + (linked ? "public-link" : "public-document") + options);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141", {}, busy));
  await screen.findByTestId("fleet-web-history", {}, busy);
}

async function review(linked: boolean) {
  if (linked) fireEvent.change(screen.getByTestId("fleet-link-source"), { target: { value: "rust-borrowing" } });
  fireEvent.change(id("page"), { target: { value: "rust-slices" } });
  await click("review");
  await click("consent");
  expect(id("confirm")).toBeEnabled();
}

async function start(linked = false, options = "") {
  await open(linked, options);
  await review(linked);
  await click("confirm");
  expect(calls("start")).toHaveLength(1);
  return recent[0];
}

function uncertain() {
  expect(id("notice")).toHaveTextContent("could not be verified");
  expect(query("stop")).toBeNull();
  expect(query("confirm")).toBeNull();
  expect(query("history")).toBeNull();
  expect(id("refresh")).toBeEnabled();
}

function slot(slotHeld: boolean) {
  fleet.setState((s) => ({ tasks: s.tasks.map((row) => row.id === "T-141" ? { ...row, slotHeld } : row) }));
}

it.each([false, true])("pins the exact public document deadline through manual recovery (link %s)", async (linked) => {
  edit = (rows) => rows.map((row) => ({ ...row, expiresAtMs: row.expiresAtMs - 1 }));
  const row = await start(linked);
  uncertain();
  expect(id("refresh")).toHaveFocus();
  await click("refresh");
  uncertain();
  edit = (rows) => rows;
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline ready for one collection");
  expect(id("history")).not.toHaveTextContent("doc.rust-lang.org");
  await click("stop");
  expect(calls("cancel")).toEqual([expect.objectContaining({ dispatchId: row.dispatchId,
    command: { type: "cancel", operationId: row.operationId } })]);
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(calls("start")).toHaveLength(1);
});

it("hides ready results from earlier dispatches but preserves their verified outcomes", async () => {
  const at = Date.now() - 12000;
  const prior = { operationId: old, dispatchId: "earlier", startedAtMs: at, updatedAtMs: at, expiresAtMs: at + 90000 };
  const consumed = { ...prior, operationId: crypto.randomUUID(), state: "consumed" as const };
  edit = (rows) => [...rows, { ...prior, state: "ready" }, consumed];
  const row = await start(true);
  expect(id("history")).not.toHaveTextContent(old);
  expect(id("history")).toHaveTextContent(consumed.operationId);
  expect(id("history")).toHaveTextContent(row.operationId);
  expect(id("notice")).toHaveTextContent("another dispatch");
  expect(id("stop")).toBeEnabled();
  await click("stop");
  expect(calls("cancel")[0].command.operationId).toBe(row.operationId);
  expect(id("history")).not.toHaveTextContent(old);
  expect(id("history")).toHaveTextContent("Outline withdrawn");
});

it("refuses consumption after confirmed withdrawal and requires the exact revoked receipt", async () => {
  const row = await start();
  edit = (rows) => rows.map((item) => ({ ...item, state: "consumed" }));
  await click("stop");
  uncertain();
  edit = () => [row];
  await click("refresh");
  uncertain();
  edit = (rows) => rows;
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("start")).toHaveLength(1);
});

it("does not restore a terminal public outline as ready on a later refresh", async () => {
  const row = await start(true);
  await click("stop");
  const terminal = recent[0];
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  edit = () => [{ ...row, updatedAtMs: terminal.updatedAtMs }];
  await click("refresh");
  uncertain();
  edit = () => [terminal];
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(calls("cancel")).toHaveLength(1);
});

it("keeps a known withdrawal closed when its row leaves and returns to the history window", async () => {
  const row = await start(true);
  await click("stop");
  const [terminal] = recent;
  edit = () => [];
  await click("refresh");
  expect(id("history")).not.toHaveTextContent("Outline ready");
  edit = () => [{ ...row, updatedAtMs: terminal.updatedAtMs }];
  await click("refresh");
  uncertain();
  edit = () => [terminal];
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(calls("cancel")).toHaveLength(1);
});

it("closes collection at the exact deadline and does not undo expiry after a clock rollback", async () => {
  const row = await start();
  edit = () => [row];
  const clock = vi.spyOn(Date, "now").mockReturnValue(row.expiresAtMs);
  await click("refresh");
  expect(id("notice")).toHaveTextContent("collection window has ended");
  expect(id("history")).not.toHaveTextContent("Outline ready");
  expect(query("stop")).toBeNull();
  expect(query("page")).toBeNull();
  clock.mockReturnValue(row.expiresAtMs - 500);
  await click("refresh");
  expect(query("stop")).toBeNull();
  expect(id("history")).not.toHaveTextContent("Outline ready");
  edit = () => [{ ...row, updatedAtMs: row.expiresAtMs - 501, state: "consumed" }];
  await click("refresh");
  expect(id("history")).toHaveTextContent("collection was used");
  expect(calls("cancel")).toHaveLength(0);
  expect(calls("start")).toHaveLength(1);
});

it("keeps withdrawal for the original worker after a slot is released but offers no further requests", async () => {
  const row = await start(true);
  await act(async () => { slot(false); });
  expect(id("history")).not.toHaveTextContent("Outline ready");
  expect(id("history")).toHaveTextContent(row.operationId);
  expect(id("stop")).toBeEnabled();
  await click("stop");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(query("page")).toBeNull();
  expect(calls("cancel")[0].command.operationId).toBe(row.operationId);
  expect(calls("start")).toHaveLength(1);
});

it.each(["subscription", "vault", "slot"])("retires an approved pair through a temporary %s change", async (source) => {
  await open(true);
  await review(true);
  const stale = id("confirm");
  const subscriptionId = fleet.getState().subscriptionId;
  await act(async () => {
    if (source === "subscription") {
      fleet.setState({ subscriptionId: "temporary" });
      fleet.setState({ subscriptionId });
    } else if (source === "slot") {
      slot(false);
      slot(true);
    } else {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    }
  });
  expect(query("confirm")).toBeNull();
  expect(screen.getByTestId("fleet-link-source")).toHaveValue("");
  fireEvent.click(stale);
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
});

it.each(["dispatch", "missing", "earlier", "future", "reading"])(
  "rejects a %s history substitution and rechecks the original receipt", async (kind) => {
    const row = await start();
    edit = () => {
      switch (kind) {
        case "dispatch": return [{ ...row, dispatchId: "previous" }];
        case "missing": return [];
        case "earlier": return [{ ...row, startedAtMs: row.startedAtMs - 1, expiresAtMs: row.expiresAtMs - 1 }];
        case "future": return [{ ...row, updatedAtMs: Date.now() + 10000 }];
        default: return [{ ...row, state: "reading" }];
      }
    };
    await click("refresh");
    uncertain();
    edit = () => [row];
    await click("refresh");
    expect(id("history")).toHaveTextContent("Outline ready");
    expect(calls("start")).toHaveLength(1);
  },
);

it("allows only withdrawal of a matching recorded result after a lost start reply", async () => {
  await open();
  await review(false);
  invoke.mockImplementationOnce(async (cmd, args) => {
    await invokeOrchestration(cmd, args);
    throw new Error();
  });
  await click("confirm");
  uncertain();
  await click("refresh");
  const row = recent[0];
  expect(id("history")).toHaveTextContent("A pending outline is recorded");
  expect(id("history")).not.toHaveTextContent("Outline ready");
  expect(query("page")).toBeNull();
  await click("stop");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(calls("cancel")[0].command.operationId).toBe(row.operationId);
  expect(calls("start")).toHaveLength(1);
});

it("blocks a reused review ID from serving as an operation receipt", async () => {
  await open(true);
  await review(true);
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration<{ review: string }>(cmd, args);
    return { ...result, operationId: result.review };
  });
  await click("confirm");
  uncertain();
  await click("refresh");
  expect(id("history")).not.toHaveTextContent("Outline ready");
  expect(id("stop")).toBeEnabled();
  expect(calls("start")).toHaveLength(1);
});

it("ignores a poll that returns an obsolete ready row after withdrawal", async () => {
  await open();
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  await review(false);
  await click("confirm");
  const row = recent[0];
  let release!: () => void;
  const blocked = new Promise<void>((done) => { release = done; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args);
    await blocked;
    return result;
  });
  const count = calls("history").length;
  await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
  expect(calls("history")).toHaveLength(count + 1);
  await click("stop");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  await act(async () => { release(); await blocked; });
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(query("notice")).toBeNull();
  expect(query("stop")).toBeNull();
  expect(calls("cancel")[0].command.operationId).toBe(row.operationId);
});

it("ends collection even when a poll stays pending until after the deadline", async () => {
  await open();
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  await review(false);
  await click("confirm");
  let release!: () => void;
  const blocked = new Promise<void>((done) => { release = done; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const data = await invokeOrchestration(cmd, args);
    await blocked;
    return data;
  });
  const count = calls("history").length;
  await act(async () => { await vi.advanceTimersByTimeAsync(90001); });
  expect(calls("history")).toHaveLength(count + 1);
  expect(id("notice")).toHaveTextContent("collection window has ended");
  expect(id("history")).not.toHaveTextContent("Outline ready");
  expect(query("stop")).toBeNull();
  await act(async () => { release(); await blocked; });
  expect(query("stop")).toBeNull();
  expect(id("history")).not.toHaveTextContent("Outline ready");
  await click("refresh");
  expect(id("history")).toHaveTextContent("Review or delivery expired");
  expect(calls("cancel")).toHaveLength(0);
  expect(calls("start")).toHaveLength(1);
});

it("pauses automatic status requests after a mismatched poll until the owner refreshes", async () => {
  await open(true);
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  await review(true);
  await click("confirm");
  edit = (rows) => rows.map((row) => ({ ...row, expiresAtMs: row.expiresAtMs - 5 }));
  await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
  uncertain();
  const count = calls("history").length;
  await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
  expect(calls("history")).toHaveLength(count);
  edit = (rows) => rows;
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline ready");
  expect(calls("start")).toHaveLength(1);
});

it("stops a read still in progress and requires a consistent cancelling history", async () => {
  edit = (rows) => rows.map((row) => ({ ...row, state: "reading" }));
  const row = await start();
  vi.spyOn(Date, "now").mockReturnValue(row.expiresAtMs);
  invoke.mockResolvedValueOnce({ generation: "browser-stub-gen-1", taskId: "T-141",
    dispatchId: row.dispatchId, status: "cancelling", operationId: row.operationId });
  edit = () => [{ ...row, state: "ready" }];
  await click("stop");
  uncertain();
  edit = () => [{ ...row, updatedAtMs: row.expiresAtMs, state: "cancelling" }];
  await click("refresh");
  expect(id("stop")).toBeDisabled();
  edit = () => [{ ...row, updatedAtMs: row.expiresAtMs, state: "cancelled" }];
  await click("refresh");
  expect(id("history")).toHaveTextContent("Page request cancelled");
  expect(query("stop")).toBeNull();
  expect(calls("cancel")).toHaveLength(1);
});

it("covers the single-page browser sample's conflicting deadline and explicit recovery", async () => {
  await start(false, "&webChangedDeadline=1");
  uncertain();
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline ready");
  expect(calls("start")).toHaveLength(1);
});

it("covers the adjacent chapter sample's prior dispatch and mismatched withdrawal", async () => {
  await start(true, "&webPriorDispatch=1&webChangedRevocation=1");
  expect(id("notice")).toHaveTextContent("another dispatch");
  expect(id("history")).not.toHaveTextContent(old);
  await click("stop");
  uncertain();
  await click("refresh");
  expect(id("history")).toHaveTextContent("Outline withdrawn");
  expect(id("history")).not.toHaveTextContent(old);
  expect(calls("cancel")).toHaveLength(1);
});
