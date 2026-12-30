import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, pgForeignKeyAction, pgIndexesAction, pgStatsAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { pgStatsExample as target } from "../../../stubs/commands/orchestrationPgStats";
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
const control = (name: string) => id("pg-stats-" + name);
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
  window.history.replaceState({}, "", "/?fleetFixture=postgres-stats" + query);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  if (query.includes("statsHistory")) {
    await screen.findByTestId("fleet-pg-stats-notice");
  } else {
    await waitFor(() => expect(control(second && !query.includes("statsConsumed") ? "cancel" : "list")).toBeEnabled());
  }
}

async function pick() {
  press("list");
  const selector = await screen.findByTestId("fleet-db-target");
  expect(selector).toHaveFocus();
  expect(control("review")).toBeDisabled();
  change("db-target", target.targetRef);
  expect(control("identity")).toHaveTextContent("PostgreSQL 16 · stats_reader@planner.invalid:5432/geometry.public.shapes");
  expect(control("identity")).toHaveTextContent("Table OID 19008");
  expect(control("identity")).toHaveTextContent(target.targetRef);
}

async function review(query = "") {
  await open(query);
  await pick();
  press("review");
  await screen.findByTestId("fleet-pg-stats-recipient");
  expect(control("dismiss")).toHaveFocus();
  expect(control("role")).not.toBeChecked();
  expect(control("estimates")).not.toBeChecked();
  expect(control("start")).toBeDisabled();
}

function accept() {
  press("estimates");
  expect(control("start")).toBeDisabled();
  press("role");
  expect(control("start")).toBeEnabled();
}

it("offers a separate main plan and rejects requests to substitute column, index or key permissions", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check planner estimates");
  click("request-postgres-foreign-key");
  expect(id("request-postgres-stats")).toBeDisabled();
  click("request-postgres-foreign-key");
  click("request-postgres-stats");
  for (const old of ["postgres", "postgres-indexes", "postgres-foreign-key"]) {
    expect(id("request-" + old)).toBeDisabled();
  }
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(pgStatsAction);
  click("new-run-submit");
  const approve = await screen.findByTestId("fleet-approve-postgres-stats");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const old of [databaseAction, pgForeignKeyAction, pgIndexesAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approve);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", pgStatsAction]));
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
  const recipient = await screen.findByTestId("fleet-pg-stats-recipient");
  for (const field of ["socks5h://proxy.invalid:1080", "Claude Code", "run-billing-1", "T-141", "disp-141"]) {
    expect(recipient).toHaveTextContent(field);
  }
  expect(absent("db-target")).toBeNull();
  expect(absent("db-route-manual-url")).toBeNull();
  expect(id("pg-stats")).toHaveTextContent("1 MiB");
  accept();
  press("estimates");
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
  await screen.findByTestId("fleet-pg-stats-role");
  expect(control("role")).not.toBeChecked();
  expect(control("estimates")).not.toBeChecked();
  expect(calls("start")).toHaveLength(0);
});

it("publishes both exact choices and reads the server denial in Chinese without exposing catalog fields in history", async () => {
  await review();
  act(() => setLocale("zh-CN"));
  expect(id("pg-stats")).toHaveTextContent("缺失估算表示未知");
  accept();
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("包括单列权限"));
  expect(control("history")).not.toHaveTextContent(target.targetRef);
  expect(control("history")).not.toHaveTextContent(target.table);
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgeRelationStats: {
    confirmed: true, noBusinessAccess: true, acceptApproximation: true,
    statsOwner: fleet.getState().subscriptionId, targetRef: target.targetRef, schema: target.schema,
    database: target.database, table: target.table, relationStats: target.relationStats,
  } }]);
  expect(absent("pg-stats-role")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain(target.targetRef);
});

it("requires explicit refresh after a dropped start and does not repeat the request", async () => {
  await review("&statsLost=1");
  accept();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("Nothing will be retried"));
  expect(control("list")).toBeDisabled();
  expect(control("refresh")).toHaveFocus();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("did not confirm"));
  expect(calls("start")).toHaveLength(1);
  expect(control("list")).toBeEnabled();
});

it("blocks new choices until missing status metadata has been reloaded", async () => {
  await open("&statsHistory=1");
  expect(control("notice")).toHaveTextContent("History could not be verified");
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  expect(calls("list")).toHaveLength(0);
});

it("rejects a changed heap number even when the table identifier and role are unchanged", async () => {
  await open("&statsChanged=1");
  await pick();
  press("review");
  await waitFor(() => expect(control("notice")).toHaveTextContent("Could not verify"));
  expect(absent("pg-stats-recipient")).toBeNull();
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
  expect(absent("pg-stats-role")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("invalidates approval even when owner, grants or task identity change and return inside the same batch", async () => {
  await open();
  for (const patch of ["subscriber", "grant", "dispatch", "revision", "scope", "vault", "slot", "run"]) {
    await pick();
    press("review");
    await screen.findByTestId("fleet-pg-stats-role");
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
          : patch === "scope" ? { requestedScope: ["worktree:read", databaseAction] } : { revision: "99" };
        fleet.setState({ tasks: before.tasks.map((task) => task.id === "T-141" ? { ...task, ...change } : task) });
      }
      vault.setState(old, true);
      fleet.setState(before, true);
    });
    await waitFor(() => expect(absent("pg-stats-role")).toBeNull());
    expect(calls("start")).toHaveLength(0);
    await waitFor(() => expect(control("list")).toBeEnabled());
  }
}, 15000);

it("does not make a consumed release collectible again", async () => {
  await open("&statsConsumed=1", true);
  expect(control("history")).toHaveTextContent("cannot be confirmed or replayed");
  expect(absent("pg-stats-cancel")).toBeNull();
});

it("withdraws a pending release after reading the current operation only", async () => {
  await open("", true);
  expect(control("list")).toBeDisabled();
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "a90b3e73-76cf-48e1-89a8-45fff2f80698" }]);
  expect(absent("pg-stats-cancel")).toBeNull();
});

it("distinguishes an unconfirmed in-flight cancellation from a withdrawn result", async () => {
  await open("&statsReading=1", true);
  expect(control("cancel")).toHaveTextContent("Cancel read");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("No estimate can be collected"));
  expect(control("history")).not.toHaveTextContent("Access ended");
  expect(absent("pg-stats-cancel")).toBeNull();
});

it("never resends cancellation after losing the withdrawal receipt", async () => {
  await open("&statsCancelLost=1", true);
  press("cancel");
  await waitFor(() => expect(control("notice")).toHaveTextContent("Nothing will be retried"));
  expect(absent("pg-stats-cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toHaveLength(1);
});
