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
  expect(summary.counts).toEqual({ all: 3, statement: 2, local: 1, pending: 0, released: 0, mixed: 0, previous: 1, unlogged: 0 });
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
