import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, mariaAction, mysqlAction, mysqlIndexesAction, type DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { mariaExample as target } from "../../../stubs/commands/orchestrationMaria";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const id = (name: string) => screen.getByTestId("fleet-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_database_session" && args.request.command.type === type).map(([, args]) => args.request.command);
const control = (name: string) => id("maria-" + name);
const press = (name: string) => fireEvent.click(control(name));

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(query = "", second = false) {
  window.history.replaceState({}, "", "/?fleetFixture=mariadb-session" + query);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  if (query.includes("mariaHistory")) {
    await screen.findByTestId("fleet-maria-notice");
  } else {
    await waitFor(() => expect(control(second && !query.includes("mariaConsumed") ? "cancel" : "list")).toBeEnabled());
  }
}

async function pick() {
  press("list");
  const selector = await screen.findByTestId("fleet-db-target");
  expect(selector).toHaveFocus();
  expect(control("review")).toBeDisabled();
  change("db-target", target.targetRef);
  expect(control("identity")).toHaveTextContent("MariaDB 10.11.11-MariaDB-0ubuntu0.24.04.2");
  for (const value of ["shape_reader@127.0.0.1", "columns.invalid:3306/geometry.shapes", "Server ID 1717",
    new Date(target.mariadb.createdUnix * 1000).toISOString(), target.mariadb.tableTagSha256,
    target.mariadb.rootSha256, target.mariadb.serverUidSha256]) expect(control("identity")).toHaveTextContent(value);
  expect([...control("order").querySelectorAll("li")].map((row) => row.textContent)).toEqual(target.columns);
  expect(control("identity")).toHaveTextContent(target.targetRef);
}

async function review(query = "") {
  await open(query);
  await pick();
  press("review");
  await screen.findByTestId("fleet-maria-recipient");
  expect(control("dismiss")).toHaveFocus();
  expect(control("role")).not.toBeChecked();
  expect(control("columns")).not.toBeChecked();
  expect(control("start")).toBeDisabled();
}

function accept() {
  press("columns");
  expect(control("start")).toBeDisabled();
  press("role");
  expect(control("start")).toBeEnabled();
}

it("offers a separate main plan and rejects requests to substitute MySQL column, index or PostgreSQL grants", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check MariaDB columns");
  click("request-mysql");
  expect(id("request-mariadb")).toBeDisabled();
  click("request-mysql");
  click("request-mariadb");
  for (const old of ["postgres", "mysql", "mysql-indexes"]) {
    expect(id("request-" + old)).toBeDisabled();
  }
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(mariaAction);
  click("new-run-submit");
  const approve = await screen.findByTestId("fleet-approve-mariadb");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const old of [databaseAction, mysqlAction, mysqlIndexesAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approve);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", mariaAction]));
  expect(calls("review")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it("requires a valid route, freezes it at review and keeps the selection separate from release", async () => {
  await open();
  await pick();
  expect(id("db-route-app")).toBeChecked();
  click("db-route-manual");
  change("db-route-manual-url", "http://proxy.invalid/untrusted");
  expect(control("review")).toBeDisabled();
  expect(id("db-route-manual-url")).toHaveAttribute("aria-invalid", "true");
  expect(id("db-route-manual-url")).toHaveAccessibleDescription(/without credentials or a path/);
  change("db-route-manual-url", "socks5h://proxy.invalid:1080");
  expect(id("db-route-manual-url")).toHaveAttribute("aria-invalid", "false");
  expect(control("review")).toBeEnabled();
  press("review");
  const recipient = await screen.findByTestId("fleet-maria-recipient");
  for (const field of ["socks5h://proxy.invalid:1080", "Claude Code", "run-billing-1", "T-141", "disp-141"]) {
    expect(recipient).toHaveTextContent(field);
  }
  expect(absent("db-target")).toBeNull();
  expect(absent("db-route-manual-url")).toBeNull();
  expect(id("maria")).toHaveTextContent("account can read values");
  expect(id("maria")).toHaveTextContent("no business rows");
  expect(control("order")).toHaveTextContent("shape_idname");
  accept();
  press("columns");
  expect(control("start")).toBeDisabled();
  press("dismiss");
  await waitFor(() => expect(control("list")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});

it("ignores composition and repeated Escape then forgets all choices on a normal Escape", async () => {
  await review();
  accept();
  fireEvent.keyDown(control("dismiss"), { key: "Escape", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(control("dismiss"), { key: "Escape", repeat: true });
  expect(control("start")).toBeEnabled();
  fireEvent.keyDown(control("dismiss"), { key: "Escape" });
  await waitFor(() => expect(control("list")).toHaveFocus());
  await pick();
  expect(id("db-route-app")).toBeChecked();
  press("review");
  await screen.findByTestId("fleet-maria-role");
  expect(control("role")).not.toBeChecked();
  expect(control("columns")).not.toBeChecked();
  expect(calls("start")).toHaveLength(0);
});

it("publishes both exact choices and reads the server denial in Chinese without exposing catalog fields in history", async () => {
  await review();
  act(() => setLocale("zh-CN"));
  expect(id("maria")).toHaveTextContent("是否允许空值");
  expect(control("identity")).toHaveTextContent("按交付顺序排列的列（共 2 列）");
  expect(control("recipient")).toHaveTextContent("最多可在 90 秒内领取一次");
  accept();
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("包括 PUBLIC 授权"));
  expect(control("history")).not.toHaveTextContent(target.targetRef);
  expect(control("history")).not.toHaveTextContent(target.table);
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgeMariadb: {
    confirmed: true, columnsOnly: true, mariadbOwner: fleet.getState().subscriptionId, targetRef: target.targetRef,
    database: target.database, table: target.table, columns: target.columns, mariadb: target.mariadb,
  } }]);
  expect(absent("maria-role")).toBeNull();
  for (const value of [target.targetRef, ...target.columns.slice(0, 1), target.mariadb.serverUidSha256, target.mariadb.rootSha256]) {
    expect(control("history")).not.toHaveTextContent(value);
    expect(JSON.stringify(fleet.getState())).not.toContain(value);
  }
});

it("requires explicit refresh after a dropped start and does not repeat the request", async () => {
  await review("&mariaLost=1");
  accept();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("no automatic retry"));
  expect(control("list")).toBeDisabled();
  expect(control("refresh")).toHaveFocus();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("did not confirm"));
  expect(calls("start")).toHaveLength(1);
  expect(control("list")).toBeEnabled();
});

it("blocks new choices until missing status metadata has been reloaded", async () => {
  await open("&mariaHistory=1");
  expect(control("notice")).toHaveTextContent("History could not be verified");
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  expect(calls("list")).toHaveLength(0);
});

it.each(["mariaChanged", "mariaOrder"])("rejects %s with the same table, digest and role", async (fault) => {
  await open("&" + fault + "=1");
  await pick();
  press("review");
  await waitFor(() => expect(control("notice")).toHaveTextContent("could not be verified"));
  expect(absent("maria-recipient")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("drops an outstanding preview when the selection closes before the review returns", async () => {
  await open();
  await pick();
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_database_session" && args.request.command.type === "review") await gate;
    return invokeOrchestration(cmd, args);
  });
  press("review");
  expect(control("review")).toBeDisabled();
  press("dismiss");
  await act(async () => resume());
  await waitFor(() => expect(calls("dismiss")).toHaveLength(1));
  expect(absent("maria-role")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it.each(["subscriber", "grant", "dispatch", "revision", "scope", "vault", "slot", "run"])(
  "invalidates the MariaDB approval after a batched %s change and restoration", async (patch) => {
    await open();
    await pick();
    press("review");
    await screen.findByTestId("fleet-maria-role");
    accept();
    const before = fleet.getState();
    const old = vault.getState();
    act(() => {
      if (patch === "subscriber") fleet.setState({ subscriptionId: "new-owner" });
      if (patch === "grant") fleet.setState({ capabilities: ["run.plan"] });
      if (patch === "vault") vault.setState({ transitionPending: true });
      if (patch === "run") fleet.setState({ runs: before.runs.map((item) => ({ ...item, state: "frozen" as const })) });
      if (["slot", "scope", "dispatch", "revision"].includes(patch)) {
        const change = patch === "slot" ? { slotHeld: false } : patch === "dispatch" ? { activeDispatchId: "other" }
          : patch === "scope" ? { requestedScope: ["worktree:read", mysqlAction] } : { revision: "99" };
        fleet.setState({ tasks: before.tasks.map((task) => task.id === "T-141" ? { ...task, ...change } : task) });
      }
      vault.setState(old, true);
      fleet.setState(before, true);
    });
    await waitFor(() => expect(absent("maria-role")).toBeNull());
    expect(calls("start")).toHaveLength(0);
    await waitFor(() => expect(control("list")).toBeEnabled());
  }, 15000);

it("does not make a consumed release collectible again", async () => {
  await open("&mariaConsumed=1", true);
  expect(control("history")).toHaveTextContent("cannot be confirmed or repeated");
  expect(absent("maria-cancel")).toBeNull();
});

it("withdraws a pending release after reading the current operation only", async () => {
  await open("", true);
  expect(control("list")).toBeDisabled();
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "a90b3e73-76cf-48e1-89a8-45fff2f80698" }]);
  expect(absent("maria-cancel")).toBeNull();
});

it("distinguishes an unconfirmed in-flight cancellation from a withdrawn result", async () => {
  await open("&mariaReading=1", true);
  expect(control("cancel")).toHaveTextContent("Cancel read");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("No result is available"));
  expect(control("history")).not.toHaveTextContent("Access ended");
  expect(absent("maria-cancel")).toBeNull();
});

it("never resends cancellation after losing the withdrawal receipt", async () => {
  await open("&mariaCancelLost=1", true);
  press("cancel");
  await waitFor(() => expect(control("notice")).toHaveTextContent("no automatic retry"));
  expect(absent("maria-cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toHaveLength(1);
});

it("keeps the started MariaDB deadline through an inconsistent receipt and reconciles without resubmission", async () => {
  await review("&mariaReceiptDrift=1");
  accept();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("There is no automatic retry"));
  expect(control("refresh")).toHaveFocus();
  expect(control("list")).toBeDisabled();
  expect(control("history")).not.toHaveTextContent("MariaDB identity");
  expect(absent("maria-cancel")).toBeNull();
  expect(absent("maria-start")).toBeNull();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("MariaDB identity"));
  expect(control("list")).toBeEnabled();
  expect(calls("start")).toHaveLength(1);
  expect(calls("cancel")).toHaveLength(0);
});

it("keeps a confirmed MariaDB withdrawal pending until history agrees with the same revocation", async () => {
  await open("", true);
  let replace = true;
  invoke.mockImplementation(async (name, args) => {
    const reply = await invokeOrchestration<{ items?: { state: string }[] }>(name, args);
    if (replace && name === "orchestration_database_session" && args.request.command.type === "history"
      && reply.items?.[0].state === "revoked") {
      reply.items[0].state = "consumed";
      replace = false;
    }
    return reply;
  });
  press("cancel");
  await waitFor(() => expect(control("notice")).toHaveTextContent("There is no automatic retry"));
  expect(control("history")).not.toHaveTextContent("cannot be confirmed or repeated");
  expect(absent("maria-cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended before release"));
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});

it("hides another dispatch's ready result and preserves earlier terminal metadata and the current withdrawal", async () => {
  const now = Date.now();
  const earlier = { dispatchId: "prior", startedAtMs: now - 6000, updatedAtMs: now - 4000, expiresAtMs: now + 80000 };
  invoke.mockImplementation(async (name, args) => {
    const reply = await invokeOrchestration<{ items: DatabaseRecord[] }>(name, args);
    if (name === "orchestration_database_session" && args.request.command.type === "history") {
      reply.items.push({ ...earlier, operationId: "667d4cbf-ad78-4441-a07c-7f940d73ab72", state: "ready" },
        { ...earlier, operationId: "70babc33-c45e-4c90-a26d-e477f3783706", state: "consumed" });
    }
    return reply;
  });
  await open("", true);
  expect(control("notice")).toHaveTextContent("A result from another dispatch is hidden");
  expect(control("history")).not.toHaveTextContent("667d4cbf-ad78-4441-a07c-7f940d73ab72");
  expect(control("history")).toHaveTextContent("70babc33-c45e-4c90-a26d-e477f3783706");
  expect(control("history")).toHaveTextContent("Column metadata is ready");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(control("history")).not.toHaveTextContent("Column metadata is ready");
  expect(control("history")).toHaveTextContent("cannot be confirmed or repeated");
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "a90b3e73-76cf-48e1-89a8-45fff2f80698" }]);
});
