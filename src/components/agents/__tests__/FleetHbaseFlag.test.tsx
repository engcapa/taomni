import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, redisFlagAction, hbaseAction, redisKeysAction, readDatabaseCatalog, reviewDatabase,
} from "../../../lib/orchestration/databaseSession";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import {
  hbaseFixture as target,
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

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=hbase-flag");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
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
  expect(id("db-session")).toHaveTextContent("HBase status flag");
  expect(id("db-route-app")).toBeChecked();
  expect(id("db-selection")).toHaveTextContent("qa:rollout/builds/config:active");
}

it("requires a dedicated plan and preserves the exact HBase scope through explicit owner approval", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check only the approved flag");
  fireEvent.click(id("request-redis-keys"));
  expect(id("request-hbase-flag")).toBeDisabled();
  fireEvent.click(id("request-redis-keys"));
  fireEvent.click(id("request-hbase-flag"));
  for (const field of ["request-redis-keys", "request-redis-flag", "request-redis-counters", "request-redis-version", "new-run-scope"]) {
    expect(id(field)).toBeDisabled();
  }
  expect(id("plan-scope")).toHaveTextContent(hbaseAction);
  fireEvent.click(id("new-run-submit"));
  const check = await screen.findByTestId("fleet-approve-hbase-flag");
  expect(screen.getByText(/latest boolean in a named HBase cell/)).toHaveTextContent("cannot choose a row");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const other of [redisFlagAction, redisKeysAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", other])).toBe(false);
  }
  fireEvent.click(check);
  fireEvent.click(id("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", hbaseAction]));
  expect(calls("start")).toHaveLength(0);
});

it("matches the approved cell, authentication target and route and does not expose a value in the desktop receipt", async () => {
  await choose();
  fireEvent.click(id("db-review"));
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(id("hbase-cell")).toHaveTextContent("qa:rollout/builds/config:active");
  expect(id("hbase-digest")).toHaveTextContent(target.scopeSha256);
  for (const fragment of ["worker_ro@reader.example.test:8443", target.hbase.serviceId,
    target.scopeSha256, "TLS SHA-256 " + target.hbase.certificateSha256,
    "CA SHA-256 " + target.hbase.rootSha256, "qa:rollout/builds/config:active"]) {
    expect(id("db-selection")).toHaveTextContent(fragment);
    expect(message).toHaveTextContent(fragment);
  }
  expect(message).toHaveTextContent("Read the latest boolean");
  expect(message).toHaveTextContent("collect the value once");
  expect(message).toHaveTextContent("90 seconds");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("db-review")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("HBase 状态开关");
  fireEvent.click(id("db-route-direct"));
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("保险库中的读取令牌");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("无法核实操作结果"));
  expect(calls("review")[1][1].request.command).toEqual({ type: "review", route: { mode: "direct" }, targetRef: target.targetRef });
  expect(calls("start")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-db-selection")).toBeNull();
  expect(id("db-history")).not.toHaveTextContent("rollout");
  expect(id("db-list")).toBeDisabled();
  fireEvent.click(id("db-refresh"));
  await waitFor(() => expect(id("db-list")).toBeEnabled());
});

it.each(["epoch", "role", "scope"])("withdraws a pending HBase read after a change of %s", async (reason) => {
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

it("rejects a changed cell, server, fingerprint or scope at the catalog and final review", async () => {
  for (const action of [redisFlagAction, redisKeysAction] as const) {
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  const selected = (await readDatabaseCatalog(binding, hbaseAction)).targets[0];
  const hbase = target.hbase;
  for (const patch of [
    { row: "another" }, { qualifier: "*" }, { namespace: "hbase" }, { table: "other" },
    { serviceId: "0".repeat(32) }, { raw: "unexpected" }, { family: "config:active" },
    { certificateSha256: "0".repeat(64) }, { rootSha256: "abc" },
  ]) {
    const other = { ...target, hbase: { ...hbase, ...patch } };
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [other] });
    await expect(readDatabaseCatalog(binding, hbaseAction)).rejects.toThrow();
  }
  for (const patch of [
    { principal: "admin" }, { scopeSha256: "d".repeat(64) }, { environment: "development" }, { redis: {} },
  ]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "catalog", route, targets: [{ ...target, ...patch }] });
    await expect(readDatabaseCatalog(binding, hbaseAction)).rejects.toThrow();
  }
  for (const patch of [
    { hbase: { ...hbase, certificateSha256: "d".repeat(64) } }, { hbase: { ...hbase, rootSha256: "e".repeat(64) } },
    { hbase: { ...hbase, row: "other" } }, { scopeSha256: "f".repeat(64) }, { host: "other.example.test" },
    { port: 8080 }, { uri: "http://example.test" }, { environment: "production" },
  ]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "review", route, expiresAtMs: Date.now() + 30000,
      review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252", target: { ...target, ...patch } });
    await expect(reviewDatabase(binding, selected, route)).rejects.toThrow();
  }
  await expect(reviewDatabase(binding, { ...target, scopeSha256: "d".repeat(64) }, route)).rejects.toThrow();
  expect(calls("review")).toHaveLength(8);
  expect(calls("start")).toHaveLength(0);
});

it("denies mixed scopes and does not infer access from another reader or window", () => {
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [],
    capabilities: databaseCapabilities(["run.plan", "redis.flag"], "main", { hbaseFlag: true }) };
  const plan: RunPlan = { requestHbaseFlag: true, objective: "review", projectId: "repo", baseRef: "main", leadAgent: "Codex" };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", hbaseAction]);
  for (const patch of [{ requestRedisVersion: true }, { requestMysql: true }, { allowWrite: true },
    { redisProjection: "boolean" as const }, { redisProjection: "counters" as const }, { requestHbaseFlag: false }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
  for (const window of ["main", "other"]) {
    const capabilities = databaseCapabilities(["run.plan", "hbase.flag"], window,
      { redisFlag: true, redisKeys: true, hbaseFlag: window === "other" });
    expect(planScope(plan, { ...ctx, capabilities })).toBeNull();
  }
});

it("withdraws the selector when a slow digest finishes after relock", async () => {
  await open();
  let resume!: () => void;
  const pending = new Promise<void>((resolve) => { resume = resolve; });
  const digest = crypto.subtle.digest.bind(crypto.subtle);
  const verify = vi.spyOn(crypto.subtle, "digest").mockImplementationOnce(async (name, data) => {
    await pending;
    return digest(name, data);
  });
  try {
    fireEvent.click(id("db-list"));
    await waitFor(() => expect(verify).toHaveBeenCalled());
    act(() => vault.setState({ state: "locked", securityEpoch: 55 }));
    await act(async () => { resume(); await verify.mock.results[0].value; });
    expect(screen.queryByTestId("fleet-db-target")).toBeNull();
    expect(calls("review")).toHaveLength(0);
  } finally {
    resume();
    verify.mockRestore();
  }
});

async function setupReader() {
  window.history.replaceState({}, "", "/?fleetFixture=hbase-flag&bindReader=1");
  await choose();
  fireEvent.click(id("db-review"));
  const dialog = await screen.findByTestId("fleet-hbase-setup");
  expect(dialog).toHaveTextContent("qa:rollout/builds/config:active");
  expect(dialog).toHaveTextContent(target.hbase.certificateSha256);
  expect(dialog).toHaveTextContent(target.scopeSha256);
  expect(dialog).toHaveTextContent(target.targetRef.slice(0, 16));
  expect(id("hbase-token")).toHaveAttribute("type", "password");
  expect(id("hbase-token")).toHaveAttribute("autocomplete", "new-password");
  expect(id("hbase-bind")).toBeDisabled();
  await waitFor(() => expect(id("hbase-token")).toHaveFocus());
}

it("binds a missing Vault token once and requires a second independent read decision", async () => {
  await setupReader();
  const secret = "test-only_".repeat(6);
  for (const invalid of ["x", secret + " ", "z".repeat(129), "x".repeat(50) + "="]) {
    change("hbase-token", invalid);
    expect(id("hbase-bind")).toBeDisabled();
    expect(id("hbase-format")).toHaveTextContent("43 to 128");
  }
  change("hbase-token", secret);
  expect(id("hbase-bind")).toBeEnabled();
  expect(id("hbase-setup")).not.toHaveTextContent(secret);
  fireEvent.keyDown(id("hbase-token"), { key: "Enter", isComposing: true });
  expect(calls("bindHbaseReader")).toHaveLength(0);
  fireEvent.keyDown(id("hbase-token"), { key: "Enter", repeat: true });
  fireEvent.keyDown(id("hbase-token"), { key: "Enter", keyCode: 229 });
  expect(calls("bindHbaseReader")).toHaveLength(0);
  fireEvent.keyDown(id("hbase-token"), { key: "Enter" });
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("Token saved"));
  expect(calls("bindHbaseReader")).toHaveLength(1);
  expect(calls("bindHbaseReader")[0][1].request.command).toEqual({ type: "bindHbaseReader", confirmed: true,
    token: secret, targetRef: target.targetRef, review: "430bd130-fa2f-4561-8e1f-a4bdc35f1252" });
  expect(calls("start")).toHaveLength(0);
  await waitFor(() => expect(id("db-review")).toHaveFocus());
  expect(id("db-session")).not.toHaveTextContent(secret);
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("latest boolean");
  expect(screen.queryByTestId("fleet-hbase-token")).toBeNull();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(calls("dismiss")).toHaveLength(1));
  expect(calls("start")).toHaveLength(0);
});

it("drops an unsaved token on dismissal or a change of Vault epoch", async () => {
  await setupReader();
  const secret = "z".repeat(43);
  change("hbase-token", secret);
  fireEvent.keyDown(id("hbase-token"), { key: "Escape", keyCode: 229 });
  expect(id("hbase-bind")).toBeEnabled();
  fireEvent.keyDown(id("hbase-token"), { key: "Escape" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Discard");
  expect(screen.getByTestId("confirm-dialog-message")).not.toHaveTextContent(secret);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(id("hbase-token")).toHaveValue(secret);
  await waitFor(() => expect(id("hbase-token")).toHaveFocus());
  fireEvent.click(id("hbase-dismiss"));
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("Review dismissed"));
  await waitFor(() => expect(id("db-review")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  fireEvent.click(id("db-review"));
  expect(await screen.findByTestId("fleet-hbase-setup")).toHaveTextContent("请勿填写 HBase 登录密码");
  expect(id("hbase-token")).toHaveValue("");
  change("hbase-token", secret);
  act(() => vault.setState({ state: "locked", securityEpoch: 91 }));
  await waitFor(() => expect(screen.queryByTestId("fleet-hbase-setup")).toBeNull());
  expect(calls("bindHbaseReader")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it("does not infer a reader binding from a mismatched or extended receipt", async () => {
  await setupReader();
  const secret = "u".repeat(48);
  change("hbase-token", secret);
  invoke.mockImplementationOnce((_, { request }) => ({
    ...binding, status: "readerBound", review: request.command.review, targetRef: "2".repeat(64), extra: secret,
  }));
  fireEvent.click(id("hbase-bind"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("Could not confirm token storage"));
  expect(screen.queryByTestId("fleet-hbase-token")).toBeNull();
  expect(id("db-list")).toBeDisabled();
  expect(id("db-session")).not.toHaveTextContent(secret);
  expect(calls("bindHbaseReader")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});
