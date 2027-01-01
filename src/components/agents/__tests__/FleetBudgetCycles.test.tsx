import { useVaultStore as vault } from "../../../stores/vaultStore";
import { Profiler } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetRunTools } from "../FleetRunTools";
import { completeBudgetPeriod, matchingRenewal } from "../budgetPeriod";

type Request = { requestId?: string; command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const listener = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/event", () => ({ listen: listener }));
const initialLocale = getLocale();
const initialUrl = window.location.href;
const scopeKey = "run:run-billing-1";
const next = "2099-01-01T00:00";

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  listener.mockReset().mockResolvedValue(() => {});
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  setLocale("en");
});

afterEach(() => { cleanup(); vault.setState(vault.getInitialState(), true); setLocale(initialLocale); window.history.replaceState({}, "", initialUrl); });

function budgetFixture() {
  const old = Date.now() - 60_000;
  return { scopeKey, renewalReview: "a".repeat(64), limitNano: "1000000000", settledNano: "1000000000", reservedNano: "0", unknownNano: "0",
    resetAtMs: old, actorRecoveryRequired: false, previousPeriodUnresolved: false, historicalSettledNano: "1500000000", lateSettledCarryNano: "500000000",
    closedPeriods: [{ previousResetAtMs: old - 86_400_000, nextResetAtMs: old, previousLimitNano: "2000000000",
      closingSettledNano: "1000000000", closingLateCarryNano: "0" }] };
}

function writes() {
  return invoke.mock.calls.flatMap(([cmd, args]) => {
    const request = args?.request as Request | undefined;
    return cmd === "orchestration_request" && request?.command === "budget.set" ? [request.params] : [];
  });
}

async function mount(tools: (request: Request) => Promise<unknown>) {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  snap.capabilities = ["run.tools"];
  snap.windowLabel = "main";
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    const request = args?.request as Request | undefined;
    if (request?.command.startsWith("budget.")) {
      return { requestId: request.requestId, ...await tools(request) as object };
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
}

function proposePeriod() {
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "2" } });
  fireEvent.change(screen.getByTestId("fleet-budget-reset-date"), { target: { value: next } });
}

async function readBudget() {
  fireEvent.click(screen.getByTestId("fleet-budget-read"));
  return screen.findByTestId("fleet-budget-renew");
}

describe("Fleet explicit budget period renewal", () => {
  it("displays a current main-window warning during refresh and removes it on generation change", async () => {
    await mount(async () => ({}));
    const emit = listener.mock.calls.find(([name]) => name === "orchestration:event")![1];
    const { generation } = fleet.getState();
    const payload = { generation, eventType: "budget.warning_80", seq: "26" };
    act(() => {
      fleet.setState({ loading: true, watermarkSeq: "25", windowLabel: "detached" });
      emit({ payload });
      fleet.setState({ windowLabel: "main" });
      emit({ payload: { ...payload, seq: "25" } });
      emit({ payload: { ...payload, generation: "old" } });
      emit({ payload: { ...payload, seq: "invalid" } });
    });
    expect(screen.queryByTestId("fleet-budget-live-warning")).toBeNull();
    act(() => emit({ payload }));
    expect(screen.getByTestId("fleet-budget-live-warning")).toHaveTextContent("80%");
    act(() => fleet.setState({ generation: "replaced" }));
    expect(screen.queryByTestId("fleet-budget-live-warning")).toBeNull();
  });

  it("exercises the isolated browser receipt fixture while the ordinary preview refuses real budget operations", async () => {
    const request = { requestId: "budget-preview-check", command: "budget.status", params: { scopeKey } };
    expect(await invokeOrchestration("orchestration_request", { request })).toMatchObject({ ok: false,
      error: { messageKey: "orch.error.previewOnly" } });
    window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    await readBudget();
    expect(screen.getByTestId("fleet-budget-renew-confirm")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$1.5");
    expect(screen.getByTestId("fleet-budget-late-carry")).toHaveTextContent("$0.5");
    expect(screen.getByTestId("fleet-budget-warning")).toHaveTextContent("80%");
    fireEvent.click(screen.getByTestId("fleet-budget-closed-toggle"));
    expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("Settled now $1.5 · Added since last renewal $0.5");
    fireEvent.click(screen.getByTestId("fleet-budget-closed-toggle"));
    proposePeriod();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(screen.getByTestId("fleet-budget-renew"));
    expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("New period saved; historical ledger retained.");
    expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$2.5");
    expect(screen.getByTestId("fleet-budget-late-carry")).toHaveTextContent("$0");
    expect(screen.queryByTestId("fleet-budget-warning")).toBeNull();
    const history = screen.getByTestId("fleet-budget-closed-toggle");
    expect(history).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(history);
    expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("Limit $2 · Settled $1 · Late charges $0.5");
    expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("The 80% warning was issued.");
    expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("Settled now $1.5 · Added since last renewal $0");
    fireEvent.click(history);
    expect(screen.getByTestId("fleet-budget-closed")).not.toBeVisible();
    fireEvent.click(screen.getByTestId("fleet-tools-close"));
    await waitFor(() => expect(screen.queryByTestId("fleet-tools-modal")).toBeNull());
    fireEvent.click(screen.getByTestId("fleet-run-tools"));
    fireEvent.click(screen.getByTestId("fleet-budget-read"));
    expect(await screen.findByTestId("fleet-budget-history")).toHaveTextContent("$2.5");
    expect(screen.getByTestId("fleet-budget-late-carry")).toHaveTextContent("$0");
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    // The schedule's persisted budget is an independent identity, not the
    // now-renewed Run's ledger or an implicit transfer of its funding.
    fireEvent.change(screen.getByTestId("fleet-budget-target"), { target: { value: "trigger" } });
    expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
    await readBudget();
    expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$1.5");
    proposePeriod();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(screen.getByTestId("fleet-budget-renew"));
    expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("New period saved");
    expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$2.5");
    expect(writes().at(-1)).toMatchObject({ scopeKey: "trigger:cron-run-billing-1" });
  });

  it("inherits exactly the selected policy and consumes consent when changing targets", async () => {
    const key = "acct:demo|src:codex|env:local|run:*|reset:1546300800000";
    window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    fireEvent.change(screen.getByTestId("fleet-budget-target"), { target: { value: "composite" } });
    expect(screen.getByTestId("fleet-budget-read")).toBeDisabled();
    for (let pass = 0; pass < 2; pass++) {
      fireEvent.change(await screen.findByTestId("fleet-composite-policy"), { target: { value: key } });
      expect(screen.getByTestId("fleet-composite-selected")).toHaveTextContent(key);
      await readBudget();
      expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$1.5");
      expect(screen.getByTestId("fleet-budget-renew-confirm")).not.toBeChecked();
      expect(screen.getByTestId("fleet-limit")).toHaveValue("");
      proposePeriod();
      expect(screen.getByTestId("fleet-budget-set")).toBeDisabled();
      fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
      if (!pass) fireEvent.change(screen.getByTestId("fleet-composite-policy"), { target: { value: "" } });
    }
    fireEvent.click(screen.getByTestId("fleet-budget-renew"));
    await waitFor(() => expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$2.5"));
    expect(writes()).toEqual([{ scopeKey: key, renewalReview: "2".repeat(64), renewExpectedResetAtMs: Date.UTC(2020, 0, 1),
      resetAtMs: Date.parse(next), limitNano: "2000000000", inheritComposite: true }]);
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
  });

  it("rejects mismatched policy pages and clears the previous selection on navigation", async () => {
    let stale = true;
    const keys = Array.from({ length: 10 }, (_, i) => "acct:" + i + "|src:codex|env:local|run:*|reset:200");
    await mount(async ({ params, requestId }) => ({ ok: true, requestId, result: {
      runId: stale ? "other" : params.compositeForRun,
      scopes: params.after ? [] : keys, more: !params.after,
    } }));
    fireEvent.change(screen.getByTestId("fleet-budget-target"), { target: { value: "composite" } });
    const retry = await screen.findByTestId("fleet-composite-retry");
    expect(screen.getByTestId("fleet-budget-read")).toBeDisabled();
    stale = false;
    fireEvent.click(retry);
    fireEvent.change(await screen.findByTestId("fleet-composite-policy"), { target: { value: keys[1] } });
    fireEvent.click(screen.getByTestId("fleet-composite-next"));
    expect(await screen.findByTestId("fleet-composite-policy")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-read")).toBeDisabled();
    fireEvent.click(screen.getByTestId("fleet-composite-prev"));
    expect(await screen.findByTestId("fleet-composite-policy")).toHaveValue("");
    expect(writes()).toEqual([]);
  });

  it("can set an initial future boundary, but ordinary edits of a read current period never move it", async () => {
    const initial = { ...budgetFixture(), resetAtMs: Date.parse(next), settledNano: "0", historicalSettledNano: "0",
      lateSettledCarryNano: "0", closedPeriods: [] };
    await mount(async (request) => request.command === "budget.status"
      ? { ok: true, result: initial } : { ok: true, result: { scopeKey, limitNano: request.params.limitNano } });
    proposePeriod();
    fireEvent.click(screen.getByTestId("fleet-budget-set"));
    await screen.findByTestId("fleet-tools-result");
    expect(writes()).toEqual([{ scopeKey, limitNano: "2000000000", resetAtMs: Date.parse(next) }]);
    fireEvent.click(screen.getByTestId("fleet-budget-read"));
    await waitFor(() => expect(screen.getByTestId("fleet-budget-reset-date")).toBeDisabled());
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "3" } });
    fireEvent.click(screen.getByTestId("fleet-budget-set"));
    await waitFor(() => expect(writes()).toHaveLength(2));
    expect(writes()[1]).toEqual({ scopeKey, limitNano: "3000000000" });
  });

  it("requires matching period history and fresh consent, preserves old charges and sends only the renewal fields and original review", async () => {
    const base = budgetFixture();
    let unresolved = true;
    let exitUnverified = false;
    await mount(async (request) => {
      if (request.command === "budget.status") return { ok: true, result: { ...base, previousPeriodUnresolved: unresolved,
        actorRecoveryRequired: exitUnverified } };
      return { ok: true, result: { ...base, ...request.params, renewalReview: "b".repeat(64), settledNano: "0", historicalSettledNano: "2500000000", lateSettledCarryNano: "0",
        closedPeriods: [...base.closedPeriods, { previousResetAtMs: base.resetAtMs, nextResetAtMs: request.params.resetAtMs,
          previousLimitNano: base.limitNano, closingSettledNano: base.settledNano, closingLateCarryNano: base.lateSettledCarryNano }] } };
    });
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
    proposePeriod();
    await readBudget();
    expect(screen.getByTestId("fleet-budget-set")).toBeDisabled();
    expect(screen.getByTestId("fleet-turn-mode")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-renew-confirm")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-renew-status")).toHaveTextContent("Settle unresolved charges");
    expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$1.5");
    expect(screen.getByTestId("fleet-budget-late-carry")).toHaveTextContent("$0.5");
    expect(writes()).toEqual([]);

    unresolved = false;
    exitUnverified = true;
    await readBudget();
    expect(screen.getByTestId("fleet-budget-renew-confirm")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-renew-status")).toHaveTextContent("without verified exit or complete accounting");
    expect(writes()).toEqual([]);
    exitUnverified = false;
    await readBudget();
    const consent = screen.getByTestId("fleet-budget-renew-confirm");
    const renew = screen.getByTestId("fleet-budget-renew");
    expect(consent).not.toBeChecked();
    expect(renew).toBeDisabled();
    fireEvent.click(consent);
    expect(renew).toBeEnabled();
    fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "3" } });
    expect(consent).not.toBeChecked();
    expect(renew).toBeDisabled();
    fireEvent.click(consent);
    fireEvent.change(screen.getByTestId("fleet-budget-reset-date"), { target: { value: "2099-02-01T00:00" } });
    expect(renew).toBeDisabled();
    fireEvent.change(screen.getByTestId("fleet-budget-reset-date"), { target: { value: next } });
    fireEvent.click(consent);
    fireEvent.click(renew);
    expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("New period saved; historical ledger retained.");
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    expect(screen.getByTestId("fleet-budget-reset-date")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-history")).toHaveTextContent("$2.5");
    expect(screen.getByTestId("fleet-budget-late-carry")).toHaveTextContent("$0");
    expect(writes()).toEqual([{ scopeKey, limitNano: "3000000000", resetAtMs: Date.parse(next), renewExpectedResetAtMs: base.resetAtMs, renewalReview: base.renewalReview }]);
  });

  it("does not display a balance with a matching request id but no scope", async () => {
    await mount(async () => ({ ok: true, result: { ...budgetFixture(), scopeKey: undefined } }));
    fireEvent.click(screen.getByTestId("fleet-budget-read"));
    await waitFor(() => expect(screen.getByTestId("fleet-budget-read")).toBeEnabled());
    expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
    expect(screen.getByTestId("fleet-tools-error")).toHaveTextContent("Missing or invalid response");
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    expect(writes()).toEqual([]);
  });

  it("does not put an unrecognized rejection detail in the budget dialog", async () => {
    await mount(async () => ({ ok: false, error: { code: "SCOPE_DENIED", retryable: false, messageKey: "private account example" } }));
    fireEvent.click(screen.getByTestId("fleet-budget-read"));
    const warning = await screen.findByTestId("fleet-tools-error");
    expect(warning).not.toHaveTextContent("private account example");
    expect(warning).toHaveTextContent("Budget request declined");
    expect(writes()).toEqual([]);
  });

  it("rejects mismatched and incomplete status without fabricating consent or history", async () => {
    const base = budgetFixture();
    let status = { ...base, scopeKey: "run:other" } as Partial<typeof base>;
    await mount(async () => ({ ok: true, result: status }));
    proposePeriod();
    fireEvent.click(screen.getByTestId("fleet-budget-read"));
    await screen.findByTestId("fleet-tools-error");
    expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
    expect(screen.queryByTestId("fleet-budget-renew-confirm")).toBeNull();
    expect(screen.queryByTestId("fleet-budget-history")).toBeNull();

    status = { ...base, closedPeriods: undefined };
    const renew = await readBudget();
    expect(renew).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-renew-confirm")).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-renew-status")).toHaveTextContent("Incomplete or unavailable history");
    expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
    expect(writes()).toEqual([]);
  });

  it("refuses renewal when exit evidence is absent or the archive does not join the active period", async () => {
    const base = budgetFixture();
    const old = base.closedPeriods[0];
    const broken = [
      { ...base, actorRecoveryRequired: undefined },
      { ...base, renewalReview: undefined },
      { ...base, renewalReview: "bad" },
      { ...base, closedPeriods: [{ ...old, nextResetAtMs: old.nextResetAtMs - 1 }] },
      { ...base, closedPeriods: [old, old] },
      { ...base, closedPeriods: [{ ...old, closingSettledNano: (1n << 128n).toString() }] },
    ];
    await mount(async () => ({ ok: true, result: broken.shift() }));
    proposePeriod();
    for (let i = 0; i < 6; i++) {
      await readBudget();
      await waitFor(() => expect(screen.getByTestId("fleet-budget-read")).toBeEnabled());
      expect(screen.getByTestId("fleet-budget-renew-confirm")).toBeDisabled();
      expect(screen.queryByTestId("fleet-budget-closed-toggle")).toBeNull();
    }
    expect(broken).toHaveLength(0);
    expect(writes()).toEqual([]);
  });

  it("clears consent after refused renewal or malformed success; requires a fresh explicit status and confirmation", async () => {
    const base = budgetFixture();
    let refuse = true;
    await mount(async (request) => {
      if (request.command === "budget.status") return { ok: true, result: base };
      if (refuse) return { ok: false, error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.budgetPreviousPeriodUnresolved" } };
      // A matching scope/date echo without the old/new archive record is not a renewal receipt.
      return { ok: true, result: { ...base, ...request.params, settledNano: "0" } };
    });
    proposePeriod();
    await readBudget();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(screen.getByTestId("fleet-budget-renew"));
    expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Settle unresolved charges");
    expect(screen.queryByTestId("fleet-budget-renew-confirm")).toBeNull();
    expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
    refuse = false;
    const renew = await readBudget();
    expect(renew).toBeDisabled();
    expect(screen.getByTestId("fleet-budget-renew-confirm")).not.toBeChecked();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(renew);
    await screen.findByTestId("fleet-tools-error");
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
    expect(writes()).toHaveLength(2);
  });

  it("rejects a changed closing amount and requires a new review before renewing", async () => {
    window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&closingCorrection=1");
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    await readBudget();
    proposePeriod();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(screen.getByTestId("fleet-budget-renew"));
    expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("No new period was opened");
    expect(screen.queryByTestId("fleet-budget-renew-confirm")).toBeNull();
    expect(writes()).toHaveLength(1);
    const renew = await readBudget();
    expect(screen.getByTestId("fleet-budget-late-carry")).toHaveTextContent("$0.75");
    expect(renew).toBeDisabled();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(renew);
    expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("New period saved");
    expect(writes().map((w) => w.renewalReview)).toEqual(["1".repeat(64), "5".repeat(64)]);
  });

  it("does not claim renewal when a late correction changed the closing ledger after consent", async () => {
    const base = budgetFixture();
    await mount(async (request) => request.command === "budget.status" ? { ok: true, result: base } : {
      ok: true, result: { ...base, ...request.params, renewalReview: "b".repeat(64), settledNano: "0", historicalSettledNano: "2500000001",
        lateSettledCarryNano: "0", closedPeriods: [{ previousResetAtMs: base.resetAtMs, nextResetAtMs: request.params.resetAtMs,
          previousLimitNano: base.limitNano, closingSettledNano: "1000000001", closingLateCarryNano: base.lateSettledCarryNano },
          ...base.closedPeriods] },
    });
    proposePeriod();
    await readBudget();
    fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
    fireEvent.click(screen.getByTestId("fleet-budget-renew"));
    expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Read this budget again");
    expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
    expect(writes()).toHaveLength(1);
  });

  it("discards a delayed read from another Run rather than applying its history to the new scope", async () => {
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
    fleet.setState({ windowLabel: "main", generation: snap.generation, connected: true, tasks: snap.tasks });
    let resolveRead: ((result: unknown) => void) | undefined;
    invoke.mockImplementation(async (cmd, args) => {
      if ((args?.request as Request | undefined)?.command === "budget.status") return new Promise((resolve) => { resolveRead = resolve; });
      return invokeOrchestration(cmd, args);
    });
    const props = { run: snap.runs[0], task: snap.tasks[0], onClose: vi.fn() };
    const view = render(<FleetRunTools {...props} />);
    fireEvent.click(screen.getByTestId("fleet-budget-read"));
    expect(screen.getByTestId("fleet-budget-read")).toBeDisabled();
    view.rerender(<FleetRunTools {...props} run={snap.runs[1]} />);
    await act(async () => resolveRead?.({ ok: true, result: budgetFixture() }));
    await waitFor(() => expect(screen.getByTestId("fleet-budget-read")).toBeEnabled());
    expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
    expect(screen.queryByTestId("fleet-budget-history")).toBeNull();
    expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
  });
});

it("accepts the first budget read as soon as the paused schedule appears", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
  let clicked = false;
  const firstRead = () => {
    if (clicked || screen.queryByTestId("fleet-automation-toggle")?.textContent !== "Resume schedule") return;
    const button = screen.queryByTestId("fleet-automation-budget-read");
    if (!button) return;
    clicked = true;
    button.click();
  };
  render(<Profiler id="archived" onRender={firstRead}><AgentsPlatformView /></Profiler>);
  fireEvent.click(await screen.findByTestId("fleet-automation-open"));
  fireEvent.change(await screen.findByTestId("fleet-automation-select"), { target: { value: "cron-archived-history" } });
  expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Disable schedule");
  fireEvent.click(screen.getByTestId("fleet-automation-toggle"));
  await waitFor(() => expect(clicked).toBe(true));
  const reads = invoke.mock.calls.map(([, args]) => args?.request as Request | undefined)
    .filter((req) => req?.command === "budget.status");
  expect(reads.map((req) => req?.params)).toEqual([{ scopeKey: "trigger:cron-archived-history" }]);
  await waitFor(() => expect(screen.getByTestId("fleet-automation-budget"))
    .toHaveTextContent("Limit 2 · Settled 1 · Reserved 0 · Unknown 0 (USD)"));
});

it("manages an archived-origin schedule and its budget independently of Run task selection", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-automation-open"));
  fireEvent.change(await screen.findByTestId("fleet-automation-select"), { target: { value: "cron-archived-history" } });
  expect(screen.getByTestId("fleet-automation-modal")).toHaveTextContent("retired-project");
  fireEvent.click(screen.getByTestId("fleet-automation-toggle"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Resume schedule"));
  fireEvent.click(screen.getByTestId("fleet-automation-budget-read"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-budget")).toHaveTextContent("Limit 2 · Settled 1 · Reserved 0 · Unknown 0 (USD)"));
  fireEvent.click(screen.getByTestId("fleet-budget-closed-toggle"));
  expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("Limit $2 · Settled $1 · Late charges $0");
  fireEvent.change(screen.getByTestId("fleet-automation-limit"), { target: { value: "4" } });
  fireEvent.click(screen.getByTestId("fleet-automation-budget-save"));
  await screen.findByText("Saved · trigger:cron-archived-history");
  expect(writes().at(-1)).toEqual({ scopeKey: "trigger:cron-archived-history", limitNano: "4000000000" });
  fireEvent.click(screen.getByTestId("fleet-automation-budget-read"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-budget")).toHaveTextContent("Limit 4 · Settled 1 · Reserved 0 · Unknown 0 (USD)"));
  fireEvent.click(screen.getByTestId("fleet-automation-toggle"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Disable schedule"));
});

it("requires an explicit legacy credential confirmation and separate resume", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-automation-open"));
  fireEvent.change(await screen.findByTestId("fleet-automation-select"), { target: { value: "cron-legacy-credential" } });
  expect(screen.getByTestId("fleet-automation-modal")).toHaveTextContent("This older registration does not prove whether credentials were required.");
  fireEvent.click(screen.getByTestId("fleet-automation-confirm-no-credential"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Resume schedule"));
  expect(screen.queryByTestId("fleet-automation-confirm-no-credential")).toBeNull();
  const writes = () => invoke.mock.calls.map(([,args]) => args?.request as Request | undefined).filter((req) => req?.command === "trigger.register").map((req) => req?.params);
  expect(writes()).toEqual([{id: "cron-legacy-credential", confirmNoCredentialRequired: true}]);
  fireEvent.click(screen.getByTestId("fleet-automation-toggle"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Disable schedule"));
  expect(writes()).toEqual([{id: "cron-legacy-credential", confirmNoCredentialRequired: true}, {id: "cron-legacy-credential", enabled: true}]);
});

function mountHeldPeriod() {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&pendingTurns=1");
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
}

it("requires consent specific to outstanding holds, preserves their split and checks the new warning", async () => {
  mountHeldPeriod();
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  const button = await readBudget();
  expect(button).toHaveTextContent("Open period with holds");
  expect(screen.getByTestId("fleet-budget-hold-review")).toHaveTextContent("$1.25 reserved and $0.5 unresolved");
  proposePeriod();
  expect(button).toBeDisabled();
  const consent = screen.getByRole("checkbox", { name: /confirm opening the next period with these holds/ });
  fireEvent.click(consent);
  expect(button).toBeEnabled();
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "2.00" } });
  expect(consent).not.toBeChecked();
  expect(writes()).toEqual([]);
  fireEvent.click(consent);
  fireEvent.click(button);
  expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("Dispatch and resume remain blocked");
  expect(writes()).toEqual([{ scopeKey, limitNano: "2000000000", resetAtMs: Date.parse(next),
    renewExpectedResetAtMs: Date.UTC(2020, 0, 1), renewalReview: "1".repeat(64), carryReview: "b".repeat(64) }]);
  expect(screen.queryByTestId("fleet-budget-hold-review")).toBeNull();
  expect(screen.getByTestId("fleet-budget-warning")).toHaveTextContent("80%");
  fireEvent.click(screen.getByTestId("fleet-budget-closed-toggle"));
  expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("Held at close · $1.25 reserved · $0.5 unresolved");
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("关账时冻结");
});

it("retains the individual schedule when opening a period with holds and leaves the trigger untouched", async () => {
  mountHeldPeriod();
  fireEvent.click(await screen.findByTestId("fleet-automation-open"));
  fireEvent.change(await screen.findByTestId("fleet-automation-select"), { target: { value: "cron-run-billing-1" } });
  fireEvent.click(await screen.findByTestId("fleet-automation-budget-read"));
  await screen.findByText(/Carry \$1.25 reserved/);
  fireEvent.change(screen.getByTestId("fleet-automation-limit"), { target: { value: "4" } });
  fireEvent.change(screen.getByLabelText(/Budget period end/), { target: { value: next } });
  const button = screen.getByRole("button", { name: "Open period with holds" });
  expect(button).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox", { name: /confirm opening the next period with these holds/ }));
  fireEvent.click(button);
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toEqual([expect.objectContaining({ scopeKey: "trigger:cron-run-billing-1", limitNano: "4000000000",
    renewalReview: "3".repeat(64), carryReview: "b".repeat(64) })]);
  expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Disable schedule");
});

it("does not authorize a missing, malformed or previously carried balance", async () => {
  const base = { ...budgetFixture(), blocked: true, reservedNano: "100", actorRecoveryRequired: true };
  let value = { ...base, carryReview: "" };
  await mount(async () => ({ ok: true, result: value }));
  proposePeriod();
  for (const changed of [{ carryReview: "x" }, { carryReview: "b".repeat(64), blocked: false },
    { carryReview: "b".repeat(64), previousPeriodUnresolved: true }]) {
    value = { ...base, ...changed };
    expect(await readBudget()).toBeDisabled();
    expect(screen.queryByTestId("fleet-budget-hold-review")).toBeNull();
  }
  expect(writes()).toEqual([]);
});

it("rejects receipts that drop, relabel, underreport or prematurely release reviewed holds", () => {
  const before = { ...budgetFixture(), carryReview: "b".repeat(64), reservedNano: "300", unknownNano: "500", blocked: true };
  const nextReset = Date.parse(next);
  const closed = { previousResetAtMs: before.resetAtMs, nextResetAtMs: nextReset, previousLimitNano: before.limitNano,
    closingSettledNano: before.settledNano, closingLateCarryNano: before.lateSettledCarryNano, closingReservedNano: "300", closingUnknownNano: "500" };
  const after = { ...before, renewalReview: "c".repeat(64), limitNano: "1000", settledNano: "0", lateSettledCarryNano: "0",
    historicalSettledNano: "2500000000", resetAtMs: nextReset, carryReview: undefined, previousPeriodUnresolved: true,
    blocked: true, blockReason: "orch.error.budgetPreviousPeriodUnresolved", warned80: true, closedPeriods: [closed, ...before.closedPeriods] };
  expect(matchingRenewal(after, scopeKey, before, nextReset, "1000")).toBe(true);
  for (const patch of [{ blocked: false }, { previousPeriodUnresolved: false }, { blockReason: undefined }, { warned80: false },
    { reservedNano: "500", unknownNano: "300" }, { reservedNano: "0" }, { carryReview: before.carryReview },
    { closedPeriods: [{ ...closed, closingReservedNano: "0" }] }, { closedPeriods: [{ ...closed, closingUnknownNano: undefined }] }]) {
    expect(matchingRenewal({ ...after, ...patch }, scopeKey, before, nextReset, "1000")).toBe(false);
  }
});

it("checks corrected periods against the displayed historical totals and live hold split", () => {
  const base = budgetFixture();
  const current = { settledNano: "1500000000", increaseNano: "500000000", creditNano: "500000000",
    reservedNano: "0", unknownNano: "0" };
  const report = (change: Partial<typeof current>) => ({
    ...base, periodAdjustments: { [base.closedPeriods[0].previousResetAtMs]: { ...current, ...change } },
  });
  expect(completeBudgetPeriod(report({}), scopeKey)).toBe(true);
  expect(completeBudgetPeriod({ ...base, periodAdjustments: {} }, scopeKey)).toBe(false);
  expect(completeBudgetPeriod({ ...base, periodAdjustments: { "1": current } }, scopeKey)).toBe(false);
  for (const change of [{ creditNano: "-1" }, { creditNano: (1n << 128n).toString() },
    { increaseNano: "1000000000" }, { settledNano: "1499999999" }, { reservedNano: "1" }, { unknownNano: "1" }]) {
    expect(completeBudgetPeriod(report(change), scopeKey)).toBe(false);
  }
  const pending = { ...report({ reservedNano: "1" }), reservedNano: "1" };
  expect(completeBudgetPeriod(pending, scopeKey)).toBe(false);
  expect(completeBudgetPeriod({ ...pending, previousPeriodUnresolved: true }, scopeKey)).toBe(true);
});
