import { expect, it } from "vitest";
import { parseReviewDepth, validDepth, validReturnHistory, type ReductionPoint, type ReturnDepth } from "./returnPeriods";

const active = ["1".repeat(16), "2".repeat(16)];
const modes = ["reviewedPeriods", "rejoinedPeriods", "repeatedPeriods"] as const satisfies readonly (keyof ReturnDepth)[];
type Mode = typeof modes[number];

// Work from the original group of four towards today. The two missing
// members left on the first close. The second active member can leave
// and return up to six times without creating another available balance.
function memberHistory(key: Mode, depth: number): ReductionPoint[] {
  const pairs = key === "repeatedPeriods" ? Math.floor(depth / 2) : key === "rejoinedPeriods" ? 1 : 0;
  const periods = Array.from({ length: depth }, (_, n) => {
    const gap = n < 2 * pairs;
    const returning = gap && n % 2 === 1;
    return {
      closedAtMs: 100 + n * 10,
      approvedAtMs: 101 + n * 10,
      before: n === 0 ? 4 : returning ? 1 : 2,
      after: gap && !returning ? 1 : 2,
      ...(returning ? { rejoined: [{ accountAlias: active[1], leftStepsBack: depth - n + 1 }] } : {}),
    };
  }).reverse();
  const point = { stepsBack: depth, closedAtMs: 100, approvedAtMs: 101, periods };
  return [point, structuredClone(point)];
}

it.each(modes)("requires an exact matching approval history for %s", (key) => {
  for (const depth of [7, 8, 9, 10, 11, 12]) {
    const choice: Parameters<typeof validDepth>[0] = { [key]: depth, readmitGroup: true };
    const points = memberHistory(key, depth);
    const verify = () => validReturnHistory(choice, 300, 2, points, active);
    expect(validDepth(choice, 2)).toBe(true);
    expect(verify()).toBe(true);
    points[1].periods![depth - 1].approvedAtMs++;
    expect(verify()).toBe(false);
    points[1] = structuredClone(points[0]);
    for (const p of points) p.periods!.pop();
    expect(verify()).toBe(false);
    expect(validDepth({ ...choice, reductions: 2 }, 2)).toBe(false);
    expect(validDepth({ ...choice, [key]: 13 }, 2)).toBe(false);
  }
});

it("rejects out-of-range rosters even when the depth and aliases appear usable", () => {
  for (const active of [0, 1.5, NaN, 6]) {
    expect(validDepth({ readmitGroup: true, reviewedPeriods: 3 }, active)).toBe(false);
  }
  expect(validDepth({ readmitGroup: true, reductions: 7 }, 1)).toBe(false);
  expect(validReturnHistory({ reviewedPeriods: 0 }, 300, 2, [])).toBe(false);
});

it("cannot reuse a departure at the far end of a repeated history", () => {
  const points = memberHistory("repeatedPeriods", 8);
  for (const p of points) p.periods![4].rejoined![0].leftStepsBack = 8;
  expect(validReturnHistory({ repeatedPeriods: 8 }, 300, 2, points, active)).toBe(false);
});

it("sends only the selected depth and reserves the empty input for last-close groups", () => {
  expect(parseReviewDepth("strict", "", 5)).toEqual({});
  expect(parseReviewDepth("strict", "", 6)).toBeUndefined();
  expect(parseReviewDepth("strict", "6", 1)).toEqual({ reductions: 6 });
  expect(parseReviewDepth("strict", "6", 2)).toBeUndefined();
  expect(parseReviewDepth("rejoined", "12", 1)).toBeUndefined();
  expect(parseReviewDepth("retained", "12", 6)).toBeUndefined();
  expect(parseReviewDepth("absent", "12", 6)).toEqual({ absentPeriods: 12 });
  for (const mode of ["absent", "repeated", "retained", "rejoined"] as const) {
    for (const value of ["", "012", "10.0", "10 ", " 10", "10\n", "１２", "+11", "13", "100"]) {
      expect(parseReviewDepth(mode, value, 2)).toBeUndefined();
    }
  }
});
