import type { RolloverReceipt } from "../../lib/orchestration/periodRollover";
import { validNano } from "../../lib/orchestration/nanoUsd";
export { validNano };

export type CurrentPeriodAmounts = {
  settledNano: string;
  increaseNano: string;
  creditNano: string;
  reservedNano: string;
  unknownNano: string;
};

export type ClosedBudgetPeriod = {
  previousResetAtMs: number;
  nextResetAtMs: number;
  previousLimitNano: string;
  previousWarned80?: boolean;
  closingSettledNano: string;
  closingLateCarryNano: string;
  closingCreditNano?: string;
  closingReservedNano?: string;
  closingUnknownNano?: string;
};

type HistoryPage = {
  periodAdjustments?: Record<string, CurrentPeriodAmounts>;
  closedPeriods?: ClosedBudgetPeriod[];
  historyRemainder?: { periodCount: number; amounts: CurrentPeriodAmounts };
};

export type HistoryRequest = { scopeKey: string; historyBeforeMs: number; historyReview: string };
export type EarlierHistory = HistoryPage & HistoryRequest;

export type Budget = HistoryPage & {
  restrictedFunding?: { accounts: number; resetAtMs: number; review: string };
  subscriptionBoundaryReview?: string;
  subscriptionRollover?: RolloverReceipt;
  scopeKey?: string;
  blockReason?: string;
  blocked?: boolean;
  carryReview?: string;
  warned80?: boolean;
  renewalReview?: string;
  resetAtMs?: number | null;
  limitNano: string;
  settledNano: string;
  reservedNano: string;
  unknownNano: string;
  historicalSettledNano?: string;
  lateSettledCarryNano?: string;
  previousPeriodUnresolved?: boolean;
  actorRecoveryRequired?: boolean;
};

function validReset(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0 && value <= 8_640_000_000_000_000;
}

export function readableBudget(budget: Budget, scopeKey: string): boolean {
  return !!budget && budget.scopeKey === scopeKey
    && [budget.limitNano, budget.settledNano, budget.reservedNano, budget.unknownNano].every(validNano)
    && (budget.resetAtMs == null || validReset(budget.resetAtMs))
    && (budget.restrictedFunding === undefined || (!!budget.restrictedFunding
      && scopeKey.startsWith("run:") && Object.keys(budget.restrictedFunding).length === 3
      && Number.isSafeInteger(budget.restrictedFunding.accounts) && budget.restrictedFunding.accounts > 0
      && budget.restrictedFunding.accounts <= 7 && validReset(budget.restrictedFunding.resetAtMs)
      && budget.restrictedFunding.resetAtMs === budget.resetAtMs
      && typeof budget.restrictedFunding.review === "string" && /^[a-f0-9]{64}$/.test(budget.restrictedFunding.review)));
}

// Old Core status has no historical-ledger evidence. It is displayable but
// cannot authorize renewal; even an empty history must be explicit.
export function completeBudgetPeriod(budget: Budget, scopeKey: string): boolean {
  return readableBudget(budget, scopeKey)
    && validNano(budget.historicalSettledNano) && validNano(budget.lateSettledCarryNano)
    && typeof budget.previousPeriodUnresolved === "boolean"
    && typeof budget.actorRecoveryRequired === "boolean"
    && typeof budget.renewalReview === "string" && /^[a-f0-9]{64}$/.test(budget.renewalReview)
    && (budget.carryReview === undefined || (typeof budget.carryReview === "string"
      && /^[a-f0-9]{64}$/.test(budget.carryReview) && budget.blocked === true
      && !budget.previousPeriodUnresolved && (budget.reservedNano !== "0" || budget.unknownNano !== "0")))
    && (budget.warned80 === undefined || typeof budget.warned80 === "boolean")
    && validPeriods(budget.closedPeriods, budget.resetAtMs)
    && consistentAdjustments(budget);
}

function validPeriods(periods: HistoryPage["closedPeriods"], end?: number | null): periods is ClosedBudgetPeriod[] {
  return Array.isArray(periods) && periods.length <= 20
    && periods.every((period) => period && typeof period === "object" && validReset(period.previousResetAtMs)
      && (period.previousWarned80 === undefined || typeof period.previousWarned80 === "boolean")
      && validReset(period.nextResetAtMs) && period.nextResetAtMs > period.previousResetAtMs
      && ((period.closingReservedNano === undefined && period.closingUnknownNano === undefined)
        || (validNano(period.closingReservedNano) && validNano(period.closingUnknownNano)))
      && (period.closingCreditNano === undefined || validNano(period.closingCreditNano))
      && validNano(period.previousLimitNano) && validNano(period.closingSettledNano) && validNano(period.closingLateCarryNano))
    && continuousHistory(periods, end);
}

const keys = ["settledNano", "increaseNano", "creditNano", "reservedNano", "unknownNano"] as const;

function validAmounts(row: CurrentPeriodAmounts) {
  return !!row && typeof row === "object" && !Array.isArray(row) && keys.every((k) => validNano(row[k]))
    && BigInt(row.increaseNano) <= BigInt(row.settledNano);
}

// Amounts in a response must account for every period behind this cursor,
// including a tail that may be many pages older than the visible window.
export function pageAmounts(page: HistoryPage) {
  const { periodAdjustments: adjusted, closedPeriods: periods, historyRemainder: tail } = page;
  if (!periods || !adjusted || Array.isArray(adjusted) || typeof adjusted !== "object"
    || Object.keys(adjusted).length !== periods.length) return;
  if (tail !== undefined && (!tail || !Number.isSafeInteger(tail.periodCount)
    || tail.periodCount < 0 || !validAmounts(tail.amounts)
    || (tail.periodCount > 0 && periods.length !== 20)
    || (tail.periodCount === 0 && keys.some((key) => tail.amounts[key] !== "0")))) return;
  const total = { settledNano: 0n, increaseNano: 0n, creditNano: 0n, reservedNano: 0n, unknownNano: 0n };
  if (tail) for (const key of keys) total[key] = BigInt(tail.amounts[key]);
  for (const period of periods) {
    const current = adjusted[period.previousResetAtMs];
    if (!validAmounts(current)) return;
    for (const key of keys) total[key] += BigInt(current[key]);
  }
  if (keys.some((key) => total[key] >= (1n << 128n))) return;
  return total;
}

function consistentAdjustments(budget: Budget) {
  // Legacy pages did not distinguish exactly 20 periods from truncated
  // evidence. Do not approve a rollover over an unaccounted prefix.
  if (budget.closedPeriods!.length === 20 && budget.historyRemainder === undefined) return false;
  if (budget.periodAdjustments === undefined) return budget.historyRemainder === undefined;
  const total = pageAmounts(budget);
  return !!total && total.settledNano === BigInt(budget.historicalSettledNano!)
    && total.increaseNano === BigInt(budget.lateSettledCarryNano!)
    && total.reservedNano <= BigInt(budget.reservedNano) && total.unknownNano <= BigInt(budget.unknownNano)
    && (total.reservedNano + total.unknownNano === 0n || budget.previousPeriodUnresolved === true);
}

export function earlierRequest(budget: Budget, page: HistoryPage): HistoryRequest | undefined {
  if (!budget.scopeKey || !budget.renewalReview || !page.historyRemainder?.periodCount || !page.closedPeriods?.length) return;
  const historyBeforeMs = Math.min(...page.closedPeriods.map((period) => period.previousResetAtMs));
  return { scopeKey: budget.scopeKey, historyBeforeMs, historyReview: budget.renewalReview };
}

export function validEarlierPage(budget: Budget, page: HistoryPage, next: EarlierHistory) {
  const expected = earlierRequest(budget, page);
  const previous = page.historyRemainder;
  if (!expected || !previous || !next || !next.historyRemainder
    || expected.scopeKey !== next.scopeKey || expected.historyBeforeMs !== next.historyBeforeMs
    || expected.historyReview !== next.historyReview || !validPeriods(next.closedPeriods, expected.historyBeforeMs)
    || next.closedPeriods.length !== Math.min(20, previous.periodCount)
    || previous.periodCount - next.closedPeriods.length !== next.historyRemainder.periodCount) return false;
  const total = pageAmounts(next);
  return !!total && keys.every((key) => total[key] === BigInt(previous.amounts[key]));
}

// Each cursor points to one contiguous page ending at the preceding boundary.
function continuousHistory(periods: ClosedBudgetPeriod[], active?: number | null) {
  const ordered = [...periods].sort((a, b) => b.previousResetAtMs - a.previousResetAtMs);
  return ordered.every((period, i) => period.nextResetAtMs === (i === 0 ? active : ordered[i - 1].previousResetAtMs));
}

const closedFields: (keyof ClosedBudgetPeriod)[] = [
  "previousResetAtMs", "nextResetAtMs", "previousLimitNano", "previousWarned80", "closingSettledNano",
  "closingLateCarryNano", "closingCreditNano", "closingReservedNano", "closingUnknownNano",
];
const carried = ["settledNano", "reservedNano", "unknownNano"] as const;

// Renewal resets the correction counters, but cannot move principal or
// holds between older cycles. The twentieth row moves into the remainder.
function retainedPeriods(before: Budget, after: Budget, closed: ClosedBudgetPeriod) {
  const prior = [...before.closedPeriods!].sort((a, b) => b.previousResetAtMs - a.previousResetAtMs);
  const retained = prior.slice(0, 19);
  const displaced = prior[19];
  const tail = after.historyRemainder;
  if (after.closedPeriods!.length !== retained.length + 1 || (before.historyRemainder && !tail)
    || (tail?.periodCount ?? 0) !== (before.historyRemainder?.periodCount ?? 0) + Number(!!displaced)
    || (before.periodAdjustments && !after.periodAdjustments)) return false;

  if (before.periodAdjustments) {
    const credits = pageAmounts(before)!.creditNano.toString();
    if ((before.historyRemainder || credits !== "0" || closed.closingCreditNano !== undefined)
      && closed.closingCreditNano !== credits) return false;
  }
  for (const row of retained) {
    const boundary = row.previousResetAtMs;
    const result = after.closedPeriods!.find((p) => p.previousResetAtMs === boundary);
    if (!result || closedFields.some((key) => result[key] !== row[key])) return false;
    const amounts = before.periodAdjustments?.[boundary];
    if (amounts && !carried.every((key) => amounts[key] === after.periodAdjustments?.[boundary]?.[key])) return false;
  }
  if (!tail) return true;
  const last = displaced && before.periodAdjustments?.[displaced.previousResetAtMs];
  return tail.amounts.creditNano === "0" && tail.amounts.increaseNano === "0"
    && carried.every((key) => BigInt(tail.amounts[key])
      === BigInt(before.historyRemainder?.amounts[key] ?? "0") + BigInt(last?.[key] ?? "0"));
}

export function matchingRenewal(budget: Budget, scopeKey: string, previous: Budget, nextReset: number, limitNano: string): boolean {
  if (!completeBudgetPeriod(previous, scopeKey) || !completeBudgetPeriod(budget, scopeKey)) return false;
  const carry = !!previous.carryReview;
  const holds = BigInt(previous.reservedNano) + BigInt(previous.unknownNano);
  const limit = BigInt(budget.limitNano);
  if (carry) {
    if (!budget.previousPeriodUnresolved || !budget.blocked || budget.blockReason !== "orch.error.budgetPreviousPeriodUnresolved"
      || budget.warned80 !== (holds >= limit - limit / 5n)) return false;
  } else if (holds !== 0n || previous.previousPeriodUnresolved || previous.actorRecoveryRequired
    || budget.previousPeriodUnresolved || budget.warned80 === true) return false;

  const current = budget.periodAdjustments?.[String(previous.resetAtMs)];
  const closed = budget.closedPeriods!.find((period) => period.previousResetAtMs === previous.resetAtMs);
  if (!closed || !retainedPeriods(previous, budget, closed)) return false;
  return budget.resetAtMs === nextReset && budget.limitNano === limitNano
    && previous.renewalReview !== budget.renewalReview && budget.carryReview === undefined
    && !budget.actorRecoveryRequired && budget.settledNano === "0" && budget.lateSettledCarryNano === "0"
    && budget.reservedNano === previous.reservedNano && budget.unknownNano === previous.unknownNano
    && BigInt(budget.historicalSettledNano!) === BigInt(previous.historicalSettledNano!) + BigInt(previous.settledNano)
    && (!budget.periodAdjustments || Object.values(budget.periodAdjustments)
      .every((item) => item.increaseNano === "0" && item.creditNano === "0"))
    && (!current || (current.reservedNano === previous.reservedNano
      && current.unknownNano === previous.unknownNano && current.settledNano === previous.settledNano))
    && closed.nextResetAtMs === nextReset && closed.previousLimitNano === previous.limitNano
    && closed.closingSettledNano === previous.settledNano && closed.closingLateCarryNano === previous.lateSettledCarryNano
    && (closed.closingReservedNano ?? "0") === previous.reservedNano
    && (closed.closingUnknownNano ?? "0") === previous.unknownNano
    && (previous.warned80 === undefined || closed.previousWarned80 === previous.warned80);
}

export function usd(nano: string) {
  const digits = nano.padStart(10, "0");
  return (digits.slice(0, -9) + "." + digits.slice(-9)).replace(/\.?0+$/, "");
}

export function localReset(text: string) {
  if (!/^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}$/.test(text)) return NaN;
  const parsed = new Date(text);
  if (!Number.isSafeInteger(parsed.getTime())) return NaN;
  const offset = parsed.getTimezoneOffset() * 60000;
  const wall = new Date(parsed.getTime() - offset).toISOString().slice(0, 16);
  // Do not normalize a nonexistent spring-forward minute or silently choose
  // one of two occurrences of a repeated wall time.
  if (wall !== text) return NaN;
  for (const delta of [-86400000, 86400000]) {
    const alternative = new Date(parsed.getTime() + delta).getTimezoneOffset() * 60000;
    if (alternative !== offset && new Date(parsed.getTime() + alternative - offset).getTimezoneOffset() * 60000 === alternative) return NaN;
  }
  return parsed.getTime();
}
