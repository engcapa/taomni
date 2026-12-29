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

async function open(automation = false, cycle = "bulk") {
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
  click("period-lookup");
}

it.each([false, true])("requires complete pages and hands a single live ticket to budget.set (automation=%s)", async (automation) => {
  await open(automation);
  const turns = automation ? 133 : 131;
  expect(await ready("period-progress")).toHaveTextContent("Verified 0 of " + turns);
  expect(el("period-progress")).toHaveTextContent("1,024");
  expect(el("period-progress")).toHaveRole("progressbar");
  expect(el("period-progress")).toHaveAttribute("aria-valuemin", "0");
  expect(el("period-progress")).toHaveAttribute("aria-valuenow", "0");
  expect(el("period-progress")).toHaveAttribute("aria-valuemax", String(turns));
  expect(absent("period-select")).toBeNull();
  expect(absent("period-offer")).toBeNull();
  expect(actions().map((s) => s.type)).toEqual(["begin"]);
  expect(writes()).toEqual([]);
  click("period-continue");
  await ready("period-offer");
  expect(el("period-progress")).toHaveTextContent("Verified " + turns + " of " + turns);
  expect(el("period-progress")).toHaveAttribute("aria-valuenow", String(turns));
  expect(el("period-select")).not.toBeChecked();
  expect(absent("period-stop")).toBeNull();
  if (automation) {
    expect(el("period-trigger")).toHaveTextContent("Verified occurrences · 21 · Billed turns · 133");
  } else {
    expect(el("period-accounts")).toHaveTextContent("Turns · 61");
    expect(el("period-accounts")).toHaveTextContent("Turns · 70");
  }
  const advances = actions().filter((s) => s.type === "advance");
  expect(advances.map((s) => s.checked)).toEqual([0, 16, 32, 48, 64, 80, 96, 112, 128]);
  expect(new Set(advances.map((s) => s.ticket)).size).toBe(1);
  click("period-select");
  const renew = automation ? "automation-renew" : "budget-renew";
  expect(el(renew + "-confirm")).toBeDisabled();
  change(automation ? "automation-limit" : "limit", "4");
  click(renew + "-confirm");
  click(renew);
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    limitNano: "4000000000", carryReview: "b".repeat(64), resetAtMs: Date.UTC(2099, 0, 1) + 987,
    subscriptionBoundary: {
      batch: { ticket: advances[0].ticket, turns }, confirmed: true, review: (automation ? "8" : "7").repeat(64),
    },
  });
  expect(actions().some((s) => s.type === "cancel")).toBe(false);
  expect(absent("period-progress")).toBeNull();
});

it("stops an in-flight page, ignores its late result and restarts at the beginning", async () => {
  await open();
  await ready("period-continue");
  let finish!: () => void;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    return new Promise((resolve) => { finish = () => resolve(reply); });
  });
  await act(async () => { click("period-continue"); });
  const ticket = actions().at(-1).ticket;
  click("period-stop");
  expect(actions().at(-1)).toEqual({ type: "cancel", ticket });
  await act(async () => { finish(); });
  expect(el("period-stopped")).toHaveTextContent("Check stopped");
  expect(absent("period-select")).toBeNull();
  expect(writes()).toEqual([]);
  click("period-lookup");
  expect(await ready("period-progress")).toHaveTextContent("Verified 0 of 131");
  click("period-continue");
  await ready("period-offer");
  expect(actions().at(-1).ticket).not.toBe(ticket);
  click("period-select");
  change("limit", "4");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  change("budget-target", "trigger");
  expect(absent("period-offer")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toEqual([]);
});

it("refuses an oversized period and preserves the old single-source contract for small periods", async () => {
  await open(false, "bulk-limit");
  expect(await ready("period-limit")).toHaveTextContent("1,025 billed turns");
  expect(el("period-limit")).toHaveTextContent("1,024");
  expect(el("budget-reset-date")).toBeEnabled();
  expect(absent("period-offer")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(el("period-limit")).toHaveTextContent("不会根据部分账单提供日期");
  change("budget-target", "trigger");
  click("budget-read");
  await ready("period-lookup");
  click("period-lookup");
  await ready("period-select");
  expect(absent("period-progress")).toBeNull();
  expect(invoke.mock.calls.some(([, a]) => a?.request?.action?.type === "triggerBoundary")).toBe(true);
  expect(writes()).toEqual([]);
});

it("withdraws the pending scan on relock or a removed capability", async () => {
  await open();
  await ready("period-continue");
  const complete = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: complete.filter((c) => c !== "billing.periodScan") }));
  expect(actions().at(-1).type).toBe("cancel");
  expect(absent("period-progress")).toBeNull();
  act(() => fleet.setState({ capabilities: complete }));
  click("period-lookup");
  await ready("period-continue");
  act(() => vault.setState({ securityEpoch: 5, state: "locked" }));
  await waitFor(() => expect(absent("period-progress")).toBeNull());
  expect(writes()).toEqual([]);
});

it("rejects skipped pages, wrong scope, partial offers, changed counts, invalid deadlines and ticket substitution", async () => {
  const selected = { runId: "run-billing-1", scopeKey: "run:run-billing-1", renewalReview: "1".repeat(64) };
  const progress = { ticket: crypto.randomUUID(), expiresAtMs: Date.now() + 300000, turns: 131, checked: 16 };
  const valid = {
    target: { runId: selected.runId }, scopeKey: selected.scopeKey, renewalReview: selected.renewalReview, limit: 1024,
    status: "scanning", ...progress, checked: 32,
  };
  for (const patch of [
    { checked: 31 }, { checked: 48 }, { turns: 130 }, { scopeKey: "other" }, { target: { runId: "other" } },
    { renewalReview: "0".repeat(64) }, { limit: 2048 }, { ticket: crypto.randomUUID() }, { expiresAtMs: 0 },
    { boundary: {} }, { status: "ready", boundary: {} }, { status: "standard", turns: 1 },
  ]) {
    invoke.mockResolvedValueOnce({ generation: "test", result: { ...valid, ...patch } });
    await expect(scanPeriod("test", selected, progress)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation: "test", result: valid });
  await expect(scanPeriod("test", selected, progress)).resolves.toMatchObject({ progress: { checked: 32 } });
});

it("discards approval if the review expires before the USD decision is submitted", async () => {
  await open();
  await ready("period-continue");
  vi.useFakeTimers();
  await act(async () => { click("period-continue"); });
  click("period-select");
  change("limit", "4");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  act(() => vi.advanceTimersByTime(300001));
  expect(el("budget-renew")).toBeDisabled();
  expect(absent("period-offer")).toBeNull();
  expect(el("period-error")).toHaveTextContent("could not be verified");
  expect(writes()).toEqual([]);
});
