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
  closingReservedNano?: string;
  closingUnknownNano?: string;
};

export type Budget = {
  periodAdjustments?: Record<string, CurrentPeriodAmounts>;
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
  closedPeriods?: ClosedBudgetPeriod[];
};

export function validNano(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9]\d{0,38})$/.test(value) && BigInt(value) < (1n << 128n);
}

function validReset(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0 && value <= 8_640_000_000_000_000;
}

export function readableBudget(budget: Budget, scopeKey: string): boolean {
  return !!budget && (budget.scopeKey === undefined || budget.scopeKey === scopeKey)
    && [budget.limitNano, budget.settledNano, budget.reservedNano, budget.unknownNano].every(validNano)
    && (budget.resetAtMs == null || validReset(budget.resetAtMs));
}

// Old Core status has no historical-ledger evidence. It is displayable but
// cannot authorize renewal; even an empty history must be explicit.
export function completeBudgetPeriod(budget: Budget, scopeKey: string): boolean {
  return readableBudget(budget, scopeKey) && budget.scopeKey === scopeKey
    && validNano(budget.historicalSettledNano) && validNano(budget.lateSettledCarryNano)
    && typeof budget.previousPeriodUnresolved === "boolean"
    && typeof budget.actorRecoveryRequired === "boolean"
    && typeof budget.renewalReview === "string" && /^[a-f0-9]{64}$/.test(budget.renewalReview)
    && (budget.carryReview === undefined || (typeof budget.carryReview === "string"
      && /^[a-f0-9]{64}$/.test(budget.carryReview) && budget.blocked === true
      && !budget.previousPeriodUnresolved && (budget.reservedNano !== "0" || budget.unknownNano !== "0")))
    && (budget.warned80 === undefined || typeof budget.warned80 === "boolean")
    && Array.isArray(budget.closedPeriods)
    && budget.closedPeriods.length <= 20
    && budget.closedPeriods.every((period) => period && typeof period === "object" && validReset(period.previousResetAtMs)
      && (period.previousWarned80 === undefined || typeof period.previousWarned80 === "boolean")
      && validReset(period.nextResetAtMs) && period.nextResetAtMs > period.previousResetAtMs
      && ((period.closingReservedNano === undefined && period.closingUnknownNano === undefined)
        || (validNano(period.closingReservedNano) && validNano(period.closingUnknownNano)))
      && validNano(period.previousLimitNano) && validNano(period.closingSettledNano) && validNano(period.closingLateCarryNano))
    && continuousHistory(budget.closedPeriods, budget.resetAtMs)
    && consistentAdjustments(budget, budget.closedPeriods);
}

// Legacy pages have no live breakdown. A partial set must never be
// presented as the definitive allocation of the reviewed total.
function consistentAdjustments(budget: Budget, periods: ClosedBudgetPeriod[]) {
  const adjusted = budget.periodAdjustments;
  if (adjusted === undefined) return true;
  if (!adjusted || Array.isArray(adjusted) || typeof adjusted !== "object"
    || Object.keys(adjusted).length !== periods.length) return false;
  let settled = 0n;
  let carried = 0n;
  let reserved = 0n;
  let unknown = 0n;
  for (const { previousResetAtMs } of periods) {
    const current = adjusted[previousResetAtMs];
    if (!current || ![current.settledNano, current.increaseNano, current.creditNano, current.reservedNano,
      current.unknownNano].every(validNano) || BigInt(current.increaseNano) > BigInt(current.settledNano)) return false;
    settled += BigInt(current.settledNano);
    carried += BigInt(current.increaseNano);
    reserved += BigInt(current.reservedNano);
    unknown += BigInt(current.unknownNano);
  }
  const total = BigInt(budget.historicalSettledNano!);
  const late = BigInt(budget.lateSettledCarryNano!);
  return (periods.length === 20 ? settled <= total && carried <= late : settled === total && carried === late)
    && reserved <= BigInt(budget.reservedNano) && unknown <= BigInt(budget.unknownNano)
    && (reserved + unknown === 0n || budget.previousPeriodUnresolved === true);
}

// Core returns the latest 20 records. Only the oldest prefix may be omitted.
function continuousHistory(periods: ClosedBudgetPeriod[], active?: number | null) {
  const ordered = [...periods].sort((a, b) => b.previousResetAtMs - a.previousResetAtMs);
  return ordered.every((period, i) => period.nextResetAtMs === (i === 0 ? active : ordered[i - 1].previousResetAtMs));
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
  return budget.resetAtMs === nextReset && budget.limitNano === limitNano
    && previous.renewalReview !== budget.renewalReview && budget.carryReview === undefined
    && !budget.actorRecoveryRequired && budget.settledNano === "0" && budget.lateSettledCarryNano === "0"
    && budget.reservedNano === previous.reservedNano && budget.unknownNano === previous.unknownNano
    && BigInt(budget.historicalSettledNano!) === BigInt(previous.historicalSettledNano!) + BigInt(previous.settledNano)
    && (!previous.periodAdjustments || budget.periodAdjustments !== undefined)
    && (!budget.periodAdjustments || Object.values(budget.periodAdjustments)
      .every((item) => item.increaseNano === "0" && item.creditNano === "0"))
    && (!current || (current.reservedNano === previous.reservedNano
      && current.unknownNano === previous.unknownNano && current.settledNano === previous.settledNano))
    && budget.closedPeriods!.some((period) => period.previousResetAtMs === previous.resetAtMs && period.nextResetAtMs === nextReset
      && period.previousLimitNano === previous.limitNano && period.closingSettledNano === previous.settledNano
      && period.closingLateCarryNano === previous.lateSettledCarryNano
      && (period.closingReservedNano ?? "0") === previous.reservedNano
      && (period.closingUnknownNano ?? "0") === previous.unknownNano
      && (previous.warned80 === undefined || period.previousWarned80 === previous.warned80));
}

export function usd(nano: string) {
  const digits = nano.padStart(10, "0");
  return (digits.slice(0, -9) + "." + digits.slice(-9)).replace(/\.?0+$/, "");
}
