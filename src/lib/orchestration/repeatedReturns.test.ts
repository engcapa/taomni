import { expect, it } from "vitest";
import { depthFields, validDepth, validReturnHistory, type ReductionPoint } from "./returnPeriods";

const active = ["1".repeat(16), "e".repeat(16)];
const choice = { repeatedPeriods: 5, readmitGroup: true } as const;

function point(): ReductionPoint {
  return {
    stepsBack: 5, closedAtMs: 300, approvedAtMs: 301, periods: [
      { closedAtMs: 700, approvedAtMs: 701, before: 1, after: 2, rejoined: [{ accountAlias: active[1], leftStepsBack: 2 }] },
      { closedAtMs: 600, approvedAtMs: 601, before: 2, after: 1 },
      { closedAtMs: 500, approvedAtMs: 501, before: 2, after: 2 },
      { closedAtMs: 400, approvedAtMs: 401, before: 1, after: 2, rejoined: [{ accountAlias: active[1], leftStepsBack: 5 }] },
      { closedAtMs: 300, approvedAtMs: 301, before: 4, after: 1 },
    ],
  };
}

it("accepts two nonoverlapping absences in an explicit four to six renewal review", () => {
  expect(validReturnHistory(choice, 800, 2, [point(), point()], active)).toBe(true);
  expect(validReturnHistory({ rejoinedPeriods: 5 }, 800, 2, [point(), point()], active)).toBe(false);
  expect(validReturnHistory(choice, 800, 2, [point(), point()], [active[0], active[0]])).toBe(false);
  expect(depthFields(choice)).toEqual({ repeatedPeriods: 5 });
  for (const n of [4, 5, 6, 7, 8, 9, 10, 11, 12]) expect(validDepth({ ...choice, repeatedPeriods: n }, 2)).toBe(true);
  for (const n of [0, 1, 2, 3, 4.2, 13, NaN]) expect(validDepth({ ...choice, repeatedPeriods: n }, 2)).toBe(false);
  for (const extra of [
    { reductions: 4 }, { reviewedPeriods: 6 }, { rejoinedPeriods: 2 }, { readmitGroup: undefined },
  ]) expect(validDepth({ ...choice, ...extra }, 2)).toBe(false);
});

it.each(["alias", "overlap", "shared exit", "foreign", "dates", "count", "same", "unknown"])(
  "rejects a different or impossible history even on a row the owner would omit (%s)", (fault) => {
    const row = point();
    const chain = row.periods!;
    switch (fault) {
      case "alias": chain[3].rejoined![0].accountAlias = active[0]; break;
      case "overlap": chain[0].rejoined![0].leftStepsBack = 4; break;
      case "shared exit": chain[0].rejoined![0].leftStepsBack = 5; break;
      case "foreign": chain[3].rejoined![0].accountAlias = "b".repeat(16); break;
      case "dates": chain[3].approvedAtMs = 501; break;
      case "count": chain[4].before = 5; break;
      case "same": chain[3].rejoined![0].leftStepsBack = 4; break;
      case "unknown": Object.assign(chain[0].rejoined![0], { alias: active[1] }); break;
    }
    expect(validReturnHistory(choice, 800, 2, [point(), row], active)).toBe(false);
    expect(validReturnHistory(choice, 800, 2, [row, structuredClone(row)], active)).toBe(false);
  },
);

it("does not infer a second gap from stable renewals of the same account", () => {
  const row = point();
  const chain = row.periods!;
  delete chain[0].rejoined;
  chain[0].before = 2;
  chain[1].after = 2;
  const rows = [row, structuredClone(row)];
  expect(validReturnHistory({ rejoinedPeriods: 5 }, 800, 2, rows, active)).toBe(true);
  expect(validReturnHistory(choice, 800, 2, rows, active)).toBe(false);
});
