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
const input = (currency: unknown) => JSON.stringify({
  payload: JSON.stringify({ ...bill, currency, usdSettlement: { totalNano: "132" } }),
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
