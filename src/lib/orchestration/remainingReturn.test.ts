import { expect, it } from "vitest";
import {
  depthFields, parseReviewDepth, validDepth, validReturnHistory, type ReductionPoint,
} from "./returnPeriods";

const aliases = Array.from("1234567", (name) => name.repeat(16));

function partial(active: number, depth: number): ReductionPoint {
  return {
    stepsBack: depth, closedAtMs: 100, approvedAtMs: 101,
    periods: Array.from({ length: depth }, (_, i) => ({
      closedAtMs: (depth - i) * 100, approvedAtMs: (depth - i) * 100 + 1,
      before: i === depth - 1 ? active + 1 : 1, after: i === 0 ? active : 1,
      ...(i ? {} : {
        rejoined: aliases.slice(1, active).map((accountAlias) => ({ accountAlias, leftStepsBack: depth })),
      }),
    })),
  };
}

it("R2439 confirms only the missing account after the original group partially returned", () => {
  for (const current of [2, 3, 6]) for (const depth of [2, 3, 12]) {
    const mode = { remainingPeriods: depth };
    const active = aliases.slice(0, current);
    const last = [aliases[current]];
    const proof = [partial(current, depth)];
    expect(parseReviewDepth("remaining", String(depth), current)).toEqual(mode);
    expect(depthFields(mode)).toEqual(mode);
    expect(validReturnHistory(mode, 1400, current, proof, active, last)).toBe(true);
    expect(validReturnHistory({ singleGapPeriods: depth }, 1400, current, proof, active, last)).toBe(false);
    expect(validReturnHistory({ rejoinedPeriods: depth }, 1400, current, proof, active, last)).toBe(false);
    expect(validReturnHistory({ absentPeriods: depth }, 1400, current, proof, active, last)).toBe(false);
  }
});

it("R2439 can bind separate returns to a single earlier joint departure", () => {
  const point = partial(3, 4);
  const periods = point.periods!;
  periods[1].rejoined = [periods[0].rejoined!.pop()!];
  periods[1].after = periods[0].before = 2;
  const check = () => validReturnHistory({ remainingPeriods: 4 }, 500, 3, [point], aliases.slice(0, 3), [aliases[3]]);
  expect(check()).toBe(true);
  periods[1].rejoined[0].leftStepsBack = 3;
  periods[2].before = periods[3].after = 2;
  // Individually valid exits in different periods cannot be combined.
  expect(check()).toBe(false);
});

it("R2439 keeps earlier choices independent and rejects ambiguous counts or aliases", () => {
  const mode = { remainingPeriods: 3 };
  const choice = { ...mode, readmitGroup: true as const };
  expect(validDepth(mode, 2)).toBe(false);
  expect(validDepth({ ...choice, replacePayer: true }, 2)).toBe(false);
  for (const key of ["reductions", "singleGapPeriods", "replacementGapPeriods", "reviewedPeriods",
    "absentPeriods", "rejoinedPeriods", "repeatedPeriods"]) {
    expect(validDepth({ ...choice, [key]: 3 }, 2)).toBe(false);
  }
  for (const current of [0, 1, 1.5, 7]) expect(parseReviewDepth("remaining", "3", current)).toBeUndefined();
  for (const text of ["", "1", "02", "+3", "3 ", " 3", "13", "３", "3.0"]) {
    expect(parseReviewDepth("remaining", text, 2)).toBeUndefined();
  }
  const point = partial(2, 3);
  const [a, b, c] = aliases;
  for (const names of [[], [a], [b], ["bad"], [c, c]]) {
    expect(validReturnHistory(mode, 400, 2, [point], [a, b], names)).toBe(false);
  }
  expect(validReturnHistory(mode, 400, 2, [point], [a, a], [c])).toBe(false);
  expect(validReturnHistory(mode, 400, 2, [point, point], [a, b], [c])).toBe(false);
});

it("R2439 requires the complete dated sequence and a proved earlier return", () => {
  for (const change of [
    (p: ReductionPoint) => { p.periods!.pop(); },
    (p: ReductionPoint) => { p.stepsBack--; },
    (p: ReductionPoint) => { p.approvedAtMs++; },
    (p: ReductionPoint) => { p.periods![0].approvedAtMs = 400; },
    (p: ReductionPoint) => { p.periods![1].approvedAtMs = 300; },
    (p: ReductionPoint) => { p.periods![1].approvedAtMs = 199; },
    (p: ReductionPoint) => { p.periods![2].before++; },
    (p: ReductionPoint) => { p.periods![0].rejoined![0].accountAlias = aliases[2]; },
    (p: ReductionPoint) => { p.periods![0].rejoined![0].leftStepsBack = 2; },
    (p: ReductionPoint) => {
      const [latest, middle, oldest] = p.periods!;
      delete latest.rejoined;
      latest.before = middle.before = middle.after = oldest.after = 2;
    },
  ]) {
    const point = partial(2, 3);
    change(point);
    expect(validReturnHistory({ remainingPeriods: 3 }, 400, 2, [point], aliases.slice(0, 2), [aliases[2]])).toBe(false);
  }
});

it("R2871 requires an explicit replacement and a joint exit with exactly one account left to return", () => {
  for (const active of [2, 3, 6]) for (const depth of [2, 3, 12]) {
    const members = aliases.slice(0, active);
    const proof = partial(active, depth);
    const candidate = aliases[active];
    const mode = { replacementRemainingPeriods: depth };
    expect(parseReviewDepth("replacementRemaining", String(depth), active)).toEqual(mode);
    expect(depthFields(mode)).toEqual(mode);
    expect(validDepth({ ...mode, replacePayer: true }, active)).toBe(true);
    expect(validDepth({ ...mode, readmitGroup: true }, active)).toBe(false);
    expect(validReturnHistory(mode, 1400, active, [proof], members, [candidate])).toBe(true);
    expect(validReturnHistory({ replacementGapPeriods: depth }, 1400, active, [proof], members, [candidate])).toBe(false);
    expect(validReturnHistory(mode, 1400, active, [proof], members, [members[1]])).toBe(false);
    expect(validReturnHistory(mode, 1400, active, [proof], members, [])).toBe(false);
    proof.periods![0].rejoined![0].accountAlias = candidate;
    expect(validReturnHistory(mode, 1400, active, [proof], members, [candidate])).toBe(false);
  }
});

it("R2871 rejects competing histories, noncanonical spans and a sole or oversized current roster", () => {
  const selected = { replacePayer: true as const, replacementRemainingPeriods: 3 };
  for (const key of ["replacementGapPeriods", "singleGapPeriods", "remainingPeriods", "staggeredPeriods",
    "repeatedPeriods", "reductions", "absentPeriods", "reviewedPeriods", "rejoinedPeriods"]) {
    expect(validDepth({ ...selected, [key]: 3 }, 2)).toBe(false);
  }
  expect(validDepth({ ...selected, readmitGroup: true }, 2)).toBe(false);
  for (const active of [0, 1, 1.5, 7]) expect(parseReviewDepth("replacementRemaining", "2", active)).toBeUndefined();
  for (const value of ["", "1", "13", "02", "2 ", "2.0", "２", "-2"]) {
    expect(parseReviewDepth("replacementRemaining", value, 2)).toBeUndefined();
  }
});
