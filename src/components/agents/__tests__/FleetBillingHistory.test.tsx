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

it("renders separate credit and USD amounts, replaces pages and clears sensitive rows on collapse", async () => {
  render(<FleetUsageView tasks={[]} />);
  open();
  expect(screen.getByTestId("usage-billing-history")).toHaveAttribute("aria-busy", "true");
  const page = await screen.findByTestId("usage-billing-page");
  expect(page).toHaveTextContent("Subscription credit (preview-plan) EUR 0.75");
  expect(page).toHaveTextContent("Net EUR 1.25");
  expect(page).toHaveTextContent("Budget amount USD 1.375");
  expect(page).toHaveTextContent("Signed maximum USD 1.2");
  expect(page).toHaveTextContent("This turn exceeded its signed maximum");
  expect(page).toHaveTextContent("On hold");
  fireEvent.click(screen.getByTestId("usage-billing-next"));
  expect(await screen.findByTestId("usage-billing-page")).toHaveTextContent("Could not reverify on this page · 1");
  expect(screen.queryByText(/preview-plan/)).toBeNull();
  expect(invoke).toHaveBeenCalledWith(history, { generation, cursor: { watermark: "13", offset: 12 } });
  open();
  await screen.findByText(/preview-plan/);
  act(() => setLocale("zh-CN"));
  fireEvent.click(screen.getByText("收起账单历史"));
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  expect(screen.getByTestId("usage-billing-history")).toHaveFocus();
});

it("discards late pages and pasted data when Vault authority changes", async () => {
  let resolve!: (value: unknown) => void;
  invoke.mockImplementation((cmd, args) => cmd === history
    ? new Promise((done) => { resolve = done; }) : invokeOrchestration(cmd, args));
  render(<FleetUsageView tasks={[]} />);
  fireEvent.change(field(), { target: { value: "private" } });
  open();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("usage-billing-history")).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "locked" }));
  expect(screen.queryByTestId("usage-billing-statement")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 2 }));
  await act(async () => resolve(await invokeOrchestration(history, { generation, cursor: null })));
  expect(field()).toHaveValue("");
  expect(screen.queryByTestId("usage-billing-page")).toBeNull();
  act(() => fleet.setState({ capabilities: [] }));
  expect(screen.queryByTestId("usage-billing-history")).toBeNull();
});

it("rejects malformed totals, unsafe timestamps and stale generations before rendering", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await invokeOrchestration<{ items: Record<string, unknown>[] }>(history, { generation, cursor: null });
  for (const bad of [
    { ceiling: { totalNanoUsd: "1", breached: false } },
    { ceiling: { totalNanoUsd: "01", breached: true } },
    { ceiling: { totalNanoUsd: "2", breached: "yes" } },
    { totalNano: "1" }, { cycleEndMs: 9e15 }, { budgetNano: (1n << 128n).toString() }]) {
    invoke.mockResolvedValueOnce({ ...page, items: [{ ...page.items[0], ...bad }] });
    open();
    await screen.findByText(/History unavailable/);
    expect(screen.queryByText(/preview-plan/)).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...page, generation: "previous" });
  open();
  await screen.findByText(/History unavailable/);
  open();
  await screen.findByText(/preview-plan/);
});

it("requires both source and settlement amounts to match the signed foreign statement", async () => {
  render(<FleetUsageView tasks={[]} />);
  const bill = { receiptId: "r", dispatchId: "d", revision: 1, currency: "EUR", totalNano: "10" };
  const statement = JSON.stringify({
    payload: JSON.stringify({ ...bill, grossNano: "20", discountNano: "10",
      cycleStartMs: 10, cycleEndMs: 30, meteredAtMs: 20, issuedAtMs: 20,
      usdSettlement: { grossNano: "22", totalNano: "11",
        quote: { quoteId: "rate", usdNumerator: "11", sourceDenominator: "10", effectiveAtMs: 20 } },
    }), signatureHex: "a".repeat(128),
  });
  fireEvent.change(field(), { target: { value: statement } });
  for (const bad of [
    { ceiling: { totalNanoUsd: "10", breached: false } },
    { ceiling: { totalNanoUsd: "0", breached: true } },
    { currency: "USD" }, { budgetNano: "10" }, { budgetNano: undefined }, { totalNano: "11" }]) {
    invoke.mockImplementationOnce(async (_, args) => ({
      ok: true, requestId: args.request.requestId, result: { ...bill, budgetNano: "11", held: false, ...bad },
    }));
    fireEvent.click(screen.getByTestId("usage-billing-import"));
    await screen.findByText(/Statement not confirmed/);
    expect(field()).toHaveValue(statement);
  }
  invoke.mockImplementationOnce(async (_, args) => ({
    ok: true, requestId: args.request.requestId, result: { ...bill, budgetNano: "11", held: false },
  }));
  fireEvent.click(screen.getByTestId("usage-billing-import"));
  await screen.findByText(/budget reconciled/);
  expect(field()).toHaveValue("");
});

it("keeps a prior ceiling breach visible after a lower signed correction", async () => {
  render(<FleetUsageView tasks={[]} />);
  const bill = { receiptId: "r", dispatchId: "d", revision: 3, currency: "USD", totalNano: "5" };
  const statement = JSON.stringify({ payload: JSON.stringify(bill), signatureHex: "c".repeat(128) });
  fireEvent.change(field(), { target: { value: statement } });
  invoke.mockImplementationOnce(async (_, args) => ({
    ok: true, requestId: args.request.requestId, result: { ...bill, held: true, budgetNano: "5",
      ceiling: { totalNanoUsd: "10", breached: true } },
  }));
  fireEvent.click(screen.getByTestId("usage-billing-import"));
  const warning = await screen.findByText(/This turn exceeded its signed maximum/);
  expect(warning).toHaveAttribute("role", "alert");
  expect(field()).toHaveValue("");
  act(() => setLocale("zh-CN"));
  expect(warning).toHaveTextContent("退款后仍需账户管理员核查");
  fireEvent.change(field(), { target: { value: "other" } });
  expect(warning).not.toBeInTheDocument();
});

it("accepts a verified Codex ceiling and keeps an earlier breach visible", async () => {
  render(<FleetUsageView tasks={[]} />);
  const page = await invokeOrchestration<{ items: Record<string, unknown>[] }>(history, { generation, cursor: null });
  invoke.mockResolvedValueOnce({ ...page, items: [{ ...page.items[0], provider: "codex" }], next: null });
  open();
  const rows = await screen.findByTestId("usage-billing-page");
  expect(rows).toHaveTextContent("codex");
  expect(rows).toHaveTextContent("Signed maximum USD 1.2");
  expect(rows).toHaveTextContent("This turn exceeded its signed maximum");
});
