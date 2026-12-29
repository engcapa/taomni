import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { compareWindows, validWindowComparison, type WindowComparison } from "../../../lib/orchestration/periodWindows";
import { periodWindowExample } from "../../../stubs/commands/orchestrationBudget";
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
const actions = () => invoke.mock.calls.flatMap(([_, a]) => a?.request?.action?.type === "periodWindows" ? [a.request.action.operation] : []);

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

async function open(automation = false, mode = "1", cycle = "sources-mismatch") {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&pendingTurns=1&signedCycle=" + cycle + "&periodWindows=" + mode);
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

const target = { runId: "run-billing-1", scopeKey: "run:run-billing-1", renewalReview: "1".repeat(64), resetAtMs: Date.UTC(2020, 0, 1) };
const begin = () => ({ type: "begin", scopeKey: target.scopeKey, target: { runId: target.runId }, renewalReview: target.renewalReview });

it("reads independent signed windows without selecting a reset date or approving a charge", async () => {
  await open();
  expect(actions()).toEqual([]);
  click("period-source-lookup");
  expect(await ready("period-none")).toHaveTextContent("No common dates could be verified");
  expect(absent("period-select")).toBeNull();
  expect(absent("period-source-row-1")).toBeNull();
  expect(el("budget-reset-date")).toBeEnabled();
  click("windows-read");
  const result = await ready("windows-result");
  expect(actions().map((a) => a.type)).toEqual(["begin", "advance"]);
  expect(actions()[0]).toEqual(begin());
  expect(result).toHaveTextContent("Accounts 2 · Billing periods 3 · Turns 3");
  expect(result).toHaveTextContent("2019-12-25T00:00:00.000Z");
  expect(result).toHaveTextContent("ends before the local reset");
  expect(result).toHaveTextContent("ends after the local reset");
  expect(result).toHaveTextContent("claude-code · Issuer aaaaaaaaaaaaaaaa · Account 1111111111111111");
  expect(result).toHaveTextContent("codex · Issuer bbbbbbbbbbbbbbbb · Account eeeeeeeeeeeeeeee");
  expect(result).toHaveTextContent("Reported use exceeds the budget credits by USD 0.125");
  expect(result).toHaveTextContent("Budget credits exceed reported use by EUR 0.000000001");
  expect(result).toHaveTextContent("Later credits USD 0.5 · Later turns 1");
  expect(result).toHaveTextContent("Metered on or after the reset 1");
  expect(result).toHaveTextContent("Net billed EUR 1.249999999");
  expect(el("budget-reset-date")).toHaveValue("");
  expect(el("budget-renew")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(result).toHaveTextContent("报告用量比本预算抵扣多 USD 0.125");
  expect(result).toHaveTextContent("本预算抵扣比报告用量多 EUR 0.000000001");
  el("windows-dismiss").focus();
  fireEvent.keyDown(el("windows-dismiss"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(el("windows-dismiss"), { key: "Escape", keyCode: 229 });
  expect(el("windows-result")).toBeVisible();
  fireEvent.keyDown(el("windows-dismiss"), { key: "Escape" });
  expect(absent("windows-result")).toBeNull();
  expect(el("windows-read")).toHaveFocus();
  expect(el("budget-reset-date")).toBeEnabled();
  expect(writes()).toEqual([]);
});

it("keeps existing date consents independent and sends only those decisions on renewal", async () => {
  await open(false, "1", "sources");
  click("period-source-lookup");
  await ready("period-sources");
  click("period-source-row-1");
  click("windows-read");
  expect(await ready("windows-result")).toHaveTextContent("This period ends at the local reset");
  expect(el("period-source-row-1")).toBeChecked();
  expect(el("period-source-row-2")).not.toBeChecked();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("windows-dismiss");
  click("period-source-row-2");
  change("limit", "4");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0].subscriptionBoundary.batch.ticket).not.toBe(actions().at(-1).ticket);
  expect(writes()[0].subscriptionBoundary.sourceConsents).toHaveLength(2);
  expect(JSON.stringify(writes()[0])).not.toContain("differenceNano");
});

it("pauses large trigger scans and can cancel and restart without showing a subset", async () => {
  await open(true);
  click("windows-read");
  expect(await ready("windows-progress")).toHaveTextContent("Verified 0 of 133");
  expect(el("windows-progress")).toHaveAttribute("aria-valuemax", "133");
  expect(absent("windows-result")).toBeNull();
  const saved = el("windows-start");
  click("windows-dismiss");
  await ready("windows-stopped");
  expect(actions().map((a) => a.type)).toEqual(["begin", "cancel"]);
  fireEvent.click(saved);
  expect(actions()).toHaveLength(2);
  click("windows-read");
  await ready("windows-start");
  click("windows-start");
  const result = await ready("windows-result");
  expect(result).toHaveTextContent("Verified occurrences · 21 · Billed turns · 133");
  expect(result).toHaveTextContent("Accounts 2 · Billing periods 3 · Turns 133");
  expect(actions().filter((a) => a.type === "advance").map((a) => a.checked))
    .toEqual([0, 16, 32, 48, 64, 80, 96, 112, 128]);
  expect(absent("period-source-row-1")).toBeNull();
  expect(writes()).toEqual([]);
});

it("discards late startup after Vault lock and revokes a pending window ticket", async () => {
  await open();
  let finish!: (value: unknown) => void;
  const generation = fleet.getState().generation;
  const first = periodWindowExample(begin());
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  click("windows-read");
  expect(el("windows-read")).toBeDisabled();
  act(() => vault.setState({ securityEpoch: 7, state: "locked" }));
  await waitFor(() => expect(absent("windows-read")).toBeNull());
  await act(async () => { finish({ generation, result: first }); });
  expect(actions().map((a) => a.type)).toEqual(["begin", "cancel"]);
  expect(absent("windows-result")).toBeNull();
  expect(writes()).toEqual([]);
});

it("clears results after losing the local capability, owner or target", async () => {
  await open();
  click("windows-read");
  await ready("windows-result");
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: capabilities.filter((v) => v !== "billing.periodWindows") }));
  expect(absent("windows-read")).toBeNull();
  expect(absent("windows-result")).toBeNull();
  act(() => fleet.setState({ capabilities }));
  expect(el("windows-read")).toBeEnabled();
  expect(absent("windows-result")).toBeNull();
  click("windows-read");
  await ready("windows-result");
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(absent("windows-read")).toBeNull();
  expect(absent("windows-result")).toBeNull();
  expect(writes()).toEqual([]);
});

it.each(["limit", "absent"])("preserves a manual date on %s and cannot grant approval", async (mode) => {
  await open(false, mode);
  change("budget-reset-date", "2098-01-01T12:00");
  click("windows-read");
  await ready("windows-" + mode);
  expect(absent("windows-result")).toBeNull();
  expect(el("budget-reset-date")).toHaveValue("2098-01-01T12:00");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(writes()).toEqual([]);
});

it("rejects wrong totals, identities, hidden fields and overlapping windows before showing data", async () => {
  await open(false, "stale");
  click("windows-read");
  await ready("windows-error");
  expect(absent("windows-result")).toBeNull();
  click("windows-read");
  await ready("windows-result");
  const first = periodWindowExample(begin()) as { ticket: string };
  const raw = periodWindowExample({ type: "advance", ticket: first.ticket, checked: 0 }) as { comparison: WindowComparison };
  const data = raw.comparison;
  expect(validWindowComparison(data, target.resetAtMs, 3, false)).toBe(true);
  const [a, b, c] = data.windows;
  for (const changed of [
    { accounts: 3 }, { occurrences: 1 }, { windows: [c, a, b] }, { windows: [a, b, c, c] },
    { windows: [a, { ...b, startMs: a.endMs - 1 }, c] },
    { windows: [a, { ...b, issuerAlias: "3".repeat(16) }, c] },
    { windows: [a, { ...b, afterReset: 0, startMs: target.resetAtMs }, c] },
    ...[{ currency: "ZZZ" }, { netNano: "5" }, { held: 2 }, { held: 1, unmatched: 1 }, { newer: -1 }, { differenceNano: "1" },
      { comparison: "scopeHigher" }, { throughReportNano: "00" }, { remainingNano: "0" },
      { revision: "0" }, { review: "token" }, { displayName: "private" }, { planId: "*" }]
      .map((patch) => ({ windows: [{ ...a, ...patch }, b, c] })),
  ]) {
    expect(validWindowComparison({ ...data, ...changed } as WindowComparison, target.resetAtMs, 3, false)).toBe(false);
  }
  expect(writes()).toEqual([]);
});

it("rejects a mismatched target, an expired ticket and mixed date-approval results", async () => {
  await open();
  const result = periodWindowExample(begin());
  for (const change of [
    { target: { runId: "different" } }, { scopeKey: "trigger:other" }, { resetAtMs: target.resetAtMs + 1 },
    { renewalReview: "2".repeat(64) }, { expiresAtMs: 1 }, { checked: 1 }, { boundary: {} }, { status: "ready" },
  ]) {
    invoke.mockResolvedValueOnce({ generation: "g", result: { ...result, ...change } });
    await expect(compareWindows("g", target)).rejects.toThrow();
  }
  expect(writes()).toEqual([]);
});
