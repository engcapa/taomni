import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  applyBillingBatch, parseBillingBatch, reviewBillingBatch, validBillingSummary, type BatchSummary,
} from "../../../lib/orchestration/billingBatch";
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
const endpoint = "orchestration_billing_batch";
const id = (name: string) => screen.getByTestId("usage-batch-" + name);
const click = (name: string) => fireEvent.click(id(name));
const fill = (value: string) => fireEvent.change(id("input"), { target: { value } });
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, arg]) => arg.request);
const identity = { provider: "codex", account: "demo", keyId: "k", issuer: "issuer" };
function envelope(key: string, patch = {}) {
  const first = key === "a";
  const payload = {
    identity, profileGeneration: generation, dispatchId: "dispatch-" + key, receiptId: "row-" + key, revision: 2,
    reservationTurnId: "turn", cycleStartMs: 1796083200000, cycleEndMs: 1798761600000, meteredAtMs: 1796169600000, issuedAtMs: 1796169600000,
    currency: "EUR", grossNano: "3000000000", discountNano: "500000000",
    subscription: { planId: "monthly", coveredNano: first ? "500000000" : "1500000000" },
    totalNano: first ? "2000000000" : "1000000000",
    usdSettlement: {
      quote: { quoteId: "rate-" + key, effectiveAtMs: 1796083200000, usdNumerator: "11", sourceDenominator: "10" },
      grossNano: "3300000000", totalNano: first ? "2200000000" : "1100000000",
    },
    ...patch,
  };
  return JSON.stringify({ payload: JSON.stringify(payload), signatureHex: "e".repeat(128) });
}
const data = [envelope("a"), envelope("b")].join("\n");

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ page: "usage", subscriptionId: "first" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ capabilities: ["usage-ledger"], connected: true, windowLabel: "main", generation });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

function open() {
  render(<FleetUsageView tasks={[]} />);
  click("open");
  expect(id("input")).toHaveFocus();
  fill(data);
}

it("previews independent increases, reductions, credits and holds before an explicit decision", async () => {
  open();
  expect(screen.queryByTestId("usage-billing-statement")).toBeNull();
  fireEvent.keyDown(id("input"), { key: "Enter" });
  fireEvent.keyDown(id("input"), { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.keyDown(id("input"), { key: "Enter", metaKey: true, keyCode: 229 });
  fireEvent.keyDown(id("input"), { key: "Escape", isComposing: true });
  expect(id("input")).toHaveValue(data);
  expect(commands()).toHaveLength(0);
  fireEvent.keyDown(id("input"), { key: "Enter", metaKey: true });
  expect(id("review")).toHaveAttribute("aria-busy", "true");
  const preview = await screen.findByTestId("usage-batch-summary");
  expect(preview).toHaveTextContent("Verified preview · 2 statements");
  expect(preview).toHaveTextContent("Budget amount USD 3.3");
  expect(preview).toHaveTextContent("Upward revisions USD 1.1");
  expect(preview).toHaveTextContent("Downward revisions USD 1.1");
  expect(preview).toHaveTextContent("Subscription credit EUR 1.5");
  expect(preview).toHaveTextContent("On hold · 1");
  expect(preview).toHaveTextContent("This turn exceeded its signed maximum");
  expect(preview).not.toHaveTextContent("signatureHex");
  expect(preview).not.toHaveTextContent("demo");
  expect(id("cancel")).toHaveFocus();
  expect(id("apply")).toBeDisabled();
  click("cancel");
  expect(await screen.findByTestId("usage-batch-input")).toHaveValue(data);
  expect(id("input")).toHaveFocus();
  expect(commands().map((c) => c.type)).toEqual(["review", "dismiss"]);
  fireEvent.keyDown(id("input"), { key: "Enter", ctrlKey: true });
  await screen.findByTestId("usage-batch-consent");
  expect(id("consent")).not.toBeChecked();
  click("consent");
  click("apply");
  expect(id("apply")).toHaveAttribute("aria-busy", "true");
  expect(id("consent")).toBeDisabled();
  expect(await screen.findByTestId("usage-batch-input")).toHaveValue("");
  expect(id("summary")).toHaveTextContent("Reconciled 2 statements");
  expect(commands().at(-1)).toMatchObject({ type: "apply", generation, statements: data.split("\n"), confirmed: true });
  expect(commands().at(-1).review).not.toBe(commands()[1].review);
  click("close");
  expect(id("open")).toHaveFocus();
  expect(screen.getByTestId("usage-billing-history")).toBeEnabled();
});

it("never sends a mixed, malformed or duplicate batch and keeps a single statement intact", () => {
  render(<FleetUsageView tasks={[]} />);
  const single = screen.getByTestId("usage-billing-statement");
  fireEvent.change(single, { target: { value: envelope("a") } });
  expect(id("open")).toBeDisabled();
  fireEvent.keyDown(single, { key: "Escape" });
  click("open");
  for (const raw of ["invalid", envelope("a"), data + "\n\n", data + "\n" + envelope("a"), data.repeat(128),
    ...[
      { profileGeneration: "old" }, { dispatchId: "dispatch-a" }, { receiptId: "row-a" }, { totalNano: "9" },
      { cycleEndMs: 1798761600001 }, { usdSettlement: null }, { discountNano: "00" }, { currency: "TTT" },
      { identity: { ...identity, issuer: "other" } }, { identity: { ...identity, account: "other" } },
      { subscription: { planId: "different", coveredNano: "1500000000" } },
    ].map((patch) => [envelope("a"), envelope("b", patch)].join("\n"))]) {
    fill(raw);
    expect(id("input")).toHaveAttribute("aria-invalid", "true");
    expect(id("review")).toBeDisabled();
  }
  fireEvent.keyDown(id("input"), { key: "Escape" });
  expect(id("input")).toHaveValue("");
  expect(commands()).toHaveLength(0);
  expect(parseBillingBatch(generation, data.replace("\n", "\r\n") + "\r\n")?.statements).toEqual(data.split("\n"));
});

it("requires every quoted gross and net to match before reviewing the original lines", async () => {
  open();
  for (const patch of [
    { grossNano: "3299999999" }, { totalNano: "1100000001" }, { quote: null },
  ]) {
    const bill = JSON.parse(JSON.parse(envelope("b")).payload);
    fill(envelope("a") + "\n" + envelope("b", { usdSettlement: { ...bill.usdSettlement, ...patch } }));
    expect(id("input")).toHaveAttribute("aria-invalid", "true");
    expect(id("review")).toBeDisabled();
    expect(id("hint")).toHaveTextContent("exchange rate");
    fireEvent.keyDown(id("input"), { key: "Enter", ctrlKey: true });
    expect(commands()).toHaveLength(0);
  }
  fill(data);
  expect(id("review")).toBeEnabled();
  click("review");
  await screen.findByTestId("usage-batch-summary");
  expect(commands()).toEqual([{ type: "review", generation, statements: data.split("\n") }]);
});

it("rejects mismatched prior amounts, holds, stale reviews and unexpected private fields", async () => {
  const input = parseBillingBatch(generation, data)!;
  const preview = await reviewBillingBatch(input);
  const clean = preview.summary;
  const bad = (patch: Partial<BatchSummary>) => expect(validBillingSummary({ ...clean, ...patch }, input)).toBe(false);
  bad({ items: [...clean.items].reverse() });
  bad({ accountAlias: "unknown" });
  bad({ totals: { ...clean.totals, held: 0 } });
  bad({ totals: { ...clean.totals, addedNano: "0", reducedNano: "0" } });
  bad({ totals: { ...clean.totals, breaches: 0 } });
  bad({ cycleEndMs: 111 });
  const first = clean.items[0];
  for (const patch of [
    { ceiling: { ...first.ceiling!, breached: false } }, { replay: true }, { dispatchId: "elsewhere" },
    { prior: { ...first.prior!, revision: "3" } }, { prior: { ...first.prior!, coveredNano: "1" } },
    { nativeSession: "private" }, { totalNano: "0" }, { coveredNano: null }, { held: false, secret: "private" },
  ]) bad({ items: [{ ...first, ...patch }, clean.items[1]] });
  const changed = structuredClone(clean);
  changed.items[0].held = true;
  changed.items[1].held = false;
  expect(validBillingSummary(changed, input)).toBe(true);
  invoke.mockResolvedValueOnce({ status: "applied", review: preview.review, generation, summary: changed });
  await expect(applyBillingBatch(input, preview)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...preview, generation: "replaced" });
  await expect(reviewBillingBatch(input)).rejects.toThrow();
  await expect(applyBillingBatch(input, { ...preview, expiresAtMs: Date.now() - 1 })).rejects.toThrow();
});

it("discards an unverified acknowledgment and makes the owner review a fresh ticket", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&changedBatch=1");
  open();
  click("review");
  await screen.findByTestId("usage-batch-consent");
  click("consent");
  click("apply");
  expect(await screen.findByTestId("usage-batch-status")).toHaveTextContent("Check billing history");
  expect(id("input")).toHaveValue(data);
  expect(screen.queryByTestId("usage-batch-summary")).toBeNull();
  click("review");
  await screen.findByTestId("usage-batch-consent");
  expect(id("apply")).toBeDisabled();
  click("consent");
  act(() => setLocale("zh-CN"));
  expect(id("summary")).toHaveTextContent("修订下调 USD 1.1");
  click("apply");
  await waitFor(() => expect(id("summary")).toHaveTextContent("已对账 2 张"));
});

it("removes pasted statements and discards a late preview after a Vault change", async () => {
  open();
  let done!: (value: unknown) => void;
  invoke.mockImplementation((cmd, args) => cmd === endpoint ? new Promise((resolve) => {
    done = resolve;
  }) : invokeOrchestration(cmd, args));
  click("review");
  const request = commands()[0];
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("usage-batch-input")).toBeNull();
  act(() => vault.setState({ state: "unlocked", transitionPending: false, securityEpoch: 7 }));
  await act(async () => done(await invokeOrchestration(endpoint, { request })));
  expect(screen.queryByTestId("usage-batch-summary")).toBeNull();
  click("open");
  expect(id("input")).toHaveValue("");
  act(() => fleet.setState({ windowLabel: "secondary" }));
  expect(screen.queryByTestId("usage-batch-open")).toBeNull();
});
