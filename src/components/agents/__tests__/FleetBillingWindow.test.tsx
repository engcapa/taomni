import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&settlement=valid&billingWindow=changed");
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ page: "usage", subscriptionId: "first" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ capabilities: grant, connected: true, windowLabel: "main", generation });
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", original);
  setLocale(locale);
});

const all = "usage-billing-window";
const next = "usage-billing-next";
const previous = "usage-billing-previous";
const panel = "usage-billing-subtotals";
const page = "usage-billing-page";
const grant = ["usage-ledger", "billing.settlement", "billing.settlementWindow"];
const cursor = { watermark: "13", offset: 12 };
const full = { generation, cursor, review: "settlementWindowV1" };

async function openLast() {
  open();
  expect(screen.queryByTestId(all)).toBeNull();
  // The page is published only after the original statement checks finish.
  const advance = await screen.findByTestId(next, {}, { timeout: 6000 });
  expect(advance).toBeEnabled();
  fireEvent.click(advance);
  await screen.findByTestId(previous, {}, { timeout: 6000 });
  return screen.getByTestId(all);
}

it("withdraws a replaced cursor, then recomputes every statement in one read on explicit request", async () => {
  render(<FleetUsageView tasks={[]} />);
  const action = await openLast();
  expect(action).toHaveAccessibleName("Verify all 13 statements");
  expect(screen.getByTestId(panel)).toHaveTextContent("On hold (1) · USD 0.5");
  expect(invoke).not.toHaveBeenCalledWith(history, full);
  fireEvent.click(action);
  expect(invoke).toHaveBeenLastCalledWith(history, full);
  expect(action).toHaveAttribute("aria-busy", "true");
  expect(screen.queryByTestId(page)).toBeNull();
  await screen.findByText(/History unavailable/);
  for (const id of [all, next, previous, page, panel]) expect(screen.queryByTestId(id)).toBeNull();
  expect(invoke.mock.calls.filter(([name]) => name === history)).toHaveLength(3);
  fireEvent.click(await openLast());
  const result = await screen.findByTestId(panel);
  expect(result).toHaveTextContent("Verified all 13 current statements together");
  expect(result).toHaveTextContent("Settled (12) · USD 3");
  expect(result).toHaveTextContent("On hold (1) · USD 0.5");
  expect(result).not.toHaveTextContent("USD 3.5");
  expect(result).not.toHaveTextContent("Verified on this page only");
  expect(screen.queryByTestId(page)).toBeNull();
  expect(screen.queryByText(/sample-receipt/)).toBeNull();
  expect(screen.getByTestId("usage-billing-history")).toHaveFocus();
  act(() => setLocale("zh-CN"));
  expect(result).toHaveTextContent("已一并核验全部 13 笔当前账单");
  fireEvent.click(screen.getByTestId("usage-billing-hide"));
  expect(screen.queryByTestId(panel)).toBeNull();
});

async function whole() {
  return invokeOrchestration<{ items: Array<Record<string, unknown>> }>(history, full);
}

it("rejects missing or extra rows, altered terms, extra fields, a foreign version and a different last page", async () => {
  const current = await whole();
  const items = current.items;
  render(<FleetUsageView tasks={[]} />);
  for (const patch of [
    { items: items.slice(1) }, { items: [...items, items[1]] }, { review: "settlementV1" },
    { end: { ...cursor, offset: 24 } }, { end: { ...cursor, owner: "hidden" } }, { generation: "other" },
    { unavailable: 0 }, { items: [{ ...items[0], discountNano: "1" }, ...items.slice(1)] },
    { items: [...items.slice(0, 12), { ...items[12], secret: "hidden" }] },
  ]) {
    const action = await openLast();
    invoke.mockResolvedValueOnce({ ...current, ...patch, end: "end" in patch ? patch.end : cursor });
    fireEvent.click(action);
    await screen.findByText(/History unavailable/);
    expect(screen.queryByTestId(panel)).toBeNull();
    expect(screen.queryByTestId(page)).toBeNull();
  }
});

it("withholds a total when the same cursor now names a different signed statement", async () => {
  const current = await whole();
  const items = current.items;
  render(<FleetUsageView tasks={[]} />);
  for (const [index, patch] of [
    [0, { accountAlias: "a".repeat(16) }], [1, { receiptId: "new-receipt" }], [4, { revision: "2" }],
    [12, { meteredAtMs: 1796169600001 }], [12, { cycleStartMs: 1796083200001 }],
    [7, { grossNano: "350000000", discountNano: "100000000" }],
    [2, { coveredNano: "0", planId: "another-plan" }],
    [8, { ceiling: { totalNanoUsd: "300000000", breached: true } }],
  ] as const) {
    const button = await openLast();
    const replaced = items.map((row, position) => position === index ? { ...row, ...patch } : row);
    invoke.mockResolvedValueOnce({ ...current, end: cursor, items: replaced });
    fireEvent.click(button);
    await screen.findByText(/History unavailable/);
    expect(screen.queryByTestId(panel)).toBeNull();
    expect(screen.queryByTestId(page)).toBeNull();
    expect(screen.queryByText(/another-plan|new-receipt/)).toBeNull();
  }
});

it("binds the order of each reviewed page but accepts a newly settled hold and reordered object keys", async () => {
  const current = await whole();
  const rows = current.items;
  render(<FleetUsageView tasks={[]} />);
  const button = await openLast();
  invoke.mockResolvedValueOnce({ ...current, end: cursor, items: [rows[1], rows[0], ...rows.slice(2)] });
  fireEvent.click(button);
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId(panel)).toBeNull();
  const retry = await openLast();
  const settled = rows.map((row) => ({ ...Object.fromEntries(Object.entries(row).reverse()), held: false }));
  invoke.mockResolvedValueOnce({ ...current, end: cursor, items: settled });
  fireEvent.click(retry);
  const view = await screen.findByTestId(panel);
  expect(view).toHaveTextContent("Settled (13) · USD 3.5");
  expect(view).not.toHaveTextContent("On hold");
});

it("rechecks the visible rows of an earlier partial page while allowing missing evidence to arrive", async () => {
  const current = await whole();
  const rows = current.items;
  render(<FleetUsageView tasks={[]} />);
  for (const replace of [true, false]) {
    const visible = [rows[0], ...rows.slice(2, 12)];
    invoke.mockResolvedValueOnce({ generation, review: "settlementV1", items: visible, unavailable: 1, next: cursor });
    const button = await openLast();
    const items = rows.map((row, i) => replace && i === 2 ? { ...row, revision: "3" } : row);
    invoke.mockResolvedValueOnce({ ...current, end: cursor, items });
    fireEvent.click(button);
    if (replace) {
      await screen.findByText(/History unavailable/);
      expect(screen.queryByTestId(panel)).toBeNull();
    } else {
      expect(await screen.findByTestId(panel)).toHaveTextContent("Verified all 13 current statements together");
    }
  }
});

it("rejects a changed prior receipt on back navigation before any total is requested", async () => {
  const current = await whole();
  render(<FleetUsageView tasks={[]} />);
  await openLast();
  const items = current.items.slice(0, 12).map((row, i) => i === 2 ? { ...row, receiptId: "foreign" } : row);
  invoke.mockResolvedValueOnce({ generation, review: "settlementV1", items, unavailable: 0, next: cursor });
  fireEvent.click(screen.getByTestId(previous));
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId(page)).toBeNull();
  expect(screen.queryByTestId(panel)).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith(history, full);
});

it("uses the current combined read after explicit recovery from a same-cursor account substitution", async () => {
  window.history.replaceState({}, "", window.location.href + "&billingRecheck=account");
  render(<FleetUsageView tasks={[]} />);
  fireEvent.click(await openLast());
  await screen.findByText(/History unavailable/);
  expect(screen.queryByTestId(panel)).toBeNull();
  fireEvent.click(await openLast());
  expect(await screen.findByTestId(panel)).toHaveTextContent("Settled (13) · USD 3.5");
  expect(screen.queryByTestId(page)).toBeNull();
});

it("never publishes a total when the original statement checks cannot be retained", async () => {
  vi.stubGlobal("crypto", { randomUUID: crypto.randomUUID.bind(crypto) });
  render(<FleetUsageView tasks={[]} />);
  open();
  fireEvent.click(await screen.findByTestId(next));
  await screen.findByTestId(previous);
  expect(screen.getByTestId(panel)).toHaveTextContent("On hold (1)");
  expect(screen.queryByTestId(all)).toBeNull();
  expect(screen.getByTestId("usage-billing-history-status")).toHaveTextContent("Refresh to verify all statements");
  expect(invoke).not.toHaveBeenCalledWith(history, full);
});

it("does not add repeated receipt labels across pages or keep per-invoice details", async () => {
  const actionView = render(<FleetUsageView tasks={[]} />);
  const action = await openLast();
  const current = await whole();
  const items = [...current.items.slice(0, 12), current.items[0]];
  invoke.mockResolvedValueOnce({ ...current, end: cursor, items });
  fireEvent.click(action);
  const warning = await screen.findByTestId(panel);
  expect(warning).toHaveTextContent("Repeated receipt number");
  expect(warning).not.toHaveTextContent("USD");
  expect(screen.queryByTestId(page)).toBeNull();
  actionView.unmount();
});

it.each(["subscription", "window", "settlement", "vault"])("drops an outstanding total on temporary %s withdrawal", async (reason) => {
  render(<FleetUsageView tasks={[]} />);
  const action = await openLast();
  const current = await whole();
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  fireEvent.click(action);
  act(() => {
    if (reason === "vault") {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    } else {
      if (reason === "subscription") fleet.setState({ subscriptionId: "next" });
      if (reason === "window") fleet.setState({ capabilities: grant.slice(0, 2) });
      if (reason === "settlement") fleet.setState({ capabilities: [grant[0], grant[2]] });
      fleet.setState({ capabilities: grant, subscriptionId: "first" });
    }
  });
  await act(async () => resolve({ ...current, end: cursor }));
  for (const id of [all, next, previous, panel, page]) expect(screen.queryByTestId(id)).toBeNull();
  expect(screen.getByTestId("usage-billing-history")).toBeEnabled();
});

it("keeps the existing page reader when there is no window grant", async () => {
  fleet.setState({ capabilities: grant.slice(0, 2) });
  render(<FleetUsageView tasks={[]} />);
  open();
  fireEvent.click(await screen.findByTestId(next));
  await screen.findByTestId(previous);
  expect(screen.queryByTestId(all)).toBeNull();
  expect(screen.getByTestId(panel)).toHaveTextContent("On hold (1) · USD 0.5");
});

it.each([48, 49])("checks the final position for a ledger of %i current statements", async (count) => {
  const current = await whole();
  const items = Array.from({ length: count }, (_, i) => ({ ...current.items[0], receiptId: "r-" + i }));
  render(<FleetUsageView tasks={[]} />);
  let end;
  for (let i = 0; i < count; i += 12) {
    const more = i + 12 < count;
    invoke.mockResolvedValueOnce({ generation, review: "settlementV1", items: items.slice(i, i + 12), unavailable: 0,
      next: more ? { watermark: "500", offset: i + 12 } : null });
    if (i) fireEvent.click(screen.getByTestId(next));
    else open();
    await screen.findByTestId(page);
    if (more) expect(screen.queryByTestId(all)).toBeNull();
    else end = { watermark: "500", offset: i };
  }
  if (count === 49) {
    expect(screen.queryByTestId(all)).toBeNull();
    expect(screen.getByTestId("usage-billing-history-status")).toHaveTextContent("48");
    return;
  }
  invoke.mockResolvedValueOnce({ ...current, end, items });
  fireEvent.click(screen.getByTestId(all));
  expect(await screen.findByTestId(panel)).toHaveTextContent("Settled (48) · USD 12");
});

const hide = "usage-billing-hide";
const openAction = "usage-billing-history";

it.each(["resolved", "rejected"])("retires a hidden read without unlocking the next request when the old one is %s", async (outcome) => {
  render(<FleetUsageView tasks={[]} />);
  let finish!: () => void;
  let resume!: (value: unknown) => void;
  const response = await invokeOrchestration(history, { generation, cursor: null, review: "settlementV1" });
  invoke.mockImplementationOnce(() => new Promise((resolve, reject) => {
    finish = () => outcome === "resolved" ? resolve(response) : reject(new Error("private account"));
  }));
  open();
  const dismiss = screen.getByTestId(hide);
  expect(dismiss).toBeEnabled();
  dismiss.focus();
  fireEvent.click(dismiss);
  expect(screen.getByTestId(openAction)).toHaveFocus();
  expect(screen.queryByTestId(hide)).toBeNull();
  invoke.mockImplementationOnce(() => new Promise((resolve) => { resume = resolve; }));
  open();
  await act(async () => finish());
  expect(screen.getByTestId(openAction)).toHaveAttribute("aria-busy", "true");
  expect(screen.queryByTestId(page)).toBeNull();
  expect(screen.queryByText(/History unavailable/)).toBeNull();
  expect(screen.queryByText(/private account/)).toBeNull();
  open();
  expect(invoke.mock.calls.filter(([cmd]) => cmd === history)).toHaveLength(2);
  await act(async () => resume(response));
  expect(await screen.findByTestId(page)).toHaveTextContent("sample-receipt-1");
});

it("only lets a plain Escape inside this reader dismiss the active total", async () => {
  render(<FleetUsageView tasks={[]} />);
  const action = await openLast();
  const current = await whole();
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  fireEvent.click(action);
  const dismiss = screen.getByTestId(hide);
  expect(dismiss).toBeEnabled();
  dismiss.focus();
  for (const extra of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { ctrlKey: true },
    { altKey: true }, { metaKey: true }, { shiftKey: true }]) {
    fireEvent.keyDown(dismiss, { key: "Escape", ...extra });
    expect(screen.getByTestId(hide)).toBeEnabled();
  }
  fireEvent.keyDown(screen.getByTestId("usage-billing-statement"), { key: "Escape" });
  expect(screen.getByTestId(hide)).toBeEnabled();
  expect(fireEvent.keyDown(dismiss, { key: "Escape" })).toBe(false);
  expect(screen.getByTestId(openAction)).toHaveFocus();
  expect(screen.queryByTestId(hide)).toBeNull();
  open();
  await screen.findByTestId(next);
  await act(async () => resolve({ ...current, end: cursor }));
  expect(screen.getByTestId(panel)).toHaveTextContent("Verified on this page only");
  expect(screen.getByTestId(panel)).not.toHaveTextContent("Verified all");
  expect(screen.getByTestId(next)).toBeEnabled();
});

it("allows a pending continuation to be hidden without publishing its rows or moving focus later", async () => {
  render(<FleetUsageView tasks={[]} />);
  open();
  const action = await screen.findByTestId(next);
  const response = await invokeOrchestration(history, { generation, cursor, review: "settlementV1" });
  let resume!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { resume = resolve; }));
  fireEvent.click(action);
  expect(screen.getByTestId(hide)).toBeEnabled();
  fireEvent.click(screen.getByTestId(hide));
  const input = screen.getByTestId("usage-billing-statement");
  input.focus();
  await act(async () => resume(response));
  expect(input).toHaveFocus();
  for (const id of [page, panel, all, previous, hide]) expect(screen.queryByTestId(id)).toBeNull();
});

const extendedGrant = [...grant, "billing.settlementExtended"];

async function longLedger(count: number, capabilities = extendedGrant) {
  const current = await whole();
  const items = Array.from({ length: count }, (_, i) => ({ ...current.items[0], receiptId: "row-" + i }));
  fleet.setState({ capabilities });
  render(<FleetUsageView tasks={[]} />);
  for (let i = 0; i < count; i += 12) {
    const more = i + 12 < count;
    invoke.mockResolvedValueOnce({ generation, review: "settlementV1", items: items.slice(i, i + 12), unavailable: 0,
      next: more ? { watermark: "500", offset: i + 12 } : null });
    if (i) fireEvent.click(screen.getByTestId(next));
    else open();
    await screen.findByTestId(page, {}, { timeout: 6000 });
    if (more) expect(screen.queryByTestId(all)).toBeNull();
  }
  const end = { watermark: "500", offset: Math.floor((count - 1) / 12) * 12 };
  return { generation, review: "settlementExtendedV1", end, items };
}

it.each([49, 61, 73, 96])("checks every row of an explicitly extended %i-statement review", async (count) => {
  const reply = await longLedger(count);
  invoke.mockResolvedValueOnce(reply);
  fireEvent.click(screen.getByTestId(all));
  expect(invoke).toHaveBeenLastCalledWith(history, { generation, review: reply.review, cursor: reply.end });
  const totals = await screen.findByTestId(panel, {}, { timeout: 6000 });
  expect(totals).toHaveTextContent("Settled (" + count + ") · USD " + String(count / 4));
  expect(totals).not.toHaveTextContent("row-");
});

it("reports the extended bound without ever offering a truncated review", async () => {
  await longLedger(97);
  expect(screen.queryByTestId(all)).toBeNull();
  expect(screen.getByTestId("usage-billing-history-status")).toHaveTextContent("96");
});

it.each(["changed", "version", "lost"])("withholds the extended response after %s", async (reason) => {
  const reply = await longLedger(49);
  if (reason === "changed") reply.items[47].receiptId = "replacement";
  if (reason === "version") reply.review = "settlementWindowV1";
  let finish!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = () => resolve(reply); }));
  fireEvent.click(screen.getByTestId(all));
  expect(screen.queryByTestId(page)).toBeNull();
  if (reason === "lost") {
    act(() => {
      fleet.setState({ capabilities: grant });
      fleet.setState({ capabilities: extendedGrant });
    });
  }
  await act(async () => { finish(); });
  if (reason !== "lost") {
    const status = screen.getByTestId("usage-billing-history-status");
    await waitFor(() => expect(status).toHaveAttribute("role", "alert"), { timeout: 6000 });
  }
  expect(screen.queryByTestId(panel)).toBeNull();
  expect(screen.queryByTestId(page)).toBeNull();
  expect(screen.queryByTestId(all)).toBeNull();
});

it("requires the original complete window capability as well as the extension", async () => {
  await longLedger(49, ["usage-ledger", "billing.settlement", "billing.settlementExtended"]);
  expect(screen.queryByTestId(all)).toBeNull();
});
