import { expect, it } from "vitest";
import { depthFields, validDepth, validReturnHistory, type ReductionPoint } from "./returnPeriods";

const active = ["1".repeat(16), "e".repeat(16)];
const missing = ["7".repeat(16), "9".repeat(16)];
const mode = { absentPeriods: 5, readmitGroup: true } as const;

function point(step: 1 | 5): ReductionPoint {
  const former = (leftStepsBack: number) => ({ accountAlias: missing[0], leftStepsBack, latestExit: 1 });
  return {
    stepsBack: step, closedAtMs: 800 - 100 * step, approvedAtMs: 801 - 100 * step,
    periods: [
      { closedAtMs: 700, approvedAtMs: 701, before: 3, after: 2 },
      { closedAtMs: 600, approvedAtMs: 601, before: 2, after: 3, pastReturns: [former(3)] },
      { closedAtMs: 500, approvedAtMs: 501, before: 3, after: 2 },
      { closedAtMs: 400, approvedAtMs: 401, before: 1, after: 3, pastReturns: [
        former(5), { accountAlias: active[1], leftStepsBack: 5 },
      ] },
      { closedAtMs: 300, approvedAtMs: 301, before: 4, after: 1 },
    ],
  };
}

function valid(points: ReductionPoint[]) {
  return validReturnHistory(mode, 800, active.length, points, active, missing);
}

it("requires a distinct 3 to 12 renewal decision and never infers it from an older mode", () => {
  for (const n of [3, 4, 5, 6, 7, 8, 9, 10, 11, 12]) {
    for (const current of [1, 2, 6]) expect(validDepth({ ...mode, absentPeriods: n }, current)).toBe(true);
  }
  for (const n of [0, 2, 3.5, 13, Infinity, NaN]) expect(validDepth({ ...mode, absentPeriods: n }, 1)).toBe(false);
  for (const current of [0, 7, 1.2]) expect(validDepth(mode, current)).toBe(false);
  expect(validDepth({ absentPeriods: 4 }, 1)).toBe(false);
  for (const extra of [{ reductions: 3 }, { repeatedPeriods: 5 }, { reviewedPeriods: 5 }, { rejoinedPeriods: 5 }]) {
    expect(validDepth({ ...mode, ...extra }, 2)).toBe(false);
    expect(validReturnHistory(extra, 800, 2, [point(1), point(5)], active, missing)).toBe(false);
  }
  expect(depthFields(mode)).toEqual({ absentPeriods: 5 });
});

it.each([7, 8, 9, 10, 11, 12])("binds an extended %i-renewal history to all members", (depth) => {
  expect(validDepth({ readmitGroup: true, reductions: depth }, 2)).toBe(false);
  const offset = depth - 5;
  const closing = 800 + 100 * offset;
  const rows = [point(1), point(5)];
  for (const row of rows) {
    row.stepsBack += offset;
    for (const step of row.periods!) {
      for (const entry of step.pastReturns ?? []) {
        entry.leftStepsBack += offset;
        if (entry.latestExit !== undefined) entry.latestExit += offset;
      }
    }
    for (let i = 0; i < offset; i++) {
      const closedAtMs = 800 + 100 * i;
      row.periods!.unshift({ closedAtMs, approvedAtMs: closedAtMs + 1, before: 2, after: 2 });
    }
  }
  // Continuous reviews now share the same depth. They must still reject
  // a relabelled history for a currently absent contributor.
  for (const key of ["repeatedPeriods", "rejoinedPeriods", "reviewedPeriods"]) {
    expect(validDepth({ readmitGroup: true, [key]: depth }, 2)).toBe(true);
    expect(validReturnHistory({ [key]: depth }, closing, 2, rows, active, missing)).toBe(false);
    expect(validDepth({ readmitGroup: true, [key]: depth, absentPeriods: depth }, 2)).toBe(false);
  }
  const check = () => validReturnHistory({ absentPeriods: depth }, closing, 2, rows, active, missing);
  expect(check()).toBe(true);
  rows[1].periods![0].closedAtMs--;
  expect(check()).toBe(false);
  rows[1].periods![0].closedAtMs++;
  for (const row of rows) row.periods![depth - 2].pastReturns![0].leftStepsBack++;
  expect(check()).toBe(false);
});

it("matches both absences of the same candidate separately from an active return", () => {
  const rows = [point(1), point(5)];
  expect(valid(rows)).toBe(true);
  expect(validReturnHistory(mode, 800, 2, rows, active, [...missing].reverse())).toBe(false);
  expect(validReturnHistory(mode, 800, 2, rows, active, [missing[0], active[1]])).toBe(false);
  expect(validReturnHistory(mode, 800, 2, rows, active, [missing[0], missing[0]])).toBe(false);
  expect(validReturnHistory(mode, 800, 2, rows, [active[1], active[1]], missing)).toBe(false);
  expect(validReturnHistory(mode, 800, 2, rows, active)).toBe(false);
});

it("supports six current payers and a sole absent contributor without a partial choice", () => {
  const accounts = "123456".split("").map((item) => item.repeat(16));
  const row: ReductionPoint = {
    stepsBack: 1, closedAtMs: 700, approvedAtMs: 701,
    periods: [
      { closedAtMs: 700, approvedAtMs: 701, before: 7, after: 6 },
      { closedAtMs: 600, approvedAtMs: 601, before: 6, after: 7,
        pastReturns: [{ accountAlias: missing[0], leftStepsBack: 3, latestExit: 1 }] },
      { closedAtMs: 500, approvedAtMs: 501, before: 7, after: 6 },
    ],
  };
  expect(validReturnHistory({ absentPeriods: 3 }, 800, 6, [row], accounts, missing.slice(0, 1))).toBe(true);
  expect(validReturnHistory({ absentPeriods: 3 }, 800, 6, [row, structuredClone(row)], accounts, missing)).toBe(false);
  expect(validReturnHistory({ absentPeriods: 3 }, 800, 6, [], accounts)).toBe(false);
});

it("does not upgrade a prior return of an active payer into a missing-member review", () => {
  const row = point(5);
  row.periods = row.periods!.slice(3);
  row.stepsBack = 2;
  row.periods[0].after = 2;
  row.periods[0].pastReturns = [{ accountAlias: active[1], leftStepsBack: 2 }];
  const steady = { closedAtMs: 700, approvedAtMs: 701, before: 2, after: 2 };
  row.periods.unshift(steady);
  row.stepsBack = 3;
  row.periods[1].pastReturns![0].leftStepsBack = 3;
  expect(validReturnHistory({ absentPeriods: 3 }, 800, 2, [row, structuredClone(row)], active, missing)).toBe(false);
});

it.each([
  "absent", "active", "wrong member", "overlap", "future exit", "unmatched", "duplicate",
  "out of order", "unknown", "foreign", "before", "after", "cut date", "approval", "outside",
  "null", "empty", "wrong mode", "ending", "swap", "unknown field",
])("rejects an inconsistent or impossible history even when repeated on all candidates (%s)", (fault) => {
  const rows = [point(1), point(5)];
  function alter(record: ReductionPoint) {
    const chain = record.periods!;
    const row = chain[1].pastReturns![0];
    const both = chain[3].pastReturns!;
    switch (fault) {
      case "absent": delete row.latestExit; break;
      case "active": both[1].latestExit = 1; break;
      case "wrong member": row.accountAlias = missing[1]; break;
      case "overlap": row.leftStepsBack = 4; break;
      case "future exit": row.latestExit = 3; break;
      case "unmatched": both[0].leftStepsBack = 6; break;
      case "duplicate": both[1] = structuredClone(both[0]); break;
      case "out of order": both.reverse(); break;
      case "unknown": both[1].accountAlias = "a".repeat(16); break;
      case "foreign": both[0].accountAlias = "not-an-alias"; break;
      case "before": chain[4].before = 3; break;
      case "after": chain[2].after = 4; break;
      case "cut date": chain[0].closedAtMs = 699; break;
      case "approval": chain[2].approvedAtMs = 600; break;
      case "outside": chain[0].approvedAtMs = 800; break;
      case "null": Object.assign(row, { latestExit: null }); break;
      case "empty": chain[1].pastReturns = []; break;
      case "wrong mode": chain[1].rejoined = [{ accountAlias: active[1], leftStepsBack: 3 }]; break;
      case "ending": chain.pop(); break;
      case "swap": chain[2].pastReturns = [structuredClone(row)]; break;
      case "unknown field": Object.assign(row, { turns: 2 }); break;
    }
  }
  alter(rows[1]);
  expect(valid(rows)).toBe(false);
  alter(rows[0]);
  expect(valid(rows)).toBe(false);
});
