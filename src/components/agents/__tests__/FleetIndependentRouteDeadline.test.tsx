import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { IndependentEvidence } from "../../../lib/orchestration/independentPeriods";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const url = location.href;
const locale = getLocale();
const timeout = { timeout: 9000 };
const el = (key: string) => screen.getByTestId("fleet-" + key);
const ready = (key: string) => screen.findByTestId("fleet-" + key, {}, timeout);
const absent = (key: string) => expect(screen.queryByTestId("fleet-" + key)).toBeNull();
const click = (key: string) => fireEvent.click(el(key));
const calls = (type: string) => invoke.mock.calls.flatMap(([, args]) => {
  const action = args?.request?.action;
  return action?.type === "independentPeriods" && action.operation.type === type ? [action.operation] : [];
});
const account = "acct:demo|src:codex|env:local|run:run-billing-1|reset:1546300800000";
const run = "run:run-billing-1";
const base = Date.now();
const cutoff = base + 120_000;
let now = base;

beforeEach(() => {
  now = base;
  vi.spyOn(Date, "now").mockImplementation(() => now);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  vi.restoreAllMocks();
});

async function open(mode = "bulk") {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources-mismatch&periodWindows=1"
    + "&localPeriod=1&accountPeriod=" + (mode === "bulk" ? "bulk" : "1") + "&independentPeriods=" + mode);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await ready("run-tools"));
  click("budget-read");
  await ready("independent-read");
}

// Keep the same 131 billed turns. The first payer has ended, the second
// can be opened and the third has the earliest still active subscription.
function compare(pauseAt = "") {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const reads: string[] = [];
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request;
    const reply = await invokeOrchestration(cmd, args) as { result?: IndependentEvidence & { status: string } };
    if (request?.command === "budget.status") {
      reads.push(request.params.scopeKey);
      if (request.params.scopeKey === pauseAt) await gate;
    }
    const view = reply?.result;
    if (view?.status === "compared" && request?.action?.type === "independentPeriods") {
      const third = structuredClone(view.accounts[1]);
      const accountAlias = "f".repeat(16);
      third.accountAlias = accountAlias;
      third.state = "running";
      delete third.reference;
      third.reports.at(-1)!.endMs = cutoff;
      view.accounts.push(third);
      const { comparison } = view;
      comparison.accounts++;
      comparison.windows[1].turns--;
      comparison.windows.push({ ...comparison.windows[1], accountAlias, turns: 1 });
    }
    return reply;
  });
  return { release, reads };
}

async function choose() {
  click("independent-read");
  fireEvent.click(await ready("independent-continue"));
  fireEvent.click(await ready("independent-choice-2"));
  expect(el("independent-result")).toHaveTextContent("f".repeat(16));
  absent("independent-choice-3");
  click("independent-open");
  await ready("independent-continue");
  return calls("select").at(-1).ticket;
}

function stayed() {
  expect(el("budget-target")).toHaveValue("run");
  absent("independent-destination");
  absent("independent-choice-2");
  expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === "budget.set")).toHaveLength(0);
}

it("retires a paused choice at another payer's deadline even before the expiry timer fires", async () => {
  await open();
  const { reads } = compare();
  const ticket = await choose();
  const count = calls("advance").length;
  now = cutoff;
  await act(async () => { click("independent-continue"); });
  expect(calls("advance")).toHaveLength(count);
  expect(calls("cancel")).toEqual([{ type: "cancel", ticket }]);
  expect(reads).toEqual([]);
  expect(el("independent-error")).toHaveAttribute("role", "alert");
  expect(el("independent-read")).toHaveFocus();
  stayed();
  now = cutoff - 1;
  await act(async () => { setLocale("zh-CN"); });
  absent("independent-continue");
  stayed();
});

it.each([account, run])("stops at the original deadline during the %s readback without reviving the ticket", async (scope) => {
  await open();
  const { reads, release } = compare(scope);
  await choose();
  click("independent-continue");
  await waitFor(() => expect(reads).toContain(scope), timeout);
  now = cutoff;
  await act(async () => release());
  expect(reads).toEqual(scope === account ? [account] : [account, run]);
  expect(calls("cancel")).toHaveLength(0);
  stayed();
  expect(el("independent-error")).toHaveAttribute("role", "alert");
  now = base;
  await act(async () => { setLocale("zh-CN"); });
  absent("independent-result");
  stayed();
});

it("keeps the original comparison active while waiting for the first selection response", async () => {
  await open();
  compare();
  const send = invoke.getMockImplementation()!;
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (name, args) => {
    const response = await send(name, args);
    if (args?.request?.action?.operation?.type === "select") await gate;
    return response;
  });
  click("independent-read");
  fireEvent.click(await ready("independent-continue"));
  fireEvent.click(await ready("independent-choice-2"));
  click("independent-open");
  const ticket = calls("select")[0].ticket;
  now = cutoff;
  await act(async () => { setLocale("zh-CN"); });
  now = base;
  await act(async () => release());
  expect(calls("cancel")).toEqual([{ type: "cancel", ticket }]);
  expect(el("independent-error")).toHaveAttribute("role", "alert");
  absent("independent-continue");
  stayed();
});

it.each(["1", "priorSelection"])("blocks an older %s selection before reading either budget", async (mode) => {
  await open(mode);
  if (mode === "1") invoke.mockImplementation(async (cmd, args) => {
    const response = await invokeOrchestration(cmd, args) as { result?: { status: string; asOfMs: number } };
    if (response?.result?.status === "selected") response.result.asOfMs = base - 1;
    return response;
  });
  click("independent-read");
  fireEvent.click(await ready("independent-choice-2"));
  await act(async () => { click("independent-open"); });
  expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === "budget.status")).toHaveLength(1);
  expect(el("independent-error")).toHaveAttribute("role", "alert");
  stayed();
});

it("drops a completed selection if the clock rolls behind its verified time during readback", async () => {
  await open();
  const { reads, release } = compare(account);
  await choose();
  now = base + 2;
  click("independent-continue");
  await waitFor(() => expect(reads).toEqual([account]), timeout);
  now = base + 1;
  await act(async () => release());
  expect(reads).toEqual([account]);
  expect(el("independent-error")).toHaveAttribute("role", "alert");
  stayed();
});

it("lets the owner leave, compare again and open the selected payer one millisecond before the cutoff", async () => {
  await open();
  const { release, reads } = compare(run);
  const first = await choose();
  click("independent-dismiss");
  expect(calls("cancel")).toEqual([{ type: "cancel", ticket: first }]);
  stayed();
  const second = await choose();
  expect(second).not.toBe(first);
  click("independent-continue");
  await waitFor(() => expect(reads).toEqual([account, run]), timeout);
  now = cutoff - 1;
  await act(async () => release());
  expect(el("independent-destination")).toHaveTextContent("codex");
  expect(el("budget-target")).toHaveValue("composite");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(calls("cancel")).toHaveLength(1);
});
