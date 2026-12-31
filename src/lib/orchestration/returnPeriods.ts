import { fields } from "./workerOperation";

type Dates = { closedAtMs: number; approvedAtMs: number };
type Reentry = { accountAlias: string; leftStepsBack: number };
type Membership = Dates & { before: number; after: number; rejoined?: Reentry[] };
export type ReductionPoint = Dates & { stepsBack: number; periods?: Membership[] };
export type ReturnDepth = { reductions?: number; reviewedPeriods?: number; rejoinedPeriods?: number; repeatedPeriods?: number };

export function validDepth(selection: ReturnDepth & { readmitGroup?: true }, active: number) {
  const strict = Object.hasOwn(selection, "reductions");
  const window = Object.hasOwn(selection, "reviewedPeriods");
  const rejoined = Object.hasOwn(selection, "rejoinedPeriods");
  const repeated = Object.hasOwn(selection, "repeatedPeriods");
  if (Number(strict) + Number(window) + Number(rejoined) + Number(repeated) > 1) return false;
  if (!strict && !window && !rejoined && !repeated) return true;
  if ((rejoined || repeated) && (active < 2 || active > 5)) return false;
  const count = strict ? selection.reductions : window ? selection.reviewedPeriods
    : repeated ? selection.repeatedPeriods : selection.rejoinedPeriods;
  return selection.readmitGroup === true && typeof count === "number" && Number.isInteger(count)
    && count >= (repeated ? 4 : 2) && count <= (strict ? 7 - active : 6);
}

export function depthFields({ reductions, reviewedPeriods, rejoinedPeriods, repeatedPeriods }: ReturnDepth) {
  if (repeatedPeriods) return { repeatedPeriods };
  if (rejoinedPeriods) return { rejoinedPeriods };
  if (reviewedPeriods) return { reviewedPeriods };
  return reductions ? { reductions } : {};
}

function validDates(dates: Dates, end: number) {
  return Number.isSafeInteger(dates.closedAtMs) && Number.isSafeInteger(dates.approvedAtMs)
    && dates.closedAtMs > 0 && dates.closedAtMs <= dates.approvedAtMs && dates.approvedAtMs < end;
}

function sameDates(a: Dates, b: Dates) {
  return a.closedAtMs === b.closedAtMs && a.approvedAtMs === b.approvedAtMs;
}

function samePeriod(a: Membership, b: Membership) {
  if (!fields(a, b.rejoined ? 5 : 4) || !sameDates(a, b) || a.before !== b.before || a.after !== b.after
    || Object.hasOwn(a, "rejoined") !== !!b.rejoined) return false;
  if (!b.rejoined) return true;
  const other = a.rejoined;
  return Array.isArray(other) && b.rejoined.length === other.length && b.rejoined.every((entry, index) => {
    const row = other[index];
    return fields(row, 2) && entry.accountAlias === row.accountAlias && entry.leftStepsBack === row.leftStepsBack;
  });
}

// Validate the complete offer before allowing the owner to select a subset.
// Every omitted member must still be represented in the original history.
export function validReturnHistory(
  mode: ReturnDepth,
  closing: number,
  current: number,
  points: readonly ReductionPoint[],
  activeAliases: readonly string[] = [],
) {
  const depth = mode.reductions ?? mode.reviewedPeriods ?? mode.rejoinedPeriods ?? mode.repeatedPeriods;
  if (!depth) return points.length === 0;
  if (!validDepth({ ...mode, readmitGroup: true }, current)
    || points.length < 2 || points.length + current > 7) return false;
  const repeated = mode.repeatedPeriods !== undefined;
  const rejoined = mode.rejoinedPeriods !== undefined || repeated;
  const retained = mode.reviewedPeriods !== undefined || rejoined;
  const active = new Set(activeAliases);
  if ((rejoined || repeated) && (active.size !== current || activeAliases.length !== current)) return false;
  const left = new Map<number, number>();
  const returned = new Map<string, number>();
  let sawRepeated = false;
  const periods = points[0]?.periods;
  if (retained && (!Array.isArray(periods) || periods.length !== depth)) return false;
  for (const point of points) {
    if (!fields(point, retained ? 4 : 3) || Object.hasOwn(point, "periods") !== retained
      || !Number.isSafeInteger(point.stepsBack) || point.stepsBack < 1 || point.stepsBack > depth) return false;
  }

  let after = current;
  let sawSame = false;
  for (let index = 0; index < depth; index++) {
    const leaving = points.filter((row) => row.stepsBack === index + 1);
    let before = after + leaving.length + (left.get(index + 1) ?? 0);
    if (retained) {
      const step = periods?.[index];
      if (!step || !validDates(step, closing)) return false;
      // During a backwards walk an increase removes only the payers whose
      // earlier departure is also present. Nobody can be counted twice.
      if (Object.hasOwn(step, "rejoined")) {
        const additions = step.rejoined;
        if (!rejoined || before !== after || !Array.isArray(additions)
          || !additions.length || additions.length >= after) return false;
        let prior = "";
        for (const member of additions) {
          if (!fields(member, 2) || !active.has(member.accountAlias) || member.accountAlias <= prior
            || !Number.isInteger(member.leftStepsBack)
            || member.leftStepsBack <= index + 1 || member.leftStepsBack > depth) return false;
          const laterExit = returned.get(member.accountAlias);
          if (laterExit !== undefined) {
            // We are walking backwards. A second return must occur before
            // the departure already bound to the more recent return.
            if (!repeated || index + 1 <= laterExit) return false;
            sawRepeated = true;
          }
          returned.set(member.accountAlias, member.leftStepsBack);
          left.set(member.leftStepsBack, 1 + (left.get(member.leftStepsBack) ?? 0));
          prior = member.accountAlias;
        }
        before -= additions.length;
      }
      if (step.before !== before || step.after !== after
        || !leaving.every((point) => sameDates(point, step))
        || !points.every((point) => Array.isArray(point.periods) && point.periods.length === depth
          && samePeriod(point.periods[index], step))) return false;
      if (before === after) sawSame = true;
      closing = step.closedAtMs;
    } else {
      const first = leaving[0];
      if (!first || !validDates(first, closing) || !leaving.every((point) => sameDates(first, point))) return false;
      closing = first.closedAtMs;
    }
    after = before;
  }
  if (after !== current + points.length) return false;
  return rejoined ? returned.size > 0 && repeated === sawRepeated : retained === sawSame;
}
