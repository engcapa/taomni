import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  accountProvider, allRunsProvider, inspectRollover, localDecision, matchesRollover, validLocalOffer,
} from "../../../lib/orchestration/periodRollover";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { periodExample } from "../../../stubs/commands/orchestrationBudget";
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
const actions = () => invoke.mock.calls.flatMap(([, a]) => a?.request?.action?.type === "periodScan" ? [a.request.action.operation] : []);
const generation = "browser-stub-gen-1";
const runId = "run-billing-1";
const scopeKey = "acct:demo|src:codex|env:local|run:*|reset:1546300800000";
const target = { runId, scopeKey, renewalReview: "2".repeat(64) };
const end = "2098-01-01T12:00";
const terms = { expectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.parse(end), limitNano: "4000000000" };
const begin = { type: "beginAccountRuns", target: { runId }, scopeKey, renewalReview: target.renewalReview, terms };

function example(mode = "runs", held = false, stale = false) {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources-mismatch&accountPeriod="
    + mode + "&localPeriod=" + (stale ? "stale" : "1") + (held ? "&pendingTurns=1" : ""));
  resetOrchestrationStub();
}

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  example();
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function select(key = scopeKey) {
  render(<AgentsPlatformView />);
  fireEvent.click(await ready("run-tools"));
  change("budget-target", "composite");
  await ready("composite-policy");
  change("composite-policy", key);
  expect(el("composite-selected")).toHaveTextContent(key);
  click("budget-read");
  await ready("period-lookup");
}

function enter() {
  expect(el("local-period-check")).toBeDisabled();
  change("limit", "4");
  expect(el("local-period-check")).toBeDisabled();
  change("budget-reset-date", end);
  expect(el("local-period-check")).toBeEnabled();
  click("local-period-check");
}

const grant = () => {
  click("local-period-account-1");
  click("account-run-1");
  click("account-run-2");
  click("account-runs-consent");
};

it.each([true, false])("moves focus with the review only if it still belongs to the request, leave=%s", async (leave) => {
  await select();
  change("limit", "4");
  change("budget-reset-date", end);
  let finish!: () => void;
  const delayed = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.action?.operation?.type === "advance") await delayed;
    return invokeOrchestration(cmd, args);
  });
  el("local-period-check").focus();
  click("local-period-check");
  await waitFor(() => expect(actions().at(-1)?.type).toBe("advance"));
  expect(el("local-period-dismiss")).toHaveFocus();
  if (leave) el("limit").focus();
  await act(async () => finish());
  await ready("account-runs");
  expect(el(leave ? "limit" : "local-period-account-1")).toHaveFocus();
  expect(writes()).toHaveLength(0);
});

it("requires each contributing run and the account-wide limit without granting another run a separate budget", async () => {
  await select();
  expect(absent("account-period-scope")).toBeNull();
  expect(el("account-runs-scope")).toHaveTextContent("all matching runs");
  enter();
  const rows = await ready("account-runs");
  expect(actions()[0]).toEqual(begin);
  expect(rows).toHaveTextContent("Confirm active run run-billing-1");
  expect(rows).toHaveTextContent("Confirm settled run run-billing-2");
  expect(rows).toHaveTextContent("Net EUR 0.249999999");
  expect(rows).toHaveTextContent("Subscription credit EUR 0.400000001");
  expect(rows).toHaveTextContent("future runs in other projects");
  expect(el("local-period-account-1")).toHaveFocus();
  expect(el("period-lookup")).toBeDisabled();
  for (const item of ["local-period-account-1", "account-run-2", "account-run-1", "account-runs-consent"]) {
    expect(el(item)).not.toBeChecked();
    expect(el("budget-renew-confirm")).toBeDisabled();
    click(item);
  }
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("account-run-1");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  click("account-run-1");
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ scopeKey, inheritComposite: true, subscriptionBoundary: {
    runId, allRuns: true, accountScope: true, localPeriod: terms, confirmed: true, batch: { turns: 3 },
    runConsents: [
      { runId, confirmed: true }, { runId: "run-billing-2", confirmed: true },
    ],
  } });
  expect(JSON.stringify(writes())).not.toMatch(/reports|netNano|coveredNano|issuedAtMs|receiptId/);
  expect(el("budget-history")).toHaveTextContent("$2.5");
});

it("separates hold consent and withdraws every signature on a limit edit", async () => {
  example("runs", true);
  await select();
  enter();
  await ready("account-runs");
  grant();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-carry");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  change("limit", "6");
  await ready("local-period-stale");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(absent("account-runs")).toBeNull();
  expect(actions().at(-1)).toMatchObject({ type: "cancel", ticket: actions()[1].ticket });
  click("local-period-check");
  await ready("account-runs");
  for (const key of ["account-run-1", "account-run-2", "account-runs-consent", "local-period-account-1", "local-period-carry"]) {
    expect(el(key)).not.toBeChecked();
  }
  grant();
  click("local-period-carry");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()[0].subscriptionBoundary.carryConfirmed).toBe(true);
});

it("keeps the signed single-run and all-run approvals distinct across capability and Vault changes", async () => {
  await select();
  enter();
  await ready("account-runs");
  grant();
  click("budget-renew-confirm");
  const existing = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: existing.filter((name) => name !== "billing.accountRunsRollover") }));
  expect(absent("account-runs")).toBeNull();
  expect(absent("local-period-check")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  act(() => fleet.setState({ capabilities: existing }));
  expect(absent("account-runs")).toBeNull();
  click("local-period-check");
  await ready("account-runs");
  act(() => setLocale("zh-CN"));
  expect(el("account-runs")).toHaveTextContent("确认已结算的运行 run-billing-2");
  expect(el("account-runs")).toHaveTextContent("今后其他项目");
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(absent("account-runs")).toBeNull());
  expect(absent("composite-selected")).toBeNull();
  expect(absent("budget-renew-confirm")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("does not display partial run identities when a large scan is paused or cancelled", async () => {
  example("runs-bulk");
  await select();
  enter();
  await ready("local-period-continue");
  expect(absent("account-runs")).toBeNull();
  expect(el("local-period-progress")).toHaveAttribute("aria-valuemax", "130");
  click("local-period-dismiss");
  await waitFor(() => expect(actions().at(-1).type).toBe("cancel"));
  const stale = actions().at(-1).ticket;
  click("local-period-check");
  fireEvent.click(await ready("local-period-continue"));
  expect(await ready("account-runs")).toHaveTextContent("129 turns");
  expect(actions().at(-1).ticket).not.toBe(stale);
  expect(writes()).toHaveLength(0);
});

it("fails closed on a bad sum, missing anchor, duplicated row, unknown state or substituted count", async () => {
  expect(allRunsProvider(scopeKey, runId, terms.expectedResetAtMs)).toBe("codex");
  expect(accountProvider(scopeKey, runId, terms.expectedResetAtMs)).toBeUndefined();
  const exact = scopeKey.replace("run:*", "run:" + runId);
  expect(allRunsProvider(exact, runId, terms.expectedResetAtMs)).toBeUndefined();
  for (const bad of [exact, scopeKey.replace("demo", "*"), scopeKey.replace("local", "remote"),
    scopeKey.replace("1546300800000", "0"), scopeKey.replace("codex", "*")]) {
    await expect(inspectRollover(generation, { ...target, scopeKey: bad }, terms, undefined, true)).rejects.toThrow();
  }
  await expect(inspectRollover(generation, target, terms)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const start = periodExample(begin);
  if (!("ticket" in start) || typeof start.ticket !== "string"
    || !("expiresAtMs" in start) || typeof start.expiresAtMs !== "number") throw new Error("missing test ticket");
  for (const change of [{ allRuns: false }, { allRuns: undefined }, { accountScope: false }, { turns: 1 }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...start, ...change } });
    await expect(inspectRollover(generation, target, terms, undefined, true)).rejects.toThrow();
  }
  const progress = { ticket: start.ticket, turns: 3, checked: 0, expiresAtMs: start.expiresAtMs };
  const done = await inspectRollover(generation, target, terms, progress, true);
  if (done.status !== "ready" || !done.offer.runs) throw new Error("missing complete evidence");
  const { offer } = done;
  const rows = done.offer.runs;
  const accepted = [offer.accounts[0].review, rows[0].review, rows[1].review];
  const decision = (votes: string[], all: boolean) => localDecision(offer, target, done.progress, votes, false, all);
  expect(decision(accepted, false)).toBeUndefined();
  expect(decision([accepted[0], accepted[1], accepted[1]], true)).toBeUndefined();
  expect(decision(accepted, true)?.runConsents).toHaveLength(2);
  expect(matchesRollover({ ...offer.receipt, runs: 1 }, offer.receipt)).toBe(false);
  expect(localDecision(offer, { ...target, scopeKey: exact }, done.progress, accepted, false, true)).toBeUndefined();
  const valid = (x: typeof offer) => validLocalOffer(x, terms, 3, false, "codex", runId);
  for (const patch of [
    { netNano: "0" }, { coveredNano: "1" }, { state: "settled" as const }, { turns: 3 },
    { runId: "other" }, { review: accepted[0] }, { review: accepted[2] }, { raw: "private" },
  ]) expect(valid({ ...offer, runs: [{ ...rows[0], ...patch }, rows[1]] })).toBe(false);
  expect(valid({ ...offer, runs: [...rows].reverse() })).toBe(false);
  expect(valid({ ...offer, runs: [rows[0]] })).toBe(false);
  expect(valid({ ...offer, receipt: { ...offer.receipt, runs: 3 } })).toBe(false);
  expect(valid({ ...offer, runs: [{ ...rows[0], state: "frozen" as "active" }, rows[1]] })).toBe(false);
});
