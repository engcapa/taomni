import { expect, it } from "vitest";
import {
  depthFields, parseReviewDepth, validDepth, validReturnHistory, type ReductionPoint,
} from "./returnPeriods";

function gap(current: number, depth: number): ReductionPoint {
  return {
    stepsBack: depth, closedAtMs: 100, approvedAtMs: 101,
    periods: Array.from({ length: depth }, (_, i) => ({
      before: i === depth - 1 ? current + 1 : current,
      after: current, closedAtMs: (depth - i) * 100, approvedAtMs: (depth - i) * 100 + 1,
    })),
  };
}

it("requires the explicit length of a single absence since the original reduction", () => {
  for (const current of [1, 2, 6]) for (const depth of [2, 3, 12]) {
    const selection = { singleGapPeriods: depth };
    expect(parseReviewDepth("singleGap", String(depth), current)).toEqual(selection);
    expect(depthFields(selection)).toEqual(selection);
    expect(validReturnHistory(selection, 1400, current, [gap(current, depth)])).toBe(true);
    expect(validReturnHistory({ reviewedPeriods: depth }, 1400, current, [gap(current, depth)])).toBe(false);
    expect(validReturnHistory({ absentPeriods: depth }, 1400, current, [gap(current, depth)])).toBe(false);
    expect(validReturnHistory({}, 1400, current, [gap(current, depth)])).toBe(false);
  }
});

it("cannot mix one gap with a subset, another depth, a new payer or an immediate review", () => {
  for (const raw of ["", "0", "1", "02", " 2", "2 ", "13", "+2", "２", "2.0"]) {
    expect(parseReviewDepth("singleGap", raw, 1)).toBeUndefined();
  }
  for (const count of [0, 1.5, 7]) expect(parseReviewDepth("singleGap", "3", count)).toBeUndefined();
  const selection = { singleGapPeriods: 3 };
  for (const key of ["reviewedPeriods", "reductions", "rejoinedPeriods", "repeatedPeriods", "absentPeriods"]) {
    expect(validDepth({ readmitGroup: true, ...selection, [key]: 3 }, 2)).toBe(false);
  }
  expect(validDepth(selection, 2)).toBe(false);
  for (const invalid of [null, undefined, 1, 13, 3.5, "3"]) {
    expect(validDepth({ singleGapPeriods: invalid as number, readmitGroup: true }, 2)).toBe(false);
  }
  expect(validReturnHistory(selection, 400, 1, [gap(1, 3), gap(1, 3)])).toBe(false);
  expect(validReturnHistory(selection, 400, 1, [])).toBe(false);
  expect(validReturnHistory(selection, 400, 1, [gap(1, 2)])).toBe(false);
});

it("ties the only exit to the oldest approval with no omissions, extra approvals or reentries", () => {
  const valid = (p: ReductionPoint) => validReturnHistory({ singleGapPeriods: 3 }, 400, 2, [p]);
  const moved = gap(2, 3);
  moved.stepsBack = 2;
  moved.closedAtMs = 200;
  moved.approvedAtMs = 201;
  moved.periods![1].before = 3;
  moved.periods![2].after = 3;
  expect(valid(moved)).toBe(false);
  for (const edit of [
    (p: ReductionPoint) => { p.periods!.pop(); },
    (p: ReductionPoint) => { p.periods![1].approvedAtMs = 300; },
    (p: ReductionPoint) => { p.periods![2].before++; },
    (p: ReductionPoint) => { p.periods![0].rejoined = []; },
    (p: ReductionPoint) => { p.periods![1].pastReturns = []; },
    (p: ReductionPoint) => { p.closedAtMs++; },
  ]) {
    const p = gap(2, 3);
    edit(p);
    expect(valid(p)).toBe(false);
  }
});
