import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, redisFlagAction, redisCountersAction, redisKeysAction, readDatabaseCatalog, reviewDatabase,
} from "../../../lib/orchestration/databaseSession";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import {
  redisCountersFixture as target,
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
  window.history.replaceState({}, "", "/?fleetFixture=redis-counters");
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
  expect(id("db-session")).toHaveTextContent("Redis counters");
  expect(id("db-route-app")).toBeChecked();
  expect(id("db-selection")).toHaveTextContent("qa_counts:debt, qa_counts:total");
}

it("requires a dedicated plan and preserves the exact counter scope through explicit owner approval", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check only the approved counters");
  fireEvent.click(id("request-redis-keys"));
  expect(id("request-redis-counters")).toBeDisabled();
  fireEvent.click(id("request-redis-keys"));
  fireEvent.click(id("request-redis-counters"));
  for (const field of ["request-redis-keys", "request-redis-flag", "request-redis-version", "new-run-scope"]) {
    expect(id(field)).toBeDisabled();
  }
  expect(id("plan-scope")).toHaveTextContent(redisCountersAction);
  fireEvent.click(id("new-run-submit"));
  const check = await screen.findByTestId("fleet-approve-redis-counters");
  expect(screen.getByText(/exact signed 64-bit integers/)).toHaveTextContent("missing or invalid");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const other of [redisFlagAction, redisKeysAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", other])).toBe(false);
  }
  fireEvent.click(check);
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", redisCountersAction]));
  expect(calls("start")).toHaveLength(0);
});

it("matches the personal key list, authentication target and route and does not expose a value in the desktop receipt", async () => {
  await choose();
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const fragment of ["counter_reader@metrics.invalid:6379/0", target.redis.runId, "Redis 7.0.15",
    "CA SHA-256 " + target.redis.rootSha256, "qa_counts:debt, qa_counts:total"]) {
    expect(id("db-selection")).toHaveTextContent(fragment);
    expect(message).toHaveTextContent(fragment);
  }
  expect(message).toHaveTextContent("Reads are sequential");
  expect(message).toHaveTextContent("the worker receives nothing");
  expect(message).toHaveTextContent("90 seconds");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("db-review")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("Redis 计数器");
  fireEvent.click(id("db-route-direct"));
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("任一计数器缺失或无效，整组都不交付");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("无法核实操作结果"));
  expect(calls("review")[1][1].request.command).toEqual({ type: "review", route: { mode: "direct" }, targetRef: target.targetRef });
  expect(calls("start")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-db-selection")).toBeNull();
  expect(id("db-history")).not.toHaveTextContent("qa_counts");
  expect(id("db-list")).toBeDisabled();
  fireEvent.click(id("db-refresh"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
});

it.each(["epoch", "role", "scope"])("withdraws reviewed counters after a change of %s", async (reason) => {
  await choose();
  fireEvent.click(id("db-review"));
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (reason === "epoch") vault.setState({ state: "locked", securityEpoch: 31 });
    if (reason === "role") fleet.setState({ capabilities: ["run.plan", "redis.flag"] });
    if (reason === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((task) => ({
      ...task, requestedScope: ["worktree:read", redisKeysAction],
    })) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(screen.queryByTestId("fleet-db-selection")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("rejects substituted projections, extra fields, duplicate keys and a reordered review on the same target", async () => {
  for (const action of [redisFlagAction, redisKeysAction] as const) {
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  const selected = (await readDatabaseCatalog(binding, redisCountersAction)).targets[0];
  for (const patch of [
    { projection: "keys" }, { projection: "boolean", keys: ["qa_counts:debt"] }, { keys: [] },
    { keys: ["qa_counts:*"] }, { keys: ["qa_counts:debt", "qa_counts:debt"] },
    { databaseIndex: 1 }, { raw: "private" }, { keys: Array.from({ length: 17 }, (_, i) => "counter:" + i) },
  ]) {
    const other = { ...target, redis: { ...target.redis, ...patch } };
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [other] });
    await expect(readDatabaseCatalog(binding, redisCountersAction)).rejects.toThrow();
  }
  for (const patch of [
    { keys: [...target.redis.keys].reverse() }, { projection: "keys" },
    { keys: ["qa_counts:total"] }, { runId: "b".repeat(40) }, { rootSha256: "e".repeat(64) },
  ]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", route, expiresAtMs: Date.now() + 30000,
      review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", target: { ...target, redis: { ...target.redis, ...patch } } });
    await expect(reviewDatabase(binding, selected, route)).rejects.toThrow();
  }
});

it("does not infer counter permissions from the Redis version, boolean or existence workflows", () => {
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "redis.flag"], "main", { redisCounters: true }) };
  const plan: RunPlan = { redisProjection: "counters", objective: "review", projectId: "repo", baseRef: "main", leadAgent: "Codex" };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", redisCountersAction]);
  for (const patch of [{ requestRedisVersion: true }, { requestMysql: true }, { allowWrite: true },
    { redisProjection: "boolean" as const }, { redisProjection: "keys" as const }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
  for (const window of ["main", "other"]) {
    const capabilities = databaseCapabilities(["run.plan", "redis.counters"], window,
      { redisFlag: true, redisKeys: true, redisCounters: window === "other" });
    expect(planScope(plan, { ...ctx, capabilities })).toBeNull();
  }
});
