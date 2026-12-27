// Explicit browser-only Run Tools fixture. The normal preview denies budget
// commands; this in-memory path cannot debit, dispatch or contact a provider.
const scopeKey = "run:run-billing-1";
const expiredAt = Date.UTC(2020, 0, 1);

const triggerScopeKey = "trigger:cron-run-billing-1";
const archivedScopeKey = "trigger:cron-archived-history";
let archivedEnabled = true;
let legacyReviewed = false;
let legacyEnabled = true;

function seedBudget(target = scopeKey) {
  return {
    scopeKey: target,
    resetAtMs: expiredAt,
    limitNano: "2000000000",
    settledNano: "1000000000",
    reservedNano: "0",
    unknownNano: "0",
    historicalSettledNano: "1500000000",
    lateSettledCarryNano: "500000000",
    previousPeriodUnresolved: false,
    actorRecoveryRequired: false,
    blocked: true,
    blockReason: "orch.error.budgetResetRequired" as string | undefined,
    closedPeriods: [{ previousResetAtMs: Date.UTC(2019, 0, 1), nextResetAtMs: expiredAt,
      previousLimitNano: "2000000000", closingSettledNano: "1000000000", closingLateCarryNano: "0" }],
  };
}

function seedBudgets() {
  return new Map([[scopeKey, seedBudget()], [triggerScopeKey, seedBudget(triggerScopeKey)],
    [archivedScopeKey, { ...seedBudget(archivedScopeKey), resetAtMs: Date.UTC(2099, 0, 1), blocked: false, blockReason: undefined }]]);
}
let budgets = seedBudgets();

export function resetBudgetRenewalFixture() {
  budgets = seedBudgets(); archivedEnabled = true; legacyReviewed = false; legacyEnabled = true;
}

export function budgetRenewalFixtureActive() {
  return new URLSearchParams(window.location.search).get("fleetFixture") === "budget-renewal";
}

export function handleAutomationFixture(command: string, params: Record<string, unknown>, requestId: string) {
  if (!budgetRenewalFixtureActive()) return undefined;
  if (command === "trigger.list") return { ok: true, requestId, result: { triggers: [
    { id: "cron-run-billing-1", kind: "cron", projectId: "billing-api", timezone: "UTC", schedule: "0 9 * * *", objective: "Current recurring work", enabled: true, budgetScopeKey: triggerScopeKey, blockedReason: null, credentialRequirementPending: false, credentialReviewRequired: false },
    { id: "cron-archived-history", kind: "cron", projectId: "retired-project", timezone: "UTC", schedule: "0 8 * * *", objective: "Archived origin", enabled: archivedEnabled, budgetScopeKey: archivedScopeKey, blockedReason: null, credentialRequirementPending: false, credentialReviewRequired: false },
    { id: "cron-legacy-credential", kind: "cron", projectId: "legacy-project", timezone: "UTC", schedule: "0 8 * * *", objective: "Older registration", enabled: legacyEnabled, budgetScopeKey: null, blockedReason: null, credentialRequirementPending: !legacyReviewed, credentialReviewRequired: !legacyReviewed },
  ] } };
  if (command === "trigger.register" && params.id === "cron-legacy-credential" && params.confirmNoCredentialRequired === true && Object.keys(params).length === 2 && !legacyReviewed) {
    legacyReviewed = true; legacyEnabled = false;
    return { ok: true, requestId, result: {triggerId: params.id, enabled: false, credentialReady: true} };
  }
  if (command === "trigger.register" && params.id === "cron-legacy-credential" && typeof params.enabled === "boolean" && Object.keys(params).length === 2) {
    legacyEnabled = params.enabled; return {ok: true, requestId, result: {triggerId: params.id, enabled: legacyEnabled}};
  }
  if (command === "trigger.register" && params.id === "cron-archived-history" && typeof params.enabled === "boolean" && Object.keys(params).length === 2) {
    archivedEnabled = params.enabled;
    return { ok: true, requestId, result: { triggerId: params.id, enabled: archivedEnabled } };
  }
  return undefined;
}

export function handleBudgetRenewalFixture(command: string, params: Record<string, unknown>, requestId: string) {
  if (!budgetRenewalFixtureActive() || (command !== "budget.status" && command !== "budget.set")) return undefined;
  const rejected = (messageKey: string) => ({ ok: false, requestId,
    error: { code: "INVALID_INPUT", retryable: false, messageKey } });
  if (typeof params.scopeKey !== "string") return rejected("orch.error.previewOnly");
  const budget = budgets.get(params.scopeKey);
  if (!budget) return rejected("orch.error.previewOnly");
  if (command === "budget.status") return { ok: true, requestId, result: structuredClone(budget) };

  // Model only the explicit renewal wire, not ordinary policy writes or any
  // provider behavior. Preserve the fixture ledger on every rejected receipt.
  const { renewExpectedResetAtMs, resetAtMs, limitNano } = params;
  if (params.scopeKey === archivedScopeKey && Object.keys(params).length === 2 && typeof limitNano === "string" && /^[1-9]\d{0,17}$/.test(limitNano) && budget.resetAtMs > Date.now()) {
    budgets.set(archivedScopeKey, { ...budget, limitNano });
    return { ok: true, requestId, result: { scopeKey: archivedScopeKey, limitNano } };
  }
  if (Object.keys(params).length !== 4 || renewExpectedResetAtMs !== budget.resetAtMs || budget.resetAtMs > Date.now()
    || typeof resetAtMs !== "number" || !Number.isSafeInteger(resetAtMs) || resetAtMs <= Date.now()
    || typeof limitNano !== "string" || !/^[1-9]\d{0,17}$/.test(limitNano)
    || budget.previousPeriodUnresolved || budget.reservedNano !== "0" || budget.unknownNano !== "0") {
    return rejected("orch.error.budgetResetRequired");
  }
  const closedPeriod = { previousResetAtMs: budget.resetAtMs, nextResetAtMs: resetAtMs,
    previousLimitNano: budget.limitNano, closingSettledNano: budget.settledNano, closingLateCarryNano: budget.lateSettledCarryNano };
  const renewed = { ...budget, resetAtMs, limitNano, settledNano: "0", lateSettledCarryNano: "0",
    historicalSettledNano: (BigInt(budget.historicalSettledNano) + BigInt(budget.settledNano)).toString(),
    blocked: false, blockReason: undefined, closedPeriods: [closedPeriod, ...budget.closedPeriods] };
  budgets.set(params.scopeKey, renewed);
  return { ok: true, requestId, result: structuredClone(renewed) };
}
