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
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing");
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ page: "usage", subscriptionId: "first" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ capabilities: ["usage-ledger"], connected: true, windowLabel: "main", generation });
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", original);
  setLocale(locale);
});

const submit = () => screen.getByTestId("usage-billing-import");
const bill = { receiptId: "receipt", dispatchId: "turn", revision: 1, totalNano: "129" };
const receipt = { ...bill, currency: "EUR", budgetNano: "132", held: false };
const quote = { quoteId: "private-quote", effectiveAtMs: 10, usdNumerator: "51", sourceDenominator: "50" };
const settlement = { quote, grossNano: "164", totalNano: "132" };
const plan = { planId: "private-plan", coveredNano: "20" };
const charge = {
  cycleStartMs: 10, cycleEndMs: 30, meteredAtMs: 20, issuedAtMs: 21,
  grossNano: "160", discountNano: "11", subscription: plan, usdSettlement: settlement,
};
const input = (currency: unknown, change: Record<string, unknown> = {}) => JSON.stringify({
  payload: JSON.stringify({ ...bill, currency, ...charge, ...change }),
  signatureHex: "c".repeat(128),
});

it("blocks unknown currencies before a click or Enter can reach the importer", () => {
  render(<FleetUsageView tasks={[]} />);
  for (const code of ["ZZZ", "XXX", "XAU", "usd", " US", "EUR\n", null]) {
    fireEvent.change(field(), { target: { value: input(code) } });
    expect(submit()).toBeDisabled();
    expect(field()).toHaveAttribute("aria-invalid", "true");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(invoke.mock.calls.some(([, a]) => a?.request?.command === "usage.billing_import")).toBe(false);
  }
});

it("refuses unsupported history currency even when amounts and ceiling are consistent", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await invokeOrchestration<{ items: Record<string, unknown>[] }>(history, { generation, cursor: null });
  invoke.mockResolvedValueOnce({ ...page, items: [{ ...page.items[0], currency: "ZZZ" }], next: null });
  open();
  await screen.findByText(/History unavailable/);
  expect(screen.queryByText(/preview-plan/)).toBeNull();
});

it("does not consume pasted data for the wrong request, a mixed error or an unexpected continuation", async () => {
  render(<FleetUsageView tasks={[]} />);
  const signed = input("EUR");
  for (const bad of [{ requestId: "other" }, { requestId: undefined }, { error: { code: "NO" } }, { next: "stale" }]) {
    fireEvent.change(field(), { target: { value: signed } });
    invoke.mockImplementationOnce(async (_, args) => ({
      ok: true, requestId: args.request.requestId, result: receipt, ...bad,
    }));
    fireEvent.click(submit());
    await screen.findByText(/Statement not confirmed/);
    expect(field()).toHaveValue(signed);
  }
});

it("admits each supported foreign code for Core verification, with an explicit unsupported message in both languages", () => {
  render(<FleetUsageView tasks={[]} />);
  for (const code of [
    "EUR", "GBP", "CNY", "JPY", "AUD", "CAD", "CHF", "HKD", "INR",
    "KRW", "SGD", "TWD", "BRL", "MXN", "NZD", "SEK", "NOK", "DKK",
  ]) {
    fireEvent.change(field(), { target: { value: input(code) } });
    expect(submit()).toBeEnabled();
  }
  fireEvent.change(field(), { target: { value: input("ZZZ") } });
  expect(screen.getByTestId("usage-billing-status")).toHaveTextContent("Unsupported billing currency");
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId("usage-billing-status")).toHaveTextContent("暂不支持此账单币种");
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(field()).toHaveValue("");
});

it("can refresh a rejected history page without publishing a stale or malformed cursor", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&currencyMismatch=1");
  render(<FleetUsageView tasks={[]} />);
  open();
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId("usage-billing-next")).toBeNull();
  open();
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Net EUR 1.25");
  const page = await invokeOrchestration<{ next: object; items: Record<string, unknown>[] }>(history, { generation, cursor: null });
  for (const response of [
    { ...page, next: { ...page.next, offset: 24 } },
    { ...page, next: { ...page.next, watermark: "9223372036854775808" } },
    { ...page, items: [{ ...page.items[0], revision: "9223372036854775808" }] },
    { ...page, items: [{ ...page.items[0], raw: "private" }] },
    { ...page, original: "private" },
  ]) {
    invoke.mockResolvedValueOnce(response);
    open();
    await screen.findByText(/History unavailable/);
    expect(screen.queryByTestId("usage-billing-page")).toBeNull();
    expect(screen.queryByTestId("usage-billing-next")).toBeNull();
  }
});

it.each([
  { label: "nested data", result: { ...receipt, ceiling: { totalNanoUsd: "132", breached: false, login: "private" } } },
  { label: "unexpected envelope", metadata: { statement: "private" } },
  { label: "non-canonical sequence", metadata: { seq: "01" } },
  { label: "overflow sequence", metadata: { seq: "18446744073709551616" } },
  { label: "numeric sequence", metadata: { seq: 1 } },
])("keeps a signed statement unconfirmed for $label", async (sample) => {
  render(<FleetUsageView tasks={[]} />);
  const signed = input("EUR");
  fireEvent.change(field(), { target: { value: signed } });
  invoke.mockImplementationOnce(async (_, args) => ({
    ok: true, requestId: args.request.requestId, seq: "1", result: "result" in sample ? sample.result : receipt,
    ...("metadata" in sample ? sample.metadata : {}),
  }));
  fireEvent.click(submit());
  await screen.findByText(/Statement not confirmed/);
  expect(field()).toHaveValue(signed);
  expect(screen.getByTestId("usage-batch-open")).toBeDisabled();
  expect(screen.queryByText(/private/)).toBeNull();
  expect(invoke.mock.calls.filter(([, args]) => args?.request?.command === "usage.billing_import")).toHaveLength(1);
});

it.each(["0", "18446744073709551615"])("accepts a canonical Core sequence of %s on a matching charge", async (seq) => {
  render(<FleetUsageView tasks={[]} />);
  fireEvent.change(field(), { target: { value: input("EUR") } });
  invoke.mockImplementationOnce(async (_, args) => ({
    ok: true, requestId: args.request.requestId, seq,
    result: { ...receipt, ceiling: { totalNanoUsd: "132", breached: false } },
  }));
  fireEvent.click(submit());
  await screen.findByText(/budget reconciled/);
  expect(field()).toHaveValue("");
});

it("leaves the entered amount for manual review when the preview adds an unrequested ceiling field", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&currencyMismatch=1&billingImport=extra");
  const signed = JSON.stringify({ payload: JSON.stringify({
    receiptId: "qa-receipt", dispatchId: "sample", revision: 1, currency: "EUR",
    totalNano: "129", ...charge,
  }), signatureHex: "0".repeat(128) });
  render(<FleetUsageView tasks={[]} />);
  fireEvent.change(field(), { target: { value: signed } });
  fireEvent.click(submit());
  await screen.findByText(/Statement not confirmed/);
  expect(field()).toHaveValue(signed);
  expect(screen.getByTestId("usage-batch-open")).toBeDisabled();
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(field()).toHaveValue("");
  expect(submit()).toBeDisabled();
});

const status = () => screen.getByTestId("usage-billing-status");
const imports = () => invoke.mock.calls.filter(([, args]) => args?.request?.command === "usage.billing_import");
const withQuote = (change: Record<string, unknown>) => ({
  usdSettlement: { ...settlement, quote: { ...quote, ...change } },
});

it.each([
  { label: "original amounts and credit", changes: [
    { discountNano: "10" }, { discountNano: "161" }, { discountNano: "011" }, { discountNano: 11 },
    { discountNano: undefined }, { grossNano: "0160" }, { grossNano: undefined },
    { subscription: null }, { subscription: { ...plan, coveredNano: "19" } },
    { subscription: { ...plan, coveredNano: 20 } }, { subscription: { ...plan, coveredNano: "020" } },
    { subscription: { ...plan, planId: "private plan" } }, { subscription: { ...plan, extra: true } },
  ] },
  { label: "cycle, meter and issue times", changes: [
    { cycleStartMs: -1 }, { cycleStartMs: 10.5 }, { cycleStartMs: undefined },
    { cycleEndMs: 20 }, { cycleEndMs: "30" }, { cycleEndMs: Number.MAX_SAFE_INTEGER + 1 },
    { meteredAtMs: 9 }, { meteredAtMs: 20.5 }, { meteredAtMs: undefined },
    { issuedAtMs: 19 }, { issuedAtMs: Date.now() + 86_400_000 }, { issuedAtMs: undefined }, { issuedAtMs: "21" },
  ] },
  { label: "original quote", changes: [
    withQuote({ quoteId: "private quote" }), withQuote({ quoteId: undefined }), withQuote({ extra: "private" }),
    withQuote({ effectiveAtMs: 9 }), withQuote({ effectiveAtMs: 21 }), withQuote({ effectiveAtMs: 15.5 }),
    withQuote({ usdNumerator: "0" }), withQuote({ sourceDenominator: "050" }),
    withQuote({ sourceDenominator: "18446744073709551616" }), withQuote({ usdNumerator: "52" }),
  ] },
  { label: "independently rounded USD amounts", changes: [
    { usdSettlement: { totalNano: "132" } }, { usdSettlement: { ...settlement, private: true } },
    { usdSettlement: { ...settlement, grossNano: "163" } }, { usdSettlement: { ...settlement, totalNano: "131" } },
    { usdSettlement: { ...settlement, grossNano: "0164" } }, { usdSettlement: { ...settlement, totalNano: "0132" } },
  ] },
])("blocks an inconsistent foreign statement locally before click or Enter for $label", ({ changes }) => {
  render(<FleetUsageView tasks={[]} />);
  for (const change of changes) {
    const signed = input("EUR", change);
    fireEvent.change(field(), { target: { value: signed } });
    expect(submit()).toBeDisabled();
    expect(field()).toHaveAttribute("aria-invalid", "true");
    fireEvent.click(submit());
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(imports()).toHaveLength(0);
    expect(field()).toHaveValue(signed);
    expect(status()).toHaveTextContent("Check the original amounts");
    expect(status()).toHaveAttribute("role", "alert");
    expect(document.body).not.toHaveTextContent(/private-quote|private-plan/);
    expect(screen.getByTestId("usage-batch-open")).toBeDisabled();
  }
  act(() => setLocale("zh-CN"));
  expect(status()).toHaveTextContent("请核对原币金额");
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(field()).toHaveValue("");
  expect(screen.getByTestId("usage-batch-open")).toBeEnabled();
});

it("uses exact integers for fully covered and full-width charges and accepts the inclusive time boundaries", () => {
  render(<FleetUsageView tasks={[]} />);
  const maximum = ((1n << 128n) - 1n).toString();
  const factor = ((1n << 64n) - 1n).toString();
  for (const change of [
    { grossNano: maximum, discountNano: "0", totalNano: maximum, subscription: null,
      usdSettlement: { quote: { ...quote, usdNumerator: factor, sourceDenominator: factor },
        grossNano: maximum, totalNano: maximum } },
    { ...withQuote({ effectiveAtMs: 20 }), issuedAtMs: 20, cycleEndMs: 21 },
    { subscription: undefined, discountNano: "31", issuedAtMs: 30 },
    { subscription: { ...plan, coveredNano: "149" }, totalNano: "0", usdSettlement: { ...settlement, totalNano: "0" } },
  ]) {
    fireEvent.change(field(), { target: { value: input("KWD", change) } });
    expect(submit()).toBeEnabled();
  }
  const overflow = input("KWD", { grossNano: maximum, discountNano: maximum, totalNano: "0", subscription: null,
    usdSettlement: { ...settlement, grossNano: maximum, totalNano: "0" } });
  fireEvent.change(field(), { target: { value: overflow } });
  expect(submit()).toBeDisabled();
  expect(imports()).toHaveLength(0);
});

it("sends only the unchanged statement on an explicit retry and keeps a failed verification distinct from a local refusal", async () => {
  render(<FleetUsageView tasks={[]} />);
  fireEvent.change(field(), { target: { value: input("EUR", { discountNano: "12" }) } });
  expect(submit()).toBeDisabled();
  const signed = input("EUR");
  fireEvent.change(field(), { target: { value: signed } });
  expect(submit()).toBeEnabled();
  expect(field()).toHaveAttribute("aria-invalid", "false");
  invoke.mockImplementationOnce(async (_, args) => ({
    ok: false, requestId: args.request.requestId, error: { messageKey: "private-account" },
  }));
  fireEvent.keyDown(field(), { key: "Enter", isComposing: true });
  expect(imports()).toHaveLength(0);
  fireEvent.keyDown(field(), { key: "Enter" });
  await screen.findByText(/Statement not confirmed/);
  expect(imports().map(([, args]) => args.request.params)).toEqual([{ statement: signed }]);
  expect(field()).toHaveValue(signed);
  expect(document.body).not.toHaveTextContent(/private-account|private-quote|private-plan/);
  invoke.mockImplementationOnce(async (_, args) => ({
    ok: true, requestId: args.request.requestId, result: { ...receipt, held: true },
  }));
  fireEvent.click(submit());
  await screen.findByText(/remains on hold/);
  expect(field()).toHaveValue("");
  expect(imports().map(([, args]) => args.request.params)).toEqual([{ statement: signed }, { statement: signed }]);
  expect(document.body).not.toHaveTextContent(/private-account|private-quote|private-plan/);
});

it("keeps currency-less USD compatibility without accepting a currency-less receipt for a foreign charge", async () => {
  render(<FleetUsageView tasks={[]} />);
  const legacy = { ...bill, held: false };
  const usd = JSON.stringify({ payload: JSON.stringify(bill), signatureHex: "a".repeat(128) });
  for (const signed of [input("EUR"), usd]) {
    fireEvent.change(field(), { target: { value: signed } });
    invoke.mockImplementationOnce(async (_, args) => ({ ok: true, requestId: args.request.requestId, result: legacy }));
    fireEvent.click(submit());
    await screen.findByText(signed === usd ? /budget reconciled/ : /Statement not confirmed/);
    expect(field()).toHaveValue(signed === usd ? "" : signed);
  }
  fireEvent.change(field(), { target: { value: input("USD") } });
  expect(submit()).toBeDisabled();
  expect(imports()).toHaveLength(2);
});
