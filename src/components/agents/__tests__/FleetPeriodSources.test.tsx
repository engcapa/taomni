import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { scanPeriod } from "../../../lib/orchestration/periodScan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const el = (id: string) => screen.getByTestId("fleet-" + id);
const ready = (id: string) => screen.findByTestId("fleet-" + id);
const absent = (id: string) => screen.queryByTestId("fleet-" + id);
const click = (id: string) => fireEvent.click(el(id));
const change = (id: string, value: string) => fireEvent.change(el(id), { target: { value } });
const writes = () => invoke.mock.calls.flatMap(([_, a]) => a?.request?.command === "budget.set" ? [a.request.params] : []);
const actions = () => invoke.mock.calls.flatMap(([_, a]) => a?.request?.action?.type === "periodScan" ? [a.request.action.operation] : []);

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function open(automation = false, cycle = "sources") {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&pendingTurns=1&signedCycle=" + cycle);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await ready(automation ? "automation-open" : "run-tools"));
  if (automation) {
    await ready("automation-select");
    change("automation-select", "cron-run-billing-1");
    click("automation-budget-read");
  } else click("budget-read");
  await ready("period-lookup");
}

it("requires a separate action, both UTC approvals and a final USD and charge confirmation", async () => {
  await open();
  click("period-lookup");
  await ready("period-none");
  expect(absent("period-sources")).toBeNull();
  expect(absent("period-select")).toBeNull();
  change("limit", "4");
  change("budget-reset-date", "2098-01-01T12:00");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("period-source-lookup");
  const panel = await ready("period-sources");
  expect(actions().map((a) => a.type)).toEqual(["begin", "beginSources", "advance"]);
  expect(panel).toHaveTextContent("claude-code · Issuer aaaaaaaaaaaaaaaa · Account 1111111111111111");
  expect(panel).toHaveTextContent("codex · Issuer bbbbbbbbbbbbbbbb · Account eeeeeeeeeeeeeeee");
  expect(panel).toHaveTextContent("monthly · USD · Turns · 1");
  expect(panel).toHaveTextContent("studio · EUR · Turns · 2");
  expect(panel).toHaveTextContent("2099-01-01T00:00:00.987Z");
  expect(panel).toHaveTextContent("USD 2.3 at 2020-01-01T00:02:00.000Z");
  expect(panel).toHaveTextContent("EUR 0.500000001 at 2019-12-31T23:59:30.000Z");
  expect(el("period-source-count")).toHaveTextContent("0 of 2 accounts");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-reset-date")).toBeDisabled();
  expect(absent("period-select")).toBeNull();
  click("period-source-row-2");
  expect(el("period-source-count")).toHaveTextContent("1 of 2 accounts");
  expect(el("budget-renew-confirm")).toBeDisabled();
  expect(el("budget-renew")).toBeDisabled();
  expect(writes()).toEqual([]);
  click("period-source-row-1");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("period-source-row-2");
  expect(el("budget-renew")).toBeDisabled();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  click("period-source-row-2");
  expect(el("budget-renew")).toBeDisabled();
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    scopeKey: "run:run-billing-1", limitNano: "4000000000", resetAtMs: Date.UTC(2099, 0, 1) + 987,
    carryReview: "b".repeat(64), subscriptionBoundary: {
      confirmed: true, runId: "run-billing-1", batch: { ticket: actions().at(-1).ticket, turns: 3 },
      sourceConsents: [
        { provider: "claude-code", issuerAlias: "a".repeat(16), currency: "USD", confirmed: true, turns: 1 },
        { provider: "codex", issuerAlias: "b".repeat(16), currency: "EUR", confirmed: true, turns: 2 },
      ],
    },
  });
  expect(writes()[0].subscriptionBoundary.accounts).toBeUndefined();
  expect(JSON.stringify(writes()[0])).not.toContain("reported");
  expect(absent("period-sources")).toBeNull();
  expect(actions().some((step) => step.type === "cancel")).toBe(false);
});

it("discards partial consent on Escape outside IME, dismissal, refreshed receipts and relock", async () => {
  await open();
  change("budget-reset-date", "2098-01-01T12:00");
  click("period-source-lookup");
  await ready("period-sources");
  click("period-source-row-1");
  el("period-source-row-1").focus();
  fireEvent.keyDown(el("period-source-row-1"), { key: "Escape", isComposing: true });
  expect(el("period-source-row-1")).toBeChecked();
  fireEvent.keyDown(el("period-source-row-1"), { key: "Escape", keyCode: 229 });
  expect(el("period-source-row-1")).toBeChecked();
  fireEvent.keyDown(el("period-source-row-1"), { key: "Escape" });
  expect(absent("period-sources")).toBeNull();
  expect(el("period-source-lookup")).toHaveFocus();
  expect(actions().at(-1).type).toBe("cancel");
  expect(el("budget-reset-date")).toBeEnabled();
  expect(el("budget-reset-date")).toHaveValue("2098-01-01T12:00");
  click("period-source-lookup");
  await ready("period-sources");
  expect(el("period-source-row-1")).not.toBeChecked();
  click("period-source-row-2");
  click("period-source-lookup");
  await waitFor(() => expect(el("period-source-row-2")).not.toBeChecked());
  act(() => setLocale("zh-CN"));
  expect(el("period-source-count")).toHaveTextContent("已有 0 / 2 个账户确认日期");
  click("period-source-dismiss");
  expect(el("budget-reset-date")).toBeEnabled();
  expect(absent("period-sources")).toBeNull();
  click("period-source-lookup");
  await ready("period-sources");
  click("period-source-row-1");
  act(() => vault.setState({ securityEpoch: 7, state: "locked" }));
  await waitFor(() => expect(absent("period-sources")).toBeNull());
  expect(writes()).toEqual([]);
});

it("pauses a large schedule, checks both issuer aliases and includes the exact occurrence receipt", async () => {
  await open(true);
  click("period-source-lookup");
  expect(await ready("period-progress")).toHaveTextContent("Verified 0 of 133");
  expect(absent("period-sources")).toBeNull();
  click("period-stop");
  expect(actions().at(-1).type).toBe("cancel");
  click("period-source-lookup");
  await ready("period-continue");
  click("period-continue");
  const panel = await ready("period-sources");
  expect(panel).toHaveTextContent("claude-code · Issuer aaaaaaaaaaaaaaaa");
  expect(panel).toHaveTextContent("claude-code · Issuer bbbbbbbbbbbbbbbb");
  expect(el("period-trigger")).toHaveTextContent("Verified occurrences · 21 · Billed turns · 133");
  expect(actions().filter((s) => s.type === "advance").map((s) => s.checked)).toEqual([0, 16, 32, 48, 64, 80, 96, 112, 128]);
  change("automation-limit", "5");
  click("period-source-row-2");
  expect(el("automation-renew-confirm")).toBeDisabled();
  click("period-source-row-1");
  click("automation-renew-confirm");
  click("automation-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0].subscriptionBoundary).toMatchObject({
    trigger: { kind: "cron", projectId: "billing-api", id: "cron-run-billing-1" },
    coverage: { occurrences: 21, turns: 133 },
    sourceConsents: [{ turns: 61, confirmed: true }, { turns: 72, confirmed: true }],
  });
  expect(writes()[0].subscriptionBoundary.runId).toBeUndefined();
});

it("does not widen ordinary client capabilities and releases stale decisions on capability loss", async () => {
  await open();
  click("period-source-lookup");
  await ready("period-sources");
  click("period-source-row-1");
  const caps = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: caps.filter((c) => c !== "billing.sourceBoundary") }));
  expect(absent("period-sources")).toBeNull();
  expect(absent("period-source-lookup")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  click("period-lookup");
  await ready("period-none");
  expect(absent("period-select")).toBeNull();
  act(() => fleet.setState({ capabilities: caps }));
  click("period-source-lookup");
  await ready("period-sources");
  expect(el("period-source-row-1")).not.toBeChecked();
  expect(writes()).toEqual([]);
});

it("withholds dates when any UTC boundary fails and keeps a manual entry available", async () => {
  await open(false, "sources-mismatch");
  click("period-source-lookup");
  expect(await ready("period-none")).toHaveTextContent("No common dates could be verified");
  expect(el("budget-reset-date")).toBeEnabled();
  expect(absent("period-select")).toBeNull();
  expect(absent("period-sources")).toBeNull();
  expect(writes()).toEqual([]);
});

it("rejects equal-source, partial, out-of-order or mutated consent projections and wrong scan contracts", async () => {
  await open();
  type Projection = {
    separateSources?: true;
    boundary: { provider?: string; sources: Array<{
      reported: { remainingNano: string; previousObservedAtMs: number };
      endMs: number; review: string; currency: string; turns: number; confirmed?: boolean; provider: string; issuerAlias: string;
    }> };
  };
  const patches: Array<(v: Projection) => void> = [
    (v) => { delete v.separateSources; },
    (v) => { v.boundary.provider = "codex"; },
    (v) => { v.boundary.sources.reverse(); },
    (v) => { v.boundary.sources.pop(); },
    (v) => { v.boundary.sources[1].endMs++; },
    (v) => { v.boundary.sources[1].review = v.boundary.sources[0].review; },
    (v) => { v.boundary.sources[1].currency = "XYZ"; },
    (v) => { v.boundary.sources[1].turns = 7; },
    (v) => { v.boundary.sources[1].reported.remainingNano = "-1"; },
    (v) => { v.boundary.sources[1].reported.previousObservedAtMs = Date.now(); },
    (v) => { v.boundary.sources[1].confirmed = true; },
    (v) => { v.boundary.sources[0].provider = "codex"; v.boundary.sources[0].issuerAlias = "b".repeat(16); },
  ];
  for (const mutate of patches) {
    invoke.mockImplementationOnce(invokeOrchestration).mockImplementationOnce(async (cmd, args) => {
      const reply = await invokeOrchestration<{ result: Projection }>(cmd, args);
      mutate(reply.result);
      return reply;
    });
    click("period-source-lookup");
    await ready("period-error");
    expect(absent("period-sources")).toBeNull();
    expect(actions().at(-1).type).toBe("cancel");
  }
  const selected = { scopeKey: "run:run-billing-1", renewalReview: "1".repeat(64), runId: "run-billing-1" };
  const response = { status: "standard", scopeKey: selected.scopeKey, renewalReview: selected.renewalReview,
    target: { runId: selected.runId }, turns: 3, limit: 1024 };
  invoke.mockResolvedValueOnce({ generation: "local", result: { ...response, separateSources: true } });
  await expect(scanPeriod("local", selected, undefined, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ generation: "local", result: { ...response, separateSources: true } });
  await expect(scanPeriod("local", selected)).rejects.toThrow();
  expect(writes()).toEqual([]);
});

it("will not substitute a saved manual date when a complete mixed-source approval expires", async () => {
  await open();
  change("limit", "4");
  change("budget-reset-date", "2098-01-01T12:00");
  vi.useFakeTimers();
  await act(async () => { click("period-source-lookup"); });
  click("period-source-row-1");
  click("period-source-row-2");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  act(() => vi.advanceTimersByTime(300001));
  expect(el("budget-renew")).toBeDisabled();
  expect(el("budget-reset-date")).toBeDisabled();
  expect(absent("period-sources")).toBeNull();
  expect(el("period-error")).toHaveTextContent("could not be verified");
  click("period-source-dismiss");
  expect(el("budget-reset-date")).toBeEnabled();
  expect(el("budget-reset-date")).toHaveValue("2098-01-01T12:00");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  expect(writes()).toEqual([]);
});

function brieflyWithdraw(name: string) {
  const caps = fleet.getState().capabilities;
  expect(caps).toContain(name);
  fleet.setState({ capabilities: caps.filter((s) => s !== name) });
  fleet.setState({ capabilities: caps });
}

async function chooseBoth(automation = false) {
  await open(automation);
  change(automation ? "automation-limit" : "limit", "4");
  change(automation ? "automation-reset-date" : "budget-reset-date", "2098-01-01T12:00");
  click("period-source-lookup");
  if (automation) fireEvent.click(await ready("period-continue"));
  await ready("period-sources");
  click("period-source-row-1");
  click("period-source-row-2");
  click(automation ? "automation-renew-confirm" : "budget-renew-confirm");
  const submit = el(automation ? "automation-renew" : "budget-renew");
  expect(submit).toBeEnabled();
  return submit;
}

it.each([false, true])("withdraws mixed-source approval before a queued renewal, automation %s", async (automation) => {
  const submit = await chooseBoth(automation);
  const ticket = actions().at(-1).ticket;
  act(() => {
    brieflyWithdraw(automation ? "billing.triggerBoundary" : "billing.sourceBoundary");
    submit.click();
  });
  expect(writes()).toEqual([]);
  expect(actions().filter((step) => step.type === "cancel")).toEqual([{ type: "cancel", ticket }]);
  expect(absent("period-sources")).toBeNull();
  expect(el(automation ? "automation-renew-confirm" : "budget-renew-confirm")).not.toBeChecked();
  expect(submit).toBeDisabled();
  click("period-source-lookup");
  if (automation) fireEvent.click(await ready("period-continue"));
  await ready("period-sources");
  expect(el("period-source-count")).toHaveTextContent("0 of 2 accounts");
  expect(actions().at(-1).ticket).not.toBe(ticket);
});

it("will not submit a mixed-source ticket past its deadline if the expiry timer has not run", async () => {
  const submit = await chooseBoth();
  vi.useFakeTimers();
  vi.setSystemTime(Date.now() + 300001);
  fireEvent.click(submit);
  expect(writes()).toEqual([]);
});

it("stops a paused mixed-source ticket at the first interruption even if the selection recovers", async () => {
  await open(true);
  click("period-source-lookup");
  const resume = await ready("period-continue");
  act(() => {
    brieflyWithdraw("billing.periodScan");
    resume.click();
  });
  expect(actions().map((step) => step.type)).toEqual(["beginSources", "cancel"]);
  expect(absent("period-continue")).toBeNull();
  expect(absent("period-sources")).toBeNull();
});

it("refuses interrupted mixed-source receipts after the review has handed its ticket to the writer", async () => {
  const submit = await chooseBoth();
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration(cmd, args);
    if (args?.request?.command === "budget.set") act(() => brieflyWithdraw("billing.sourceBoundary"));
    return value;
  });
  fireEvent.click(submit);
  await waitFor(() => expect(el("budget-read")).toBeEnabled());
  expect(writes()).toHaveLength(1);
  expect(actions().filter((op) => op.type === "cancel")).toEqual([]);
  expect(absent("tools-result")).toBeNull();
  expect(el("tools-error")).toHaveTextContent("Could not confirm the closing amounts");
});

it("ignores unrelated changes during a mixed-source review", async () => {
  const submit = await chooseBoth();
  act(() => brieflyWithdraw("billing.triggerBoundary"));
  fireEvent.click(submit);
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
});
