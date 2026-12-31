import { fields } from "./workerOperation";

type Dates = { closedAtMs: number; approvedAtMs: number };
type Membership = Dates & { before: number; after: number };
export type ReductionPoint = Dates & { stepsBack: number; periods?: Membership[] };
export type ReturnDepth = { reductions?: number; reviewedPeriods?: number };

export function validDepth(selection: ReturnDepth & { readmitGroup?: true }, active: number) {
  const strict = Object.hasOwn(selection, "reductions");
  const window = Object.hasOwn(selection, "reviewedPeriods");
  if (strict && window) return false;
  if (!strict && !window) return true;
  const count = strict ? selection.reductions : selection.reviewedPeriods;
  return selection.readmitGroup === true && typeof count === "number" && Number.isInteger(count)
    && count >= 2 && count <= (strict ? 7 - active : 6);
}

export function depthFields({ reductions, reviewedPeriods }: ReturnDepth) {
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
  return fields(a, 4) && sameDates(a, b) && a.before === b.before && a.after === b.after;
}

// Validate the complete offer before allowing the owner to select a subset.
// Every omitted member must still be represented in the original history.
export function validReturnHistory(
  mode: ReturnDepth,
  closing: number,
  current: number,
  points: readonly ReductionPoint[],
) {
  const depth = mode.reductions ?? mode.reviewedPeriods;
  if (!depth) return points.length === 0;
  if (!validDepth({ ...mode, readmitGroup: true }, current)
    || points.length < 2 || points.length + current > 7) return false;
  const retained = mode.reviewedPeriods !== undefined;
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
    const before = after + leaving.length;
    if (retained) {
      const step = periods?.[index];
      if (!step || !fields(step, 4) || !validDates(step, closing)
        || step.before !== before || step.after !== after
        || !leaving.every((point) => sameDates(point, step))
        || !points.every((point) => Array.isArray(point.periods) && point.periods.length === depth
          && samePeriod(point.periods[index], step))) return false;
      if (!leaving.length) sawSame = true;
      closing = step.closedAtMs;
    } else {
      const first = leaving[0];
      if (!first || !validDates(first, closing) || !leaving.every((point) => sameDates(first, point))) return false;
      closing = first.closedAtMs;
    }
    after = before;
  }
  return retained === sawSame;
}
