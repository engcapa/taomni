import { expect, it } from "vitest";
import type { AccountTurn } from "./providerAccountEvidence";
import { pageDebits } from "./accountPageDebits";

function debit(index: number, amount: string, signed = false): AccountTurn {
  return {
    turnRef: String(index).repeat(64), bound: true, instanceAlias: "a".repeat(16), sameCredential: index > 1,
    credentialGeneration: String(index), scopes: 3, records: 2, unassignedOnDispatch: false,
    status: "settled", heldScopes: 0, maxHoldNano: null, settledNano: amount,
    invoice: signed ? { revision: "1", currency: "EUR", meteredAtMs: 1, totalNano: "1", budgetNano: amount } : null,
  };
}

it("counts each settled turn once beyond integer precision and separates statement coverage", () => {
  const values = [debit(1, "9007199254740993", true), debit(2, "1", true), debit(3, "0")];
  const summary = pageDebits(values)!;
  expect(summary.counts).toEqual({
    all: 3, statement: 2, local: 1, pending: 0, released: 0, mixed: 0, previous: 1, unlogged: 0,
    compared: 0, variance: 0,
  });
  expect(summary.statement).toBe("9007199254740994");
  expect(summary.local).toBe("0");
  expect(summary.matching("previous").map((row) => row.index)).toEqual([0]);
  expect(summary.matching("local").map((row) => row.index)).toEqual([2]);
});

it("keeps signed and unsigned holds, mixed scopes and released turns out of both subtotals", () => {
  const summary = pageDebits((["unknown", "reserved", "released", "mixed"] as const).map((status, i) => ({
    ...debit(i + 1, "9", i === 0), status, settledNano: null,
    heldScopes: [3, 3, 0, 1][i], maxHoldNano: i === 2 ? null : "123",
  })))!;
  expect(summary.local).toBeNull();
  expect(summary.statement).toBeNull();
  expect(summary.matching("pending").map((row) => row.index)).toEqual([0, 1]);
  expect(summary.matching("mixed").map((row) => row.index)).toEqual([3]);
  expect(summary.matching("released").map((row) => row.index)).toEqual([2]);
});

it("never reports a zero or a subtotal in place of a missing, invalid or contradictory settlement", () => {
  for (const value of [null, "1.25", "00", "-1", "1"]) {
    expect(pageDebits([debit(1, "1"), { ...debit(2, "3", true), settledNano: value }])).toBeUndefined();
  }
});

function priced(index: number, referenceNanoUsd: string, amount: string): AccountTurn {
  const service = { default: 1, flex: 0, scale: 0, priority: 1, fast: 0, ultrafast: 0, auto: 0 };
  return {
    ...debit(index, amount, true),
    invoice: { revision: "1", currency: "USD", meteredAtMs: 1, totalNano: amount, budgetNano: amount },
    gatewayUsage: {
      requests: 2, measured: 2, inputTokens: 10_000_000, outputTokens: 5, cacheRead: 1, cacheWrite: null, reasoning: 0,
      responsesCache: { tokens: 0, ttl30mTokens: null, ttl12hTokens: null }, responsesService: service,
      responsesComparison: { agree: 2, different: 0, partial: 0, service, referenceNanoUsd },
    },
  };
}

it("R2251 preserves a one-nanodollar difference over the safe integer boundary, including a real zero", () => {
  const summary = pageDebits([priced(1, "9007199254740993", "9007199254740994"), priced(2, "0", "0")])!;
  expect(summary.comparison).toEqual({
    requests: 4, reference: "9007199254740993", debit: "9007199254740994", above: 1, below: 0,
  });
  expect(summary.matching("compared").map((row) => row.index)).toEqual([0, 1]);
  expect(summary.matching("variance").map((row) => row.index)).toEqual([0]);
  expect(summary.estimate).toBeNull();
});

it("R2251 counts a complete zero estimate and keeps all unpaired debits out of signed comparisons", () => {
  const estimate = priced(1, "0", "0");
  Object.assign(estimate, { status: "reserved", records: 0, invoice: null, settledNano: null, heldScopes: 3, maxHoldNano: "3" });
  delete estimate.gatewayUsage!.responsesComparison;
  estimate.gatewayUsage!.responsesEstimate = { referenceNanoUsd: "0" };
  const missing = priced(2, "1", "1");
  delete missing.gatewayUsage!.responsesComparison!.referenceNanoUsd;
  const summary = pageDebits([
    estimate, missing, { ...priced(3, "1", "2"), invoice: null }, { ...priced(4, "1", "2"), records: 3 },
    { ...priced(5, "1", "2"), unassignedOnDispatch: true },
    { ...priced(6, "1", "2"), status: "unknown", settledNano: null, maxHoldNano: "2", heldScopes: 3 },
    { ...priced(7, "1", "2"), status: "mixed", settledNano: null, maxHoldNano: "2", heldScopes: 1 },
    { ...priced(8, "1", "2"), status: "released", settledNano: null },
  ])!;
  expect(summary.estimate).toEqual({ requests: 2, reference: "0" });
  expect(summary.comparison).toBeNull();
  expect(summary.matching("compared")).toEqual([]);
  expect(summary.matching("variance")).toEqual([]);
  expect(summary.statement).toBe("5");
  expect(summary.local).toBe("2");
});

it("R2301 keeps instance and full credential generation together even when signed differences cancel", () => {
  const version = "9007199254740993";
  const first = { ...priced(1, "9007199254740993", "9007199254740994"), credentialGeneration: version };
  const second = { ...priced(2, "2", "1"), credentialGeneration: version, instanceAlias: "b".repeat(16), sameCredential: false };
  const third = { ...priced(3, "2", "0"), credentialGeneration: "9007199254740992", sameCredential: false };
  const fourth = { ...priced(4, "3", "5"), credentialGeneration: version, sameCredential: false };
  const summary = pageDebits([first, second, third, fourth])!;
  expect(summary.comparison?.debit).toBe(summary.comparison?.reference);
  expect(summary.origins.map(({ id, items }) => [id, items.length])).toEqual([["1", 2], ["2", 1], ["3", 1]]);
  const [a, b, c] = summary.origins;
  expect(summary.matching("variance", a).map(({ index }) => index)).toEqual([0, 3]);
  expect(summary.matching("local", b)).toEqual([]);
  expect(summary.matching("previous", c).map(({ index }) => index)).toEqual([2]);
  expect(pageDebits(a.items)?.comparison).toEqual({
    requests: 4, reference: "9007199254740996", debit: "9007199254740999", above: 2, below: 0,
  });
  expect(pageDebits(b.items)?.statement).toBe("1");
  expect(pageDebits(c.items)?.statement).toBe("0");
});
