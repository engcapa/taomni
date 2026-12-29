import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseAction, databaseCapabilities, mysqlAction, pgIndexesAction, readDatabaseCatalog, reviewDatabase,
} from "../../../lib/orchestration/databaseSession";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import {
  databaseFixtureTarget, mysqlFixtureTarget, pgIndexesFixtureTarget as target,
} from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const route = { mode: "direct" } as const;
const url = window.location.href;
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const calls = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_database_session" && args.request.command.type === type);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=postgres-indexes");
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

async function select() {
  await open();
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  expect(screen.queryByTestId("fleet-db-indexes")).toBeNull();
  change("db-target", target.targetRef);
  expect(id("db-route-app")).toBeChecked();
  expect(id("db-indexes")).toHaveTextContent("by_name, shapes_pkey");
}

it("separates index permission from column access even for the same engine and role", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Review test indexes");
  fireEvent.click(id("request-postgres"));
  expect(id("request-postgres-indexes")).toBeDisabled();
  fireEvent.click(id("request-postgres"));
  fireEvent.click(id("request-postgres-indexes"));
  expect(id("request-postgres")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("request-sqlite-description")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(pgIndexesAction);
  expect(id("new-run-modal")).toHaveTextContent("up to 16 named B-tree indexes");
  fireEvent.click(id("new-run-submit"));
  await screen.findByTestId("fleet-approve-postgres-indexes");
  expect(screen.queryByTestId("fleet-approve-postgres")).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", databaseAction])).toBe(false);
  fireEvent.click(id("approve-postgres-indexes"));
  expect(id("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(id("approve-postgres-indexes"));
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", pgIndexesAction]));
  expect(calls("start")).toHaveLength(0);
});

it("names the server, columns, indexes and selected route before releasing a one-time decision", async () => {
  await select();
  expect(id("db-history")).toHaveTextContent("Check the account grants and every named index");
  expect(id("db-history")).not.toHaveTextContent("by_name");
  fireEvent.click(id("db-route-manual"));
  change("db-route-manual-url", "http://user:password@localhost:3128");
  expect(id("db-review")).toBeDisabled();
  change("db-route-manual-url", "socks5h://localhost:1080");
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const text of ["shape_reader@metadata.invalid:5432/geometry.public.shapes", "by_name, shapes_pkey", "shape_id, name"]) {
    expect(id("db-selection")).toHaveTextContent(text);
    expect(message).toHaveTextContent(text);
  }
  expect(message).toHaveTextContent("socks5h://localhost:1080");
  expect(message).toHaveTextContent("90 seconds");
  expect(message).toHaveTextContent("No rows or index definitions");
  fireEvent.keyDown(screen.getByTestId("confirm-dialog-cancel"), { key: "Escape" });
  expect(await screen.findByTestId("fleet-db-notice")).toHaveTextContent("Review dismissed");
  await waitFor(() => expect(id("db-review")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("PostgreSQL 索引元数据");
  expect(id("db-session")).toHaveTextContent("不能含有表达式");
  fireEvent.click(id("db-route-direct"));
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("键列顺序、主键与唯一性标记");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("无法核实操作结果"));
  expect(calls("start")).toHaveLength(1);
  expect(calls("review")[1][1]).toEqual({ request: { ...binding, command: { type: "review", route, targetRef: target.targetRef } } });
  expect(screen.queryByTestId("fleet-db-indexes")).toBeNull();
  expect(id("db-list")).toBeDisabled();
  fireEvent.click(id("db-refresh"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
});

it.each(["permission", "lock", "scope", "dispatch"])("withdraws an outstanding index review on %s change", async (reason) => {
  await select();
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (reason === "lock") vault.setState({ state: "locked", securityEpoch: 42 });
    if (reason === "permission") fleet.setState({ capabilities: ["run.plan", "db.postgres"] });
    if (reason === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((task) =>
      ({ ...task, requestedScope: ["worktree:read", databaseAction] })) });
    if (reason === "dispatch") fleet.setState({ tasks: fleet.getState().tasks.map((task) =>
      ({ ...task, activeDispatchId: "other" })) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(screen.queryByTestId("fleet-db-selection")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("rejects inherited or substituted scope, malformed selections, missing indexes and columns in a different order", async () => {
  const selected = (await readDatabaseCatalog(binding, pgIndexesAction)).targets[0];
  for (const action of [databaseAction, mysqlAction] as const) await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  for (const indexes of [null, "index", [], ["x", "x"], ["x.y"], ["*"], ["Id"], ["(name)"], ["a".repeat(64)],
    Array.from({ length: 17 }, (_, i) => "idx" + i)]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [{ ...target, indexes }] });
    await expect(readDatabaseCatalog(binding, pgIndexesAction)).rejects.toThrow();
  }
  const receipt = { ...binding, status: "review", route, expiresAtMs: Date.now() + 55000,
    review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252" };
  for (const change of [{ ...target, columns: ["name", "shape_id"] }, { ...target, indexes: ["shapes_pkey", "by_name"] },
    { ...target, indexes: ["by_name"] }, { ...target, sql: "raw" }, { ...mysqlFixtureTarget, indexes: target.indexes },
    { ...databaseFixtureTarget, targetRef: target.targetRef }]) {
    invoke.mockResolvedValueOnce({ ...receipt, target: change });
    await expect(reviewDatabase(binding, selected, route)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [databaseFixtureTarget] });
  const legacy = (await readDatabaseCatalog(binding, databaseAction)).targets[0];
  invoke.mockResolvedValueOnce({ ...receipt, target: { ...target, targetRef: legacy.targetRef } });
  await expect(reviewDatabase(binding, legacy, route)).rejects.toThrow();
  expect(calls("start")).toHaveLength(0);
});

it("requires the configured main-window plan capability with no additional effects", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres"], "main", { postgresIndexes: true });
  expect(capabilities).toEqual(["run.plan", "db.postgres.indexes"]);
  expect(databaseCapabilities(capabilities, "viewer", { postgresIndexes: true })).toEqual(["run.plan"]);
  const ctx = { capabilities, ptyPresets: [], acpV2Peer: null, windowLabel: "main" };
  const plan: RunPlan = { indexAction: pgIndexesAction, leadAgent: "Codex", objective: "review", projectId: "test", baseRef: "main" };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", pgIndexesAction]);
  for (const patch of [{ requestPostgres: true }, { requestMysql: true }, { allowWrite: true },
    { requestDocxRead: true }, { redisProjection: "keys" }, { remoteCheck: "terminal.run" },
    { indexAction: databaseAction }, { leadAgent: "Taomni Built-in" }]) {
    expect(planScope({ ...plan, ...patch } as RunPlan, ctx)).toBeNull();
  }
  expect(planScope(plan, { ...ctx, windowLabel: "detached" })).toBeNull();
  expect(planScope(plan, { ...ctx, capabilities: ["run.plan", "db.postgres"] })).toBeNull();
});
