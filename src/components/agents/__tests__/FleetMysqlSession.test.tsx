import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, databaseAction, mysqlAction, readDatabaseCatalog, reviewDatabase, type DatabaseTarget,
} from "../../../lib/orchestration/databaseSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { databaseFixtureTarget, mysqlFixtureTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const route = { mode: "direct" } as const;
const url = window.location.href;
const locale = getLocale();

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=mysql-session");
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

it("includes server, exact account, certificate root and columns in both renderer and personal consent", async () => {
  await open();
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", mysqlFixtureTarget.targetRef);
  expect(id("db-session")).toHaveTextContent("MySQL column metadata");
  fireEvent.click(id("db-review"));
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const fragment of ["MySQL 8.4.2", mysqlFixtureTarget.mysql.serverUuid, "shape_reader@127.0.0.1",
    "metadata.invalid:3306/geometry.shapes", "CA SHA-256 " + "f".repeat(64), "shape_id, name"]) {
    expect(id("db-selection")).toHaveTextContent(fragment);
    expect(dialog).toHaveTextContent(fragment);
  }
  expect(dialog).not.toHaveTextContent("PostgreSQL");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await screen.findByTestId("fleet-db-notice");
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("MySQL 列元数据");
});

it("keeps the two database permissions exclusive and rejects switching at approval", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Check test columns");
  change("new-run-project", "repo");
  fireEvent.click(id("request-postgres"));
  expect(id("request-mysql")).toBeDisabled();
  fireEvent.click(id("request-postgres"));
  fireEvent.click(id("request-mysql"));
  expect(id("request-postgres")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(mysqlAction);
  fireEvent.click(id("new-run-submit"));
  await screen.findByTestId("fleet-approve-mysql");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", databaseAction])).toBe(false);
  fireEvent.click(id("approve-mysql"));
  expect(id("plan-approve")).toBeEnabled();
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", mysqlAction]));
});

it("rejects stale server identities, other protocols and untrusted catalog fields before starting", async () => {
  const selected = (await readDatabaseCatalog(binding, mysqlAction)).targets[0];
  await expect(readDatabaseCatalog(binding, databaseAction)).rejects.toThrow();
  for (const patch of [{ serverUuid: "291bff18-0c46-45cc-b85e-807550d35601" }, { serverVersion: "8.4.3" },
    { accountHost: "localhost" }, { rootSha256: "a".repeat(64) }, { credentialId: "bad" }]) {
    const target = { ...selected, mysql: { ...selected.mysql, ...patch } };
    invoke.mockResolvedValueOnce({ ...binding, status: "review", review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252",
      target, expiresAtMs: Date.now() + 20000, route });
    await expect(reviewDatabase(binding, selected, route)).rejects.toThrow();
  }
  for (const wrong of [databaseFixtureTarget, { ...selected, schema: "other" }, { ...selected, mysql: undefined },
    { ...selected, mysql: { ...selected.mysql, serverVersion: "8.4.0-MariaDB" } }, { ...selected, principal: "root" }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", targets: [wrong], route });
    await expect(readDatabaseCatalog(binding, mysqlAction)).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([, args]) => args.request.command.type !== "start")).toBe(true);
  await expect(reviewDatabase(binding, { ...selected, mysql: null } as unknown as DatabaseTarget, route)).rejects.toThrow();
});

it("only enables advertised main-window engines and refuses mixed or missing scopes", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres"], "main", { mysqlMetadata: true });
  expect(capabilities).toEqual(["run.plan", "db.mysql"]);
  expect(databaseCapabilities(capabilities, "other", { mysqlMetadata: true })).toEqual(["run.plan"]);
  const ctx = { capabilities, ptyPresets: [], acpV2Peer: null, windowLabel: "main" };
  const plan = { requestMysql: true, leadAgent: "Codex", projectId: "p", baseRef: "main", objective: "check" };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", mysqlAction]);
  for (const patch of [{ requestPostgres: true }, { allowWrite: true }, { requestModel: true }, { requestDocxRead: true }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
});
