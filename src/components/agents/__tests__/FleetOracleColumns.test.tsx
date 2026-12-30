import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, mariaAction, starrocksAction, oracleAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { oracleExample as example } from "../../../stubs/commands/orchestrationOracle";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalLocale = getLocale();
const originalUrl = location.href;
const item = (name: string) => screen.getByTestId("fleet-" + name);
const control = (name: string) => item("oracle-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-oracle-" + name);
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
  window.history.replaceState({}, "", "/?fleetFixture=oracle-session" + (scenario ? "&oracle" + scenario + "=1" : ""));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  if (scenario === "History") await screen.findByTestId("fleet-oracle-notice");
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
  await screen.findByTestId("fleet-oracle-recipient");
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

it("plans the independent Oracle action only after excluding PG and MariaDB", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Read the Oracle catalog");
  fireEvent.click(item("request-postgres"));
  expect(item("request-oracle")).toBeDisabled();
  fireEvent.click(item("request-postgres"));
  fireEvent.click(item("request-oracle"));
  expect(item("request-postgres")).toBeDisabled();
  expect(item("request-mariadb")).toBeDisabled();
  expect(item("new-run-scope")).toBeDisabled();
  expect(item("plan-scope")).toHaveTextContent(oracleAction);
  fireEvent.click(item("new-run-submit"));
  const approval = await screen.findByTestId("fleet-approve-oracle");
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(item("plan-approve")).toBeDisabled();
  for (const old of [databaseAction, mariaAction, starrocksAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approval);
  fireEvent.click(item("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", oracleAction]));
  expect(calls("review")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it("shows the exact registered proof and both column types in delivery order", async () => {
  await open();
  await select();
  const identity = control("identity");
  for (const value of ["Oracle 19.26.0.0.0", "Original database and listener", "qa1", "or_reader@oracle.invalid:9443",
    "sandbox.geometry.shapes", example.oracle.serviceId, "vaultdb", "pdbdemo", "TCPS 2484", "owner geometry (123)",
    "table shapes (41679046)", "data object 41679047", example.oracle.createdAt, example.oracle.lastDdlAt,
    example.oracle.certificateSha256, example.oracle.tokenSha256, example.oracle.databaseRootSha256,
    example.oracle.rootSha256, example.targetRef]) {
    expect(identity).toHaveTextContent(value);
  }
  expect([...control("order").querySelectorAll("li")].map((row) => row.textContent)).toEqual([
    "shape_id · Position 1 · number · 22 bytes · 9 digits, scale 0 · Required", "name · Position 2 · varchar2 · 48 bytes · Allows null",
  ]);
  expect(item("db-route-app")).toBeChecked();
  fireEvent.click(item("db-route-manual"));
  change("db-route-manual-url", "http://proxy.invalid/path");
  expect(control("review")).toBeDisabled();
  expect(item("db-route-manual-url")).toHaveAttribute("aria-invalid", "true");
  expect(item("db-route-manual-url")).toHaveAccessibleDescription(/without credentials or a path/);
  change("db-route-manual-url", "socks5h://proxy.invalid:1080");
  press("review");
  const recipient = await screen.findByTestId("fleet-oracle-recipient");
  for (const value of ["Claude Code", "run-billing-1", "T-141", "disp-141", "socks5h://proxy.invalid:1080", "One retrieval", "Review by"]) {
    expect(recipient).toHaveTextContent(value);
  }
  expect(screen.queryByTestId("fleet-db-target")).toBeNull();
  expect(screen.queryByTestId("fleet-db-route-manual")).toBeNull();
  expect(item("oracle")).toHaveTextContent("Oracle account can read rows");
  expect(item("oracle")).toHaveTextContent("Keep row values, service and account details");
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
  await screen.findByTestId("fleet-oracle-role");
  expect(control("role")).not.toBeChecked();
  expect(control("columns")).not.toBeChecked();
  expect(calls("review")[1].route).toEqual({ mode: "direct" });
  expect(calls("start")).toHaveLength(0);
});

it("submits the exact registered identity and column types in Chinese then shows the denial without keeping metadata in activity", async () => {
  await prepare();
  act(() => setLocale("zh-CN"));
  expect(item("oracle")).toHaveTextContent("请确保整张表都可公开");
  expect(control("instance")).toHaveTextContent("qa1");
  expect(control("identity")).toHaveTextContent("原数据库与监听端口");
  expect(control("identity")).toHaveTextContent("所有者 geometry（123）· 表 shapes（41679046）");
  expect(control("order")).toHaveTextContent("第 2 列 · varchar2 · 48 字节 · 可为空");
  expect(control("recipient")).toHaveTextContent("仅供 Claude Code 领取一次");
  authorize();
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("证书、服务登记和原数据库授权"));
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgeOracle: {
    confirmed: true, metadataOnly: true, useVaultServiceToken: true, readOnlyTransaction: true, publicReadGrant: true, serviceSideLogin: true,
    oracleOwner: fleet.getState().subscriptionId, targetRef: example.targetRef,
    database: example.database, schema: example.schema, table: example.table, columns: example.columns, oracle: example.oracle,
  } }]);
  expect(absent("role")).toBeNull();
  for (const v of [example.targetRef, "shape_id", example.oracle.rootSha256, example.oracle.certificateSha256,
    example.oracle.instanceName, example.oracle.serviceId, example.oracle.createdAt, "certificateSha256", "sandbox.geometry.shapes", "or_reader", "oracle.invalid"]) {
    expect(control("history")).not.toHaveTextContent(v);
    expect(JSON.stringify(fleet.getState())).not.toContain(v);
  }
});

it.each(["Changed", "Instance", "Order", "Names", "Port", "Replaced", "Database", "Object", "Broker", "Modified", "Bytes", "Root", "DatabaseId", "Version", "Null", "Token", "Tcps", "Data", "Pdb", "Precision"])("discards a changed login, port, instance, database, object, timestamp or ordered column (%s)", async (fault) => {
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
    await screen.findByTestId("fleet-oracle-role");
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

async function enroll(scenario = "Setup") {
  await open(scenario);
  await select();
  press("review");
  await screen.findByTestId("fleet-oracle-token");
  expect(control("dismiss")).toHaveFocus();
  expect(control("bind")).toBeDisabled();
  expect(control("token")).toHaveAttribute("type", "password");
  expect(control("token")).toHaveAttribute("autocomplete", "new-password");
  expect(absent("role")).toBeNull();
  expect(absent("start")).toBeNull();
}

it("enrolls a dedicated Vault token without starting a read and requires fresh consent", async () => {
  await enroll();
  change("oracle-token", "invalid");
  expect(control("token")).toHaveAttribute("aria-invalid", "true");
  expect(control("bind-confirm")).toBeDisabled();
  change("oracle-token", "a".repeat(64));
  press("bind-confirm");
  expect(control("bind")).toBeEnabled();
  change("oracle-token", "a".repeat(65));
  expect(control("bind")).toBeDisabled();
  expect(control("bind-confirm")).not.toBeChecked();
  change("oracle-token", "a".repeat(64));
  press("bind-confirm");
  const field = control("token");
  fireEvent.keyDown(field, { key: "Enter", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(field, { key: "Enter", repeat: true });
  expect(calls("bindOracleReader")).toHaveLength(0);
  fireEvent.keyDown(field, { key: "Enter" });
  expect(field).toHaveValue("");
  await screen.findByTestId("fleet-oracle-saved");
  expect(control("list")).toHaveFocus();
  expect(calls("bindOracleReader")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  expect(JSON.stringify(fleet.getState())).not.toContain("a".repeat(64));
  await select();
  press("review");
  await screen.findByTestId("fleet-oracle-role");
  expect(absent("token")).toBeNull();
  expect(control("start")).toBeDisabled();
  authorize();
  press("start");
  await waitFor(() => expect(calls("start")).toHaveLength(1));
  expect(calls("review")).toHaveLength(2);
  expect(JSON.stringify(calls("start"))).not.toContain("a".repeat(64));
});

it("clears a typed grant on Escape, replacement owner and Vault suspension", async () => {
  await enroll();
  for (const cause of ["escape", "owner", "vault"]) {
    change("oracle-token", "a".repeat(64));
    press("bind-confirm");
    const field = control("token");
    if (cause === "escape") {
      fireEvent.keyDown(field, { key: "Escape", isComposing: true, keyCode: 229 });
      expect(field).toHaveValue("a".repeat(64));
      fireEvent.keyDown(field, { key: "Escape" });
    } else {
      const previous = fleet.getState();
      const locked = vault.getState();
      act(() => {
        if (cause === "owner") fleet.setState({ subscriptionId: "replacement" });
        else vault.setState({ transitionPending: true });
        fleet.setState(previous, true);
        vault.setState(locked, true);
      });
    }
    await waitFor(() => expect(absent("token")).toBeNull());
    expect(field).toHaveValue("");
    await waitFor(() => expect(control("list")).toBeEnabled());
    await select();
    press("review");
    await screen.findByTestId("fleet-oracle-token");
    expect(control("token")).toHaveValue("");
    expect(control("bind-confirm")).not.toBeChecked();
  }
  expect(calls("bindOracleReader")).toHaveLength(0);
});

it("does not retry a lost binding receipt and recovers by a separate review", async () => {
  await enroll("Setup=1&oracleBindLost");
  change("oracle-token", "a".repeat(64));
  press("bind-confirm");
  press("bind");
  await waitFor(() => expect(control("notice")).toHaveTextContent("no automatic retry"));
  expect(absent("token")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  await select();
  press("review");
  await screen.findByTestId("fleet-oracle-role");
  expect(calls("bindOracleReader")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  expect(control("start")).toBeDisabled();
});
