import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { redisCountersAction, redisFlagAction, redisSetAction, redisHashAction, redisKeysAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { setFixture as target } from "../../../stubs/commands/orchestrationRedisSet";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const url = window.location.href;
const id = (name: string) => screen.getByTestId("fleet-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_database_session" && args.request.command.type === type).map(([, args]) => args.request.command);
const names = () => within(id("redis-set-members")).getAllByRole("checkbox");
const consent = () => id("redis-set-consent");

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(query = "", second = false) {
  window.history.replaceState({}, "", "/?fleetFixture=redis-set-members" + query);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  await waitFor(() => expect(id(second ? "db-cancel" : "db-list")).toBeEnabled());
}

async function load(query = "") {
  await open(query);
  click("db-list");
  await screen.findByTestId("fleet-db-target");
  change("db-target", target.targetRef);
  expect(id("db-session")).toHaveTextContent("Public Redis set membership");
  expect(id("db-selection")).toHaveTextContent("public_set:shipping");
  expect(id("db-route-app")).toBeChecked();
  expect(id("redis-set-hint")).toHaveTextContent("whole key");
  expect(names()).toHaveLength(3);
  expect(consent()).toBeDisabled();
  expect(id("db-review")).toBeDisabled();
}

function selectMembers() {
  const [first, second, last] = names();
  expect([first, second, last].map((field) => (field as HTMLInputElement).value)).toEqual(["standard", "express", "pickup"]);
  fireEvent.click(last);
  expect(consent()).toBeDisabled();
  fireEvent.click(second);
  expect(consent()).toBeDisabled();
  fireEvent.click(first);
  expect(consent()).toBeEnabled();
  expect(id("db-review")).toBeDisabled();
  fireEvent.click(consent());
  expect(id("db-review")).toBeEnabled();
}

it("keeps the set permission distinct from hash fields, counters, keys and guarded local checks", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check the public shipping options");
  expect(absent("request-redis-flag")).toBeNull();
  expect(absent("request-redis-counters")).toBeNull();
  expect(absent("request-redis-hash-flags")).toBeNull();
  click("request-redis-set-members");
  expect(id("request-redis-version")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(redisSetAction);
  click("new-run-submit");
  const approve = await screen.findByTestId("fleet-approve-redis-set-members");
  expect(screen.getByText(/up to eight public membership checks/)).toHaveTextContent("approve each name and connection");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const old of [redisFlagAction, redisKeysAction, redisCountersAction, redisHashAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approve);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", redisSetAction]));
  expect(calls("start")).toHaveLength(0);
});

it("resets each approval on edits, route changes, target changes and dismissal and keeps canonical order", async () => {
  await load();
  expect(id("db-history")).toHaveTextContent("No membership results were shared");
  expect(id("db-history")).toHaveTextContent("Check the dedicated Redis reader");
  selectMembers();
  fireEvent.click(names()[0]);
  expect(consent()).not.toBeChecked();
  expect(consent()).toBeDisabled();
  fireEvent.click(names()[0]);
  expect(consent()).not.toBeChecked();
  fireEvent.click(consent());
  click("db-route-direct");
  expect(names()[1]).not.toBeChecked();
  expect(consent()).toBeDisabled();
  selectMembers();
  change("db-target", "");
  expect(absent("redis-set-members")).toBeNull();
  change("db-target", target.targetRef);
  selectMembers();
  click("db-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  const current = fleet.getState().tasks.find((t) => t.id === "T-141")!;
  for (const fragment of [current.runId, current.id, current.agentId, "disp-141", "standard, express, pickup",
    target.redis.keys[0], target.redis.runId, target.targetRef, target.redis.rootSha256,
    "set_reader@methods.invalid:6379/0", "90 seconds", "blocks the whole result"]) {
    expect(message).toHaveTextContent(fragment);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(names()[0]).toHaveFocus());
  expect(consent()).not.toBeChecked();
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(id("db-review")).toBeDisabled();
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("db-session")).toHaveTextContent("Redis 公开集合成员核对");
  selectMembers();
  click("db-review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("阻止整组交付");
  const owner = fleet.getState().subscriptionId;
  expect(calls("review")[1]).toEqual({ type: "review", targetRef: target.targetRef, setOwner: owner, route: { mode: "direct" } });
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("请求不会自动重发"));
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgePublicSet: {
    confirmed: true, allMembersPublic: true, setOwner: owner, targetRef: target.targetRef, key: target.redis.keys[0],
    members: ["standard", "express", "pickup"],
  } }]);
  expect(absent("db-selection")).toBeNull();
  expect(id("db-list")).toBeDisabled();
  click("db-refresh");
  await waitFor(() => expect(id("db-list")).toBeEnabled());
  expect(id("db-history")).toHaveTextContent("数据库未确认完成或取消");
  expect(calls("start")).toHaveLength(1);
  expect(id("db-history")).not.toHaveTextContent("pickup");
  expect(JSON.stringify(fleet.getState())).not.toContain("public_set:shipping");
});

it.each(["owner", "vault", "permission", "dispatch", "scope"])("withdraws a pending review on changes to %s", async (cause) => {
  await load();
  selectMembers();
  click("db-review");
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => {
    if (cause === "owner") fleet.setState({ subscriptionId: "new-owner" });
    if (cause === "vault") vault.setState({ transitionPending: true });
    if (cause === "permission") fleet.setState({ capabilities: ["run.plan", "redis.flag"] });
    if (cause === "dispatch" || cause === "scope") fleet.setState({ tasks: fleet.getState().tasks.map((task) =>
      cause === "dispatch" ? { ...task, activeDispatchId: "replacement" } : { ...task, requestedScope: ["worktree:read", redisFlagAction] }) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(absent("redis-set-members")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("rejects a reordered reply with the same target", async () => {
  await load("&setStale=1");
  selectMembers();
  click("db-review");
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("Could not verify"));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("discards a late reply from the previous subscriber", async () => {
  await load();
  let resume!: () => void;
  const blocked = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_database_session" && args.request.command.type === "review") await blocked;
    return invokeOrchestration(cmd, args);
  });
  selectMembers();
  click("db-review");
  await waitFor(() => expect(calls("review")).toHaveLength(1));
  act(() => fleet.setState({ subscriptionId: "new-owner" }));
  await act(async () => resume());
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(absent("redis-set-members")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it.each([["", "Cancel read", "did not confirm"], ["&setState=ready", "Withdraw result", "Access ended before release"]])(
  "withdraws only the original operation for %s and never infers a delivery", async (query, action, receipt) => {
    await open(query, true);
    if (query) expect(id("db-history")).toHaveTextContent("Ready for one pickup by the original worker");
    expect(id("db-cancel")).toHaveTextContent(action);
    click("db-cancel");
    await waitFor(() => expect(id("db-history")).toHaveTextContent(receipt));
    expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "4e35223e-9792-404f-b1a7-d53798d8261f" }]);
    expect(absent("db-cancel")).toBeNull();
    expect(calls("start")).toHaveLength(0);
    expect(id("db-history")).not.toHaveTextContent("pickup");
  });

it("rejects malformed private proxy routes, requires fresh member consent, and never falls back to direct", async () => {
  await load();
  selectMembers();
  click("db-route-manual");
  change("db-route-manual-url", "http://localhost:8888/extra");
  expect(id("db-review")).toBeDisabled();
  expect(consent()).toBeDisabled();
  expect(calls("review")).toHaveLength(0);
  change("db-route-manual-url", "socks5h://localhost:1080");
  selectMembers();
  click("db-review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("socks5h://localhost:1080");
  expect(calls("review")).toHaveLength(1);
  expect(calls("review")[0].route).toEqual({ mode: "custom", url: "socks5h://localhost:1080" });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(names()[0]).toHaveFocus());
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(names().every((checkbox) => !(checkbox as HTMLInputElement).checked)).toBe(true);
});

it("does not replace an operation from another task while an admission is still pending", async () => {
  await load();
  selectMembers();
  click("db-review");
  const confirm = await screen.findByTestId("confirm-dialog-confirm");
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_database_session" && args.request.command.type === "start") await gate;
    return invokeOrchestration(cmd, args);
  });
  fireEvent.click(confirm);
  await waitFor(() => expect(calls("start")).toHaveLength(1));
  fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  await waitFor(() => expect(id("db-cancel")).toBeEnabled());
  await act(async () => resume());
  expect(id("db-history")).toHaveTextContent("Checking the Redis target");
  expect(absent("db-notice")).toBeNull();
  expect(absent("redis-set-members")).toBeNull();
  expect(calls("start")).toHaveLength(1);
});

it.each(["return", "move"])("honors focus after a pending Redis dismissal when the owner chooses to %s", async (intent) => {
  await load();
  selectMembers();
  click("db-review");
  const cancel = await screen.findByTestId("confirm-dialog-cancel");
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_database_session" && args.request.command.type === "dismiss") await gate;
    return invokeOrchestration(cmd, args);
  });
  await act(async () => { fireEvent.click(cancel); });
  expect(calls("dismiss")).toHaveLength(1);
  expect(names()[0]).toBeDisabled();
  expect(id("db-review")).toBeDisabled();
  const other = screen.getByTestId("agents-dispatch-open");
  if (intent === "move") {
    other.focus();
    expect(other).toHaveFocus();
  }
  await act(async () => resume());
  expect(id("db-notice")).toHaveTextContent("No connection was opened");
  expect(names()[0]).toBeEnabled();
  expect(intent === "move" ? other : names()[0]).toHaveFocus();
  expect(calls("start")).toHaveLength(0);
  expect(consent()).not.toBeChecked();
});
