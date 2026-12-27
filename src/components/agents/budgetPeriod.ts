export type ClosedBudgetPeriod = {
  previousResetAtMs: number;
  nextResetAtMs: number;
  previousLimitNano: string;
  closingSettledNano: string;
  closingLateCarryNano: string;
};

export type Budget = {
  scopeKey?: string;
  blockReason?: string;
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

function validNano(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9]\d{0,38})$/.test(value);
}

function validReset(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0 && value <= 8_640_000_000_000_000;
}

export function readableBudget(budget: Budget, scopeKey: string): boolean {
  return (budget.scopeKey === undefined || budget.scopeKey === scopeKey)
    && [budget.limitNano, budget.settledNano, budget.reservedNano, budget.unknownNano].every(validNano)
    && (budget.resetAtMs == null || validReset(budget.resetAtMs));
}

// Old Core status has no historical-ledger evidence. It is displayable but
// cannot authorize renewal; even an empty history must be explicit.
export function completeBudgetPeriod(budget: Budget, scopeKey: string): boolean {
  return budget.scopeKey === scopeKey && readableBudget(budget, scopeKey)
    && validNano(budget.historicalSettledNano) && validNano(budget.lateSettledCarryNano)
    && typeof budget.previousPeriodUnresolved === "boolean"
    && (budget.actorRecoveryRequired === undefined || typeof budget.actorRecoveryRequired === "boolean")
    && Array.isArray(budget.closedPeriods)
    && budget.closedPeriods.length <= 20
    && budget.closedPeriods.every((period) => period && typeof period === "object" && validReset(period.previousResetAtMs)
      && validReset(period.nextResetAtMs) && period.nextResetAtMs > period.previousResetAtMs
      && validNano(period.previousLimitNano) && validNano(period.closingSettledNano) && validNano(period.closingLateCarryNano));
}

export function matchingRenewal(budget: Budget, scopeKey: string, oldReset: number, nextReset: number, limitNano: string): boolean {
  return completeBudgetPeriod(budget, scopeKey) && budget.resetAtMs === nextReset && budget.limitNano === limitNano
    && budget.closedPeriods!.some((period) => period.previousResetAtMs === oldReset && period.nextResetAtMs === nextReset);
}
