import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { redisCountersAction, redisFlagAction, redisHashAction, redisKeysAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { hashFixture as target } from "../../../stubs/commands/orchestrationRedisHash";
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
const names = () => within(id("redis-hash-fields")).getAllByRole("checkbox");
const consent = () => id("redis-hash-consent");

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
  window.history.replaceState({}, "", "/?fleetFixture=redis-hash-flags" + query);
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
  expect(id("db-session")).toHaveTextContent("Public Redis hash flags");
  expect(id("db-selection")).toHaveTextContent("public_flags:checkout");
  expect(id("db-route-app")).toBeChecked();
  expect(id("redis-hash-hint")).toHaveTextContent("whole hash");
  expect(names()).toHaveLength(2);
  expect(consent()).toBeDisabled();
  expect(id("db-review")).toBeDisabled();
}

function selectFields() {
  const [first, second] = names();
  fireEvent.click(second);
  expect(consent()).toBeDisabled();
  fireEvent.click(first);
  expect(consent()).toBeEnabled();
  expect(id("db-review")).toBeDisabled();
  fireEvent.click(consent());
  expect(id("db-review")).toBeEnabled();
}

it("keeps the read-only plan distinct from flags, counters, keys and the guarded local version check", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check the public checkout flags");
  expect(absent("request-redis-flag")).toBeNull();
  expect(absent("request-redis-counters")).toBeNull();
  click("request-redis-hash-flags");
  expect(id("request-redis-version")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(redisHashAction);
  click("new-run-submit");
  const approve = await screen.findByTestId("fleet-approve-redis-hash-flags");
  expect(screen.getByText(/up to eight public boolean fields/)).toHaveTextContent("separately before sharing");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const old of [redisFlagAction, redisKeysAction, redisCountersAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approve);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", redisHashAction]));
  expect(calls("start")).toHaveLength(0);
});

it("resets each approval on edits, route changes, target changes and dismissal and keeps canonical order", async () => {
  await load();
  expect(id("db-history")).toHaveTextContent("No flags were shared");
  expect(id("db-history")).toHaveTextContent("Check the dedicated Redis account");
  selectFields();
  fireEvent.click(names()[0]);
  expect(consent()).not.toBeChecked();
  expect(consent()).toBeDisabled();
  fireEvent.click(names()[0]);
  expect(consent()).not.toBeChecked();
  fireEvent.click(consent());
  click("db-route-direct");
  expect(names()[1]).not.toBeChecked();
  expect(consent()).toBeDisabled();
  selectFields();
  change("db-target", "");
  expect(absent("redis-hash-fields")).toBeNull();
  change("db-target", target.targetRef);
  selectFields();
  click("db-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  const current = fleet.getState().tasks.find((t) => t.id === "T-141")!;
  for (const fragment of [current.runId, current.id, current.agentId, "disp-141", "preview, new_cart",
    target.redis.keys[0], target.redis.runId, target.targetRef, target.redis.rootSha256,
    "hash_reader@flags.invalid:6379/0", "90 seconds", "the worker receives nothing"]) {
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
  expect(id("db-session")).toHaveTextContent("Redis 哈希公开开关");
  selectFields();
  click("db-review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("整组都不交付");
  const owner = fleet.getState().subscriptionId;
  expect(calls("review")[1]).toEqual({ type: "review", targetRef: target.targetRef, hashOwner: owner, route: { mode: "direct" } });
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("系统不会自动重试"));
  expect(calls("start")).toEqual([{ type: "start", review: expect.any(String), confirmed: true, acknowledgePublicHash: {
    confirmed: true, hashOwner: owner, targetRef: target.targetRef, key: target.redis.keys[0], fields: ["preview", "new_cart"],
  } }]);
  expect(absent("db-selection")).toBeNull();
  expect(id("db-list")).toBeDisabled();
  click("db-refresh");
  await waitFor(() => expect(id("db-list")).toBeEnabled());
  expect(id("db-history")).toHaveTextContent("数据库未确认完成或取消");
  expect(calls("start")).toHaveLength(1);
  expect(id("db-history")).not.toHaveTextContent("preview");
  expect(JSON.stringify(fleet.getState())).not.toContain("public_flags:checkout");
});

it.each(["owner", "vault", "permission", "dispatch", "scope"])("withdraws a pending review on changes to %s", async (cause) => {
  await load();
  selectFields();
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
  expect(absent("redis-hash-fields")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("rejects a reordered reply with the same target", async () => {
  await load("&hashStale=1");
  selectFields();
  click("db-review");
  await waitFor(() => expect(id("db-notice")).toHaveTextContent("Could not confirm"));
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
  selectFields();
  click("db-review");
  await waitFor(() => expect(calls("review")).toHaveLength(1));
  act(() => fleet.setState({ subscriptionId: "new-owner" }));
  await act(async () => resume());
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(absent("redis-hash-fields")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it.each([["", "Cancel read", "did not confirm"], ["&hashState=ready", "Withdraw result", "Access ended before release"]])(
  "uses the original operation for %s and never infers a delivery", async (query, action, receipt) => {
    await open(query, true);
    expect(id("db-cancel")).toHaveTextContent(action);
    click("db-cancel");
    await waitFor(() => expect(id("db-history")).toHaveTextContent(receipt));
    expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "56c313b9-99ba-4266-80ad-421c341c8cee" }]);
    expect(absent("db-cancel")).toBeNull();
    expect(calls("start")).toHaveLength(0);
    expect(id("db-history")).not.toHaveTextContent("preview");
  });
