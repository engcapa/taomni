import { describe, expect, it } from "vitest";
import { parseBillingBatch, validBillingSummary, type BatchSummary } from "./billingBatch";

const quote = { quoteId: "q-1", effectiveAtMs: 10, usdNumerator: "2", sourceDenominator: "3" };
const settlement = { quote, grossNano: "4", totalNano: "2" };
const amounts = { grossNano: "5", discountNano: "2", totalNano: "3" };

function statement(id: string, patch: object = {}) {
  const payload = {
    identity: { provider: "codex", account: "a", keyId: "k", issuer: "i" },
    receiptId: id, dispatchId: "dispatch-" + id, reservationTurnId: "turn", profileGeneration: "gen",
    nativeSession: "s", nativeTurn: id, revision: 2, currency: "EUR", cycleStartMs: 10, cycleEndMs: 30,
    meteredAtMs: 20, issuedAtMs: 21, ...amounts, usdSettlement: settlement, ...patch,
  };
  return JSON.stringify({ payload: JSON.stringify(payload), signatureHex: "a".repeat(128) });
}

function batch(second: object = {}) {
  return parseBillingBatch("gen", statement("a") + "\n" + statement("b", second));
}

describe("per-statement conversion of a pasted batch", () => {
  it("keeps distinct quotes and rounds the original gross and net separately", () => {
    const input = batch({ usdSettlement: {
      quote: { ...quote, quoteId: "q-2", effectiveAtMs: 20, usdNumerator: "1", sourceDenominator: "4" },
      grossNano: "2", totalNano: "1",
    } });
    expect(input?.expected.map((row) => row.budgetNano)).toEqual(["2", "1"]);
    expect(input?.statements[0]).toBe(statement("a"));
    expect(batch({ ...amounts, discountNano: "5", totalNano: "0", usdSettlement: { ...settlement, totalNano: "0" } }))
      .toBeDefined();
  });

  it.each([
    { totalNano: "1" }, { totalNano: "3" }, { grossNano: "3" }, { grossNano: "5" }, { grossNano: null },
    { quote: null }, { raw: "unexpected" },
  ])("rejects inconsistent settlement %j", (patch) => {
    expect(batch({ usdSettlement: { ...settlement, ...patch } })).toBeUndefined();
  });

  it.each([
    { effectiveAtMs: 9 }, { effectiveAtMs: 21 }, { effectiveAtMs: 10.5 }, { quoteId: "bad id" },
    { usdNumerator: "02" }, { sourceDenominator: "0" }, { usdNumerator: "18446744073709551616" },
    { sourceDenominator: 3 }, { privateRef: "unexpected" },
  ])("rejects invalid quote %j", (patch) => {
    expect(batch({ usdSettlement: { ...settlement, quote: { ...quote, ...patch } } })).toBeUndefined();
  });

  it("accepts a full-width quotient and rejects a gross overflow even with zero net", () => {
    const amount = String((1n << 128n) - 1n);
    const rate = String((1n << 64n) - 1n);
    const data = { grossNano: amount, discountNano: amount, totalNano: "0" };
    const price = { ...quote, usdNumerator: rate, sourceDenominator: rate };
    expect(batch({ ...data, usdSettlement: { quote: price, grossNano: amount, totalNano: "0" } })).toBeDefined();
    expect(batch({ ...data, usdSettlement: {
      quote: { ...price, sourceDenominator: "1" }, grossNano: amount, totalNano: "0",
    } })).toBeUndefined();
  });

  it("rejects a corrected prior dollar amount even if the displayed change is adjusted to match", () => {
    const input = batch()!;
    const summary: BatchSummary = {
      ...input.group, accountAlias: "a".repeat(16),
      items: ["a", "b"].map((id) => ({
        ...amounts, receiptId: id, dispatchId: "dispatch-" + id, revision: "2", budgetNano: "2", coveredNano: null,
        held: false, ceiling: null, replay: false,
        prior: { ...amounts, discountNano: "1", totalNano: "4", revision: "1", coveredNano: null, budgetNano: "3" },
      })),
      totals: { totalNano: "6", budgetNano: "4", newNano: "0", addedNano: "0", reducedNano: "2", held: 0, breaches: 0 },
    };
    expect(validBillingSummary(summary, input)).toBe(true);
    summary.items[1].prior!.budgetNano = "4";
    summary.totals.reducedNano = "3";
    expect(validBillingSummary(summary, input)).toBe(false);
  });
});
