import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { balanceHistory, comparisonStep, type Balance } from "../../../lib/orchestration/subscriptionBalance";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const generation = "browser-stub-gen-1";
const endpoint = "orchestration_subscription_balance";
const enabled = ["usage-ledger", "billing.subscription", "billing.comparisonScan"];
const el = (id: string) => screen.getByTestId("usage-" + id);
const ready = (id: string) => screen.findByTestId("usage-" + id);
const absent = (id: string) => screen.queryByTestId("usage-" + id);
const click = (id: string) => fireEvent.click(el(id));
const choose = (index: string) => fireEvent.change(el("balance-period"), { target: { value: index } });
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, a]) => a.request.action);
const scans = () => actions().filter((a) => a.type === "comparisonScan").map((a) => a.operation);

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance&reportCompare=bulk");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ capabilities: enabled, generation, connected: true, windowLabel: "main",
    subscriptionId: "balance-subscription", page: "usage" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function open() {
  render(<FleetUsageView tasks={[]} />);
  click("balance-open");
  await ready("balance-history");
}

async function inspect() {
  await open();
  click("balance-compare");
  await ready("comparison-continue");
}

it("shows the complete 257-turn comparison only after the 17th page and preserves the signed remaining amount", async () => {
  await inspect();
  expect(el("comparison-progress")).toHaveTextContent("Checked 0 of 257");
  expect(el("comparison-progress")).toHaveRole("progressbar");
  expect(el("comparison-progress")).toHaveAttribute("aria-valuemin", "0");
  expect(el("comparison-progress")).toHaveAttribute("aria-valuenow", "0");
  expect(el("comparison-progress")).toHaveAttribute("aria-valuemax", "257");
  expect(el("balance-compare")).toBeDisabled();
  expect(absent("balance-comparison")).toBeNull();
  expect(scans().map((s) => s.type)).toEqual(["begin"]);
  click("comparison-continue");
  const result = await ready("balance-comparison");
  expect(result).toHaveTextContent("257 turns · EUR 2.57");
  expect(result).toHaveTextContent("still on hold · 13");
  expect(result).toHaveTextContent("report time · 5");
  expect(result).toHaveTextContent("exceeds");
  expect(el("balance-history")).toHaveTextContent("Remaining at that time EUR 8");
  expect(absent("comparison-progress")).toBeNull();
  const pages = scans().filter((step) => step.type === "advance");
  expect(pages.map((step) => step.checked)).toEqual(Array.from({ length: 17 }, (_, i) => i * 16));
  expect(new Set(pages.map((step) => step.ticket)).size).toBe(1);
  expect(actions().every((s) => s.type === "history" || s.type === "comparisonScan")).toBe(true);
});

it("cancels mid-page, ignores the late response and never carries a previous subtotal to another cycle", async () => {
  await inspect();
  let finish!: () => void;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    return new Promise((resolve) => { finish = () => resolve(reply); });
  });
  await act(async () => { click("comparison-continue"); });
  const ticket = scans().at(-1).ticket;
  fireEvent.keyDown(el("comparison-stop"), { key: "Escape", isComposing: true });
  expect(el("comparison-stop")).toBeEnabled();
  fireEvent.keyDown(el("comparison-stop"), { key: "Escape" });
  expect(scans().at(-1)).toEqual({ type: "cancel", ticket });
  await act(async () => { finish(); });
  expect(el("comparison-stopped")).toHaveTextContent("Comparison stopped");
  expect(absent("balance-comparison")).toBeNull();
  click("balance-compare");
  await ready("comparison-continue");
  choose("1");
  expect(scans().at(-1).type).toBe("cancel");
  expect(absent("comparison-continue")).toBeNull();
  click("balance-compare");
  expect(await ready("balance-comparison")).toHaveTextContent("No matching local invoices");
  choose("0");
  expect(absent("balance-comparison")).toBeNull();
});

it("refuses an oversized match, explains the limit in both languages and permits a new comparison", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance&reportCompare=limit");
  await open();
  click("balance-compare");
  expect(await ready("comparison-limit")).toHaveTextContent("1,025 invoices");
  expect(el("comparison-limit")).toHaveTextContent("1,024");
  expect(absent("balance-comparison")).toBeNull();
  expect(absent("comparison-continue")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(el("comparison-limit")).toHaveTextContent("请在账单历史中逐笔检查金额");
  choose("1");
  expect(absent("comparison-limit")).toBeNull();
  click("balance-compare");
  expect(await ready("balance-comparison")).toHaveTextContent("本机没有匹配的账单，抵扣金额未知。");
});

it("expires progress, discards an old capability and keeps the small legacy comparison available", async () => {
  await inspect();
  vi.useFakeTimers();
  // A fresh request schedules the deadline against the controlled clock.
  click("comparison-stop");
  await act(async () => { click("balance-compare"); });
  act(() => vi.advanceTimersByTime(300001));
  expect(el("comparison-error")).toHaveTextContent("Refresh balances");
  expect(absent("comparison-progress")).toBeNull();
  vi.useRealTimers();
  click("balance-compare");
  await ready("comparison-continue");
  act(() => fleet.setState({ capabilities: enabled.slice(0, 2) }));
  expect(scans().at(-1).type).toBe("cancel");
  expect(absent("comparison-progress")).toBeNull();
  click("balance-compare");
  expect(await ready("balance-comparison")).toHaveTextContent("2 turns · EUR 3");
  act(() => fleet.setState({ capabilities: enabled }));
  expect(absent("balance-comparison")).toBeNull();
  click("balance-compare");
  await ready("comparison-continue");
  act(() => vault.setState({ securityEpoch: 8, state: "locked" }));
  expect(absent("comparison-progress")).toBeNull();
  expect(absent("balance-history")).toBeNull();
});

it("rejects changed issuer projections, cursor substitution, malformed accounting and partial sums", async () => {
  const entry: Balance = (await balanceHistory(generation)).items[0];
  const cursor = { ticket: crypto.randomUUID(), turns: 257, checked: 256, expiresAtMs: Date.now() + 300000 };
  const detail = { status: "verified", turns: 257, held: 13, newer: 5, coveredNano: "2570000000", aboveReported: true };
  const final = {
    ...cursor, limit: 1024, checked: 257, status: "compared", cycleRef: entry.cycleRef,
    revision: entry.revision, balance: entry, detail,
  };
  for (const patch of [
    { checked: 256 }, { turns: 258 }, { limit: 2048 }, { status: "scanning" }, { cycleRef: "0".repeat(64) },
    { revision: "2" }, { ticket: crypto.randomUUID() }, { expiresAtMs: 0 }, { account: "private" },
    ...[{ turns: 256 }, { held: 258 }, { newer: -1 }, { coveredNano: "01" }, { aboveReported: false }]
      .map((item) => ({ detail: { ...detail, ...item } })),
    ...[{ currency: "USD" }, { accountAlias: "1".repeat(16) }, { planId: "changed" }, { remainingNano: "1" }]
      .map((item) => ({ balance: { ...entry, ...item } })),
  ]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...final, ...patch } });
    await expect(comparisonStep(generation, entry, cursor)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation, result: final });
  await expect(comparisonStep(generation, entry, cursor)).resolves.toEqual({ status: "compared", detail });
});

it("allows a delivered report to be recorded even when its immediate comparison exceeds the legacy limit", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance&reportInbox=1&reportCompare=bulk");
  act(() => fleet.setState({ capabilities: [...enabled, "billing.subscriptionInbox"] }));
  await open();
  click("balance-inbox");
  await ready("report-source");
  fireEvent.change(el("report-source"), { target: { value: "2".repeat(64) } });
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<{ result: { summary?: { detail: object } } }>(cmd, args);
    if (args?.request?.action?.type === "inbox" && reply.result.summary) reply.result.summary.detail = { status: "tooMany" };
    return reply;
  });
  click("report-review");
  expect(await ready("balance-comparison")).toHaveTextContent("report can be recorded separately");
  click("report-confirm");
  click("report-apply");
  expect(await ready("report-status")).toHaveTextContent("Budget holds are unchanged");
  click("report-close");
  await waitFor(() => expect(el("balance-history")).toHaveTextContent("Remaining at that time EUR 7.499999999"));
  click("balance-compare");
  await ready("comparison-continue");
  click("comparison-continue");
  expect(await ready("balance-comparison")).toHaveTextContent("257 turns · EUR 2.57");
});

it.each([301000, -1000])("refuses out-of-window progress before sending another page at offset %i", async (offset) => {
  const now = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(now);
  try {
    await inspect();
    clock.mockReturnValue(now + offset);
    await act(async () => { click("comparison-continue"); });
    expect(scans().map((op) => op.type)).toEqual(["begin", "cancel"]);
    expect(el("comparison-error")).toHaveTextContent("Refresh balances");
    expect(absent("comparison-progress")).toBeNull();
    expect(absent("balance-comparison")).toBeNull();
    clock.mockReturnValue(now);
    click("balance-compare");
    await ready("comparison-continue");
    expect(scans().map((op) => op.type)).toEqual(["begin", "cancel", "begin"]);
  } finally {
    clock.mockRestore();
  }
});
