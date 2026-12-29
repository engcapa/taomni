import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore } from "../../../stores/orchestrationStore";
import { useVaultStore } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { handleBudgetRenewalFixture } from "../../../stubs/commands/orchestrationBudget";
import { AgentsPlatformView } from "../AgentsPlatformView";
import {
  completeBudgetPeriod, earlierRequest, matchingRenewal, validEarlierPage,
  type Budget, type EarlierHistory,
} from "../budgetPeriod";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
const initialLocale = getLocale();
const initialUrl = window.location.href;
const scopeKey = "run:run-billing-1";
const renewalDate = "2099-01-01T00:00";

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&earlierPeriods=1");
  resetOrchestrationStub();
  useOrchestrationStore.setState(useOrchestrationStore.getInitialState(), true);
  useVaultStore.setState(useVaultStore.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  setLocale("en");
});

afterEach(() => {
  cleanup();
  setLocale(initialLocale);
  useVaultStore.setState(useVaultStore.getInitialState(), true);
  window.history.replaceState({}, "", initialUrl);
});

function data() {
  const get = <T,>(params: Record<string, unknown>) => {
    const reply = handleBudgetRenewalFixture("budget.status", params, "read");
    if (!reply?.ok || !("result" in reply)) throw new Error("Missing history");
    return reply.result as T;
  };
  const first = get<Budget>({ scopeKey });
  const older = get<EarlierHistory>(earlierRequest(first, first)!);
  return { first, older };
}

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.click(screen.getByTestId("fleet-budget-read"));
  fireEvent.click(await screen.findByTestId("fleet-budget-closed-toggle"));
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "2" } });
  fireEvent.change(screen.getByTestId("fleet-budget-reset-date"), { target: { value: renewalDate } });
  fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
  expect(screen.getByTestId("fleet-budget-renew")).toBeEnabled();
  return screen.getByTestId("fleet-budget-history-older");
}

it("shows separate older corrections, clears consent, returns to recent closes and verifies renewal", async () => {
  const older = await open();
  const history = screen.getByTestId("fleet-budget-closed");
  expect(screen.getByTestId("fleet-budget-history-remainder")).toHaveTextContent("Settled $1.5 · Added $0.5 · Reduced $0.25");
  expect(within(history).getAllByRole("listitem")).toHaveLength(20);
  older.focus();
  fireEvent.click(older);
  const recent = await screen.findByTestId("fleet-budget-history-latest");
  expect(screen.getByText(/Showing 2 closed periods/)).toHaveFocus();
  expect(screen.getByTestId("fleet-budget-renew-confirm")).not.toBeChecked();
  expect(within(history).getAllByRole("listitem")).toHaveLength(2);
  expect(history).toHaveTextContent("older record has no breakdown");
  expect(history).toHaveTextContent("Reductions without a budget credit $0.25");
  act(() => setLocale("zh-CN"));
  expect(recent).toHaveTextContent("返回最近周期");
  expect(history).toHaveTextContent("该历史周期未记录结账时的下调金额");
  fireEvent.click(recent);
  expect(within(history).getAllByRole("listitem")).toHaveLength(20);
  fireEvent.click(screen.getByTestId("fleet-budget-renew-confirm"));
  fireEvent.click(screen.getByTestId("fleet-budget-renew"));
  fireEvent.click(await screen.findByTestId("fleet-budget-closed-toggle"));
  expect(screen.getByTestId("fleet-budget-closed")).toHaveTextContent("结账时确认下调 $0.25");
  expect(screen.getByTestId("fleet-budget-history-remainder")).toHaveTextContent("下调 $0");
});

it("rejects skipped rows, incorrect tail counts, changed amounts and foreign reviews", () => {
  const { first, older } = data();
  expect(completeBudgetPeriod(first, scopeKey)).toBe(true);
  expect(validEarlierPage(first, first, older)).toBe(true);
  for (const change of [
    { scopeKey: "run:unrelated" }, { historyReview: "x".repeat(64) }, { historyBeforeMs: older.historyBeforeMs + 1 },
    { closedPeriods: older.closedPeriods!.slice(0, 1) }, { historyRemainder: undefined },
    { historyRemainder: { ...older.historyRemainder!, periodCount: 1 } },
    { historyRemainder: { periodCount: 0, amounts: first.historyRemainder!.amounts } },
    { periodAdjustments: {} },
  ]) expect(validEarlierPage(first, first, { ...older, ...change })).toBe(false);
  const row = older.periodAdjustments![older.closedPeriods![0].previousResetAtMs];
  for (const key of Object.keys(row)) {
    const altered = structuredClone(older);
    const record = altered.periodAdjustments![older.closedPeriods![0].previousResetAtMs];
    Object.assign(record, { [key]: "1" });
    expect(validEarlierPage(first, first, altered)).toBe(false);
  }
  const tail = first.historyRemainder!;
  for (const invalid of [undefined, { ...tail, periodCount: 0 }, { ...tail, periodCount: 1.5 },
    { ...tail, amounts: { ...tail.amounts, settledNano: "0" } },
    { ...tail, amounts: { ...tail.amounts, creditNano: (1n << 128n).toString() } }]) {
    expect(completeBudgetPeriod({ ...first, historyRemainder: invalid }, scopeKey)).toBe(false);
  }
});

it("rejects a closing receipt that loses credits or replaces earlier closes at equal totals", () => {
  const { first } = data();
  const resetAtMs = Date.parse(renewalDate);
  const receipt = handleBudgetRenewalFixture("budget.set", { scopeKey, limitNano: "1000000000",
    renewExpectedResetAtMs: first.resetAtMs, resetAtMs, renewalReview: first.renewalReview }, "close");
  if (!receipt?.ok || !("result" in receipt)) throw new Error("Missing closure");
  const after = receipt.result as Budget;
  const valid = (b: Budget) => matchingRenewal(b, scopeKey, first, resetAtMs, "1000000000");
  expect(valid(after)).toBe(true);
  for (const index of [0, 1]) {
    const altered = structuredClone(after);
    altered.closedPeriods![index].closingCreditNano = "1";
    expect(valid(altered)).toBe(false);
  }
  expect(valid({ ...after, historyRemainder: { ...after.historyRemainder!, periodCount: 2 } })).toBe(false);
});

it("invalidates a stale rendering and requires a fresh read after an unverified page", async () => {
  const older = await open();
  invoke.mockResolvedValueOnce({ ok: true, result: { ...data().older, scopeKey: "other" } });
  fireEvent.click(older);
  await screen.findByText(/Could not verify this page/);
  expect(screen.queryByTestId("fleet-budget-renew")).toBeNull();
  expect(screen.queryByTestId("fleet-budget-closed")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-budget-read"));
  expect(await screen.findByTestId("fleet-budget-renew-confirm")).not.toBeChecked();
});

it("does not deliver an earlier page into another Vault epoch", async () => {
  const older = await open();
  let release!: (data: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { release = resolve; }));
  fireEvent.click(older);
  await waitFor(() => expect(older).toHaveAttribute("aria-busy", "true"));
  expect(older).toBeDisabled();
  act(() => useVaultStore.setState({ securityEpoch: 1, state: "locked" }));
  await act(async () => release({ ok: true, result: data().older }));
  act(() => useVaultStore.setState({ securityEpoch: 2, state: "unlocked" }));
  expect(screen.queryByTestId("fleet-budget-closed")).toBeNull();
  expect(screen.queryByTestId("fleet-budget-renew-confirm")).toBeNull();
});
