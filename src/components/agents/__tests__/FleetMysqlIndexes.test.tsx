import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, mysqlAction, mysqlIndexesAction, pgIndexesAction, readDatabaseCatalog, reviewDatabase,
} from "../../../lib/orchestration/databaseSession";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import {
  mysqlFixtureTarget, mysqlIndexesFixtureTarget as target, pgIndexesFixtureTarget,
} from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const route = { mode: "settings" } as const;
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_database_session" && args.request.command.type === type);
const url = window.location.href;
const locale = getLocale();

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=mysql-indexes");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
}

async function choose() {
  await open();
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", target.targetRef);
  expect(id("db-session")).toHaveTextContent("MySQL index metadata");
  expect(id("db-route-app")).toBeChecked();
  expect(id("db-indexes")).toHaveTextContent("by_name · Key columns 2, PRIMARY · Key columns 1");
}

it("requires a dedicated read-only MySQL index plan and owner consent for the original action", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Check test index counts");
  change("new-run-project", "repo");
  fireEvent.click(id("request-mysql"));
  expect(id("request-mysql-indexes")).toBeDisabled();
  fireEvent.click(id("request-mysql"));
  fireEvent.click(id("request-mysql-indexes"));
  for (const field of ["request-mysql", "request-postgres-indexes", "request-postgres", "new-run-scope"]) {
    expect(id(field)).toBeDisabled();
  }
  expect(id("plan-scope")).toHaveTextContent(mysqlIndexesAction);
  expect(id("new-run-modal")).toHaveTextContent("up to 16 visible B-tree indexes");
  fireEvent.click(id("new-run-submit"));
  await screen.findByTestId("fleet-approve-mysql-indexes");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const action of [mysqlAction, pgIndexesAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", action])).toBe(false);
  }
  fireEvent.click(id("approve-mysql-indexes"));
  expect(id("plan-approve")).toBeEnabled();
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", mysqlIndexesAction]));
  expect(calls("start")).toHaveLength(0);
});

it("matches each reviewed count, ordered index name and TLS identity before deciding", async () => {
  await choose();
  expect(id("db-history")).toHaveTextContent("Check the MySQL grants, exact names and key counts");
  expect(id("db-history")).not.toHaveTextContent("by_name");
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const fragment of [target.mysql.serverUuid, "MySQL 8.4.2", "metadata.invalid:3306/geometry.shapes",
    "shape_reader@127.0.0.1", "CA SHA-256 " + target.mysql.rootSha256, "shape_id, name",
    "by_name · Key columns 2", "PRIMARY · Key columns 1"]) {
    expect(message).toHaveTextContent(fragment);
    expect(id("db-selection")).toHaveTextContent(fragment);
  }
  expect(message).toHaveTextContent("90 seconds");
  expect(message).toHaveTextContent("No rows or index definitions");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("db-review")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("MySQL 索引元数据");
  expect(id("db-indexes")).toHaveTextContent("by_name · 2 个键列, PRIMARY · 1 个键列");
  fireEvent.click(id("db-route-direct"));
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("by_name · 2 个键列");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("无法核实操作结果"));
  expect(calls("start")).toHaveLength(1);
  expect(calls("review")[1][1].request.command).toEqual({ type: "review", route: { mode: "direct" }, targetRef: target.targetRef });
  expect(screen.queryByTestId("fleet-db-selection")).toBeNull();
  expect(id("db-list")).toBeDisabled();
  fireEvent.click(id("db-refresh"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
});

it.each(["epoch", "role", "scope"])("withdraws the original MySQL index review after a change of %s", async (reason) => {
  await choose();
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (reason === "epoch") vault.setState({ state: "locked", securityEpoch: 31 });
    if (reason === "role") fleet.setState({ capabilities: ["run.plan", "db.mysql"] });
    if (reason === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((task) => ({
      ...task, requestedScope: ["worktree:read", pgIndexesAction],
    })) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(screen.queryByTestId("fleet-db-indexes")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("rejects unsupported versions, cross-engine catalogs and unclear or inconsistent key counts", async () => {
  for (const action of [mysqlAction, pgIndexesAction] as const) await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  for (const mysqlIndexes of [null, [], ["by_name"], [{}], [null], [{ name: "primary", keyParts: 1 }],
    [{ name: "by_name", keyParts: 0 }], [{ name: "by_name", keyParts: 3 }], [{ name: "by_name", keyParts: 1.5 }],
    [{ name: "by_name", keyParts: "2" }], [{ name: "by_name", keyParts: 2, sql: "bad" }],
    [...target.mysqlIndexes, target.mysqlIndexes[0]], Array.from({ length: 17 }, (_, i) => ({ name: "i" + i, keyParts: 1 }))]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [{ ...target, mysqlIndexes }] });
    await expect(readDatabaseCatalog(binding, mysqlIndexesAction)).rejects.toThrow();
  }
  for (const bad of [mysqlFixtureTarget, pgIndexesFixtureTarget, { ...target, indexes: ["x"] },
    { ...target, mysql: { ...target.mysql, serverVersion: "8.0.12" } },
    { ...target, mysql: { ...target.mysql, serverVersion: "8.4.0-MariaDB" } }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [bad] });
    await expect(readDatabaseCatalog(binding, mysqlIndexesAction)).rejects.toThrow();
  }
  const selected = (await readDatabaseCatalog(binding, mysqlIndexesAction)).targets[0];
  for (const changed of [{ ...target, mysqlIndexes: [...target.mysqlIndexes].reverse() },
    { ...target, mysqlIndexes: [{ name: "by_name", keyParts: 1 }, target.mysqlIndexes[1]] },
    { ...target, mysql: { ...target.mysql, accountHost: "localhost" } },
    { ...mysqlFixtureTarget, targetRef: target.targetRef }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", route, expiresAtMs: Date.now() + 30000,
      review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", target: changed });
    await expect(reviewDatabase(binding, selected, route)).rejects.toThrow();
  }
  expect(calls("start")).toHaveLength(0);
});

it("does not reconstruct an implicit MySQL plan from a stale capability", () => {
  const available = databaseCapabilities(["run.plan", "db.mysql"], "main", { mysqlIndexes: true });
  expect(available).toEqual(["run.plan", "db.mysql.indexes"]);
  expect(databaseCapabilities(available, "detached", { mysqlIndexes: true })).toEqual(["run.plan"]);
  const context = { capabilities: available, ptyPresets: [], windowLabel: "main", acpV2Peer: null };
  const plan: RunPlan = { indexAction: mysqlIndexesAction, objective: "review", projectId: "repo", baseRef: "main", leadAgent: "Codex" };
  expect(planScope(plan, context)).toEqual(["worktree:read", mysqlIndexesAction]);
  expect(planScope(plan, { ...context, capabilities: ["run.plan", "db.mysql"] })).toBeNull();
  expect(planScope({ ...plan, requestMysql: true }, context)).toBeNull();
  expect(planScope({ ...plan, allowWrite: true }, context)).toBeNull();
  expect(planScope({ ...plan, requestModel: true }, context)).toBeNull();
});
