import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, readDatabaseCatalog, readDatabaseHistory, validDatabaseRoute } from "../../../lib/orchestration/databaseSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { databaseFixture, databaseFixtureTarget as target } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_database_session";
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const operationId = "8b11557f-be3f-42ae-95ef-b5440653518f";
const id = (key: string) => screen.getByTestId("fleet-" + key);
const el = (key: string) => id("db-" + key);
const db = (kind: string) => invoke.mock.calls.filter(([cmd, args]) => cmd === command && args.request.command.type === kind);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=postgres-session");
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
  await waitFor(() => expect(el("list")).toBeEnabled());
}

async function choose() {
  fireEvent.click(el("list"));
  await screen.findByTestId("fleet-db-target");
  expect(screen.queryByTestId("fleet-db-review")).toBeNull();
  change("db-target", target.targetRef);
  await screen.findByTestId("fleet-db-selection");
  expect(el("selection")).toHaveTextContent("shape_reader@metadata.invalid:5432/geometry.public.shapes");
  expect(el("selection")).toHaveTextContent("shape_id, name");
}

it("separates account denials from connection problems without exposing the target or making a new request", async () => {
  await open();
  expect(el("history")).toHaveTextContent("Account permissions do not match this read");
  expect(el("history")).toHaveTextContent("No alternate route was used");
  expect(el("history")).not.toHaveTextContent(target.host);
  expect(el("history")).not.toHaveTextContent(target.principal);
  expect(db("list")).toHaveLength(0);
  expect(db("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(el("history")).toHaveTextContent("核对服务端授权");
  expect(el("history")).toHaveTextContent("未切换到其他路径");
});

it("binds the plan approval to one main-window worker, with no other domain or write scope", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Review test shape metadata");
  change("new-run-project", "example");
  change("new-run-scope", "edit");
  expect(id("request-postgres")).toBeDisabled();
  change("new-run-scope", "read");
  fireEvent.click(id("request-postgres"));
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("request-redis-version")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(databaseAction);
  fireEvent.click(id("new-run-submit"));
  await screen.findByTestId("fleet-approve-postgres");
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(id("approve-postgres"));
  expect(id("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(id("approve-postgres"));
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", databaseAction]));
  expect(db("start")).toHaveLength(0);
});

it("defaults to Settings, checks the exact table, rejects proxy credentials and dismisses without starting", async () => {
  await open();
  await choose();
  expect(el("route-app")).toBeChecked();
  fireEvent.click(el("route-manual"));
  change("db-route-manual-url", "http://user:secret@localhost:8090");
  expect(el("review")).toBeDisabled();
  expect(db("review")).toHaveLength(0);
  change("db-route-manual-url", "socks5h://localhost:1080");
  fireEvent.click(el("review"));
  const cancel = await screen.findByTestId("confirm-dialog-cancel");
  const msg = screen.getByTestId("confirm-dialog-message");
  expect(msg).toHaveTextContent("socks5h://localhost:1080");
  expect(msg).toHaveTextContent("shape_id, name");
  expect(msg).toHaveTextContent("T-141");
  expect(msg).not.toHaveTextContent("secret");
  await waitFor(() => expect(cancel).toHaveFocus());
  fireEvent.click(cancel);
  expect(await screen.findByTestId("fleet-db-notice")).toHaveTextContent("Review dismissed");
  expect(db("dismiss")).toHaveLength(1);
  expect(db("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(el("notice")).toHaveTextContent("未连接数据库");
});

it("keeps a failed start unconfirmed and requires history refresh, without surfacing raw errors", async () => {
  await open();
  await choose();
  fireEvent.click(el("route-direct"));
  fireEvent.click(el("review"));
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-db-notice")).toHaveTextContent("Could not verify");
  expect(db("review")[0][1]).toEqual({ request: { ...binding, command: { type: "review", route: { mode: "direct" }, targetRef: target.targetRef } } });
  expect(db("start")).toHaveLength(1);
  expect(el("session")).not.toHaveTextContent("sessionReadUnavailable");
  expect(el("list")).toBeDisabled();
  fireEvent.click(el("refresh"));
  await waitFor(() => expect(el("list")).toBeEnabled());
});

it.each(["epoch", "window", "generation", "dispatch", "frozen"])("does not release a reviewed table after changing %s", async (which) => {
  await open();
  await choose();
  fireEvent.click(el("review"));
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (which === "epoch") vault.setState({ state: "locked", securityEpoch: 9 });
    if (which === "window") fleet.setState({ windowLabel: "viewer" });
    if (which === "generation") fleet.setState({ generation: "other" });
    if (which === "dispatch") fleet.setState({ tasks: fleet.getState().tasks.map((item) => ({ ...item, activeDispatchId: "other" })) });
    if (which === "frozen") fleet.setState({ runs: fleet.getState().runs.map((run) => ({ ...run, state: "frozen" })) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(db("start")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-db-selection")).toBeNull();
});

it("keeps an unconfirmed cancellation visible on returning to a different task", async () => {
  await open();
  fireEvent.click(id("task-item-T-142"));
  fireEvent.click(await screen.findByTestId("fleet-db-cancel"));
  await waitFor(() => expect(el("history")).toHaveTextContent("did not confirm"));
  expect(screen.queryByTestId("fleet-db-cancel")).toBeNull();
  fireEvent.click(id("task-item-T-141"));
  await waitFor(() => expect(el("list")).toBeEnabled());
  fireEvent.click(id("task-item-T-142"));
  await waitFor(() => expect(el("history")).toHaveTextContent("did not confirm"));
  expect(db("cancel")).toHaveLength(1);
});

it("rejects a substituted review and a receipt that includes target details", async () => {
  await open();
  await choose();
  invoke.mockImplementationOnce((_cmd, args) => ({ ...databaseFixture(args, binding.generation), target: { ...target, table: "other" } }));
  fireEvent.click(el("review"));
  await screen.findByTestId("fleet-db-notice");
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  expect(db("start")).toHaveLength(0);
  for (const bad of [{ credentialId: "test" }, { columns: ["name", "name"] }, { environment: "production" }, { host: "user@host" }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", targets: [{ ...target, ...bad }], route: { mode: "direct" } });
    await expect(readDatabaseCatalog(binding)).rejects.toThrow();
  }
  for (const bad of [{ state: "success" }, { target }, { dispatchId: "test#1" }, { expiresAtMs: 170000 }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ state: "ready", operationId, dispatchId: binding.dispatchId,
      startedAtMs: 10, updatedAtMs: 11, expiresAtMs: 90010, ...bad }] });
    await expect(readDatabaseHistory(binding)).rejects.toThrow();
  }
});

it.each(["reading", "ready"])("restores a %s receipt and cancels by operation ID, keeping cancellation distinct from completion", async (state) => {
  let status = state;
  const now = Date.now();
  invoke.mockImplementation((cmd, args) => {
    if (cmd === command) {
      if (args.request.command.type === "history") return { ...binding, status: "history", items: [
        { operationId, dispatchId: binding.dispatchId, state: status, startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 90000 },
      ] };
      if (args.request.command.type === "cancel") {
        status = state === "reading" ? "cancelling" : "revoked";
        return { ...binding, operationId, status };
      }
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-db-cancel"));
  await waitFor(() => expect(screen.queryByTestId("fleet-db-cancel")).toBeNull());
  expect(el("history")).toHaveTextContent(state === "reading" ? "Waiting for the database" : "Access ended");
  expect(db("cancel")[0][1]).toEqual({ request: { ...binding, command: { type: "cancel", operationId } } });
  expect(db("start")).toHaveLength(0);
  expect(el("history")).not.toHaveTextContent("metadata.invalid");
});

it("refuses unsupported combinations, fallback to legacy planning, and unsupported proxy routes", () => {
  const context = { windowLabel: "main", capabilities: ["run.plan", "db.postgres"], ptyPresets: [], acpV2Peer: null };
  const input = { requestPostgres: true, leadAgent: "Codex", objective: "test", projectId: "repo", baseRef: "main" };
  expect(planScope(input, context)).toEqual(["worktree:read", databaseAction]);
  for (const bad of [{ allowWrite: true }, { requestModel: true }, { requestRedisVersion: true },
    { leadAgent: "Taomni Built-in" }, { ptyPeerRef: "other" }, { delegateBudget: { turnNano: "2", limitNano: "7" } }]) {
    expect(planScope({ ...input, ...bad }, context)).toBeNull();
  }
  expect(planScope(input, { ...context, windowLabel: "detached" })).toBeNull();
  expect(planScope(input, { ...context, capabilities: ["db.postgres"] })).toBeNull();
  for (const url of ["http://u:p@x", "https://x", "http://host/../", "socks5://x", "http://host?token=secret", "http://:0"]) {
    expect(validDatabaseRoute({ mode: "custom", url })).toBe(false);
  }
  expect(validDatabaseRoute({ mode: "custom", url: "socks5h://[::1]:1080" })).toBe(true);
});
