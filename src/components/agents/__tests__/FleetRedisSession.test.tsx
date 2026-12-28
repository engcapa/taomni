import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, readDatabaseCatalog, redisKeysAction, redisFlagAction,
} from "../../../lib/orchestration/databaseSession";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { redisFixtureTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-" + key);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const url = window.location.href;
const locale = getLocale();

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=redis-session");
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

async function open(flag: boolean) {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(flag ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
}

it.each([true, false])("shows only the selected Redis projection and one reviewed server, flag=%s", async (flag) => {
  await open(flag);
  expect(id("db-session")).toHaveTextContent(flag ? "Redis boolean flag" : "Redis key existence");
  fireEvent.click(id("db-list"));
  await screen.findByTestId("fleet-db-target");
  change("db-target", redisFixtureTarget(flag).targetRef);
  expect(id("db-selection")).toHaveTextContent("flag_reader@flags.invalid:6379/0");
  expect(id("db-selection")).toHaveTextContent("a".repeat(40));
  expect(id("db-selection")).toHaveTextContent("qa_flags:review");
  if (flag) expect(id("db-selection")).not.toHaveTextContent("unused");
  else expect(id("db-selection")).toHaveTextContent("qa_flags:unused");
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent(flag ? "its boolean value" : "No values will be returned");
  expect(message).not.toHaveTextContent("column");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await screen.findByTestId("fleet-db-notice");
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command?.type === "start")).toBe(false);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent(flag ? "Redis 布尔开关" : "Redis 键存在性");
});

it.each(["keys", "flag"])("cannot turn a %s approval into a different Redis operation", async (mode) => {
  await open(false);
  const other = mode === "keys" ? "flag" : "keys";
  const action = mode === "keys" ? redisKeysAction : redisFlagAction;
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check the test configuration");
  fireEvent.click(id("request-redis-" + mode));
  expect(id("request-redis-" + other)).toBeDisabled();
  expect(id("request-redis-version")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(action);
  fireEvent.click(id("new-run-submit"));
  const decision = await screen.findByTestId("fleet-approve-redis-" + mode);
  expect(screen.queryByTestId("fleet-approve-redis-" + other)).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(decision);
  expect(id("plan-approve")).toBeEnabled();
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", action]));
});

it("rejects an out-of-scope key, changed database, wrong server or another projection", async () => {
  const target = redisFixtureTarget(false);
  for (const patch of [{ keys: ["*"] }, { keys: ["x", "x"] }, { runId: "x".repeat(40) }, { databaseIndex: 1 },
    { keys: Array.from({ length: 17 }, (_, i) => "key" + i) }, { projection: "boolean" }, { serverVersion: "6.2.3" },
    { passwordRef: "vault:wrong" }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route: { mode: "direct" },
      targets: [{ ...target, redis: { ...target.redis, ...patch } }] });
    await expect(readDatabaseCatalog(binding, redisKeysAction)).rejects.toThrow();
  }
  await expect(readDatabaseCatalog(binding, redisFlagAction)).rejects.toThrow();
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "redis.flag"], "main", { redisKeys: true }) };
  const plan = { objective: "check", projectId: "p", baseRef: "main", leadAgent: "Codex", redisProjection: "keys" as const };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", redisKeysAction]);
  expect(planScope({ ...plan, redisProjection: "boolean" }, ctx)).toBeNull();
  for (const patch of [{ requestRedisVersion: true }, { requestMysql: true }, { allowWrite: true }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
});
