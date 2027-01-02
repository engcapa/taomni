import { expect, it } from "vitest";
import { depthFields, parseReviewDepth, validDepth, validReturnHistory, type ReductionPoint } from "./returnPeriods";

const names = Array.from("1234567", (digit) => digit.repeat(16));

function proof(active: number, depth: number, missingOldest = false): ReductionPoint {
  // Example: A B C -> A B -> A -> A C. The approved group can stay
  // unchanged for several more cycles before the owner asks to restore B.
  const exit = missingOldest ? depth : depth - 1;
  const dates = (step: number) => ({
    closedAtMs: (depth + 1 - step) * 100, approvedAtMs: (depth + 1 - step) * 100 + 1,
  });
  const prior = missingOldest ? active : 2;
  const periods = [
    ...Array.from({ length: depth - 3 }, (_, i) => ({ ...dates(i + 1), before: active, after: active })),
    { ...dates(depth - 2), before: 1, after: active,
      rejoined: names.slice(1, active).map((accountAlias) => ({
        accountAlias, leftStepsBack: missingOldest ? depth - 1 : depth,
      })) },
    { ...dates(depth - 1), before: prior, after: 1 },
    { ...dates(depth), before: active + 1, after: prior },
  ];
  return { stepsBack: exit, ...dates(exit), periods };
}

function valid(point: ReductionPoint, active = 2, depth = 3) {
  return validReturnHistory({ staggeredPeriods: depth }, 1300, active, [point], names.slice(0, active), [names[active]]);
}

it("R2699 reviews exactly one account still missing from distinct original reductions", () => {
  for (const active of [2, 3, 6]) for (const depth of [3, 8, 12]) {
    const mode = { staggeredPeriods: depth };
    expect(parseReviewDepth("staggered", String(depth), active)).toEqual(mode);
    expect(depthFields(mode)).toEqual(mode);
    for (const oldest of [false, true]) expect(valid(proof(active, depth, oldest), active, depth)).toBe(true);
  }
});

it("R2699 keeps the original mode, consent list, period count and login aliases exclusive", () => {
  const point = proof(2, 3);
  const chosen = { staggeredPeriods: 3 };
  expect(valid(point)).toBe(true);
  for (const field of ["remainingPeriods", "reviewedPeriods", "rejoinedPeriods", "reductions", "replacementGapPeriods",
    "singleGapPeriods", "repeatedPeriods", "absentPeriods"]) {
    const other = { [field]: 3 };
    expect(validDepth({ ...chosen, readmitGroup: true, ...other }, 2)).toBe(false);
    expect(validReturnHistory(other, 400, 2, [point], names.slice(0, 2), [names[2]])).toBe(false);
  }
  expect(validDepth(chosen, 2)).toBe(false);
  expect(validDepth({ ...chosen, replacePayer: true, readmitGroup: true }, 2)).toBe(false);
  for (const invalid of ["", "2", "03", "-3", " 3", "3 ", "3.0", "３", "13"]) {
    expect(parseReviewDepth("staggered", invalid, 2)).toBeUndefined();
  }
  for (const invalid of [0, 1, 1.5, 7]) expect(parseReviewDepth("staggered", "3", invalid)).toBeUndefined();
  const [a, b, c] = names;
  for (const [active, missing] of [[[a, b], []], [[a, b], [a]], [[a, b], [a, c]], [[b, b], [c]], [[a, c], [b]]]) {
    expect(validReturnHistory(chosen, 400, 2, [point], active, missing)).toBe(false);
  }
  expect(validReturnHistory(chosen, 400, 2, [point, point], [a, b], [c])).toBe(false);
});

it("R2699 rejects a joint departure, an earlier unchanged prefix, and exits after a return", () => {
  const point = proof(2, 3);
  const [back, middle, oldest] = point.periods!;
  const cameBack = back.rejoined![0];
  expect(valid(point)).toBe(true);
  // B and C both left in the middle period. The earlier approval just kept all three.
  cameBack.leftStepsBack = 2;
  middle.before = oldest.after = 3;
  expect(valid(point)).toBe(false);
  // Both left at the oldest approval, with no change in the middle period.
  cameBack.leftStepsBack = 3;
  middle.before = oldest.after = 1;
  point.stepsBack = 3;
  point.closedAtMs = 100;
  point.approvedAtMs = 101;
  expect(valid(point)).toBe(false);
  expect(validReturnHistory({ remainingPeriods: 3 }, 400, 2, [point], names.slice(0, 2), [names[2]])).toBe(true);
  // A B C -> A C -> A B C -> A B. C left only after B's return.
  oldest.after = middle.before = 2;
  middle.after = back.before = 3;
  middle.rejoined = back.rejoined;
  delete back.rejoined;
  point.stepsBack = 1;
  point.closedAtMs = 300;
  point.approvedAtMs = 301;
  expect(valid(point)).toBe(false);
});

it("R2699 refuses a missing period, time overlap or ambiguous return evidence", () => {
  for (const alter of [
    (p: ReductionPoint) => { p.periods!.pop(); },
    (p: ReductionPoint) => { p.periods![1].approvedAtMs = p.approvedAtMs = 300; },
    (p: ReductionPoint) => { p.periods![1].closedAtMs = 199; },
    (p: ReductionPoint) => { p.periods![0].rejoined![0].leftStepsBack = 2; },
    (p: ReductionPoint) => { p.periods![0].rejoined![0].accountAlias = names[2]; },
    (p: ReductionPoint) => { p.periods![0].rejoined!.push({ ...p.periods![0].rejoined![0] }); },
  ]) {
    const point = proof(2, 3);
    alter(point);
    expect(valid(point)).toBe(false);
  }
});
