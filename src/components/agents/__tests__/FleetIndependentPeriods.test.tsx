import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  inspectIndependent, validIndependentEvidence, type IndependentEvidence,
} from "../../../lib/orchestration/independentPeriods";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { independentExample } from "../../../stubs/commands/orchestrationBudget";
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
const writes = () => invoke.mock.calls.flatMap(([, a]) => a?.request?.command === "budget.set" ? [a.request.params] : []);
const actions = () => invoke.mock.calls.flatMap(([, a]) => a?.request?.action?.type === "independentPeriods" ? [a.request.action.operation] : []);
const generation = "browser-stub-gen-1";
const runId = "run-billing-1";
const accountKey = "acct:demo|src:codex|env:local|run:run-billing-1|reset:1546300800000";
const target = { runId, scopeKey: "run:" + runId, renewalReview: "1".repeat(64), resetAtMs: Date.UTC(2020, 0, 1) };
const end = "2098-01-01T12:00";

function seed(mode = "1", held = false) {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources-mismatch&periodWindows=1&localPeriod=1"
    + "&accountPeriod=" + (mode === "bulk" ? "bulk" : "1") + "&independentPeriods=" + mode + (held ? "&pendingTurns=1" : ""));
  resetOrchestrationStub();
}

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  seed();
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  vi.useRealTimers();
});

async function open(mode = "1", held = false) {
  seed(mode, held);
  render(<AgentsPlatformView />);
  fireEvent.click(await ready("run-tools"));
  click("budget-read");
  await ready("independent-read");
}

async function choose() {
  click("independent-read");
  const card = await ready("independent-result");
  expect(card).toHaveTextContent("no verified period covers all accounts");
  expect(card).toHaveTextContent("The latest verified period has ended");
  expect(card).toHaveTextContent("No billed turns");
  expect(card).not.toHaveTextContent("acct:demo");
  expect(absent("independent-choice-1")).toBeNull();
  expect(el("independent-open")).toBeDisabled();
  click("independent-choice-2");
  expect(el("independent-open")).toBeEnabled();
  click("independent-open");
}

it("routes one eligible account only after a second complete read and two matching budget status receipts", async () => {
  await open();
  change("limit", "3");
  change("budget-reset-date", "2097-01-01T12:00");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  await choose();
  expect(await ready("independent-destination")).toHaveTextContent("codex");
  await ready("account-period-scope");
  expect(el("independent-destination")).toHaveFocus();
  expect(el("independent-warning")).toHaveTextContent("Dispatch can still be blocked");
  expect(absent("period-lookup")).toBeNull();
  expect(el("budget-target")).toHaveValue("composite");
  expect(el("budget-reset-date")).toHaveValue("");
  expect(el("limit")).toHaveValue("");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(actions().map((a) => a.type)).toEqual(["begin", "advance", "select", "advance"]);
  expect(actions()[2]).toMatchObject({ accountAlias: "e".repeat(16), confirmed: true, ticket: actions()[1].ticket });
  const reads = invoke.mock.calls.flatMap(([, a]) => a?.request?.command === "budget.status" ? [a.request.params.scopeKey] : []);
  expect(reads).toEqual([target.scopeKey, accountKey, target.scopeKey]);
  expect(writes()).toHaveLength(0);

  change("limit", "4");
  change("budget-reset-date", end);
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-check");
  await ready("local-period-offer");
  click("local-period-account-1");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ scopeKey: accountKey, inheritComposite: true, renewalReview: "9".repeat(64),
    limitNano: "4000000000", resetAtMs: Date.parse(end), subscriptionBoundary: { runId, accountScope: true,
      accountConsents: [{ accountAlias: "e".repeat(16), confirmed: true }] } });
  expect(writes()[0].subscriptionBoundary.batch.ticket).not.toBe(actions()[1].ticket);
  expect(JSON.stringify(writes())).not.toMatch(/reference|issuedAtMs|reportId|remainingNano/);
  expect(el("independent-warning")).toHaveTextContent("original run budget still applies");
  click("independent-return");
  expect(el("budget-target")).toHaveFocus();
  expect(el("budget-target")).toHaveValue("run");
  expect(absent("budget-renew")).toBeNull();
  click("budget-read");
  fireEvent.click(await ready("independent-read"));
  expect(await ready("independent-result")).toHaveTextContent("has not reached its end date");
  expect(absent("independent-open")).toBeNull();
  expect(writes()).toHaveLength(1);
});

it("preserves the untouched run form when the owner withdraws or dismisses a choice", async () => {
  await open();
  change("limit", "3");
  change("budget-reset-date", end);
  click("independent-read");
  fireEvent.click(await ready("independent-choice-2"));
  click("independent-choice-2");
  expect(el("independent-open")).toBeDisabled();
  const button = el("independent-dismiss");
  button.focus();
  fireEvent.keyDown(button, { key: "Escape", keyCode: 229, isComposing: true });
  expect(el("independent-result")).toBeVisible();
  fireEvent.keyDown(button, { key: "Escape" });
  expect(el("independent-read")).toHaveFocus();
  expect(absent("independent-result")).toBeNull();
  expect(actions().at(-1)).toMatchObject({ type: "cancel", ticket: actions()[1].ticket });
  expect(el("budget-reset-date")).toHaveValue(end);
  expect(el("limit")).toHaveValue("3");
  expect(writes()).toHaveLength(0);
});

it("pauses each large review before progress and discards cancelled or replaced choices", async () => {
  await open("bulk");
  click("independent-read");
  await ready("independent-continue");
  expect(el("independent-progress")).toHaveAttribute("aria-valuemax", "131");
  expect(absent("independent-result")).toBeNull();
  click("independent-dismiss");
  await ready("independent-stopped");
  click("independent-read");
  fireEvent.click(await ready("independent-continue"));
  fireEvent.click(await ready("independent-choice-2"));
  click("independent-open");
  await ready("independent-continue");
  expect(absent("independent-destination")).toBeNull();
  expect(actions().at(-1).type).toBe("select");
  click("independent-continue");
  await ready("account-period-scope");
  expect(actions().filter((a) => a.type === "advance")).toHaveLength(18);
  expect(writes()).toHaveLength(0);
});

it("never opens a policy on an internal gap, an ambiguous issuer, duplicate policies or a held source", async () => {
  for (const [mode, reason] of [["gap", "Missing reports from"], ["identity", "ambiguous"],
    ["duplicate", "ambiguous"], ["held", "Pending settlement"]]) {
    await open(mode, mode === "held");
    click("independent-read");
    expect(await ready("independent-result")).toHaveTextContent(reason);
    expect(absent("independent-choice-2")).toBeNull();
    expect(absent("independent-open")).toBeNull();
    expect(writes()).toHaveLength(0);
    cleanup();
    fleet.setState(fleet.getInitialState(), true);
  }
});

it("keeps changed evidence or stale authoritative account status out of the account page", async () => {
  for (const mode of ["changed", "stale", "earlier"]) {
    await open(mode);
    await choose();
    await ready("independent-error");
    expect(el("budget-target")).toHaveValue("run");
    expect(absent("independent-destination")).toBeNull();
    expect(writes()).toHaveLength(0);
    cleanup();
    fleet.setState(fleet.getInitialState(), true);
  }
});

it("hides the entry outside the main window and clears choices on a Vault or owner change", async () => {
  await open();
  const { capabilities, subscriptionId } = fleet.getState();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(absent("independent-read")).toBeNull();
  act(() => fleet.setState({ windowLabel: "main", capabilities: capabilities.filter((v) => v !== "billing.accountRollover") }));
  expect(absent("independent-read")).toBeNull();
  act(() => fleet.setState({ capabilities }));
  click("budget-read");
  fireEvent.click(await ready("independent-read"));
  fireEvent.click(await ready("independent-choice-2"));
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(absent("independent-result")).toBeNull();
  act(() => fleet.setState({ subscriptionId }));
  await choose();
  await ready("account-period-scope");
  act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(absent("independent-destination")).toBeNull();
  expect(absent("account-period-scope")).toBeNull();
  act(() => vault.setState({ state: "unlocked" }));
  expect(absent("independent-destination")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it.each([accountKey, target.scopeKey])("rejects an earlier request's otherwise exact %s readback", async (stale) => {
  await open();
  const reads: string[] = [];
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    if (args?.request?.command !== "budget.status") return reply;
    const key = args.request.params.scopeKey;
    reads.push(key);
    return key === stale ? { ...reply as object, requestId: "earlier" } : reply;
  });
  await choose();
  await waitFor(() => expect(absent("independent-error") || absent("independent-destination")).toBeTruthy());
  expect(absent("independent-destination")).toBeNull();
  expect(el("independent-error")).toBeVisible();
  expect(reads).toEqual(stale === accountKey ? [accountKey] : [accountKey, target.scopeKey]);
  expect(el("budget-target")).toHaveValue("run");
  expect(writes()).toHaveLength(0);
});

function interrupt(reason: string) {
  const { capabilities, subscriptionId, runs, tasks } = fleet.getState();
  if (reason === "Vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else if (reason === "subscription") {
    fleet.setState({ subscriptionId: "other" });
    fleet.setState({ subscriptionId });
  } else if (reason === "visibility") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (reason === "task") {
    fleet.setState({ tasks: [...tasks, ...tasks] });
    fleet.setState({ tasks });
  } else if (reason === "run") {
    fleet.setState({ runs: [...runs, ...runs] });
    fleet.setState({ runs });
  } else {
    expect(capabilities).toContain(reason);
    fleet.setState({ capabilities: capabilities.filter((cap) => cap !== reason) });
    fleet.setState({ capabilities });
  }
}

const interruptions = ["Vault", "subscription", "visibility", "task", "run", "run.tools", "billing.independentPeriods"];
it.each(interruptions)("retires a selected account on transient loss of %s before another click", async (reason) => {
  await open();
  click("independent-read");
  fireEvent.click(await ready("independent-choice-2"));
  const old = el("independent-open");
  const ticket = actions().at(-1).ticket;
  act(() => {
    interrupt(reason);
    old.click();
  });
  expect(actions().filter((op) => op.type === "select")).toHaveLength(0);
  expect(actions().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket }]);
  expect(absent("independent-result")).toBeNull();
  expect(absent("independent-destination")).toBeNull();
  expect(writes()).toHaveLength(0);
  await choose();
  await ready("independent-destination");
});

it("requires the independent grant to survive an in-flight read and the subsequent account form", async () => {
  await open();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const reads: string[] = [];
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.command === "budget.status") {
      reads.push(args.request.params.scopeKey);
      if (args.request.params.scopeKey === accountKey) await gate;
    }
    return invokeOrchestration(cmd, args);
  });
  await choose();
  await waitFor(() => expect(reads).toEqual([accountKey]));
  act(() => interrupt("billing.independentPeriods"));
  await act(async () => release());
  expect(reads).toEqual([accountKey]);
  expect(absent("independent-destination")).toBeNull();
  await choose();
  await ready("independent-destination");
  change("limit", "4");
  act(() => interrupt("billing.accountRollover"));
  expect(el("budget-target")).toHaveValue("run");
  expect(el("limit")).toHaveValue("");
  expect(absent("independent-destination")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("keeps the selected account through unrelated changes and grant reordering", async () => {
  await open();
  click("independent-read");
  fireEvent.click(await ready("independent-choice-2"));
  act(() => fleet.setState({ capabilities: [...fleet.getState().capabilities].reverse().concat("other") }));
  click("independent-open");
  await ready("independent-destination");
  expect(writes()).toHaveLength(0);
});

it("drops a delayed account readback after an edit and keeps the newer amount", async () => {
  await open();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.command === "budget.status" && args.request.params.scopeKey === accountKey) await gate;
    return invokeOrchestration(cmd, args);
  });
  await choose();
  await waitFor(() => expect(actions().filter((op) => op.type === "advance")).toHaveLength(2));
  change("limit", "7");
  await act(async () => release());
  expect(el("limit")).toHaveValue("7");
  expect(el("budget-target")).toHaveValue("run");
  expect(absent("independent-destination")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("rejects spliced report dates, amounts, expired rows, extra fields and counterfeit choices", async () => {
  const begin = { type: "begin", runId, scopeKey: target.scopeKey, renewalReview: target.renewalReview };
  const start = independentExample(begin) as { ticket: string };
  const raw = independentExample({ type: "advance", ticket: start.ticket, checked: 0 }) as IndependentEvidence;
  expect(validIndependentEvidence(raw, target.resetAtMs, 2)).toBe(true);
  for (const alter of [
    (v: IndependentEvidence) => { v.accounts[1].reports[1].startMs++; },
    (v: IndependentEvidence) => { v.accounts[1].reports[0].usedNano = "1"; },
    (v: IndependentEvidence) => { v.accounts[0].current = true; },
    (v: IndependentEvidence) => { v.accounts[0].reference = "f".repeat(64); },
    (v: IndependentEvidence) => { v.accounts.reverse(); },
    (v: IndependentEvidence) => { v.accounts[1].state = "ambiguous"; },
    (v: IndependentEvidence) => { v.accounts[1].reports[0].revision = "8"; },
    (v: IndependentEvidence) => { v.allCurrent = true; },
    (v: IndependentEvidence) => { v.frozen = true; },
    (v: IndependentEvidence) => { Object.assign(v.accounts[1], { account: "demo" }); },
  ]) {
    const invalid = structuredClone(raw);
    alter(invalid);
    expect(validIndependentEvidence(invalid, target.resetAtMs, 2)).toBe(false);
  }
});

it("requires a new scan with the same ticket, deadline and exact owner before navigation", async () => {
  invoke.mockImplementation(async (_cmd, args) => ({ generation, result: independentExample(args.request.action.operation) }));
  const first = await inspectIndependent(generation, target);
  if (first.status !== "scanning") throw new Error();
  const done = await inspectIndependent(generation, target, first.progress);
  if (done.status !== "compared") throw new Error();
  const choice = { account: done.evidence.accounts[1], progress: done.progress };
  const checking = await inspectIndependent(generation, target, undefined, choice);
  if (checking.status !== "scanning") throw new Error();
  const route = await invokeOrchestration<{ result: { route: Record<string, unknown> } }>("orchestration_subscription_balance",
    { request: { generation, action: { type: "independentPeriods",
      operation: { type: "advance", ticket: checking.progress.ticket, checked: 0 } } } });
  for (const invalid of [{ accountAlias: "1".repeat(16) }, { scopeKey: accountKey.replace("run-billing-1", "*") },
    { reference: "0".repeat(64) }, { endMs: Date.now() - 1 }, { account: "exposed" }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...route.result, route: { ...route.result.route, ...invalid } } });
    await expect(inspectIndependent(generation, target, checking.progress, choice)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation, result: { ...route.result, expiresAtMs: checking.progress.expiresAtMs + 1 } });
  await expect(inspectIndependent(generation, target, checking.progress, choice)).rejects.toThrow();
});

it("offers no partial output on malformed, absent or over-limit histories", async () => {
  for (const [mode, result] of [["partial", "error"], ["absent", "absent"], ["limit", "limit"]]) {
    await open(mode);
    click("independent-read");
    await ready("independent-" + result);
    expect(absent("independent-result")).toBeNull();
    expect(absent("independent-open")).toBeNull();
    expect(writes()).toHaveLength(0);
    cleanup();
    fleet.setState(fleet.getInitialState(), true);
  }
});

it.each(["begin", "advance"])("releases a stale %s ticket exactly once across relock and delayed delivery", async (hold) => {
  await open();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  let received = "";
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    const action = args?.request?.action;
    if (action?.type === "independentPeriods" && action.operation.type === hold) {
      received = (reply as { result: { ticket: string } }).result.ticket;
      await gate;
    }
    return reply;
  });
  click("independent-read");
  await waitFor(() => expect(received).toBeTruthy());
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  await act(async () => release());
  expect(actions().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket: received }]);
  expect(absent("independent-result")).toBeNull();
  expect(writes()).toHaveLength(0);
});
