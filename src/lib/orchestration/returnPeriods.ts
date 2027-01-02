import { fields } from "./workerOperation";

type Dates = { closedAtMs: number; approvedAtMs: number };
type Reentry = { accountAlias: string; leftStepsBack: number };
type PastReturn = Reentry & { latestExit?: number };
type Membership = Dates & { before: number; after: number; rejoined?: Reentry[]; pastReturns?: PastReturn[] };
export type ReductionPoint = Dates & { stepsBack: number; periods?: Membership[] };
export const maxReviewPeriods = 12;
export type ReturnDepth = {
  reductions?: number; reviewedPeriods?: number; rejoinedPeriods?: number; repeatedPeriods?: number; absentPeriods?: number;
  singleGapPeriods?: number; replacementGapPeriods?: number; replacementRemainingPeriods?: number;
  remainingPeriods?: number; staggeredPeriods?: number;
};

export function validDepth(selection: ReturnDepth & { readmitGroup?: true; replacePayer?: true }, active: number) {
  const strict = Object.hasOwn(selection, "reductions");
  const window = Object.hasOwn(selection, "reviewedPeriods");
  const rejoined = Object.hasOwn(selection, "rejoinedPeriods");
  const repeated = Object.hasOwn(selection, "repeatedPeriods");
  const absent = Object.hasOwn(selection, "absentPeriods");
  const single = Object.hasOwn(selection, "singleGapPeriods");
  const replacement = Object.hasOwn(selection, "replacementGapPeriods");
  const jointReplacement = Object.hasOwn(selection, "replacementRemainingPeriods");
  const remaining = Object.hasOwn(selection, "remainingPeriods");
  const staggered = Object.hasOwn(selection, "staggeredPeriods");
  if ([strict, window, rejoined, repeated, absent, single, replacement, jointReplacement, remaining, staggered].filter(Boolean).length > 1) return false;
  if (remaining || staggered || repeated) {
    const depth = repeated ? selection.repeatedPeriods : staggered ? selection.staggeredPeriods : selection.remainingPeriods;
    return selection.readmitGroup === true && !Object.hasOwn(selection, "replacePayer")
      && Number.isInteger(active) && active >= 2 && active <= 6
      && typeof depth === "number" && Number.isInteger(depth) && depth >= (repeated ? 4 : staggered ? 3 : 2) && depth <= maxReviewPeriods;
  }
  if (replacement || jointReplacement) {
    const depth = jointReplacement ? selection.replacementRemainingPeriods : selection.replacementGapPeriods;
    return selection.replacePayer === true && !Object.hasOwn(selection, "readmitGroup")
      && Number.isInteger(active) && active >= 2 && active <= 6
      && typeof depth === "number" && Number.isInteger(depth) && depth >= 2 && depth <= maxReviewPeriods;
  }
  if (absent || single) {
    const depth = single ? selection.singleGapPeriods : selection.absentPeriods;
    return selection.readmitGroup === true && Number.isInteger(active) && active >= 1 && active <= 6
      && typeof depth === "number" && Number.isInteger(depth) && depth >= (single ? 2 : 3) && depth <= maxReviewPeriods;
  }
  if (!strict && !window && !rejoined) return true;
  if (!Number.isInteger(active) || active < (rejoined ? 2 : 1) || active > 5) return false;
  const count = strict ? selection.reductions : window ? selection.reviewedPeriods : selection.rejoinedPeriods;
  return selection.readmitGroup === true && typeof count === "number" && Number.isInteger(count)
    && count >= 2 && count <= (strict ? 7 - active : maxReviewPeriods);
}

const intervalFields = {
  strict: "reductions", retained: "reviewedPeriods", rejoined: "rejoinedPeriods",
  repeated: "repeatedPeriods", absent: "absentPeriods", singleGap: "singleGapPeriods",
  replacementGap: "replacementGapPeriods", replacementRemaining: "replacementRemainingPeriods",
  remaining: "remainingPeriods", staggered: "staggeredPeriods",
} as const satisfies Record<string, keyof ReturnDepth>;
export type ReturnInterval = keyof typeof intervalFields;

// Only the ordinary last-close review can omit a depth. Send exactly the
// validated choice, without normalizing whitespace or alternative numerals.
export function parseReviewDepth(mode: ReturnInterval, input: string, active: number): ReturnDepth | undefined {
  if (mode === "strict" && input === "") return active >= 1 && active <= 5 && Number.isInteger(active) ? {} : undefined;
  if (!/^[1-9][0-9]?$/.test(input)) return undefined;
  const choice: ReturnDepth = { [intervalFields[mode]]: Number(input) };
  if (mode === "replacementGap" || mode === "replacementRemaining") {
    return validDepth({ replacePayer: true, ...choice }, active) ? choice : undefined;
  }
  return validDepth({ readmitGroup: true, ...choice }, active) ? choice : undefined;
}

export function depthFields({
  reductions, reviewedPeriods, rejoinedPeriods, repeatedPeriods, absentPeriods, singleGapPeriods, replacementGapPeriods,
  replacementRemainingPeriods, remainingPeriods, staggeredPeriods,
}: ReturnDepth) {
  if (staggeredPeriods) return { staggeredPeriods };
  if (remainingPeriods) return { remainingPeriods };
  if (replacementRemainingPeriods) return { replacementRemainingPeriods };
  if (replacementGapPeriods) return { replacementGapPeriods };
  if (singleGapPeriods) return { singleGapPeriods };
  if (absentPeriods) return { absentPeriods };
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

// The renderer receives aliases only after Core has authenticated the whole
// group. Walk from today's roster, adding each missing member at their latest
// departure. Earlier gaps may only refer to an alias then in that roster.
function validAbsentHistory(
  depth: number,
  closing: number,
  current: number,
  points: readonly ReductionPoint[],
  active: readonly string[],
  missing: readonly string[],
) {
  const members = new Set(active);
  const periods = points[0]?.periods;
  if (members.size !== current || active.length !== current || !points.length
    || missing.length !== points.length || current + points.length > 7
    || ![...active, ...missing].every((alias) => typeof alias === "string" && /^[0-9a-f]{16}$/.test(alias))
    || !Array.isArray(periods) || periods.length !== depth) return false;
  const latest = new Map<string, number>();
  const exits: string[][] = Array.from({ length: depth + 1 }, () => []);
  for (const [index, point] of points.entries()) {
    const name = missing[index];
    if (!fields(point, 4) || !Number.isInteger(point.stepsBack) || point.stepsBack < 1 || point.stepsBack > depth
      || members.has(name) || (index > 0 && name <= missing[index - 1])
      || !periods[point.stepsBack - 1] || !sameDates(point, periods[point.stepsBack - 1])
      || !Array.isArray(point.periods) || point.periods.length !== depth) return false;
    latest.set(name, point.stepsBack);
    exits[point.stepsBack].push(name);
  }
  let found = false;
  for (let n = 1; n <= depth; n++) {
    const step = periods[n - 1];
    if (!step || !validDates(step, closing) || step.after !== members.size || Object.hasOwn(step, "rejoined")) return false;
    const returns = step.pastReturns;
    if (Object.hasOwn(step, "pastReturns")) {
      if (exits[n].length || !Array.isArray(returns) || !returns.length || returns.length >= members.size) return false;
      let previous = "";
      for (const row of returns) {
        if (!row || row.accountAlias <= previous || !members.delete(row.accountAlias)
          || !Number.isInteger(row.leftStepsBack) || row.leftStepsBack <= n || row.leftStepsBack > depth) return false;
        const last = latest.get(row.accountAlias);
        if (!fields(row, last === undefined ? 2 : 3) || Object.hasOwn(row, "latestExit") !== (last !== undefined)
          || row.latestExit !== last || (last !== undefined && last >= n)) return false;
        if (last !== undefined) found = true;
        exits[row.leftStepsBack].push(row.accountAlias);
        previous = row.accountAlias;
      }
    } else {
      for (const name of exits[n]) {
        if (members.has(name)) return false;
        members.add(name);
      }
    }
    if (step.before !== members.size || !points.every((point) => samePastPeriod(point.periods![n - 1], step))) return false;
    closing = step.closedAtMs;
  }
  return found && members.size === current + points.length;
}

function samePastPeriod(a: Membership, b: Membership) {
  const rows = b.pastReturns;
  if (!fields(a, rows ? 5 : 4) || !sameDates(a, b) || a.before !== b.before || a.after !== b.after
    || Object.hasOwn(a, "pastReturns") !== !!rows) return false;
  if (!rows) return true;
  const other = a.pastReturns;
  return Array.isArray(other) && rows.length === other.length && rows.every((entry, index) => {
    const row = other[index];
    return fields(row, entry.latestExit === undefined ? 2 : 3)
      && Object.hasOwn(row, "latestExit") === Object.hasOwn(entry, "latestExit")
      && entry.accountAlias === row.accountAlias && entry.leftStepsBack === row.leftStepsBack
      && entry.latestExit === row.latestExit;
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
  missingAliases: readonly string[] = [],
) {
  if (Object.hasOwn(mode, "absentPeriods")) {
    return validDepth({ ...mode, readmitGroup: true }, current) && mode.absentPeriods !== undefined
      && validAbsentHistory(mode.absentPeriods, closing, current, points, activeAliases, missingAliases);
  }
  const jointReplacement = Object.hasOwn(mode, "replacementRemainingPeriods");
  const replacement = jointReplacement || Object.hasOwn(mode, "replacementGapPeriods");
  const remaining = jointReplacement || Object.hasOwn(mode, "remainingPeriods");
  const staggered = Object.hasOwn(mode, "staggeredPeriods");
  const selected = replacement ? { ...mode, replacePayer: true as const } : { ...mode, readmitGroup: true as const };
  const single = replacement || remaining || Object.hasOwn(mode, "singleGapPeriods");
  const gap = jointReplacement ? mode.replacementRemainingPeriods : replacement ? mode.replacementGapPeriods
    : remaining ? mode.remainingPeriods : mode.singleGapPeriods;
  if (single && (!validDepth(selected, current) || points.length !== 1 || points[0]?.stepsBack !== gap)) return false;
  if (staggered && (points.length !== 1 || mode.staggeredPeriods === undefined)) return false;
  const depth = gap ?? mode.staggeredPeriods ?? mode.reductions ?? mode.reviewedPeriods ?? mode.rejoinedPeriods ?? mode.repeatedPeriods;
  if (depth === undefined) {
    return points.length === 0 && !["reductions", "reviewedPeriods", "rejoinedPeriods", "repeatedPeriods"]
      .some((key) => Object.hasOwn(mode, key));
  }
  const repeated = mode.repeatedPeriods !== undefined;
  const finalRepeat = repeated && points.length === 1;
  if (!validDepth(selected, current) || (finalRepeat && points[0]?.stepsBack !== depth)
    || (!single && !staggered && !finalRepeat && points.length < 2) || points.length + current > 7) return false;
  const rejoined = remaining || staggered || mode.rejoinedPeriods !== undefined || repeated;
  const retained = single || mode.reviewedPeriods !== undefined || rejoined;
  const active = new Set(activeAliases);
  if (rejoined && (active.size !== current || activeAliases.length !== current
    || !activeAliases.every((alias) => typeof alias === "string" && /^[0-9a-f]{16}$/.test(alias)))) return false;
  if ((remaining || staggered || finalRepeat) && (missingAliases.length !== 1 || typeof missingAliases[0] !== "string"
    || !/^[0-9a-f]{16}$/.test(missingAliases[0]) || active.has(missingAliases[0]))) return false;
  const left = new Map<number, number>();
  const returned = new Map<string, number>();
  let sawRepeated = false;
  let repeatedAtFirstDeparture = false;
  const periods = points[0]?.periods;
  if (retained && (!Array.isArray(periods) || periods.length !== depth)) return false;
  for (const point of points) {
    if (!fields(point, retained ? 4 : 3) || Object.hasOwn(point, "periods") !== retained
      || !Number.isSafeInteger(point.stepsBack) || point.stepsBack < 1 || point.stepsBack > depth) return false;
  }

  let after = current;
  let sawSame = false;
  let reductions = 0;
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
            // Every previous return must be from that same joint departure.
            || (remaining && member.leftStepsBack !== depth)
            || member.leftStepsBack <= index + 1 || member.leftStepsBack > depth) return false;
          const laterExit = returned.get(member.accountAlias);
          if (laterExit !== undefined) {
            // We are walking backwards. A second return must occur before
            // the departure already bound to the more recent return.
            if (!repeated || index + 1 <= laterExit) return false;
            sawRepeated = true;
            // The sole candidate must have left with this same payer at
            // the oldest approval, not in an unrelated earlier period.
            if (member.leftStepsBack === depth) repeatedAtFirstDeparture = true;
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
      if (staggered) {
        // The oldest approval must begin the departures. Once a payer
        // returns, the only changes allowed are further original returns.
        if ((index === depth - 1 && before <= after) || (reductions > 0 && before < after)) return false;
        if (before > after) reductions++;
      }
      if (before === after) sawSame = true;
      closing = step.closedAtMs;
    } else {
      const first = leaving[0];
      if (!first || !validDates(first, closing) || !leaving.every((point) => sameDates(first, point))) return false;
      closing = first.closedAtMs;
    }
    after = before;
  }
  if (after !== current + points.length || (staggered && reductions < 2) || (finalRepeat && !repeatedAtFirstDeparture)) return false;
  return rejoined ? returned.size > 0 && repeated === sawRepeated : retained === sawSame;
}
