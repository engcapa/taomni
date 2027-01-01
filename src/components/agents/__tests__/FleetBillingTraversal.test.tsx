import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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

const extended = [...grant, "billing.settlementExtended"];
const totals = ["settlementWindowV1", "settlementExtendedV1"];

async function visit(count: number, capabilities: string[]) {
  const sample = await invokeOrchestration<{ items: Array<Record<string, unknown>> }>(history, {
    generation, cursor: { offset: 12, watermark: "13" }, review: "settlementWindowV1",
  });
  const rows = Array.from({ length: count }, (_, i) => ({ ...sample.items[0], receiptId: "record-" + i }));
  fleet.setState({ capabilities });
  render(<FleetUsageView tasks={[]} />);

  async function move(offset: number, direction: string, change = {}, reject = false) {
    const items = rows.slice(offset, offset + 12);
    invoke.mockResolvedValueOnce({
      generation, review: "settlementV1", items, unavailable: 0,
      next: offset + 12 < count ? { watermark: "500", offset: offset + 12 } : null, ...change,
    });
    if (direction === "first") open();
    else fireEvent.click(screen.getByTestId(direction));
    if (reject) {
      await screen.findByText(/History unavailable/, {}, { timeout: 5000 });
      for (const id of [page, panel, all]) expect(screen.queryByTestId(id)).toBeNull();
    } else await screen.findByTestId(page, {}, { timeout: 5000 });
    expect(invoke.mock.calls.some(([cmd, args]) => cmd === history && totals.includes(args.review))).toBe(false);
  }
  for (let at = 0; at < count; at += 12) await move(at, at ? next : "first");
  return { rows, move };
}

it.each([
  { count: 13, capabilities: grant.slice(0, 2) },
  { count: 49, capabilities: grant },
  { count: 97, capabilities: extended },
])("keeps the adjacent original statement after reaching $count rows without a whole review", async ({ count, capabilities }) => {
  const { rows, move } = await visit(count, capabilities);
  const start = count - 13;
  const items = rows.slice(start, start + 12);
  items[0] = { ...items[0], receiptId: "replaced" };
  await move(start, previous, { items }, true);
});

it("rejects an added continuation behind a full terminal page at the original watermark", async () => {
  const { move } = await visit(24, grant);
  await move(0, previous);
  await move(12, next, { next: { watermark: "500", offset: 24 } }, true);
});

it("rejects truncation before the confirmed end when navigating forward again", async () => {
  const { move } = await visit(25, grant);
  await move(12, previous);
  await move(0, previous);
  await move(12, next, { next: null }, true);
});

it("keeps the original end beyond the cache and accepts new hold states on re-read", async () => {
  const { move, rows } = await visit(109, extended);
  expect(screen.queryByTestId(all)).toBeNull();
  for (let at = 96; at >= 0; at -= 12) await move(at, previous);
  const items = rows.slice(12, 24).map((row) => ({ ...row, held: true }));
  await move(12, next, { items });
  expect(screen.getByTestId(panel)).toHaveTextContent("On hold (12)");
  await move(24, next, { next: null }, true);
});

it("clears a conflicting ninth-page return and permits only a new history pass", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&settlement=valid&billingWindow=extended&billingRecheck=long");
  resetOrchestrationStub();
  fleet.setState({ capabilities: extended });
  render(<FleetUsageView tasks={[]} />);
  open();
  for (let i = 1; i <= 9; i++) {
    await screen.findByTestId(page, {}, { timeout: 5000 });
    expect(screen.getByTestId("usage-billing-history-status")).toHaveTextContent("Page " + i);
    expect(screen.queryByTestId(all)).toBeNull();
    if (i !== 9) fireEvent.click(screen.getByTestId(next));
  }
  fireEvent.click(screen.getByTestId(previous));
  await screen.findByText(/History unavailable/, {}, { timeout: 5000 });
  expect(screen.queryByTestId(panel)).toBeNull();
  expect(screen.queryByTestId(page)).toBeNull();
  open();
  await screen.findByTestId(page);
  expect(screen.getByTestId("usage-billing-history-status")).toHaveTextContent("Page 1");
});
