import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const original = window.location.href;
const locale = getLocale();
const generation = "browser-stub-gen-1";
const history = "orchestration_billing_history";
const open = () => fireEvent.click(screen.getByTestId("usage-billing-history"));
const field = () => screen.getByTestId("usage-billing-statement");

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&settlement=valid");
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ page: "usage", subscriptionId: "first" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ capabilities: reviewed, connected: true, windowLabel: "main", generation });
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", original);
  setLocale(locale);
});

const reviewed = ["usage-ledger", "billing.settlement"];
const query = { generation, cursor: null, review: "settlementV1" };
const output = "usage-billing-conversion";
const reviewedPage = () => invokeOrchestration<{
  generation: string;
  items: Array<Record<string, unknown> & { settlement: Record<string, unknown> }>;
}>(history, query);

it("requires an explicit conversion review from a capable Core before publishing a foreign bill", async () => {
  const legacy = await invokeOrchestration(history, { generation, cursor: null });
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce(legacy);
  open();
  expect(invoke).toHaveBeenCalledWith(history, query);
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  expect(screen.queryByTestId("usage-billing-next")).toBeNull();
});

it("recognizes reviewed new three-letter currencies while rejecting funds, precious metals and unknown codes", () => {
  render(<FleetUsageView tasks={[]} />);
  const change = (currency: string) => fireEvent.change(field(), { target: { value: JSON.stringify({
    payload: JSON.stringify({ receiptId: "review", dispatchId: "dispatch", revision: 1, totalNano: "1",
      currency, grossNano: "2", discountNano: "1", cycleStartMs: 0, cycleEndMs: 1, meteredAtMs: 0, issuedAtMs: 0,
      usdSettlement: { grossNano: "5", totalNano: "3",
        quote: { quoteId: "rate", usdNumerator: "5", sourceDenominator: "2", effectiveAtMs: 0 } },
    }),
    signatureHex: "a".repeat(128),
  }) } });
  for (const code of ["AED", "KWD", "BHD", "PLN", "VND", "XAF", "XCG", "XPF", "ZWG"]) {
    change(code);
    expect(screen.getByTestId("usage-billing-import")).toBeEnabled();
  }
  for (const code of ["ZZZ", "XXX", "XAU", "XDR", "BOV", "USN", "UYI", "XTS", "XAD", "UYW", "KWD\n", "kwd"]) {
    change(code);
    expect(screen.getByTestId("usage-billing-import")).toBeDisabled();
  }
});

it("shows the exact ratio, UTC origin and separate gross and net rounding without changing holds", async () => {
  render(<FleetUsageView tasks={[]} />);
  open();
  const detail = await screen.findByTestId(output);
  expect(detail).toHaveTextContent("4 KWD = 13 USD");
  expect(detail).toHaveTextContent("2026-12-01T00:00:00.000Z");
  expect(detail).toHaveTextContent("Gross USD 8.125000004");
  expect(detail).toHaveTextContent("Gross rounded up");
  expect(detail).toHaveTextContent("Net exact");
  expect(screen.getByTestId("usage-billing-page")).toHaveTextContent("Budget amount USD 4.0625");
  expect(screen.getByTestId("usage-billing-page")).toHaveTextContent("On hold");
  expect(screen.getByTestId("usage-billing-page")).toHaveTextContent("exceeded its signed maximum");
  act(() => setLocale("zh-CN"));
  expect(detail).toHaveTextContent("毛额向上取整");
  expect(detail).toHaveTextContent("净额无需取整");
  expect(detail).toHaveTextContent("原始汇率");
  fireEvent.click(screen.getByTestId("usage-billing-hide"));
  expect(screen.queryByTestId(output)).toBeNull();
  expect(screen.getByTestId("usage-billing-history")).toHaveFocus();
});

it("rejects the entire reviewed page for any inconsistent term or an unrequested private field", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await reviewedPage();
  const item = page.items[0];
  for (const bad of [
    { usdNumerator: "12" }, { usdNumerator: 13 }, { sourceDenominator: "0" },
    { sourceDenominator: "04" }, { usdNumerator: "18446744073709551616" },
    { grossNanoUsd: "8125000003" }, { grossNanoUsd: "8125000004.0" },
    { netRoundedUp: true }, { grossRoundedUp: false }, { grossRoundedUp: 1 },
    { quoteId: "private" }, { effectiveAtMs: 1796083199999 }, { effectiveAtMs: 1796169600001 },
    { effectiveAtMs: "1796083200000" },
  ]) {
    invoke.mockResolvedValueOnce({ ...page, items: [{ ...item, settlement: { ...item.settlement, ...bad } }] });
    open();
    await screen.findByText(/History unavailable/);
    expect(screen.queryByTestId(output)).toBeNull();
    expect(screen.queryByText(/preview-plan/)).toBeNull();
  }
  for (const bad of [
    { settlement: undefined }, { settlement: null }, { settlement: [] }, { budgetNano: "4062500001" },
    { currency: "USD", budgetNano: item.totalNano },
  ]) {
    invoke.mockResolvedValueOnce({ ...page, items: [{ ...item, ...bad }] });
    open();
    await screen.findByText(/History unavailable/);
    expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  }
  open();
  await screen.findByTestId(output);
});

it("checks exact and rounded-up nano amounts at the full u64 rate limit and the u128 charge limit", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await reviewedPage();
  const item = page.items[0];
  const rate = ((1n << 64n) - 1n).toString();
  const charge = ((1n << 128n) - 1n).toString();
  const equal = { effectiveAtMs: item.meteredAtMs, usdNumerator: rate, sourceDenominator: rate,
    grossNanoUsd: charge, grossRoundedUp: false, netRoundedUp: false };
  const gross = { ...item, grossNano: charge, discountNano: charge, coveredNano: "0", totalNano: "0",
    budgetNano: "0", ceiling: null, settlement: equal };
  invoke.mockResolvedValueOnce({ ...page, items: [gross] });
  open();
  expect(await screen.findByTestId(output)).toHaveTextContent("Gross exact");
  const one = { ...gross, grossNano: "1", discountNano: "0", totalNano: "1", budgetNano: "1",
    settlement: { ...equal, grossNanoUsd: "1", usdNumerator: "1", grossRoundedUp: true, netRoundedUp: true } };
  invoke.mockResolvedValueOnce({ ...page, items: [one] });
  open();
  expect(await screen.findByTestId(output)).toHaveTextContent("Net rounded up");
  expect(screen.getByTestId("usage-billing-page")).toHaveTextContent("Budget amount USD 0.000000001");
});

it("requires a null conversion for USD and keeps the review version across page changes", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await reviewedPage();
  const item = page.items[0];
  invoke.mockResolvedValueOnce({ ...page, items: [{ ...item, currency: "USD", budgetNano: item.totalNano, settlement: null }] });
  open();
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Net USD 1.25");
  expect(screen.queryByTestId(output)).toBeNull();
  fireEvent.click(screen.getByTestId("usage-billing-next"));
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Could not reverify");
  expect(invoke).toHaveBeenCalledWith(history, { ...query, cursor: { watermark: "13", offset: 12 } });
  expect(screen.queryByTestId(output)).toBeNull();
  invoke.mockResolvedValueOnce({ ...page, review: "settlementV2" });
  open();
  await screen.findByText(/History unavailable/);
});

it("withdraws an inflight settlement when the capability changes or the Vault is locked", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await reviewedPage();
  let finish!: (v: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  open();
  act(() => fleet.setState({ capabilities: ["usage-ledger"] }));
  act(() => fleet.setState({ capabilities: reviewed }));
  await act(async () => finish(page));
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  open();
  await screen.findByTestId(output);
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId(output)).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "unlocked", securityEpoch: 11 }));
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
});

it("rejects a bad rate then refreshes, preserving the separated legacy page when support disappears", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&settlement=invalid");
  render(<FleetUsageView tasks={[]} />);
  open();
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId("usage-billing-next")).toBeNull();
  open();
  await screen.findByTestId(output);
  act(() => fleet.setState({ capabilities: ["usage-ledger"] }));
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  const unexpected = await reviewedPage();
  invoke.mockResolvedValueOnce(unexpected);
  open();
  await screen.findByText(/History unavailable/);
  open();
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Net EUR 1.25");
  expect(screen.queryByTestId(output)).toBeNull();
});

const subtotal = "usage-billing-subtotals";

it("rejects a page that promises another row after the original statement limit", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await reviewedPage();
  for (const watermark of ["12", "1"]) {
    invoke.mockResolvedValueOnce({ ...page, next: { watermark, offset: 12 } });
    open();
    await screen.findByText(/History unavailable/);
    expect(screen.queryByTestId("usage-billing-next")).toBeNull();
    expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  }
});

it.each([0, 2])("refuses a continuation with %i remaining records for one available slot", async (unavailable) => {
  render(<FleetUsageView tasks={[]} />);
  open();
  const next = await screen.findByTestId("usage-billing-next");
  invoke.mockResolvedValueOnce({ generation, review: "settlementV1", items: [], unavailable, next: null });
  fireEvent.click(next);
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  open();
  expect(await screen.findByTestId(output)).toHaveTextContent("4 KWD = 13 USD");
});

it("never publishes unexpected ceiling fields alongside an otherwise valid signed amount", async () => {
  const page = await reviewedPage();
  const item = { ...page.items[0], ceiling: { totalNanoUsd: "1", breached: true, proof: "private" } };
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce({ ...page, items: [item] });
  open();
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
});

it("sums each verified conversion once and keeps pending amounts outside settled debits", async () => {
  const page = await reviewedPage();
  const row = page.items[0];
  const small = {
    ...row, grossNano: "1", discountNano: "0", coveredNano: "0", totalNano: "1", budgetNano: "4",
    held: false, ceiling: null,
    settlement: { ...row.settlement, grossNanoUsd: "4", grossRoundedUp: true, netRoundedUp: true },
  };
  const items = [row, { ...small, receiptId: "one" }, { ...small, receiptId: "two" }];
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce({ ...page, items, unavailable: 9 });
  open();
  const panel = await screen.findByTestId(subtotal);
  expect(panel).toHaveTextContent("Verified on this page only");
  expect(panel).toHaveTextContent("Settled (2) · KWD 0.000000002 · USD 0.000000008");
  expect(panel).toHaveTextContent("On hold (1) · KWD 1.25 · USD 4.0625");
  expect(panel).toHaveTextContent("Gross KWD 2.500000001 · Discount KWD 0.500000001 · Subscription credit KWD 0.75");
  expect(panel).toHaveTextContent("Gross KWD 0.000000002 · Discount KWD 0 · Subscription credit KWD 0");
  expect(panel).not.toHaveTextContent("4.062500008");
  act(() => setLocale("zh-CN"));
  expect(panel).toHaveTextContent("已入账（2 笔）");
  expect(panel).toHaveTextContent("待核对（1 笔）");
  fireEvent.click(screen.getByTestId("usage-billing-next"));
  await screen.findByText(/本页无法重新核验/);
  expect(screen.queryByTestId(subtotal)).toBeNull();
});

it("keeps zero values and separates accounts, providers, periods, plans and currencies", async () => {
  const page = await reviewedPage();
  const zero = { ...page.items[0], currency: "USD", grossNano: "0", discountNano: "0", coveredNano: "0",
    totalNano: "0", budgetNano: "0", held: false, ceiling: null, settlement: null };
  const items = [
    zero, { ...zero, accountAlias: "ffffffffffffffff" }, { ...zero, provider: "codex" },
    { ...zero, cycleEndMs: 1798761600001, receiptId: "period" }, { ...zero, planId: "other", receiptId: "plan" },
    { ...page.items[0], receiptId: "kwd" },
  ];
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce({ ...page, items, next: null, unavailable: 0 });
  open();
  const panel = await screen.findByTestId(subtotal);
  expect(panel.querySelectorAll("li")).toHaveLength(6);
  expect(panel.textContent?.match(/Settled \(1\) · USD 0/g)).toHaveLength(5);
  expect(panel).not.toHaveTextContent("USD 0 · USD 0");
  expect(panel).toHaveTextContent("codex");
  expect(panel).toHaveTextContent("ffffffffffffffff");
  expect(panel).toHaveTextContent("other");
  expect(panel).toHaveTextContent("2027-01-01T00:00:00.001Z");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId(subtotal)).toBeNull();
});

it("keeps the original rows without adding indistinguishable receipt numbers across instances", async () => {
  const page = await reviewedPage();
  const item = page.items[0];
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce({ ...page, items: [item, { ...item, revision: "3" }], next: null, unavailable: 0 });
  open();
  const panel = await screen.findByTestId(subtotal);
  expect(panel).toHaveTextContent("Repeated receipt number");
  expect(panel).not.toHaveTextContent("USD");
  expect(screen.getAllByTestId(output)).toHaveLength(2);
  fireEvent.click(screen.getByTestId("usage-billing-hide"));
  expect(screen.queryByTestId(subtotal)).toBeNull();
});

it("recovers from a rejected conversion and an impossible next page only on manual refresh", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&settlement=invalid&billingHistory=overflow");
  render(<FleetUsageView tasks={[]} />);
  open();
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId(subtotal)).toBeNull();
  open();
  expect(await screen.findByTestId(subtotal)).toHaveTextContent("On hold (1) · KWD 1.25 · USD 4.0625");
  fireEvent.click(screen.getByTestId("usage-billing-next"));
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId(subtotal)).toBeNull();
  expect(screen.queryByTestId("usage-billing-next")).toBeNull();
  expect(invoke.mock.calls.filter(([cmd]) => cmd === history)).toHaveLength(3);
  open();
  fireEvent.click(await screen.findByTestId("usage-billing-next"));
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Could not reverify on this page · 1");
  expect(screen.queryByTestId(subtotal)).toBeNull();
});

it("separates adjustments and historical ceiling breaches for each settlement state", async () => {
  const page = await reviewedPage();
  const row = { ...page.items[0], currency: "USD", settlement: null, held: false,
    grossNano: "3000000001", discountNano: "500000001", coveredNano: "1500000000",
    totalNano: "1000000000", budgetNano: "1000000000" };
  const items = [
    row, // A credit has lowered the net below the original limit. The earlier breach still counts.
    { ...row, receiptId: "same", ceiling: { totalNanoUsd: "1000000000", breached: false } },
    { ...row, receiptId: "none", ceiling: null },
    { ...row, receiptId: "wait", held: true, ceiling: { totalNanoUsd: "1000000000", breached: false } },
  ];
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce({ ...page, items, next: null, unavailable: 1 });
  open();
  const panel = await screen.findByTestId(subtotal);
  const settled = screen.getByText("Settled (3) · USD 3").parentElement;
  const held = screen.getByText("On hold (1) · USD 1").parentElement;
  expect(settled).toHaveTextContent("Gross USD 9.000000003 · Discount USD 1.500000003 · Subscription credit USD 4.5");
  expect(settled).toHaveTextContent("With signed limits 2 · Ever exceeded 1");
  expect(held).toHaveTextContent("Gross USD 3.000000001 · Discount USD 0.500000001 · Subscription credit USD 1.5");
  expect(held).toHaveTextContent("With signed limits 1 · Ever exceeded 0");
  expect(held).not.toHaveTextContent("USD 4.5");
  act(() => setLocale("zh-CN"));
  expect(panel).toHaveTextContent("毛额 USD 9.000000003 · 折扣 USD 1.500000003 · 订阅抵扣 USD 4.5");
  expect(panel).toHaveTextContent("有签名上限 2 笔 · 曾超限 1 笔");
});

it("retains amounts above a single statement limit and omits absent plans and ceilings", async () => {
  const page = await reviewedPage();
  const max = ((1n << 128n) - 1n).toString();
  const row = { ...page.items[0], currency: "USD", settlement: null, held: false, planId: null, coveredNano: null,
    grossNano: max, discountNano: max, totalNano: "0", budgetNano: "0", ceiling: null };
  const items = [row, { ...row, receiptId: "second" }];
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce({ ...page, items, next: null, unavailable: 0 });
  open();
  const panel = await screen.findByTestId(subtotal);
  expect(panel).toHaveTextContent("Gross USD 680564733841876926926749214863.53642291");
  expect(panel).toHaveTextContent("Discount USD 680564733841876926926749214863.53642291");
  expect(panel).toHaveTextContent("Settled (2) · USD 0");
  expect(panel).not.toHaveTextContent("Subscription credit");
  expect(panel).not.toHaveTextContent("signed limits");
});

const previous = "usage-billing-previous";
const next = "usage-billing-next";

it("rereads earlier statements with their original limit and accepts a fresh reservation status", async () => {
  const first = await reviewedPage();
  const row = first.items[0];
  const second = { watermark: "28", offset: 12 };
  const third = { watermark: "28", offset: 24 };
  const pageOne = { ...first, next: second };
  const pageTwo = { ...first, next: third, items: [{ ...row, receiptId: "middle" }] };
  const last = { ...first, items: [], unavailable: 3, next: null };
  render(<FleetUsageView tasks={[]} />);
  invoke.mockResolvedValueOnce(pageOne).mockResolvedValueOnce(pageTwo).mockResolvedValueOnce(last)
    .mockResolvedValueOnce({ ...pageTwo, items: [{ ...row, receiptId: "middle", held: false }] })
    .mockResolvedValueOnce(pageOne);
  open();
  fireEvent.click(await screen.findByTestId(next));
  expect(await screen.findByTestId(subtotal)).toHaveTextContent("On hold (1)");
  fireEvent.click(screen.getByTestId(next));
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Could not reverify on this page · 3");
  expect(screen.queryByTestId(next)).toBeNull();
  expect(screen.queryByText(/middle/)).toBeNull();
  const back = screen.getByTestId(previous);
  back.focus();
  fireEvent.click(back);
  expect(back).toHaveAttribute("aria-busy", "true");
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  expect(await screen.findByTestId(subtotal)).toHaveTextContent("Settled (1)");
  expect(screen.getByTestId(previous)).toHaveFocus();
  expect(screen.getByTestId(next)).toBeEnabled();
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId(previous)).toHaveAccessibleName("上一页");
  fireEvent.click(screen.getByTestId(previous));
  expect(await screen.findByTestId(subtotal)).toHaveTextContent("待核对（1 笔）");
  expect(screen.queryByTestId(previous)).toBeNull();
  expect(screen.getByTestId("usage-billing-history")).toHaveFocus();
  expect(invoke.mock.calls.filter(([cmd]) => cmd === history).map(([, args]) => args))
    .toEqual([null, second, third, second, null].map((cursor) => ({ ...query, cursor })));
});

it.each([null, { watermark: "14", offset: 12 }])("requires the exact old continuation on a return to page one (%j)", async (continuation) => {
  const page = await reviewedPage();
  render(<FleetUsageView tasks={[]} />);
  open();
  fireEvent.click(await screen.findByTestId(next));
  const back = await screen.findByTestId(previous);
  invoke.mockResolvedValueOnce({ ...page, next: continuation });
  fireEvent.click(back);
  await screen.findByText(/History unavailable/);
  for (const id of [previous, next, output, subtotal, "usage-billing-page"]) expect(screen.queryByTestId(id)).toBeNull();
  expect(invoke.mock.calls.filter(([cmd]) => cmd === history)).toHaveLength(3);
  open();
  expect(await screen.findByTestId(subtotal)).toHaveTextContent("On hold (1)");
});

it("withdraws a pending return when the settlement grant is lost and regained in a single render", async () => {
  const page = await reviewedPage();
  render(<FleetUsageView tasks={[]} />);
  open();
  fireEvent.click(await screen.findByTestId(next));
  const back = await screen.findByTestId(previous);
  let resolve!: (page: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  fireEvent.click(back);
  act(() => {
    fleet.setState({ capabilities: ["usage-ledger"] });
    fleet.setState({ capabilities: reviewed });
  });
  await act(async () => resolve(page));
  for (const id of [previous, next, output, subtotal, "usage-billing-page"]) expect(screen.queryByTestId(id)).toBeNull();
  open();
  expect(await screen.findByTestId(subtotal)).toHaveTextContent("On hold (1)");
});
