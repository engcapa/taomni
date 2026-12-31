import { expect, it } from "vitest";
import { validWindows, type ReferenceWindow } from "./responsePriceWindows";

const first = { requests: 1, referenceNanoUsd: "9007199254740993" };
const empty = { requests: 1, referenceNanoUsd: "0" };
const last = { requests: 1, referenceNanoUsd: "1" };
const amount = "9007199254740994";
const change = { afterIssuerChange: true } as const;
const skip = { afterUnusedRefresh: true } as const;

it("checks one handover on any later window independently of unused refreshes and zero subtotals", () => {
  for (const count of [3, 16]) {
    for (let index = 1; index < count; index++) {
      const rows: ReferenceWindow[] = [first, ...Array.from({ length: count - 2 }, () => ({ ...empty, ...skip })), last];
      rows[index] = { ...rows[index], ...change };
      expect(validWindows(rows, count, amount)).toBe(true);
      expect(validWindows(rows, count, first.referenceNanoUsd)).toBe(false);
    }
  }
  expect(validWindows([first, { ...last, ...change, requests: 15 }], 16, amount)).toBe(true);
});

it("refuses repeated legacy markers, changed wire types, duplicate or missing counts and extra issuer information", () => {
  const transferred = { ...empty, ...change };
  for (const parts of [
    [{ ...first, ...change }, empty, last],
    [first, transferred, { ...last, ...change, ...skip }],
    [first, { ...transferred, issuer: "unknown" }, last],
    [first, { ...transferred, switchAtMs: 12 }, last],
    [first, { ...transferred, afterUnusedRefresh: false }, last],
    [first, { ...transferred, requests: 0 }, { ...last, requests: 2 }],
    [first, { ...transferred, requests: 2 }, last],
    ...[1, "true", false, undefined, null].map((value) => [first, { ...empty, afterIssuerChange: value }, last]),
  ]) {
    expect(validWindows(parts as ReferenceWindow[], 3, amount)).toBe(false);
  }
  expect(validWindows([first, { ...last, ...change, requests: 16 }], 17, amount)).toBe(false);
});

it("counts multiple changes only in a complete, consistently encoded breakdown", () => {
  const middle = { ...empty, issuerChanges: 1 };
  const end = { ...last, issuerChanges: 1 };
  expect(validWindows([first, middle, end], 3, amount)).toBe(true);
  expect(validWindows([first, middle, { ...end, ...skip, issuerChanges: 2 }], 3, amount)).toBe(true);
  expect(validWindows([first, { ...end, ...skip, issuerChanges: 3 }], 2, amount)).toBe(true);
  for (const rows of [
    [{ ...first, issuerChanges: 1 }, middle, last],
    [first, middle, last],
    [first, middle, { ...end, ...change }],
    [first, { ...empty, ...change }, end],
    [first, { ...middle, issuerChanges: 2 }, end],
    [first, { ...middle, ...skip, issuerChanges: 3 }, end],
    ...[false, 0, -1, 1.5, 4, "2", null, undefined].map((issuerChanges) =>
      [first, { ...middle, ...skip, issuerChanges }, end]),
  ]) expect(validWindows(rows as ReferenceWindow[], 3, amount)).toBe(false);
});
