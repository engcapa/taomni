import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { inspectRollover, localDecision, matchesRollover, validLocalOffer, type LocalOffer } from "../../../lib/orchestration/periodRollover";
import { periodExample } from "../../../stubs/commands/orchestrationBudget";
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

const end = "2098-01-01T12:00";
const terms = { expectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.parse(end),
  limitNano: "4000000000", carryReview: "b".repeat(64) };
const target = { runId: "run-billing-1", scopeKey: "run:run-billing-1", renewalReview: "1".repeat(64) };
const begin = { type: "beginLocal", scopeKey: target.scopeKey, renewalReview: target.renewalReview,
  target: { runId: target.runId }, terms };

async function open(mode = "1", automation = false, held = true) {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources-mismatch&periodWindows=1&localPeriod="
    + mode + (held ? "&pendingTurns=1" : ""));
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await ready(automation ? "automation-open" : "run-tools"));
  if (automation) {
    await ready("automation-select");
    change("automation-select", "cron-run-billing-1");
    click("automation-budget-read");
  } else click("budget-read");
  await ready("period-lookup");
  if (mode) expect(el("local-period-check")).toBeDisabled();
  change(automation ? "automation-limit" : "limit", "4");
  if (mode) expect(el("local-period-check")).toBeDisabled();
  change(automation ? "automation-reset-date" : "budget-reset-date", end);
}

async function check() {
  click("local-period-check");
  return ready("local-period-offer");
}

it("requires independent decisions for each account, held turns and the final local policy", async () => {
  await open();
  expect(actions()).toEqual([]);
  const view = await check();
  expect(actions()[0]).toEqual(begin);
  expect(actions().map((a) => a.type)).toEqual(["beginLocal", "advance"]);
  expect(el("budget-reset-date")).toBeEnabled();
  expect(el("budget-reset-date")).toHaveValue(end);
  expect(el("limit")).toHaveValue("4");
  expect(view).toHaveTextContent("Accounts 2 · Reports 4 · Turns 3 · Pending settlement 2");
  expect(view).toHaveTextContent("USD 4");
  expect(view).toHaveTextContent("Credits used by this budget USD 0.375");
  expect(view).toHaveTextContent("Credits used by this budget EUR 0.500000001");
  expect(view).toHaveTextContent("2019-12-25T00:00:00.000Z");
  expect(view).toHaveTextContent("2020-01-09T00:00:00.000Z");
  expect(el("period-source-lookup")).toBeDisabled();
  click("local-period-account-2");
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-account-1");
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-carry");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("local-period-account-2");
  expect(el("budget-renew")).toBeDisabled();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  click("local-period-account-2");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ resetAtMs: terms.resetAtMs, limitNano: terms.limitNano,
    carryReview: terms.carryReview, subscriptionBoundary: {
      runId: target.runId, confirmed: true, localPeriod: terms, carryConfirmed: true,
      batch: { ticket: actions()[1].ticket, turns: 3 }, accountConsents: [
        { accountAlias: "1".repeat(16), confirmed: true }, { accountAlias: "e".repeat(16), confirmed: true },
      ],
    } });
  expect(JSON.stringify(writes())).not.toMatch(/usedNano|remainingNano|throughReportNano|issuedAtMs/);
  expect(el("budget-history")).toHaveTextContent("$2.5");
  expect(absent("budget-renew")).toBeNull();
  expect(actions().map((a) => a.type)).toEqual(["beginLocal", "advance"]);
});

it("revokes all old approvals on a changed limit or date and keeps manual submission blocked until dismissal", async () => {
  await open("1", false, false);
  await check();
  expect(absent("local-period-carry")).toBeNull();
  click("local-period-account-1");
  click("local-period-account-2");
  click("budget-renew-confirm");
  change("limit", "5");
  expect(await ready("local-period-stale")).toBeVisible();
  expect(actions().at(-1)).toEqual({ type: "cancel", ticket: actions()[1].ticket });
  expect(absent("local-period-offer")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  change("limit", "4");
  expect(el("budget-renew-confirm")).toBeDisabled();
  await check();
  expect(el("local-period-account-1")).not.toBeChecked();
  change("budget-reset-date", "2097-01-01T12:00");
  expect(el("local-period-stale")).toBeVisible();
  await check();
  act(() => setLocale("zh-CN"));
  expect(el("local-period-offer")).toHaveTextContent("本预算已抵扣 EUR 0.500000001");
  fireEvent.keyDown(el("local-period-account-2"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(el("local-period-account-2"), { key: "Escape", keyCode: 229 });
  expect(el("local-period-offer")).toBeVisible();
  fireEvent.keyDown(el("local-period-account-2"), { key: "Escape" });
  expect(el("local-period-check")).toHaveFocus();
  expect(el("period-lookup")).toBeEnabled();
  expect(el("budget-renew-confirm")).toBeEnabled();
  expect(el("budget-reset-date")).toHaveValue("2097-01-01T12:00");
  expect(writes()).toEqual([]);
});

it("keeps read-only inspection separate and retries an invalid report chain without manual fallback", async () => {
  await open("stale");
  click("local-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("could not be matched");
  expect(el("budget-renew-confirm")).toBeDisabled();
  expect(actions().at(-1).type).toBe("cancel");
  await check();
  click("local-period-account-1");
  click("windows-read");
  expect(await ready("windows-result")).toHaveTextContent("Accounts 2 · Billing periods 2 · Turns 3");
  expect(el("local-period-account-1")).toBeChecked();
  expect(el("local-period-account-2")).not.toBeChecked();
  click("windows-dismiss");
  click("local-period-dismiss");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(writes()).toEqual([]);
});

it("pauses and cancels a large trigger review before matching the registration and every occurrence", async () => {
  await open("1", true, false);
  click("local-period-check");
  expect(await ready("local-period-progress")).toHaveTextContent("Verified 0 of 133");
  expect(absent("local-period-offer")).toBeNull();
  expect(el("automation-renew-confirm")).toBeDisabled();
  click("local-period-dismiss");
  expect(actions().map((a) => a.type)).toEqual(["beginLocal", "cancel"]);
  click("local-period-check");
  await ready("local-period-continue");
  click("local-period-continue");
  expect(await ready("local-period-offer")).toHaveTextContent("Verified occurrences · 21 · Billed turns · 133");
  expect(actions().filter((s) => s.type === "advance").map((s) => s.checked)).toEqual([0, 16, 32, 48, 64, 80, 96, 112, 128]);
  click("local-period-account-1");
  click("local-period-account-2");
  click("automation-renew-confirm");
  click("automation-renew");
  await screen.findByText(/New period saved/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0].subscriptionBoundary).toMatchObject({
    trigger: { kind: "cron", projectId: "billing-api", id: "cron-run-billing-1" }, coverage: { occurrences: 21, turns: 133 },
  });
  expect(writes()[0].subscriptionBoundary.runId).toBeUndefined();
  expect(writes()[0].subscriptionBoundary.carryConfirmed).toBeUndefined();
  expect(writes()[0].carryReview).toBeUndefined();
});

it("rejects obsolete receipts after lock and a late first page cannot replace the current budget", async () => {
  await open();
  let finish!: (value: unknown) => void;
  const generation = fleet.getState().generation;
  const initial = periodExample(begin);
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  click("local-period-check");
  act(() => vault.setState({ securityEpoch: 8, state: "locked" }));
  await waitFor(() => expect(absent("local-period-check")).toBeNull());
  await act(async () => { finish({ generation, result: initial }); });
  expect(actions().map((a) => a.type)).toEqual(["beginLocal", "cancel"]);
  expect(writes()).toEqual([]);
});

it("requires the new capability and main-window ownership without changing older workflows", async () => {
  await open("");
  expect(absent("local-period-check")).toBeNull();
  expect(el("period-lookup")).toBeEnabled();
  expect(el("windows-read")).toBeEnabled();
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: [...capabilities, "billing.periodRollover"] }));
  expect(el("local-period-check")).toBeEnabled();
  act(() => fleet.setState({ windowLabel: "other" }));
  expect(absent("local-period-check")).toBeNull();
  expect(writes()).toEqual([]);
});

it("rejects a wrong issuer, repeated consent, missing cycles, stale terms and extra receipt fields", async () => {
  await open();
  const started = periodExample(begin) as { ticket: string };
  const response = periodExample({ type: "advance", ticket: started.ticket, checked: 0 }) as unknown as { boundary: LocalOffer };
  const offer = response.boundary;
  expect(validLocalOffer(offer, terms, 3, false)).toBe(true);
  const [a, b] = offer.accounts;
  for (const changed of [
    { accounts: [a] }, { accounts: [b, a] }, { accounts: [a, a] }, { accounts: [a, { ...b, review: a.review }] },
    { terms: { ...terms, limitNano: "5" } }, { terms: { ...terms, carryReview: undefined } },
    { terms: { ...terms, resetAtMs: terms.resetAtMs + 1 } },
    { receipt: { ...offer.receipt, held: 1 } }, { receipt: { ...offer.receipt, reports: 3 } },
    ...[{ issuerAlias: b.issuerAlias }, { planId: "other" }, { alias: "sensitive" }, { reports: [a.reports[0]] },
      { reports: [a.reports[0], { ...a.reports[1], startMs: 0 }] },
      { reports: [{ ...a.reports[0], revision: "6" }, a.reports[1]] },
      { reports: [{ ...a.reports[0], usedNano: "01" }, a.reports[1]] },
      { reports: [a.reports[0], { ...a.reports[1], endMs: terms.resetAtMs - 1 }] }]
      .map((patch) => ({ accounts: [{ ...a, ...patch }, b] })),
  ]) expect(validLocalOffer({ ...offer, ...changed } as LocalOffer, terms, 3, false)).toBe(false);
  expect(matchesRollover({ ...offer.receipt, held: 0 }, offer.receipt)).toBe(false);
  expect(matchesRollover({ ...offer.receipt, privateId: "unexpected" } as typeof offer.receipt, offer.receipt)).toBe(false);
  expect(matchesRollover(undefined, offer.receipt)).toBe(false);
  expect(matchesRollover(offer.receipt)).toBe(false);
  const page = { ticket: started.ticket, turns: 3, checked: 3, expiresAtMs: Date.now() + 120000 };
  expect(localDecision(offer, target, page, [a.review, a.review], true)).toBeUndefined();
  expect(localDecision(offer, target, page, [a.review, b.review], false)).toBeUndefined();
  for (const changes of [{ localPeriod: false }, { checked: 16 }, { target: { runId: "other" } }, { expiresAtMs: 1 }]) {
    invoke.mockResolvedValueOnce({ generation: "g", result: { ...started, ...changes } });
    await expect(inspectRollover("g", target, terms)).rejects.toThrow();
  }
  expect(writes()).toEqual([]);
});
