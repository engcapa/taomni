import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { disclosures } from "../../../lib/orchestration/debugStep";
import { debugSeries, debugStep, localCapabilities } from "../../../lib/orchestration/localPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=debug-step&series=1";
const endpoint = "orchestration_workspace_job";
const id = (key: string) => screen.getByTestId("fleet-debug-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-debug-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-debug-" + key);
const calls = (type: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === endpoint && args.request.command.sample?.command.type === type);
const other = (key: string) => screen.getByTestId("fleet-" + key);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", path);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

async function open(extra = "") {
  window.history.replaceState({}, "", path + extra);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await shown("refresh");
  expect(calls("status")).toHaveLength(0);
}

async function edit() {
  click("refresh");
  expect(await shown("path")).toHaveFocus();
  expect(id("review")).toBeDisabled();
  input("name", "total");
  input("line", "4");
  input("path", "sum.public.c");
  expect(id("review")).toBeEnabled();
}
async function preview(n = "4") {
  await edit();
  expect(id("count")).toHaveValue("1");
  input("count", n);
  click("review");
  await shown("offer");
  expect(id("withdraw")).toHaveFocus();
  expect(id("start")).toBeDisabled();
}

function approve() {
  for (const item of disclosures) {
    expect(id("releaseAllSteps")).toBeDisabled();
    click(item);
  }
  expect(id("releaseAllSteps")).toBeEnabled();
  expect(id("start")).toBeDisabled();
  click("releaseAllSteps");
  expect(id("start")).toBeEnabled();
}

it("derives the independent series option only from both trusted main settings", () => {
  const settings = { debugCSteps: true, debugCStep: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const raw = ["run.plan", debugStep, debugSeries];
  const trusted = localCapabilities(raw, "main", settings);
  expect(trusted.filter((s) => s === debugSeries)).toHaveLength(1);
  expect(localCapabilities(trusted, "main", { ...settings, debugCSteps: false })).not.toContain(debugSeries);
  expect(localCapabilities(trusted, "main", { ...settings, debugCStep: false })).not.toContain(debugSeries);
  expect(localCapabilities(trusted, "other", settings)).not.toContain(debugSeries);
});

it("explains what the plan permits without starting or claiming any step", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  for (const [key, value] of [["new-run-objective", "Check the updates"], ["new-run-project", "example"],
    ["new-run-scope", "read"], ["request-job", debugStep]]) fireEvent.change(other(key), { target: { value } });
  expect(other("new-run-modal")).toHaveTextContent("one breakpoint and one to four steps");
  expect(other("plan-scope")).toHaveTextContent("dap.start");
  expect(other("plan-scope")).not.toHaveTextContent(debugSeries);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== debugSeries) }));
  expect(other("plan-approve")).toBeDisabled();
  expect(calls("startSteps")).toHaveLength(0);
});

it("shows each location and a separate release, then all five values once before withdrawal", async () => {
  await open();
  await preview();
  expect(id("lines")).toHaveTextContent("4 → 5 → 6 → 7 → 8");
  for (const item of ["Claude Code", "disp-141", "all values of total", "initial value"]) {
    expect(id("offer")).toHaveTextContent(item);
  }
  approve();
  click("inspectLocals");
  expect(id("releaseValues")).not.toBeChecked();
  expect(id("releaseAllSteps")).not.toBeChecked();
  expect(id("releaseAllSteps")).toBeDisabled();
  expect(id("start")).toBeDisabled();
  for (const item of [...disclosures.slice(3), "releaseAllSteps"]) click(item);
  click("start");
  const results = await shown("stops");
  expect(id("stop")).toHaveFocus();
  expect(absent("values")).toBeNull();
  for (const [step, value] of [21, 42, -3, 21, 1].entries()) {
    expect(results).toHaveTextContent((step ? "After step " + step : "Breakpoint") + " · Line " + (4 + step) + " · Value " + value);
  }
  expect(results).toHaveTextContent("debug-steps-result");
  expect(id("history")).not.toHaveTextContent("total");
  act(() => setLocale("zh-CN"));
  expect(id("stops")).toHaveTextContent("第 2 步后 · 第 6 行 · 值 -3");
  expect(id("stop")).toHaveTextContent("撤回结果");
  click("stop");
  expect(await shown("path")).toHaveFocus();
  expect(absent("stops")).toBeNull();
  expect(calls("startSteps")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});

it("checks the upper line bound, ignores composing Escape and keeps one-step selection independent", async () => {
  await open();
  await edit();
  input("count", "3");
  input("line", "125");
  expect(id("limits")).toHaveTextContent("line 124");
  expect(id("review")).toBeDisabled();
  input("line", "4");
  click("review");
  await shown("offer");
  approve();
  for (const flag of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("releaseAllSteps"), { key: "Escape", ...flag });
    expect(id("start")).toBeEnabled();
  }
  fireEvent.keyDown(id("releaseAllSteps"), { key: "Escape" });
  expect(await shown("path")).toHaveFocus();
  expect(calls("withdraw")).toHaveLength(1);
  input("count", "1");
  click("review");
  await shown("offer");
  expect(absent("releaseAllSteps")).toBeNull();
  for (const item of disclosures) click(item);
  click("start");
  expect(await shown("values")).toHaveTextContent("Line 5 holds 42");
  expect(calls("start")).toHaveLength(1);
  expect(calls("startSteps")).toHaveLength(0);
});

it("handles an uncertain start and a corrupted stop without retrying or rendering a prefix", async () => {
  await open("&lostStep=1&partialSeries=1");
  await preview("3");
  approve();
  click("start");
  expect(await shown("message")).toHaveTextContent("No confirmed reply");
  expect(id("refresh")).toHaveFocus();
  click("refresh");
  await waitFor(() => expect(id("message")).toHaveTextContent("Unable to verify"));
  expect(absent("stops")).toBeNull();
  expect(absent("values")).toBeNull();
  window.history.replaceState({}, "", path);
  click("refresh");
  expect(await shown("stops")).toHaveTextContent("After step 3");
  expect(id("stops")).not.toHaveTextContent("After step 4");
  expect(calls("startSteps")).toHaveLength(1);
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("stops")).toBeNull();
});

it("does not transfer a review, an in-flight read or a result across capability changes", async () => {
  await open();
  await preview("2");
  approve();
  const originalPermissions = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: originalPermissions.filter((v) => v !== debugSeries) }));
  expect(absent("offer")).toBeNull();
  expect(calls("withdraw")).toHaveLength(1);
  act(() => fleet.setState({ capabilities: originalPermissions }));
  await preview();
  approve();
  let release!: () => void;
  const delayed = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (...args: Parameters<typeof invokeOrchestration>) => {
    const result = await invokeOrchestration(...args);
    await delayed;
    return result;
  });
  click("start");
  expect(calls("startSteps")).toHaveLength(1);
  act(() => fleet.setState({ subscriptionId: "other" }));
  await act(async () => { release(); await delayed; });
  expect(absent("stops")).toBeNull();
  expect(absent("values")).toBeNull();
  expect(absent("stop")).toBeNull();
});

it("keeps the original owner when its own complete receipts arrive and refreshes for mixed events", async () => {
  await open();
  await preview("2");
  approve();
  click("start");
  expect(await shown("stops")).toHaveTextContent("After step 2");
  const previous = fleet.getState();
  const operationId = id("history").textContent?.match(/\b[0-9a-f-]{36}\b/)?.[0];
  expect(operationId).toBeTruthy();
  const seq = Number(previous.watermarkSeq);
  const response = (first: number, mixed: boolean) => {
    invoke.mockImplementationOnce(async (_cmd: string, args: { request: { requestId: string } }) => ({
      ok: true, requestId: args.request.requestId, seq: String(first + 2), result: {
        events: ["reading", "ready"].map((state, i) => ({
          seq: String(first + 1 + i), generation: previous.generation, runId: "run-billing-1", entityId: "disp-141",
          createdAtMs: Date.now(), eventType: mixed && i === 1 ? "projection.invalidated" : "domain.session.operation",
          revision: "1", projection: { state, operationId, action: debugStep },
        })),
      },
    }));
  };
  response(seq, false);
  await act(async () => { await fleet.getState().syncEventsSince(); });
  expect(fleet.getState().watermarkSeq).toBe(String(seq + 2));
  expect(fleet.getState().subscriptionId).toBe(previous.subscriptionId);
  expect(id("stops")).toHaveTextContent("After step 2");
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe")).toHaveLength(1);
  response(seq + 2, true);
  await act(async () => { await fleet.getState().syncEventsSince(); });
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe")).toHaveLength(2);
  expect(absent("stops")).toBeNull();
  expect(calls("startSteps")).toHaveLength(1);
});

it("never reuses the old cursor after a manual refresh replaces the subscription", async () => {
  await open();
  const previous = fleet.getState();
  const seq = String(BigInt(previous.watermarkSeq) + 1n);
  let resume!: () => void;
  const paused = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementationOnce(async (_cmd: string, args: { request: { requestId: string } }) => {
    await paused;
    return { ok: true, requestId: args.request.requestId, seq, result: { events: [{
      seq, generation: previous.generation, runId: "run-billing-1", entityId: "disp-141",
      createdAtMs: Date.now(), eventType: "domain.session.operation", revision: "1",
      projection: { state: "ready", operationId: crypto.randomUUID(), action: debugStep },
    }] } };
  });
  let pending!: Promise<void>;
  act(() => { pending = previous.syncEventsSince(); });
  await act(async () => { await fleet.getState().refresh(); });
  const fresh = fleet.getState();
  expect(fresh.subscriptionId).not.toBe(previous.subscriptionId);
  await act(async () => { resume(); await pending; });
  expect(fleet.getState().subscriptionId).toBe(fresh.subscriptionId);
  expect(fleet.getState().watermarkSeq).toBe(fresh.watermarkSeq);
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe")).toHaveLength(2);
});

it("a stop supersedes a delayed read and never releases a partial series", async () => {
  await open("&holdStep=1");
  await preview("3");
  approve();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await act(async () => { click("start"); });
  expect(id("history")).toHaveTextContent("Preparing all approved steps");
  let release!: () => void;
  const delayed = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (...args: Parameters<typeof invokeOrchestration>) => {
    const status = await invokeOrchestration(...args);
    await delayed;
    return status;
  });
  await act(async () => { await vi.advanceTimersByTimeAsync(1200); });
  expect(calls("status")).toHaveLength(3);
  await act(async () => { click("stop"); });
  expect(id("history")).toHaveTextContent("Cancelled");
  await act(async () => { release(); await delayed; });
  expect(id("history")).toHaveTextContent("Cancelled");
  expect(absent("stop")).toBeNull();
  expect(absent("stops")).toBeNull();
  expect(calls("startSteps")).toHaveLength(1);
  expect(calls("stop")).toHaveLength(1);
});
