import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { databaseAction, objectFieldsAction, objectListAction, objectVerifyAction, objectPathsAction } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { objectPathsExample as example } from "../../../stubs/commands/orchestrationObjectPaths";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const originalLocale = getLocale();
const originalUrl = location.href;
const item = (name: string) => screen.getByTestId("fleet-" + name);
const control = (name: string) => item("object-paths-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-object-paths-" + name);
const press = (name: string) => fireEvent.click(control(name));
const change = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });
const calls = (kind: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_storage_session" && args.request.command.type === kind).map(([, args]) => args.request.command);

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

async function open(scenario = "", second = false) {
  window.history.replaceState({}, "", "/?fleetFixture=object-paths" + (scenario ? "&paths" + scenario + "=1" : ""));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId(second ? "fleet-task-item-T-142" : "fleet-task-item-T-141"));
  if (scenario === "History") await screen.findByTestId("fleet-object-paths-notice");
  else await waitFor(() => expect(control(second && scenario !== "Consumed" ? "cancel" : "list")).toBeEnabled());
}

async function select() {
  press("list");
  expect(await screen.findByTestId("fleet-db-target")).toHaveFocus();
  expect(control("review")).toBeDisabled();
  change("db-target", example.targetRef);
  expect(control("review")).toBeEnabled();
}

async function prepare(scenario = "") {
  await open(scenario);
  await select();
  press("review");
  await screen.findByTestId("fleet-object-paths-recipient");
  expect(control("dismiss")).toHaveFocus();
  expect(control("role")).not.toBeChecked();
  expect(control("projection")).not.toBeChecked();
  expect(control("start")).toBeDisabled();
}


function authorize() {
  press("role");
  expect(control("start")).toBeDisabled();
  press("projection");
  expect(control("start")).toBeDisabled();
  press("member");
  press("next");
  expect(control("member")).not.toBeChecked();
  expect(control("start")).toBeDisabled();
  press("member");
  expect(control("start")).toBeEnabled();
}

it("plans the versioned release separately from verification, prefix listing and flat fields", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check public release values");
  fireEvent.click(item("request-object-fields"));
  expect(item("request-object-paths")).toBeDisabled();
  fireEvent.click(item("request-object-fields"));
  fireEvent.click(item("request-object-paths"));
  for (const name of ["request-object-list", "request-object-size", "request-object-verify", "request-object-fields", "new-run-scope"]) {
    expect(item(name)).toBeDisabled();
  }
  expect(item("plan-scope")).toHaveTextContent(objectPathsAction);
  fireEvent.click(item("new-run-submit"));
  const approval = await screen.findByTestId("fleet-approve-object-paths");
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  expect(item("plan-approve")).toBeDisabled();
  for (const old of [objectFieldsAction, objectListAction, objectVerifyAction]) {
    expect(await fleet.getState().approvePlan(run, "approve", "repo", "main", ["worktree:read", old])).toBe(false);
  }
  fireEvent.click(approval);
  fireEvent.click(item("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", objectPathsAction]));
  expect(calls("review")).toHaveLength(0);
  expect(calls("start")).toHaveLength(0);
});

it("shows the object version, strong validator, content evidence and every public mapping twice", async () => {
  await open();
  await select();
  const { object } = example;
  for (const step of ["before", "after"]) {
    if (step === "after") {
      press("review");
      await screen.findByTestId("fleet-object-paths-recipient");
    }
    for (const value of [example.id, example.host, object.key, object.paths.versionId, object.paths.etag, object.verify.sha256,
      String(object.verify.bytes), example.targetRef, "123456789012"]) expect(control("identity")).toHaveTextContent(value);
    expect(control("order")).toHaveTextContent("release.inventory.units → available_units (integer)");
    expect(control("order")).toHaveTextContent("release.ready → build_ready (boolean)");
  }
  expect(control("recipient")).toHaveTextContent("T-141");
  expect(control("recipient")).toHaveTextContent("disp-141");
  expect(calls("review")).toEqual([{ type: "review", targetRef: example.targetRef, route: { mode: "settings" },
    pathsOwner: fleet.getState().subscriptionId }]);
  expect(calls("start")).toHaveLength(0);
});

it("requires individual checks even after revisiting the previous mapping and sends once in source order", async () => {
  await prepare();
  expect(control("previous")).toBeDisabled();
  authorize();
  expect(control("next")).toBeDisabled();
  press("previous");
  expect(control("member")).toBeChecked();
  press("member");
  expect(control("start")).toBeDisabled();
  press("next");
  expect(control("member")).toBeChecked();
  press("previous");
  expect(control("member")).not.toBeChecked();
  press("member");
  press("start");
  await waitFor(() => expect(control("history")).toHaveTextContent("Storage access denied"));
  expect(calls("start")).toEqual([{
    type: "start", review: expect.any(String), confirmed: true,
    acknowledgePaths: {
      targetRef: example.targetRef, pathsOwner: fleet.getState().subscriptionId, fixedVersion: true, confirmed: true,
      publicScalarsOnly: true, verify: example.object.verify, paths: example.object.paths,
      approvedNames: ["available_units", "build_ready"],
    },
  }]);
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_database_session")).toHaveLength(0);
  for (const value of [example.host, example.targetRef, example.object.key, example.object.paths.versionId,
    example.object.paths.etag, example.object.verify.sha256, "available_units", "build_ready", "release.inventory.units"]) {
    expect(control("history")).not.toHaveTextContent(value);
  }
});

it("shows translated approval and per-path requirements", async () => {
  setLocale("zh-CN");
  await prepare();
  expect(control("order")).toHaveTextContent("release.ready → build_ready（布尔值）");
  expect(control("order")).toHaveTextContent("待复核");
  press("member");
  expect(control("order")).toHaveTextContent("已批准");
  expect(control("start")).toBeDisabled();
});
it("accepts Escape only outside composition and loses all previous choices", async () => {
  await prepare();
  authorize();
  fireEvent.keyDown(control("dismiss"), { key: "Escape", isComposing: true, keyCode: 229 });
  fireEvent.keyDown(control("dismiss"), { key: "Escape", repeat: true });
  expect(control("start")).toBeEnabled();
  fireEvent.keyDown(control("dismiss"), { key: "Escape" });
  await waitFor(() => expect(control("list")).toHaveFocus());
  await select();
  fireEvent.click(item("db-route-direct"));
  press("review");
  await screen.findByTestId("fleet-object-paths-role");
  expect(control("role")).not.toBeChecked();
  expect(control("projection")).not.toBeChecked();
  expect(control("member")).not.toBeChecked();
  expect(calls("review")[1].route).toEqual({ mode: "direct" });
  expect(calls("start")).toHaveLength(0);
});


it.each(["Version", "Tag", "Digest", "Bytes", "Owner", "Name", "Segments", "Kind", "Key", "Order", "Count",
  "Ref", "Route", "Subscriber"])("discards any changed assignment before the release (%s)", async (scenario) => {
  await open(scenario);
  await select();
  press("review");
  await waitFor(() => expect(control("notice")).toHaveTextContent("could not be verified"));
  expect(absent("recipient")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});
it("discards a late review for the previous selection and keeps the replacement unopened", async () => {
  await open();
  await select();
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_storage_session" && args.request.command.type === "review") await gate;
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

it.each(["owner", "grant", "task", "dispatch", "role", "vault", "slot", "run"])(
  "loses both decisions across a batched %s change", async (cause) => {
    await open();
    await select();
    press("review");
    await screen.findByTestId("fleet-object-paths-role");
    authorize();
    const before = fleet.getState();
    const secure = vault.getState();
    act(() => {
      if (cause === "owner") fleet.setState({ subscriptionId: "replacement" });
      if (cause === "grant") fleet.setState({ capabilities: ["run.plan", "storage.fields"] });
      if (cause === "run") fleet.setState({ runs: before.runs.map((row) => ({ ...row, state: "frozen" as const })) });
      if (cause === "vault") vault.setState({ transitionPending: true });
      if (["task", "dispatch", "role", "slot"].includes(cause)) {
        const patch = cause === "task" ? { revision: "99" } : cause === "dispatch" ? { activeDispatchId: "other" }
          : cause === "role" ? { requestedScope: ["worktree:read", databaseAction] } : { slotHeld: false };
        fleet.setState({ tasks: before.tasks.map((task) => task.id === "T-141" ? { ...task, ...patch } : task) });
      }
      vault.setState(secure, true);
      fleet.setState(before, true);
    });
    await waitFor(() => expect(absent("role")).toBeNull());
    expect(calls("start")).toHaveLength(0);
    await waitFor(() => expect(control("list")).toBeEnabled());
  }, 15000,
);

it("blocks new reviews on unknown history until a manual read succeeds", async () => {
  await open("History");
  expect(control("notice")).toHaveTextContent("History is unavailable");
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("list")).toBeEnabled());
  expect(calls("list")).toHaveLength(0);
});

it("requires an authoritative receipt after a lost opening and never resends", async () => {
  await prepare("Lost");
  authorize();
  press("start");
  await waitFor(() => expect(control("notice")).toHaveTextContent("outcome is unknown"));
  expect(control("refresh")).toHaveFocus();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("No values were released"));
  expect(calls("start")).toHaveLength(1);
});

it("refuses a reused operation before looking up the new version and keeps expired history readable", async () => {
  await prepare("Reused");
  expect(control("history")).toHaveTextContent("Expired before collection");
  authorize();
  const reads = calls("history").length;
  await act(async () => { press("start"); });
  expect(absent("notice")).toHaveTextContent("outcome is unknown");
  expect(control("list")).toBeDisabled();
  expect(control("refresh")).toHaveFocus();
  expect(absent("identity")).toBeNull();
  expect(calls("history")).toHaveLength(reads);
  await act(async () => { press("refresh"); });
  expect(control("history")).toHaveTextContent("Storage access denied");
  expect(control("history")).toHaveTextContent("Expired before collection");
  expect(control("list")).toBeEnabled();
  expect(calls("start")).toHaveLength(1);
});

it("requires the same deadline on the first response, manual checks and later polls before withdrawal", async () => {
  await prepare("Deadline");
  authorize();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await act(async () => { press("start"); });
  expect(absent("notice")).toHaveTextContent("outcome is unknown");
  expect(absent("cancel")).toBeNull();
  await act(async () => { press("refresh"); });
  expect(control("notice")).toHaveTextContent("History is unavailable");
  expect(control("history")).not.toHaveTextContent("Public values ready");
  expect(control("list")).toBeDisabled();
  await act(async () => { press("refresh"); });
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  const count = calls("history").length;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration<{ items: { expiresAtMs: number }[] }>(cmd, args);
    result.items[0].expiresAtMs--;
    return result;
  });
  await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
  expect(control("notice")).toHaveTextContent("History is unavailable");
  expect(absent("cancel")).toBeNull();
  await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
  expect(calls("history")).toHaveLength(count + 1);
  await act(async () => { press("refresh"); });
  expect(control("cancel")).toBeEnabled();
  await act(async () => { press("cancel"); });
  expect(control("history")).toHaveTextContent("Access ended");
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("start")).toHaveLength(1);
});

it("does not turn a confirmed withdrawal into a spent result or repeat it on refresh", async () => {
  await open("Withdrawal", true);
  await act(async () => { press("cancel"); });
  expect(absent("notice")).toHaveTextContent("outcome is unknown");
  expect(control("history")).not.toHaveTextContent("Retrieval used");
  expect(absent("cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  await act(async () => { press("refresh"); });
  expect(control("history")).toHaveTextContent("Access ended");
  expect(calls("cancel")).toHaveLength(1);
});

it("makes the last ready result read-only at the deadline and waits for the final status", async () => {
  let deadline = 0;
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration<{ items: { expiresAtMs: number }[] }>(cmd, args);
    if (cmd === "orchestration_storage_session" && args.request.taskId === "T-142" && args.request.command.type === "history") {
      deadline = result.items[0].expiresAtMs;
    }
    return result;
  });
  await open("", true);
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  vi.setSystemTime(deadline - 100);
  await act(async () => { press("refresh"); });
  expect(control("cancel")).toBeEnabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(101); });
  expect(absent("cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  const ended = "The collection window has ended. Refresh history to check whether the worker collected the result.";
  expect(control("notice")).toHaveTextContent(ended);
  expect(control("history")).not.toHaveTextContent("Public values ready");
  expect(control("history")).not.toHaveTextContent("Available until");
  expect(control("history")).not.toHaveTextContent("Expired before collection");
  vi.setSystemTime(deadline - 1000);
  await act(async () => { press("refresh"); });
  expect(absent("cancel")).toBeNull();
  expect(control("notice")).toHaveTextContent(ended);
  expect(control("history")).not.toHaveTextContent("Available until");
  act(() => setLocale("zh-CN"));
  expect(control("notice")).toHaveTextContent("领取期限已过，请刷新记录，核实执行者是否已领取结果。");
  expect(control("notice")).not.toHaveTextContent("数据库");
  act(() => setLocale("en"));
  expect(calls("cancel")).toHaveLength(0);
  vi.setSystemTime(deadline + 1);
  await act(async () => { press("refresh"); });
  expect(control("history")).toHaveTextContent("Expired before collection");
  expect(control("list")).toBeEnabled();
});

it("keeps the earlier dispatch's spent receipt and only offers the current result for withdrawal", async () => {
  await open("Prior", true);
  expect(control("history")).not.toHaveTextContent("26a11e95-33bd-4db9-8ea1-d43621832f96");
  expect(control("history")).toHaveTextContent("267fb973-5c65-42df-b159-a6a1366f9d75");
  expect(control("history")).toHaveTextContent("Public values ready for one retrieval");
  expect(control("notice")).toHaveTextContent("another dispatch");
  await act(async () => { press("cancel"); });
  expect(control("history")).not.toHaveTextContent("Public values ready");
  expect(control("history")).not.toHaveTextContent("Available until");
  expect(control("history")).toHaveTextContent("Delivery to the worker is unconfirmed");
  expect(control("history")).toHaveTextContent("Access ended before release");
  expect(control("list")).toBeEnabled();
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922" }]);
});

it("withdraws a pending result after losing the worker slot without advertising it as collectible", async () => {
  await open("", true);
  await act(async () => {
    fleet.setState((state) => ({
      tasks: state.tasks.map((task) => task.id === "T-142" ? { ...task, slotHeld: false } : task),
    }));
  });
  expect(control("list")).toBeDisabled();
  expect(control("history")).not.toHaveTextContent("Public values ready");
  expect(control("history")).not.toHaveTextContent("Available until");
  expect(item("object-paths")).toHaveTextContent("no active authorized worker");
  expect(control("cancel")).toBeEnabled();
  await act(async () => { press("cancel"); });
  expect(control("history")).toHaveTextContent("Access ended before release");
  expect(control("list")).toBeDisabled();
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});

it("rechecks the original operation after a brief owner replacement and discards the earlier pending history", async () => {
  await open("", true);
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const reads = calls("history").length;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration<{ items: { state: string }[] }>(cmd, args);
    await gate;
    result.items[0].state = "consumed";
    return result;
  });
  press("refresh");
  const before = fleet.getState();
  await act(async () => {
    fleet.setState({ subscriptionId: "replacement" });
    fleet.setState(before, true);
  });
  await act(async () => release());
  expect(calls("history")).toHaveLength(reads + 2);
  expect(control("history")).not.toHaveTextContent("Retrieval used");
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  expect(calls("cancel")).toHaveLength(0);
});

it("withdraws only the original ready operation", async () => {
  await open("", true);
  expect(control("cancel")).toHaveTextContent("Withdraw result");
  expect(control("list")).toBeDisabled();
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922" }]);
  expect(absent("cancel")).toBeNull();
});

it("does not claim that an unconfirmed read was cancelled", async () => {
  await open("Reading", true);
  expect(control("cancel")).toHaveTextContent("Cancel read");
  press("cancel");
  await waitFor(() => expect(control("history")).toHaveTextContent("No values were released"));
  expect(control("history")).not.toHaveTextContent("Access ended");
  expect(absent("cancel")).toBeNull();
});

it("refreshes a lost revocation receipt and never repeats the withdrawal", async () => {
  await open("CancelLost", true);
  press("cancel");
  await waitFor(() => expect(control("notice")).toHaveTextContent("outcome is unknown"));
  expect(absent("cancel")).toBeNull();
  expect(control("list")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(control("history")).toHaveTextContent("Access ended"));
  expect(calls("cancel")).toHaveLength(1);
});

it("does not interpret spent pickup as proven delivery", async () => {
  await open("Consumed", true);
  expect(control("history")).toHaveTextContent("Delivery to the worker is unconfirmed");
  expect(absent("cancel")).toBeNull();
  expect(control("list")).toBeEnabled();
  act(() => fleet.setState((s) => ({
    tasks: s.tasks.map((task) => task.id === "T-142" ? { ...task, slotHeld: false } : task),
  })));
  await waitFor(() => expect(control("list")).toBeDisabled());
  expect(absent("cancel")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("does not restore the approved versioned path plan after a temporary subscription change", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Review pinned versions");
  fireEvent.click(item("request-object-paths"));
  fireEvent.click(item("new-run-submit"));
  fireEvent.click(await screen.findByTestId("fleet-approve-object-paths"));
  expect(item("plan-approve")).toBeEnabled();
  const state = fleet.getState();
  act(() => {
    fleet.setState({ subscriptionId: "different-window" });
    fleet.setState(state, true);
  });
  expect(item("approve-object-paths")).not.toBeChecked();
  expect(item("plan-approve")).toBeDisabled();
  expect(calls("review")).toHaveLength(0);
});
