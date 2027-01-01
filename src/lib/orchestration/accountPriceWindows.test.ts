import { expect, it } from "vitest";
import { pageDebits } from "./accountPageDebits";
import { accountPriceWindows } from "./accountPriceWindows";
import type { AccountTurn } from "./providerAccountEvidence";
import type { ReferenceWindow } from "./responsePriceWindows";

function signed(index: number, parts: ReferenceWindow[], debit = "1"): AccountTurn {
  const count = parts.reduce((n, part) => n + part.requests, 0);
  const amount = String(parts.reduce((n, part) => n + BigInt(part.referenceNanoUsd), 0n));
  const service = { default: count, flex: 0, scale: 0, priority: 0, fast: 0, ultrafast: 0, auto: 0 };
  return {
    turnRef: String(index).repeat(64), bound: true, instanceAlias: "a".repeat(16), sameCredential: true,
    credentialGeneration: "3", scopes: 2, records: count, unassignedOnDispatch: false,
    status: "settled", heldScopes: 0, maxHoldNano: null, settledNano: debit,
    invoice: { revision: "1", currency: "USD", meteredAtMs: 1, totalNano: debit, budgetNano: debit },
    gatewayUsage: {
      requests: count, measured: count, inputTokens: 10_000_000, outputTokens: 5, cacheRead: 1, cacheWrite: null, reasoning: 0,
      responsesCache: { tokens: 0, ttl30mTokens: null, ttl12hTokens: null }, responsesService: service,
      responsesComparison: {
        agree: count, different: 0, partial: 0, service, referenceNanoUsd: amount, referenceWindows: parts,
      },
    },
  };
}

const zero = { requests: 1, referenceNanoUsd: "0" };
const shifted = { ...zero, afterUnusedRefresh: true, issuerChanges: 2 } as const;

it("separates changes from windows and counts every affected turn only once per category", () => {
  const page = pageDebits([
    signed(1, [zero, { ...shifted, requests: 4 }]),
    signed(2, [zero, { ...zero, requests: 2, afterIssuerChange: true }]),
    signed(3, [zero, { ...zero, issuerChanges: 1 }, zero, { ...shifted, issuerChanges: 1 }]),
    signed(4, [zero, zero]),
  ])!;
  const selection = accountPriceWindows(page, "all", undefined, "chain")!;
  expect(selection.counts).toEqual({ all: 4, split: 4, unused: 2, issuer: 3, chain: 2 });
  expect(selection.lines.map((line) => [line.index, line.positions])).toEqual([[0, [2]], [2, [2, 4]]]);
  expect(selection.logged).toEqual({ requests: 6, reference: 0n });
  expect(selection.windows).toBe(3);
  expect(selection.comparison).toEqual({ requests: 9, debit: "2", reference: "0", above: 2, below: 0 });
  expect(accountPriceWindows(page, "all", undefined, "issuer")!.logged.requests).toBe(8);
});

it("preserves full precision above Number.MAX_SAFE_INTEGER and only compares covered signed turns", () => {
  const parts = [zero, { ...shifted, referenceNanoUsd: "9007199254740993" }];
  const page = pageDebits([
    signed(1, parts, "9007199254740994"), { ...signed(2, parts), records: 3 },
    { ...signed(3, parts), unassignedOnDispatch: true }, { ...signed(4, parts), invoice: null },
  ])!;
  const selection = accountPriceWindows(page, "all", undefined, "unused")!;
  expect(selection.logged).toEqual({ requests: 4, reference: 36028797018963972n });
  expect(selection.compared).toBe(1);
  expect(selection.comparison).toEqual({
    requests: 2, debit: "9007199254740994", reference: "9007199254740993", above: 1, below: 0,
  });
  expect(accountPriceWindows(page, "local", undefined, "unused")!.comparison).toBeNull();
  expect(accountPriceWindows(page, "variance", undefined, "unused")!.logged.requests).toBe(1);
});

it("sums provisional requests from two turns until the second receives a signed statement", () => {
  function held(index: number, price: string): AccountTurn {
    const split = [zero, { ...shifted, requests: 2, referenceNanoUsd: price }];
    const turn = signed(index, split, price);
    const { responsesComparison, ...meter } = turn.gatewayUsage!;
    return {
      ...turn, status: "unknown", records: 0, invoice: null, settledNano: null, heldScopes: 2, maxHoldNano: "500",
      gatewayUsage: { ...meter, responsesEstimate: {
        referenceNanoUsd: price, referenceWindows: responsesComparison!.referenceWindows,
      } },
    };
  }
  const first = held(1, "7");
  const second = held(2, "12");
  const page = accountPriceWindows(pageDebits([first, second])!, "all", undefined, "chain")!;
  expect(page.estimate).toEqual({ requests: 4, reference: 19n });
  expect(page.comparison).toBeNull();
  const signedSecond = signed(2, second.gatewayUsage!.responsesEstimate!.referenceWindows!, "13");
  const revised = accountPriceWindows(pageDebits([first, signedSecond])!, "all", undefined, "chain")!;
  expect(revised.estimate).toEqual({ requests: 2, reference: 7n });
  expect(revised.logged).toEqual({ requests: 2, reference: 12n });
  expect(revised.comparison).toEqual({ requests: 3, reference: "12", debit: "13", above: 1, below: 0 });
});

it("keeps all 16 explicit windows on each of eight turns and never fabricates a single window", () => {
  const parts = Array.from({ length: 16 }, () => ({ requests: 1, referenceNanoUsd: "1" }));
  const page = pageDebits(Array.from({ length: 8 }, (_, i) => signed(i + 1, parts)))!;
  const selection = accountPriceWindows(page, "all", undefined, "split")!;
  expect(selection.options).toEqual(["all", "split"]);
  expect(selection.windows).toBe(128);
  expect(selection.logged).toEqual({ requests: 128, reference: 128n });
  const sole = signed(1, parts);
  delete sole.gatewayUsage!.responsesComparison!.referenceWindows;
  const unsplit = accountPriceWindows(pageDebits([sole])!, "all", undefined, "split")!;
  expect(unsplit.options).toEqual(["all"]);
  expect(unsplit.lines).toEqual([]);
  expect(unsplit.comparison).toBeNull();
});

it("rejects ambiguous handovers, excess rates, uncovered requests and inconsistent window subtotals", () => {
  const partial = signed(1, [zero, shifted]);
  partial.gatewayUsage!.responsesComparison!.agree = 1;
  const conflict = signed(1, [zero, shifted]);
  conflict.gatewayUsage!.responsesComparison!.referenceNanoUsd = "1";
  for (const bad of [partial, conflict, signed(1, [zero, { ...shifted, afterIssuerChange: true }]),
    signed(1, [zero, { ...shifted, referenceNanoUsd: "10000005000000001" }])]) {
    expect(accountPriceWindows(pageDebits([signed(2, [zero, shifted]), bad])!, "all", undefined, "issuer")).toBeUndefined();
  }
});
