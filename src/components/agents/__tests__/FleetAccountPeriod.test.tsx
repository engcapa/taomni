import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  accountProvider, inspectRollover, localDecision, matchesRollover, validLocalOffer,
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
const scopeKey = "acct:demo|src:codex|env:local|run:run-billing-1|reset:1546300800000";
const wildcard = scopeKey.replace("run:run-billing-1", "run:*");
const target = { runId, scopeKey, renewalReview: "9".repeat(64) };
const end = "2098-01-01T12:00";
const terms = { expectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.parse(end), limitNano: "4000000000" };
const begin = { type: "beginAccount", target: { runId }, scopeKey, renewalReview: target.renewalReview, terms };

function example(mode = "1", held = false, stale = false) {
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

it("reviews a one-turn exact composite policy without using another plan or setting the provider date", async () => {
  await select();
  expect(el("account-period-scope")).toHaveTextContent("selected codex account and run run-billing-1");
  expect(absent("period-source-lookup")).toBeNull();
  expect(actions()).toHaveLength(0);
  enter();
  const offer = await ready("local-period-offer");
  expect(actions()[0]).toEqual(begin);
  expect(actions().map((a) => a.type)).toEqual(["beginAccount", "advance"]);
  expect(offer).toHaveTextContent("Accounts 1 · Reports 2 · Turns 1 · Pending settlement 0");
  expect(offer).toHaveTextContent("EUR 0.500000001");
  expect(offer).toHaveTextContent("Only the selected budget renews");
  expect(absent("local-period-account-2")).toBeNull();
  expect(el("period-lookup")).toBeDisabled();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-account-1");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ scopeKey, inheritComposite: true, limitNano: terms.limitNano, resetAtMs: terms.resetAtMs,
    subscriptionBoundary: { runId, accountScope: true, localPeriod: terms, confirmed: true,
      batch: { ticket: actions()[1].ticket, turns: 1 }, accountConsents: [{ accountAlias: "e".repeat(16), confirmed: true }] } });
  expect(el("budget-history")).toHaveTextContent("$2.5");
  expect(JSON.stringify(writes())).not.toMatch(/issuedAtMs|grossNano|reportId|remainingNano/);
});

it("never offers a single-run attestation for a wildcard policy", async () => {
  await select(wildcard);
  expect(absent("account-period-scope")).toBeNull();
  expect(absent("local-period-check")).toBeNull();
  expect(el("period-lookup")).toBeEnabled();
  expect(writes()).toHaveLength(0);
  expect(actions()).toHaveLength(0);
});

it("requires independent hold and budget consent and clears both on an amount change", async () => {
  example("1", true);
  await select();
  enter();
  await ready("local-period-offer");
  expect(el("local-period-offer")).toHaveTextContent("Pending settlement 2");
  click("local-period-account-1");
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-carry");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  change("limit", "6");
  await ready("local-period-stale");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  expect(absent("local-period-offer")).toBeNull();
  expect(actions().at(-1)).toMatchObject({ type: "cancel", ticket: actions()[1].ticket });
  click("local-period-check");
  await ready("local-period-offer");
  expect(el("local-period-carry")).not.toBeChecked();
  expect(el("local-period-account-1")).not.toBeChecked();
  click("local-period-account-1");
  click("local-period-carry");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()[0]).toMatchObject({ scopeKey, inheritComposite: true, limitNano: "6000000000",
    subscriptionBoundary: { accountScope: true, carryConfirmed: true } });
});

it("pauses a large account scan, cancels the correct ticket and starts with new evidence", async () => {
  example("bulk");
  await select();
  enter();
  await ready("local-period-continue");
  expect(el("local-period-progress")).toHaveAttribute("aria-valuemax", "130");
  expect(absent("local-period-offer")).toBeNull();
  click("local-period-dismiss");
  await waitFor(() => expect(actions().at(-1).type).toBe("cancel"));
  const old = actions()[1].ticket;
  expect(absent("local-period-continue")).toBeNull();
  click("local-period-check");
  fireEvent.click(await ready("local-period-continue"));
  await ready("local-period-offer");
  expect(el("local-period-offer")).toHaveTextContent("Turns 130");
  expect(actions().at(-1).ticket).not.toBe(old);
  expect(actions().filter((a) => a.type === "advance")).toHaveLength(9);
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(absent("local-period-offer")).toBeNull());
  expect(writes()).toHaveLength(0);
});

it("requires a current capability, continuous evidence and approval of the selected policy", async () => {
  example("1", false, true);
  await select();
  enter();
  expect(await ready("local-period-error")).toHaveTextContent("Check the funding scope");
  expect(el("budget-renew")).toBeDisabled();
  expect(absent("local-period-offer")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(el("account-period-scope")).toHaveTextContent("最多 32 份连续签名报告");
  expect(el("local-period-error")).toHaveTextContent("无法核实该账户");
  click("local-period-check");
  await ready("local-period-offer");
  expect(el("local-period-offer")).toHaveTextContent("仅续办选定的预算");
  click("local-period-account-1");
  click("budget-renew-confirm");
  const original = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: original.filter((name) => name !== "billing.accountRollover") }));
  expect(absent("local-period-check")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  act(() => fleet.setState({ capabilities: original }));
  expect(absent("local-period-offer")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  expect(writes()).toHaveLength(0);
});

it("rejects forged single-account markers, wrong funding targets, selector substitutions and incompatible limits", async () => {
  expect(accountProvider(scopeKey, runId, terms.expectedResetAtMs)).toBe("codex");
  for (const key of [wildcard, scopeKey.replace("demo", "*"), scopeKey.replace("local", "other"),
    scopeKey.replace("codex", "any"), scopeKey.replace("1546300800000", "none"),
    scopeKey.replace("1546300800000", "099"), scopeKey.replace("1546300800000", String(Date.now()))]) {
    expect(accountProvider(key, runId, terms.expectedResetAtMs)).toBeUndefined();
    await expect(inspectRollover(generation, { ...target, scopeKey: key }, terms)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
  const start = periodExample(begin);
  if (!("ticket" in start)) throw new Error("Expected account ticket");
  for (const changes of [{ accountScope: false }, { accountScope: undefined }, { target: { runId: "elsewhere" } },
    { scopeKey: wildcard }, { localPeriod: false }, { expiresAtMs: 11 }, { turns: 0 }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...start, ...changes } });
    await expect(inspectRollover(generation, target, terms)).rejects.toThrow();
  }
  const progress = await inspectRollover(generation, target, terms);
  if (progress.status !== "scanning") throw new Error("Expected progress");
  const done = await inspectRollover(generation, target, terms, progress.progress);
  if (done.status !== "ready") throw new Error("Expected verified account");
  const { offer } = done;
  expect(validLocalOffer(offer, terms, 1, false, "codex")).toBe(true);
  expect(validLocalOffer(offer, terms, 1, false, "claude-code")).toBe(false);
  expect(validLocalOffer(offer, terms, 1, false)).toBe(false);
  expect(validLocalOffer(offer, terms, 1, true, "codex")).toBe(false);
  expect(localDecision(offer, { ...target, scopeKey: wildcard }, done.progress, [offer.accounts[0].review], false)).toBeUndefined();
  const legacy = { ...offer.receipt };
  delete legacy.accountScope;
  expect(matchesRollover(legacy, offer.receipt)).toBe(false);
  expect(matchesRollover(offer.receipt, legacy)).toBe(false);
  expect(validLocalOffer({ ...offer, receipt: legacy }, terms, 1, false, "codex")).toBe(false);
});
