import { expect, it } from "vitest";
import { parseReviewDepth, validDepth, validReturnHistory, type ReductionPoint } from "./returnPeriods";

const names = Array.from("abcdef0", (letter) => letter.repeat(16));
const last = "7".repeat(16);
const active = names.slice(0, 2);
const dates = (n: number) => ({ closedAtMs: 1300 - n * 100, approvedAtMs: 1301 - n * 100 });
const member = (leftStepsBack: number) => ({ leftStepsBack, accountAlias: names[1] });

function proof(size = 2, depth = 4): ReductionPoint {
  const skipped = depth - 4;
  return {
    ...dates(depth), stepsBack: depth, periods: [
      ...Array.from({ length: skipped }, (_, i) => ({ ...dates(i + 1), before: size, after: size })),
      { ...dates(depth - 3), before: size - 1, after: size, rejoined: [member(depth - 2)] },
      { ...dates(depth - 2), before: size, after: size - 1 },
      { ...dates(depth - 1), before: size - 1, after: size, rejoined: [member(depth)] },
      { ...dates(depth), before: size + 1, after: size - 1 },
    ],
  };
}

const verify = (point: ReductionPoint) =>
  validReturnHistory({ repeatedPeriods: point.stepsBack }, 1300, 2, [point], active, [last]);

it.each([[2, 4], [3, 5], [6, 12]])("R2788 accepts a sole candidate after %i active payers and %i complete approvals", (size, depth) => {
  const mode = { repeatedPeriods: depth };
  expect(parseReviewDepth("repeated", String(depth), size)).toEqual(mode);
  expect(validReturnHistory(mode, 1300, size, [proof(size, depth)], names.slice(0, size), [last])).toBe(true);
});

it("R2788 requires a disjoint returning identity and checks both verified reentries", () => {
  const point = proof();
  const mode = { repeatedPeriods: 4 };
  for (const missing of [[], [names[1]], [last, last], [last.toUpperCase() + "!"]]) {
    expect(validReturnHistory(mode, 1300, 2, [point], active, missing)).toBe(false);
  }
  for (const payers of [[], [names[0], names[0]], [names[0], names[2]]]) {
    expect(validReturnHistory(mode, 1300, 2, [point], payers, [last])).toBe(false);
  }
  point.periods![0].rejoined![0].accountAlias = names[0];
  expect(verify(point)).toBe(false);
});

it("R2788 rejects a separate departure, padded history, lost approvals and mixed modes", () => {
  const later = proof();
  later.periods![3].before = 2;
  later.periods!.push({ ...dates(5), before: 3, after: 2 });
  expect(verify({ ...later, stepsBack: 5, ...dates(5) })).toBe(false);
  const padded = proof();
  padded.periods!.push({ ...dates(5), before: 3, after: 3 });
  expect(validReturnHistory({ repeatedPeriods: 5 }, 1300, 2, [padded], active, [last])).toBe(false);
  const conflict = proof();
  conflict.periods![3].approvedAtMs = dates(3).closedAtMs;
  expect(verify(conflict)).toBe(false);
  const mode = { readmitGroup: true, repeatedPeriods: 4 } as const;
  expect(validDepth({ ...mode, replacePayer: true }, 2)).toBe(false);
  expect(validDepth({ ...mode, remainingPeriods: 4 }, 2)).toBe(false);
  for (const size of [1, 7]) expect(validDepth(mode, size)).toBe(false);
  for (const other of ["strict", "retained", "rejoined"] as const) {
    expect(parseReviewDepth(other, "4", 6)).toBeUndefined();
  }
  for (const other of [{ staggeredPeriods: 4 }, { remainingPeriods: 4 }, { rejoinedPeriods: 4 }]) {
    expect(validReturnHistory(other, 1300, 2, [proof()], active, [last])).toBe(false);
  }
});
