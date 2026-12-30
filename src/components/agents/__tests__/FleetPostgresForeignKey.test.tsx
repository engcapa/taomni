import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, pgForeignKeyAction, pgIndexesAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { foreignKeyExample as target } from "../../../stubs/commands/orchestrationForeignKey";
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
const names = () => within(id("pg-fk-pairs")).getAllByRole("checkbox");
const consent = () => id("pg-fk-consent");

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
  window.history.replaceState({}, "", "/?fleetFixture=postgres-foreign-key" + query);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  await waitFor(() => expect(id(second ? "db-cancel" : "db-list")).toBeEnabled());
}

const pairs = ["public.shapes.shape_id → public.palettes.external_id", "public.shapes.name → public.palettes.label"];

async function load(query = "") {
  await open(query);
  click("db-list");
  await screen.findByTestId("fleet-db-target");
  change("db-target", target.targetRef);
  expect(id("db-session")).toHaveTextContent("PostgreSQL foreign key");
  expect(id("db-selection")).toHaveTextContent("geometry.public.shapes → public.palettes · shapes_palette_fk");
  expect(id("db-route-app")).toBeChecked();
  expect(id("pg-fk-objects")).toHaveTextContent(target.targetRef);
  expect(names()).toHaveLength(2);
  expect(consent()).toBeDisabled();
  expect(id("db-review")).toBeDisabled();
}

function selectBoth() {
  const [first, second] = names();
  expect([first, second].map((input) => (input as HTMLInputElement).value)).toEqual(pairs);
  fireEvent.click(second);
  expect(consent()).toBeDisabled();
  fireEvent.click(first);
  expect(consent()).toBeEnabled();
  expect(id("db-review")).toBeDisabled();
  fireEvent.click(consent());
  expect(id("db-review")).toBeEnabled();
}

it("requires a new plan and disallows either single-table permission as a substitute", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check two registered tables");
  click("request-postgres-indexes");
  expect(id("request-postgres-foreign-key")).toBeDisabled();
  click("request-postgres-indexes");
  click("request-postgres-foreign-key");
  expect(id("request-postgres")).toBeDisabled();
  expect(id("request-postgres-indexes")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(pgForeignKeyAction);
  click("new-run-submit");
  const approve = await screen.findByTestId("fleet-approve-postgres-foreign-key");
  expect(screen.getByText(/one registered foreign key/)).toHaveTextContent("review both tables");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const old of [pgIndexesAction, databaseAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approve);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", pgForeignKeyAction]));
  expect(calls("start")).toHaveLength(0);
});

it("keeps ordered source and target columns, consent, route and object IDs together", async () => {
  await load();
  expect(id("db-history")).toHaveTextContent("Check both object IDs");
  expect(id("db-history")).not.toHaveTextContent("shapes_palette_fk");
  selectBoth();
  fireEvent.click(names()[0]);
  expect(consent()).not.toBeChecked();
  expect(consent()).toBeDisabled();
  fireEvent.click(names()[0]);
  expect(consent()).not.toBeChecked();
  fireEvent.click(consent());
  click("db-route-direct");
  expect(names()[1]).not.toBeChecked();
  expect(consent()).toBeDisabled();
  selectBoth();
  change("db-target", "");
  expect(absent("pg-fk-pairs")).toBeNull();
  change("db-target", target.targetRef);
  selectBoth();
  click("db-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  const task = fleet.getState().tasks.find((t) => t.id === "T-141")!;
  for (const fragment of [task.runId, task.id, task.agentId, "disp-141", ...pairs, target.targetRef, "shapes_palette_fk",
    "shape_reader@metadata.invalid:5432/geometry.public.shapes", "21000", "21001", "21002", "90 seconds", "No rows, DDL"]) {
    expect(message).toHaveTextContent(fragment);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(names()[0]).toHaveFocus());
  expect(consent()).not.toBeChecked();
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(id("db-review")).toBeDisabled();
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("PostgreSQL 外键");
  selectBoth();
  click("db-review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("不返回任何表中记录");
  const owner = fleet.getState().subscriptionId;
  expect(calls("review")[1]).toEqual({ type: "review", targetRef: target.targetRef, foreignKeyOwner: owner, route: { mode: "direct" } });
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("不会自动重试"));
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgeForeignKey: {
    confirmed: true, bothTables: true, foreignKeyOwner: owner, targetRef: target.targetRef,
    schema: target.schema, table: target.table, columns: target.columns, foreignKey: target.foreignKey,
  } }]);
  expect(absent("pg-fk-pairs")).toBeNull();
  expect(id("db-list")).toBeDisabled();
  click("db-refresh");
  await waitFor(() => expect(id("db-list")).toBeEnabled());
  expect(calls("start")).toHaveLength(1);
  expect(JSON.stringify(fleet.getState())).not.toContain(target.foreignKey.name);
});

it.each(["owner", "vault", "permission", "dispatch", "scope"])("withdraws a pending review on changes to %s", async (cause) => {
  await load();
  selectBoth();
  click("db-review");
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (cause === "owner") fleet.setState({ subscriptionId: "new-owner" });
    if (cause === "vault") vault.setState({ transitionPending: true });
    if (cause === "permission") fleet.setState({ capabilities: ["run.plan", "db.postgres"] });
    if (cause === "dispatch" || cause === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((task) =>
      cause === "dispatch" ? { ...task, activeDispatchId: "replacement" } : { ...task, requestedScope: ["worktree:read", databaseAction] }) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(absent("pg-fk-pairs")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("rejects a reordered reply with the same target", async () => {
  await load("&fkChanged=1");
  selectBoth();
  click("db-review");
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("Could not confirm"));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("discards a late reply from the previous subscriber", async () => {
  await load();
  let resume!: () => void;
  const blocked = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_database_session" && args.request.command.type === "review") await blocked;
    return invokeOrchestration(cmd, args);
  });
  selectBoth();
  click("db-review");
  await waitFor(() => expect(calls("review")).toHaveLength(1));
  act(() => fleet.setState({ subscriptionId: "new-owner" }));
  await act(async () => resume());
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(absent("pg-fk-pairs")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it.each([["", "Cancel read", "did not confirm"], ["&fkReady=1", "Withdraw result", "Access ended before release"]])(
  "withdraws only the original operation for %s and never infers a delivery", async (query, action, receipt) => {
    await open(query, true);
    if (query) expect(id("db-history")).toHaveTextContent("Ready for the original Worker");
    expect(id("db-cancel")).toHaveTextContent(action);
    click("db-cancel");
    await waitFor(() => expect(id("db-history")).toHaveTextContent(receipt));
    expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "55ab5179-dc76-4ccb-853d-0234a5a96153" }]);
    expect(absent("db-cancel")).toBeNull();
    expect(calls("start")).toHaveLength(0);
    expect(id("db-history")).not.toHaveTextContent("shapes_palette_fk");
  });

it("rejects malformed private proxy routes, requires fresh paired column consent, and never falls back to direct", async () => {
  await load();
  selectBoth();
  click("db-route-manual");
  change("db-route-manual-url", "http://localhost:8888/extra");
  expect(id("db-review")).toBeDisabled();
  expect(consent()).toBeDisabled();
  expect(calls("review")).toHaveLength(0);
  change("db-route-manual-url", "socks5h://localhost:1080");
  selectBoth();
  click("db-review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("socks5h://localhost:1080");
  expect(calls("review")).toHaveLength(1);
  expect(calls("review")[0].route).toEqual({ mode: "custom", url: "socks5h://localhost:1080" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(names()[0]).toHaveFocus());
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(names().every((checkbox) => !(checkbox as HTMLInputElement).checked)).toBe(true);
});
