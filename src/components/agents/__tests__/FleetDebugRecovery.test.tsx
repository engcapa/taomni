import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { disclosures, seriesDisclosures, type Page } from "../../../lib/orchestration/debugStep";
import { debugSeries, debugStep } from "../../../lib/orchestration/localPlan";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { debugExample } from "../../../stubs/commands/orchestrationDebug";
import { FleetDebugStep } from "../FleetDebugStep";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const task: OrchestrationTask = {
  id: "T-141", title: "Check", runId: "run-billing-1", agentId: "Claude Code", branch: "main",
  state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "disp-141", attemptCount: 1, retryFailureStreak: 0,
  requestedScope: ["worktree:read", debugStep], revision: "6", createdAtMs: 5, updatedAtMs: 7,
};
const run = { id: task.runId, projectId: "p", baseRef: "main", objective: "Review", leadAgent: "Claude Code",
  policyVersion: "1", state: "active" as const, createdAtMs: 1 };
const binding = { taskId: task.id, generation: "generation", dispatchId: task.activeDispatchId ?? null };
const original = location.href;
const locale = getLocale();
const url = "/?fleetFixture=debug-step&series=1";
const id = (key: string) => screen.getByTestId("fleet-debug-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-debug-" + key);
const show = (key: string) => screen.findByTestId("fleet-debug-" + key);
const click = (key: string) => fireEvent.click(id(key));
const calls = (type: string) => invoke.mock.calls.map(([, args]) => args.request.command.sample.command)
  .filter(command => command.type === type);
const change = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
let observe: (data: Page) => unknown;

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", url);
  setLocale("en");
  fleet.setState({ ...fleet.getInitialState(), connected: true, generation: binding.generation, subscriptionId: "owner",
    capabilities: ["run.plan", debugStep, debugSeries], windowLabel: "main", tasks: [task], runs: [run],
    selectedTaskId: task.id }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked", securityEpoch: 2 }, true);
  const session = {};
  observe = data => data;
  invoke.mockReset().mockImplementation(async (cmd, args) => {
    expect(cmd).toBe("orchestration_workspace_job");
    const result: unknown = debugExample(session, binding, args.request.command);
    return args.request.command.sample.command.type === "status" ? observe(result as Page) : result;
  });
  render(<FleetDebugStep task={task} generation={binding.generation} epoch={2} readOnly={false} />);
});

afterEach(() => {
  cleanup();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

async function approved(count = 1) {
  click("refresh");
  await show("path");
  change("name", "total");
  change("line", "4");
  change("path", "sum.public.c");
  change("count", String(count));
  click("review");
  await show("offer");
  for (const key of count === 1 ? disclosures : seriesDisclosures) click(key);
  expect(id("start")).toBeEnabled();
}

it.each([1, 4])("retains only the confirmed stop after a failed status for %i step(s)", async count => {
  await approved(count);
  let operationId: string | undefined;
  observe = data => {
    operationId = data.current?.operationId;
    if (count === 1) throw new Error("no response");
    return data;
  };
  if (count === 4) window.history.replaceState({}, "", url + "&partialSeries");
  click("start");
  await show("message");
  expect(absent("values")).toBeNull();
  expect(absent("stops")).toBeNull();
  expect(absent("path")).toBeNull();
  expect(id("stop")).toBeEnabled();
  expect(id("stop")).toHaveTextContent("Stop or withdraw");
  expect(operationId).toBeDefined();
  observe = data => data;
  click("stop");
  await show("path");
  expect(calls("stop")).toEqual([{ type: "stop", operationId }]);
  expect(calls(count === 1 ? "start" : "startSteps")).toHaveLength(1);
  expect(absent("stop")).toBeNull();
});

it("never infers a stop from a lost start and a malformed status", async () => {
  await approved(3);
  window.history.replaceState({}, "", url + "&lostStep&partialSeries");
  click("start");
  await show("message");
  expect(absent("stop")).toBeNull();
  click("refresh");
  await waitFor(() => expect(id("message")).toHaveTextContent("Unable to verify"));
  expect(absent("stop")).toBeNull();
  window.history.replaceState({}, "", url);
  click("refresh");
  expect(await show("stops")).toHaveTextContent("After step 3");
  click("stop");
  await show("path");
  expect(calls("startSteps")).toHaveLength(1);
});

it.each([false, true])("prevents a prior receipt from restoring a stopped operation, running=%s", async running => {
  if (running) window.history.replaceState({}, "", url + "&holdStep");
  await approved();
  let replay: Page | undefined;
  observe = data => { replay = data; return data; };
  click("start");
  await show("stop");
  expect(replay?.current).toBeTruthy();
  observe = () => replay;
  click("stop");
  await show("message");
  expect(absent("history")).toBeNull();
  expect(absent("values")).toBeNull();
  expect(absent("stop")).toBeNull();
  expect(calls("stop")).toHaveLength(1);
  observe = data => data;
  await approved();
  click("start");
  await show("stop");
  expect(calls("start")).toHaveLength(2);
});

it.each(["slot", "alias", "duplicate-task", "duplicate-run", "selection", "vault"])(
  "rejects the same operation after transient loss of %s even within a batched render", async change => {
    await approved();
    click("start");
    await show("values");
    const original = fleet.getState();
    act(() => {
      if (change === "slot") fleet.setState({ tasks: [{ ...task, slotHeld: false }] });
      if (change === "alias") fleet.setState({ tasks: [task, { ...task, id: "T-142" }] });
      if (change === "duplicate-task") fleet.setState({ tasks: [task, { ...task, activeDispatchId: "another" }] });
      if (change === "duplicate-run") fleet.setState({ runs: [run, run] });
      if (change === "selection") fleet.setState({ selectedTaskId: "T-142" });
      if (change === "vault") vault.setState({ transitionPending: true });
      fleet.setState(original);
      vault.setState({ transitionPending: false });
    });
    expect(absent("values")).toBeNull();
    expect(absent("stop")).toBeNull();
    click("refresh");
    await show("message");
    expect(calls("status")).toHaveLength(3);
    expect(absent("values")).toBeNull();
    expect(absent("stop")).toBeNull();
    expect(calls("start")).toHaveLength(1);
  });

it("losing the slot discards every checked permission without sending start", async () => {
  await approved(4);
  act(() => fleet.setState({ tasks: [{ ...task, slotHeld: false }] }));
  expect(absent("offer")).toBeNull();
  expect(absent("start")).toBeNull();
  act(() => fleet.setState({ tasks: [task] }));
  expect(absent("offer")).toBeNull();
  expect(calls("startSteps")).toHaveLength(0);
  expect(calls("withdraw")).toHaveLength(1);
});

it.each(["disp-141", "previous"])("keeps an unowned ready row on %s as history only", async dispatchId => {
  const now = Date.now();
  observe = data => ({ ...data, current: null, items: [{ dispatchId, operationId: crypto.randomUUID(),
    state: "ready", startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 60000 }] });
  click("refresh");
  const history = await show("history");
  expect(history).toHaveTextContent("Availability for this worker is unconfirmed");
  expect(history).not.toHaveTextContent("ready for this worker");
  expect(absent("values")).toBeNull();
  expect(absent("stops")).toBeNull();
  expect(absent("stop")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("discards an expired recovery option even when the wall clock is later moved back", async () => {
  await approved();
  vi.useFakeTimers();
  const now = Date.now();
  observe = () => { throw new Error("lost status"); };
  await act(async () => { click("start"); });
  expect(id("stop")).toBeEnabled();
  await act(() => vi.advanceTimersByTimeAsync(90001));
  expect(absent("stop")).toBeNull();
  vi.setSystemTime(now);
  act(() => setLocale("zh-CN"));
  expect(absent("stop")).toBeNull();
  expect(absent("values")).toBeNull();
  expect(calls("stop")).toHaveLength(0);
});

it.each(["first", "manual", "poll"])("stops during the %s read and ignores its delayed ready result", async phase => {
  await approved(3);
  if (phase !== "first") {
    click("start");
    await show("stops");
  }
  let release!: () => void;
  const delayed = new Promise<void>(resolve => { release = resolve; });
  let expected: string | undefined;
  observe = async data => {
    expected = data.current?.operationId;
    await delayed;
    return data;
  };
  if (phase === "poll") {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // Force a fresh render so the poll is scheduled against the fake clock.
    act(() => setLocale("zh-CN"));
    await act(() => vi.advanceTimersByTimeAsync(1201));
  } else {
    await act(async () => { click(phase === "manual" ? "refresh" : "start"); });
    expect(id("refresh")).toBeDisabled();
  }
  expect(expected).toBeTruthy();
  expect(id("stop")).toBeEnabled();
  observe = data => data;
  await act(async () => { click("stop"); });
  expect(calls("stop")).toEqual([{ type: "stop", operationId: expected }]);
  expect(absent("stops")).toBeNull();
  expect(absent("stop")).toBeNull();
  expect(id("path")).toHaveFocus();
  const final = id("history").textContent;
  await act(async () => { release(); await delayed; });
  expect(id("history").textContent).toEqual(final);
  expect(absent("stops")).toBeNull();
  expect(absent("stop")).toBeNull();
  expect(calls("startSteps")).toHaveLength(1);
});

it("pins the variable and source line of a recovered current operation before the next read", async () => {
  const operationId = crypto.randomUUID();
  const now = Date.now();
  let variable = "total";
  observe = data => ({
    ...data, items: [{ operationId, dispatchId: "disp-141", state: "ready", startedAtMs: now,
      updatedAtMs: now, expiresAtMs: now + 60000 }],
    current: { operationId, state: "ready", targetDigest: "4".repeat(64), expiresAtMs: now + 60000,
      sample: { operationId, action: "dap.start", variable, line: 4, nextLine: 5, before: 21, after: 42 } },
  });
  click("refresh");
  expect(await show("values")).toHaveTextContent("total");
  variable = "other";
  click("refresh");
  await show("message");
  expect(absent("values")).toBeNull();
  expect(id("stop")).toBeEnabled();
  expect(calls("start")).toHaveLength(0);
});

it("retires a stalled first read at the original deadline without waiting for a response", async () => {
  await approved();
  vi.useFakeTimers();
  const now = Date.now();
  let release!: () => void;
  const delayed = new Promise<void>(resolve => { release = resolve; });
  observe = async data => { await delayed; return data; };
  await act(async () => { click("start"); });
  expect(id("stop")).toBeEnabled();
  expect(id("refresh")).toBeDisabled();
  await act(() => vi.advanceTimersByTimeAsync(90001));
  expect(absent("stop")).toBeNull();
  expect(id("refresh")).toBeEnabled();
  vi.setSystemTime(now);
  await act(async () => { release(); await delayed; });
  expect(absent("values")).toBeNull();
  expect(absent("stop")).toBeNull();
  expect(calls("start")).toHaveLength(1);
  expect(calls("status")).toHaveLength(2);
});
