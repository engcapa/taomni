import { expect, it } from "vitest";
import { depthFields, validDepth, validReturnHistory, type ReductionPoint } from "./returnPeriods";

const first = "1".repeat(16);
const second = "e".repeat(16);
const active = [first, second];
const mode = { rejoinedPeriods: 2, readmitGroup: true } as const;

function point(): ReductionPoint {
  return {
    stepsBack: 2, closedAtMs: 300, approvedAtMs: 301,
    periods: [
      { closedAtMs: 400, approvedAtMs: 401, before: 1, after: 2, rejoined: [{ accountAlias: second, leftStepsBack: 2 }] },
      { closedAtMs: 300, approvedAtMs: 301, before: 4, after: 1 },
    ],
  };
}

it("requires a dedicated interval and at least two current and two returning contributors", () => {
  expect(depthFields(mode)).toEqual({ rejoinedPeriods: 2 });
  for (const active of [1, 6]) expect(validDepth(mode, active)).toBe(false);
  for (const count of [1, 2.4, 13, NaN]) expect(validDepth({ ...mode, rejoinedPeriods: count }, 2)).toBe(false);
  for (const extra of [{ reductions: 2 }, { reviewedPeriods: 2 }, { readmitGroup: undefined }]) {
    expect(validDepth({ ...mode, ...extra }, 2)).toBe(false);
  }
  expect(validReturnHistory(mode, 500, 2, [point()], active)).toBe(false);
  expect(validReturnHistory(mode, 500, 2, [point(), point()], active)).toBe(true);
});

it("does not promote an ordinary reduction or a retained group into a verified return", () => {
  const unchanged = point();
  unchanged.periods![0] = { closedAtMs: 400, approvedAtMs: 401, before: 2, after: 2 };
  unchanged.periods![1].after = 2;
  expect(validReturnHistory(mode, 500, 2, [unchanged, unchanged], active)).toBe(false);
  expect(validReturnHistory({ reviewedPeriods: 2 }, 500, 2, [point(), point()], active)).toBe(false);
  expect(validReturnHistory({ reviewedPeriods: 2 }, 500, 2, [unchanged, unchanged], active)).toBe(true);
});

it.each(["direction", "unlinked", "dormant", "late", "duplicate", "extra", "mixed", "empty", "missing"])(
  "rejects inconsistent %s evidence before showing any alias", (fault) => {
    const changed = point();
    const [latest, departure] = changed.periods!;
    const entry = latest.rejoined![0];
    switch (fault) {
      case "direction": latest.before = 3; break;
      case "unlinked": entry.leftStepsBack = 1; break;
      case "dormant": entry.accountAlias = "7".repeat(16); break;
      case "late": departure.approvedAtMs = latest.closedAtMs; break;
      case "duplicate": latest.rejoined!.push(entry); break;
      case "extra": Object.assign(entry, { note: "hidden" }); break;
      case "mixed": changed.stepsBack = 1; break;
      case "empty": latest.rejoined = []; break;
      case "missing": delete latest.rejoined; break;
    }
    for (const points of [[changed, point()], [point(), changed], [changed, changed]]) {
      expect(validReturnHistory(mode, 500, 2, points, active)).toBe(false);
    }
  },
);

it("pairs independent returns across two departures without crediting an existing member again", () => {
  const third = "f".repeat(16);
  const proof: ReductionPoint = {
    stepsBack: 4, closedAtMs: 100, approvedAtMs: 101,
    periods: [
      { closedAtMs: 400, approvedAtMs: 401, before: 2, after: 3, rejoined: [{ accountAlias: third, leftStepsBack: 4 }] },
      { closedAtMs: 300, approvedAtMs: 301, before: 1, after: 2, rejoined: [{ accountAlias: second, leftStepsBack: 3 }] },
      { closedAtMs: 200, approvedAtMs: 201, before: 2, after: 1 },
      { closedAtMs: 100, approvedAtMs: 101, before: 5, after: 2 },
    ],
  };
  const valid = () => validReturnHistory({ rejoinedPeriods: 4 }, 500, 3,
    [proof, structuredClone(proof)], [...active, third]);
  expect(valid()).toBe(true);
  proof.periods![0].rejoined![0].accountAlias = second;
  expect(valid()).toBe(false);
});
