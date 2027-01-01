import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  redisKeysAction, redisCountersAction, redisFlagAction, redisHashAction, redisSetAction, redisScoresAction,
} from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { scoreFixture as example } from "../../../stubs/commands/orchestrationRedisScores";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalLocale = getLocale();
const originalUrl = location.href;
const item = (name: string) => screen.getByTestId("fleet-" + name);
const control = (name: string) => item("redis-scores-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-redis-scores-" + name);
const press = (name: string) => fireEvent.click(control(name));
const change = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const endpoint = "orchestration_database_session";
const calls = (kind: string) => invoke.mock.calls.filter(([name, args]) =>
  name === endpoint && args.request.command.type === kind).map(([, args]) => args.request.command);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  setLocale(originalLocale);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", originalUrl);
});

async function open(extra = "", pending = false) {
  window.history.replaceState({}, "", "/?fleetFixture=redis-public-scores" + extra);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(pending ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  await waitFor(() => expect(control(pending ? "cancel" : "list")).toBeEnabled());
}

async function select() {
  press("list");
  expect(await screen.findByTestId("fleet-db-target")).toHaveFocus();
  expect(control("review")).toBeDisabled();
  change("db-target", example.targetRef);
  expect(control("review")).toBeEnabled();
}

async function review() {
  press("review");
  await screen.findByTestId("fleet-redis-scores-recipient");
  expect(control("dismiss")).toHaveFocus();
  for (const field of ["role", "projection", "member"]) expect(control(field)).not.toBeChecked();
  expect(control("start")).toBeDisabled();
}

async function prepare() {
  await open();
  await select();
  await review();
}

function authorize() {
  for (let i = 0; i < 3; i++) {
    if (i) press("next");
    expect(control("member")).not.toBeChecked();
    press("member");
    expect(control("start")).toBeDisabled();
  }
  press("role");
  expect(control("start")).toBeDisabled();
  press("projection");
  expect(control("start")).toBeEnabled();
}

it("plans only sorted-set scores, with separate approval and no prior Redis action", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Review public build scores");
  expect(screen.queryByTestId("fleet-request-redis-set-members")).toBeNull();
  expect(screen.queryByTestId("fleet-request-redis-hash-flags")).toBeNull();
  fireEvent.click(item("request-redis-public-scores"));
  expect(item("request-redis-version")).toBeDisabled();
  expect(item("new-run-scope")).toBeDisabled();
  expect(item("plan-scope")).toHaveTextContent(redisScoresAction);
  fireEvent.click(item("new-run-submit"));
  const approve = await screen.findByTestId("fleet-approve-redis-public-scores");
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(item("plan-approve")).toBeDisabled();
  for (const other of [redisFlagAction, redisKeysAction, redisCountersAction, redisHashAction, redisSetAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", other])).toBe(false);
  }
  fireEvent.click(approve);
  fireEvent.click(item("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", redisScoresAction]));
  expect(calls("start")).toHaveLength(0);
});

it("shows the pinned identity and mappings twice with a specific receiver before any request", async () => {
  await open();
  await select();
  for (const step of ["list", "review"]) {
    if (step === "review") await review();
    for (const value of [example.id, example.host, example.redis.runId, example.redis.rootSha256, example.principal,
      example.redis.keys[0], example.redis.serverVersion, example.targetRef]) {
      expect(control("identity")).toHaveTextContent(value);
    }
    expect(control("pairs")).toHaveTextContent("1. linux_fast → cedar");
    expect(control("pairs")).toHaveTextContent("3. win_preview → elm");
  }
  expect(control("recipient")).toHaveTextContent("T-141");
  expect(control("recipient")).toHaveTextContent("disp-141");
  expect(calls("review")).toEqual([{ type: "review", route: { mode: "settings" },
    targetRef: example.targetRef, scoreOwner: fleet.getState().subscriptionId }]);
  expect(calls("start")).toHaveLength(0);
});

it("requires each member and invalidates final decisions after a member is unchecked", async () => {
  await prepare();
  expect(control("previous")).toBeDisabled();
  press("role");
  press("projection");
  expect(control("start")).toBeDisabled();
  authorize();
  expect(control("next")).toBeDisabled();
  expect(control("progress")).toHaveTextContent("3 approved");
  press("previous");
  expect(control("member")).toBeChecked();
  press("member");
  expect(control("progress")).toHaveTextContent("2 approved");
  for (const name of ["role", "projection"]) expect(control(name)).not.toBeChecked();
  press("member");
  expect(control("start")).toBeDisabled();
  press("projection");
  press("role");
  expect(control("start")).toBeEnabled();
});

it("keeps the original decision evidence on reply loss and reconciles history without a second start", async () => {
  await prepare();
  authorize();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("outcome is unknown"));
  expect(control("refresh")).toHaveFocus();
  expect(control("list")).toBeDisabled();
  expect(calls("start")).toEqual([{
    type: "start", review: expect.any(String), confirmed: true,
    acknowledgePublicScores: {
      key: example.redis.keys[0], targetRef: example.targetRef, scoreOwner: fleet.getState().subscriptionId,
      confirmed: true, aliasesOnly: true, allScoresPublic: true, members: example.redis.publicScores.members,
    },
  }]);
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Redis may have received"));
  expect(calls("start")).toHaveLength(1);
  for (const value of ["cedar", "linux_fast", example.redis.keys[0], example.targetRef]) {
    expect(control("history")).not.toHaveTextContent(value);
  }
});

it("discards a reordered preview without exposing consent or starting a read", async () => {
  await open("&scoreDrift=1");
  await select();
  press("review");
  await waitFor(() => expect(control("notice")).toHaveTextContent("could not be verified"));
  expect(absent("recipient")).toBeNull();
  expect(absent("member")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("preserves IME typing, restores focus on dismissal and opens a new unchecked review on route change", async () => {
  await prepare();
  authorize();
  fireEvent.keyDown(control("dismiss"), { key: "Escape", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(control("dismiss"), { key: "Escape", repeat: true });
  expect(control("start")).toBeEnabled();
  fireEvent.keyDown(control("dismiss"), { key: "Escape" });
  await waitFor(() => expect(control("list")).toHaveFocus());
  expect(calls("dismiss")).toHaveLength(1);
  await select();
  fireEvent.click(item("db-route-direct"));
  await review();
  expect(calls("review")[1].route).toEqual({ mode: "direct" });
  press("dismiss");
  await waitFor(() => expect(calls("dismiss")).toHaveLength(2));
  expect(calls("start")).toHaveLength(0);
});

it("discards the original late response only and keeps the replacement closed", async () => {
  await open();
  await select();
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === endpoint && args.request.command.type === "review") await gate;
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

it("clears even batched subscriber, task, lease, Vault, run and permission replacement", async () => {
  await open();
  for (const cause of ["subscriber", "permission", "dispatch", "slot", "task", "run", "vault", "window", "view"]) {
    await select();
    await review();
    authorize();
    const before = fleet.getState();
    const secure = vault.getState();
    act(() => {
      if (cause === "subscriber") fleet.setState({ subscriptionId: "replacement" });
      if (cause === "permission") fleet.setState({ capabilities: ["run.plan", "redis.setMembers"] });
      if (cause === "run") fleet.setState({ runs: before.runs.map((run) => ({ ...run, state: "frozen" as const })) });
      if (cause === "vault") vault.setState({ transitionPending: true });
      if (cause === "window") fleet.setState({ windowLabel: "other" });
      if (cause === "view") fleet.setState({ selectedTaskId: "T-142" });
      if (cause === "dispatch" || cause === "slot" || cause === "task") {
        const patch = cause === "dispatch" ? { activeDispatchId: "other" } : cause === "slot" ? { slotHeld: false } : { revision: "99" };
        fleet.setState({ tasks: before.tasks.map((task) => task.id === "T-141" ? { ...task, ...patch } : task) });
      }
      vault.setState(secure, true);
      fleet.setState(before, true);
    });
    await waitFor(() => expect(absent("role")).toBeNull());
    await waitFor(() => expect(control("list")).toBeEnabled());
  }
  expect(calls("start")).toHaveLength(0);
}, 15000);

it("withdraws the original pending result without exposing aliases or requesting another read", async () => {
  await open("&scoreReady=1", true);
  expect(control("history")).toHaveTextContent("Scores ready");
  expect(control("list")).toBeDisabled();
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended before release"));
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "5c594f33-5e21-4af0-a146-c1df33163bf9" }]);
  expect(absent("cancel")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("shows the uncertainty after stopping a request in flight", async () => {
  await open("", true);
  expect(control("history")).toHaveTextContent("reading the approved scores");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Redis may have received"));
  expect(calls("cancel")).toHaveLength(1);
  expect(absent("cancel")).toBeNull();
});

it("shows Chinese source, recipient, release and score controls", async () => {
  setLocale("zh-CN");
  await prepare();
  expect(control("identity")).toHaveTextContent("0 号库中的有序集合");
  expect(control("recipient")).toHaveTextContent("领取一次分数");
  expect(control("progress")).toHaveTextContent("已同意 0 项");
  press("member");
  expect(control("progress")).toHaveTextContent("已同意 1 项");
  expect(control("start")).toBeDisabled();
});

it("retires an overdue Redis result despite a stalled poll and ignores its late ready reply", async () => {
  await open("&scoreReady=1&scoreLateHistory=1");
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  await act(async () => { fireEvent.click(item("task-item-T-142")); });
  expect(control("history")).toHaveTextContent("Scores ready");
  act(() => setLocale("zh-CN"));
  await act(async () => { await vi.advanceTimersByTimeAsync(4100); });
  expect(calls("history")).toHaveLength(3);
  expect(control("notice")).toHaveTextContent("领取期限已过");
  expect(absent("cancel")).toBeNull();
  expect(control("history")).not.toHaveTextContent("分数已就绪");
  expect(control("history")).not.toHaveTextContent("未在有效期内领取");
  expect(control("list")).toBeDisabled();
  act(() => setLocale("en"));
  expect(control("notice")).toHaveTextContent("The collection window has ended");
  await act(async () => { press("refresh"); });
  expect(control("history")).toHaveTextContent("Expired before collection");
  await act(async () => { await vi.advanceTimersByTimeAsync(10000); });
  expect(control("list")).toBeEnabled();
  expect(control("history")).toHaveTextContent("Expired before collection");
  expect(control("history")).not.toHaveTextContent("Scores ready");
  expect(absent("cancel")).toBeNull();
  expect(calls("cancel")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it.each(["subscriber", "vault"])("ignores an earlier Redis response after the %s changes and returns in one batch", async (cause) => {
  await open("&scoreReady=1", true);
  const reads = calls("history").length;
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (name, args) => {
    const prior = await invokeOrchestration<{ items: { state: string }[] }>(name, args);
    await held;
    prior.items[0].state = "consumed";
    return prior;
  });
  press("refresh");
  const before = fleet.getState();
  const secure = vault.getState();
  await act(async () => {
    if (cause === "subscriber") fleet.setState({ subscriptionId: "other-subscriber" });
    else vault.setState({ transitionPending: true });
    fleet.setState(before, true);
    vault.setState(secure, true);
  });
  await act(async () => release());
  expect(calls("history")).toHaveLength(reads + 2);
  expect(control("history")).toHaveTextContent("Scores ready");
  expect(control("history")).not.toHaveTextContent("Score access used");
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  expect(calls("start")).toHaveLength(0);
  expect(calls("cancel")).toHaveLength(0);
});
