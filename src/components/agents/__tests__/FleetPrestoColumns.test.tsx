import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, mariaAction, starrocksAction, prestoAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { prestoExample as example } from "../../../stubs/commands/orchestrationPresto";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalLocale = getLocale();
const originalUrl = location.href;
const item = (name: string) => screen.getByTestId("fleet-" + name);
const control = (name: string) => item("presto-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-presto-" + name);
const press = (name: string) => fireEvent.click(control(name));
const change = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const calls = (kind: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_database_session" && args.request.command.type === kind).map(([, args]) => args.request.command);

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  setLocale(originalLocale);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", originalUrl);
});

async function open(scenario = "", second = false) {
  window.history.replaceState({}, "", "/?fleetFixture=presto-session" + (scenario ? "&presto" + scenario + "=1" : ""));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  if (scenario === "History") await screen.findByTestId("fleet-presto-notice");
  else await waitFor(() => expect(control(second && scenario !== "Consumed" ? "cancel" : "list")).toBeEnabled());
}

async function select() {
  press("list");
  expect(await screen.findByTestId("fleet-db-target")).toHaveFocus();
  expect(control("review")).toBeDisabled();
  change("db-target", example.targetRef);
  expect(control("review")).toBeEnabled();
}

async function prepare(scenario = "") {
  await open(scenario);
  await select();
  press("review");
  await screen.findByTestId("fleet-presto-recipient");
  expect(control("dismiss")).toHaveFocus();
  expect(control("role")).not.toBeChecked();
  expect(control("columns")).not.toBeChecked();
  expect(control("start")).toBeDisabled();
}

function authorize() {
  press("role");
  expect(control("start")).toBeDisabled();
  press("columns");
  expect(control("start")).toBeEnabled();
}

it("plans the independent Presto action only after excluding PG and MariaDB", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Read the Presto catalog");
  fireEvent.click(item("request-postgres"));
  expect(item("request-presto")).toBeDisabled();
  fireEvent.click(item("request-postgres"));
  fireEvent.click(item("request-presto"));
  expect(item("request-postgres")).toBeDisabled();
  expect(item("request-mariadb")).toBeDisabled();
  expect(item("new-run-scope")).toBeDisabled();
  expect(item("plan-scope")).toHaveTextContent(prestoAction);
  fireEvent.click(item("new-run-submit"));
  const approval = await screen.findByTestId("fleet-approve-presto");
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(item("plan-approve")).toBeDisabled();
  for (const old of [databaseAction, mariaAction, starrocksAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approval);
  fireEvent.click(item("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", prestoAction]));
  expect(calls("review")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it("shows the exact registered proof and both column types in delivery order", async () => {
  await open();
  await select();
  const identity = control("identity");
  for (const value of ["PrestoDB 0.300", "Sole registered coordinator ID", "qa-coordinator", "ps_reader@presto.invalid:8443", "sandbox.geometry.shapes",
    "hive-hadoop2 · read-only+sql-standard", "Catalog sandbox · Schema geometry · Table shapes",
    "same name and shape", "20 pages", "16 seconds", example.presto.certificateSha256,
    example.presto.rootSha256, example.targetRef]) {
    expect(identity).toHaveTextContent(value);
  }
  expect([...control("order").querySelectorAll("li")].map((row) => row.textContent)).toEqual([
    "shape_id · Position 1 · bigint · Allows null", "name · Position 2 · varchar · Allows null",
  ]);
  expect(item("db-route-app")).toBeChecked();
  fireEvent.click(item("db-route-manual"));
  change("db-route-manual-url", "http://proxy.invalid/path");
  expect(control("review")).toBeDisabled();
  expect(item("db-route-manual-url")).toHaveAttribute("aria-invalid", "true");
  expect(item("db-route-manual-url")).toHaveAccessibleDescription(/without credentials or a path/);
  change("db-route-manual-url", "socks5h://proxy.invalid:1080");
  press("review");
  const recipient = await screen.findByTestId("fleet-presto-recipient");
  for (const value of ["Claude Code", "run-billing-1", "T-141", "disp-141", "socks5h://proxy.invalid:1080", "seven metadata and transaction statements", "paging and rollback", "90 seconds"]) {
    expect(recipient).toHaveTextContent(value);
  }
  expect(screen.queryByTestId("fleet-db-target")).toBeNull();
  expect(screen.queryByTestId("fleet-db-route-manual")).toBeNull();
  expect(item("presto")).toHaveTextContent("The account can select rows from this table");
  expect(item("presto")).toHaveTextContent("Keep row values, the coordinator ID");
  authorize();
  press("role");
  expect(control("start")).toBeDisabled();
  press("dismiss");
  await waitFor(() => expect(control("list")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});

it("accepts Escape only outside composition and loses all previous choices", async () => {
  await prepare();
  authorize();
  fireEvent.keyDown(control("dismiss"), { key: "Escape", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(control("dismiss"), { key: "Escape", repeat: true });
  expect(control("start")).toBeEnabled();
  fireEvent.keyDown(control("dismiss"), { key: "Escape" });
  await waitFor(() => expect(control("list")).toHaveFocus());
  await select();
  fireEvent.click(item("db-route-direct"));
  press("review");
  await screen.findByTestId("fleet-presto-role");
  expect(control("role")).not.toBeChecked();
  expect(control("columns")).not.toBeChecked();
  expect(calls("review")[1].route).toEqual({ mode: "direct" });
  expect(calls("start")).toHaveLength(0);
});

it("submits the exact registered identity and column types in Chinese then shows the denial without keeping metadata in activity", async () => {
  await prepare();
  act(() => setLocale("zh-CN"));
  expect(item("presto")).toHaveTextContent("此账号可查询该表的行数据");
  expect(control("node")).toHaveTextContent("qa-coordinator");
  expect(control("identity")).toHaveTextContent("登记的唯一协调节点 ID");
  expect(control("identity")).toHaveTextContent("目录 sandbox · 模式 geometry · 表 shapes");
  expect(control("order")).toHaveTextContent("第 2 列 · varchar · 允许空值");
  expect(control("recipient")).toHaveTextContent("领取期限最长 90 秒");
  authorize();
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("权限及原表登记信息"));
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgePresto: {
    confirmed: true, metadataOnly: true, useHttpsWithVault: true, readOnlyTransaction: true, acknowledgeSelectGrant: true, singleCoordinator: true,
    prestoOwner: fleet.getState().subscriptionId, targetRef: example.targetRef,
    database: example.database, schema: example.schema, table: example.table, columns: example.columns, presto: example.presto,
  } }]);
  expect(absent("role")).toBeNull();
  for (const v of [example.targetRef, "shape_id", example.presto.rootSha256, example.presto.certificateSha256,
    example.presto.nodeId, example.presto.accessControl, "transactionId", "sandbox.geometry.shapes", "ps_reader", "presto.invalid"]) {
    expect(control("history")).not.toHaveTextContent(v);
    expect(JSON.stringify(fleet.getState())).not.toContain(v);
  }
});

it.each(["Changed", "Node", "Order", "Names", "Port", "Replaced", "Catalog", "Access", "Connector", "Null"])("discards a changed certificate, port, connector, catalog, policy, table or ordered column evidence (%s)", async (fault) => {
  await open(fault);
  await select();
  press("review");
  await waitFor(() => expect(control("notice")).toHaveTextContent("could not be verified"));
  expect(absent("recipient")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("discards a late review for the previous selection and keeps the replacement unopened", async () => {
  await open();
  await select();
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
  expect(absent("role")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("loses both decisions across batched owner, grant, revision, run and Vault changes", async () => {
  await open();
  for (const cause of ["owner", "grant", "task", "dispatch", "role", "vault", "slot", "run"]) {
    await select();
    press("review");
    await screen.findByTestId("fleet-presto-role");
    authorize();
    const before = fleet.getState();
    const secure = vault.getState();
    act(() => {
      if (cause === "owner") fleet.setState({ subscriptionId: "replacement" });
      if (cause === "grant") fleet.setState({ capabilities: ["run.plan", mariaAction] });
      if (cause === "run") fleet.setState({ runs: before.runs.map((row) => ({ ...row, state: "frozen" as const })) });
      if (cause === "vault") vault.setState({ transitionPending: true });
      if (["task", "dispatch", "role", "slot"].includes(cause)) {
        const patch = cause === "task" ? { revision: "99" } : cause === "dispatch" ? { activeDispatchId: "other" }
          : cause === "role" ? { requestedScope: ["worktree:read", databaseAction] } : { slotHeld: false };
        fleet.setState({ tasks: before.tasks.map((task) => task.id === "T-141" ? { ...task, ...patch } : task) });
      }
      vault.setState(secure, true);
      fleet.setState(before, true);
    });
    await waitFor(() => expect(absent("role")).toBeNull());
    expect(calls("start")).toHaveLength(0);
    await waitFor(() => expect(control("list")).toBeEnabled());
  }
}, 15000);

it("blocks new reviews on unknown history until a manual read succeeds", async () => {
  await open("History");
  expect(control("notice")).toHaveTextContent("Could not verify history");
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  expect(calls("list")).toHaveLength(0);
});

it("requires an authoritative receipt after a lost opening and never resends", async () => {
  await prepare("Lost");
  authorize();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("no automatic retry"));
  expect(control("refresh")).toHaveFocus();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("did not confirm"));
  expect(calls("start")).toHaveLength(1);
});

it("withdraws only the original ready operation", async () => {
  await open("", true);
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  expect(control("list")).toBeDisabled();
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922" }]);
  expect(absent("cancel")).toBeNull();
});

it("does not claim that an unconfirmed read was cancelled", async () => {
  await open("Reading", true);
  expect(control("cancel")).toHaveTextContent("Cancel read");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("No result is available"));
  expect(control("history")).not.toHaveTextContent("Access ended");
  expect(absent("cancel")).toBeNull();
});

it("refreshes a lost revocation receipt and never repeats the withdrawal", async () => {
  await open("CancelLost", true);
  press("cancel");
  await waitFor(() => expect(control("notice")).toHaveTextContent("no automatic retry"));
  expect(absent("cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toHaveLength(1);
});

it("does not interpret spent pickup as proven delivery", async () => {
  await open("Consumed", true);
  expect(control("history")).toHaveTextContent("cannot be confirmed or repeated");
  expect(absent("cancel")).toBeNull();
});
