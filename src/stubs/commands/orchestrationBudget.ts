import { independentFixture, independentMode, resetIndependentExample, restrictedFixture, groupSize } from "./orchestrationIndependent";
import type { LocalTerms } from "../../lib/orchestration/periodRollover";
import { confirmLocal, localExample, localMode, localScopes, localWindows } from "./orchestrationLocalPeriod";
import { projectBudgetHistory } from "./orchestrationBudgetHistory";
import { resetWebhookFixture, webhookFixture } from "./orchestrationWebhook";

// Explicit browser-only Run Tools fixture. The normal preview denies budget
// commands; this in-memory path cannot debit, dispatch or contact a provider.
const scopeKey = "run:run-billing-1";
const compositeKey = "acct:demo|src:codex|env:local|run:*|reset:1546300800000";
const accountKey = compositeKey.replace("run:*", "run:run-billing-1");
const accountPeriod = () => new URLSearchParams(window.location.search).get("accountPeriod");
const expiredAt = Date.UTC(2020, 0, 1);

const triggerScopeKey = "trigger:cron-run-billing-1";
const archivedScopeKey = "trigger:cron-archived-history";
const retiredScope = "trigger:cron-archived-signed";
const webhookScope = "trigger:release-hook";
let archivedEnabled = true;
let legacyReviewed = false;
let legacyEnabled = true;

function seedBudget(target = scopeKey) {
  const carry = typeof window !== "undefined" && target !== archivedScopeKey
    && new URLSearchParams(window.location.search).get("pendingTurns") === "1";
  return {
    scopeKey: target,
    renewalReview: (target === scopeKey ? "1" : target === compositeKey ? "2" : target === accountKey ? "9" : target === triggerScopeKey ? "3"
      : target === retiredScope ? "7" : target === webhookScope ? "8" : "4").repeat(64),
    resetAtMs: expiredAt,
    ...(typeof window !== "undefined" && target === scopeKey && new URLSearchParams(window.location.search).has("continuation")
      ? { restrictedFunding: { accounts: new URLSearchParams(location.search).get("continuation") === "group"
        ? groupSize() : 1,
        resetAtMs: expiredAt, review: "6".repeat(64) } } : {}),
    limitNano: "2000000000",
    warned80: true,
    settledNano: "1000000000",
    reservedNano: carry ? "1250000000" : "0",
    unknownNano: carry ? "500000000" : "0",
    carryReview: carry ? "b".repeat(64) : undefined,
    historicalSettledNano: "1500000000",
    lateSettledCarryNano: "500000000",
    previousPeriodUnresolved: false,
    actorRecoveryRequired: carry,
    blocked: true,
    blockReason: (carry ? "orch.error.budgetActorRecoveryRequired" : "orch.error.budgetResetRequired") as string | undefined,
    closedPeriods: [{ previousWarned80: true, previousResetAtMs: Date.UTC(2019, 0, 1), nextResetAtMs: target === archivedScopeKey ? Date.UTC(2099, 0, 1) : expiredAt,
      previousLimitNano: "2000000000", closingSettledNano: "1000000000", closingLateCarryNano: "0" }],
    periodAdjustments: { [Date.UTC(2019, 0, 1)]: { settledNano: "1500000000", increaseNano: "500000000",
      creditNano: "0", reservedNano: "0", unknownNano: "0" } },
  };
}

function seedBudgets() {
  return new Map([[scopeKey, seedBudget()], [compositeKey, seedBudget(compositeKey)], [triggerScopeKey, seedBudget(triggerScopeKey)],
    [accountKey, seedBudget(accountKey)], [retiredScope, seedBudget(retiredScope)], [webhookScope, seedBudget(webhookScope)],
    [archivedScopeKey, { ...seedBudget(archivedScopeKey), resetAtMs: Date.UTC(2099, 0, 1), blocked: false, blockReason: undefined }]]);
}
let budgets = seedBudgets();
const damagedReceipts = new Set<string>();
function damageOnce(action: string) {
  if (new URLSearchParams(window.location.search).get("budgetReceipts") !== "mixed"
    || damagedReceipts.has(action)) return false;
  damagedReceipts.add(action);
  return true;
}

export function resetBudgetRenewalFixture() {
  resetWebhookFixture();
  damagedReceipts.clear();
  scan = undefined;
  localTerms = undefined;
  localStale = false;
  windowScan = undefined;
  resetIndependentExample();
  invalidWindowShown = false;
  budgets = seedBudgets(); archivedEnabled = true; legacyReviewed = false; legacyEnabled = true;
}

export function budgetRenewalFixtureActive() {
  return new URLSearchParams(window.location.search).get("fleetFixture") === "budget-renewal";
}

const sampleEnd = Date.UTC(2099, 0, 1) + 987;
const sampleReview = "f".repeat(64);
const signedCycle = () => new URLSearchParams(window.location.search).get("signedCycle");
const sharedReview = (scope: string) => (scope === scopeKey ? "d" : "e").repeat(64);
const accounts = [
  { accountAlias: "1111111111111111", planId: "monthly", currency: "USD", turns: 1, previousRevision: "3", revision: "5" },
  { accountAlias: "eeeeeeeeeeeeeeee", planId: "studio", currency: "EUR", turns: 2, previousRevision: "7", revision: "11" },
];

const schedules = [
  { id: "cron-run-billing-1", kind: "cron", projectId: "billing-api", coverage: { occurrences: 1, turns: 2 }, review: "9".repeat(64) },
  { id: "cron-archived-signed", kind: "cron", projectId: "retired-project", coverage: { occurrences: 2, turns: 2 }, review: "a".repeat(64) },
  { id: "release-hook", kind: "webhook", projectId: "billing-api", coverage: { occurrences: 2, turns: 3 }, review: "c".repeat(64) },
];

function matchSchedule(scope: unknown, value: unknown) {
  if ((!bulk() && signedCycle() !== "trigger") || !value || typeof value !== "object" || Object.keys(value).length !== 3) return;
  const trigger = value as Record<string, unknown>;
  return schedules.find((s) => scope === "trigger:" + s.id && trigger.id === s.id
    && trigger.kind === s.kind && trigger.projectId === s.projectId);
}

type Scan = {
  separateSources?: true;
  localPeriod?: true;
  accountScope?: true;
  allRuns?: true;
  allProjects?: true;
  allRotations?: true;
  includeIdleWindows?: true;
  includeSharedCycles?: true;
  ticket: string;
  checked: number;
  turns: number;
  expiresAtMs: number;
  scopeKey: string;
  renewalReview: string;
  target: Record<string, unknown>;
};
let scan: Scan | undefined;
let localTerms: LocalTerms | undefined;
let localStale = false;
const sources = () => signedCycle() === "sources" || signedCycle() === "sources-mismatch";
const bulk = () => sources() || signedCycle() === "bulk" || signedCycle() === "bulk-limit";
const sampleGroup = [{ ...accounts[0], turns: 61 }, { ...accounts[1], turns: 70 }];
const bulkReview = (scope: string) => (scope === scopeKey ? "7" : "8").repeat(64);

// Read-only window comparisons are intentionally disjoint from scan, the
// in-memory date approval fixture above. No comparison ID can renew a plan.
let windowScan: (Scan & { resetAtMs: number; limit: number }) | undefined;
let invalidWindowShown = false;

function windowRows(state: Scan) {
  const trigger = state.scopeKey !== scopeKey;
  const aligned = signedCycle() === "sources";
  const one = {
    provider: "claude-code", issuerAlias: "a".repeat(16), accountAlias: accounts[0].accountAlias,
    planId: "monthly", currency: "USD", revision: "3", turns: trigger ? 61 : 1, held: 0, unmatched: 0, newer: 0, afterReset: 0,
    startMs: aligned ? Date.UTC(2019, 0, 1) : Date.UTC(2019, 11, 1), endMs: aligned ? expiredAt : Date.UTC(2019, 11, 25),
    observedAtMs: aligned ? expiredAt - 60000 : Date.UTC(2019, 11, 24),
    grossNano: "1500000000", discountNano: "125000000", netNano: "1000000000",
    throughReportNano: "375000000", afterReportNano: "0",
    usedNano: "500000000", remainingNano: "100000000", grantedNano: "600000000",
    comparison: "reportHigher", differenceNano: "125000000",
  };
  const held = new URLSearchParams(window.location.search).get("pendingTurns") === "1" ? 1 : 0;
  const later = {
    ...one, startMs: one.endMs, endMs: Date.UTC(2020, 0, 25), observedAtMs: Date.UTC(2020, 0, 2),
    revision: "1", turns: 1, held, newer: 1, afterReset: 1,
    grossNano: "750000000", discountNano: "0", netNano: "250000000",
    throughReportNano: "0", afterReportNano: "500000000", usedNano: "0",
    remainingNano: "1000000000", grantedNano: "1000000000", comparison: "equal", differenceNano: "0",
  };
  const other = {
    ...one, issuerAlias: "b".repeat(16), accountAlias: accounts[1].accountAlias,
    provider: trigger ? "claude-code" : "codex", currency: "EUR", planId: "studio",
    turns: state.turns - one.turns - Number(!aligned), held, revision: "7",
    startMs: aligned ? one.startMs : Date.UTC(2019, 11, 9),
    endMs: aligned ? expiredAt : Date.UTC(2020, 0, 9), observedAtMs: expiredAt - 30000,
    grossNano: "2000000000", discountNano: "250000000", netNano: "1249999999",
    throughReportNano: "500000001", usedNano: "500000000", remainingNano: "500000001", grantedNano: "1000000001",
    comparison: "scopeHigher", differenceNano: "1",
  };
  return { accounts: 2, occurrences: trigger ? 21 : null, windows: aligned ? [one, other] : [one, later, other] };
}

export function restrictedExample(operation: Record<string, unknown>) {
  if (!budgetRenewalFixtureActive() || !sources() || !accountPeriod() || !localMode()) throw new Error();
  return restrictedFixture(operation, budgets.get(scopeKey)!, budgets.get(accountKey)!);
}

export function independentExample(operation: Record<string, unknown>) {
  if (!budgetRenewalFixtureActive() || !sources() || !accountPeriod() || !localMode()) throw new Error();
  return independentFixture(operation, budgets.get(scopeKey)!, budgets.get(accountKey)!);
}

export function periodWindowExample(operation: Record<string, unknown>) {
  const mode = new URLSearchParams(window.location.search).get("periodWindows");
  if (!budgetRenewalFixtureActive() || !sources() || !mode) throw new Error();
  if (operation.type === "begin") {
    const key = String(operation.scopeKey);
    const current = budgets.get(key);
    const target = operation.target as Record<string, unknown>;
    if (!current || current.resetAtMs !== expiredAt || operation.renewalReview !== current.renewalReview
      || Object.keys(target).length !== 1 || (key === scopeKey ? target.runId !== "run-billing-1"
        : !matchSchedule(key, target.trigger))) throw new Error();
    const header = { scopeKey: key, target, renewalReview: current.renewalReview, resetAtMs: expiredAt, limit: 1024 };
    if (mode === "limit") return { ...header, status: "limit", turns: 1025 };
    windowScan = { ...header, turns: key === scopeKey ? 3 : 133, checked: 0, ticket: crypto.randomUUID(), expiresAtMs: Date.now() + 300000 };
    return { ...windowScan, status: "scanning" };
  }
  const state = windowScan;
  if (!state || state.ticket !== operation.ticket || state.expiresAtMs <= Date.now()) throw new Error();
  if (operation.type === "cancel") {
    windowScan = undefined;
    return { status: "cancelled", ticket: operation.ticket };
  }
  if (operation.type !== "advance" || state.checked !== operation.checked) throw new Error();
  state.checked = Math.min(state.checked + 16, state.turns);
  if (state.checked < state.turns) return { ...state, status: "scanning" };
  windowScan = undefined;
  if (mode === "absent") {
    return { status: "absent", scopeKey: state.scopeKey, target: state.target,
      renewalReview: state.renewalReview, resetAtMs: expiredAt, turns: state.turns, limit: 1024 };
  }
  const comparison = localMode() ? localWindows(state) : windowRows(state);
  if (mode === "stale" && !invalidWindowShown) {
    invalidWindowShown = true;
    comparison.windows[0].differenceNano = "0";
  }
  return { ...state, status: "compared", comparison };
}

function sourceExample(current: Scan) {
  const direct = current.scopeKey === scopeKey;
  const dates = { previousStartMs: Date.UTC(2019, 0, 1), startMs: expiredAt, endMs: sampleEnd };
  const key = current.ticket.replaceAll("-", "");
  return {
    ...dates, review: key.repeat(2),
    ...(!direct ? { coverage: { occurrences: 21, turns: current.turns } } : {}),
    sources: [
      { ...accounts[0], ...dates, provider: "claude-code", issuerAlias: "a".repeat(16),
        reported: { previousObservedAtMs: expiredAt - 60000, observedAtMs: expiredAt + 120000,
          previousRemainingNano: "100000000", remainingNano: "2300000000" },
        turns: direct ? 1 : 61, review: key + "1".repeat(32) },
      { ...accounts[1], ...dates, provider: direct ? "codex" : "claude-code", issuerAlias: "b".repeat(16),
        reported: { previousObservedAtMs: expiredAt - 30000, observedAtMs: expiredAt + 240000,
          previousRemainingNano: "500000001", remainingNano: "1900000000" },
        turns: direct ? 2 : 72, review: key + "2".repeat(32) },
    ],
  };
}

export function periodExample(operation: Record<string, unknown>) {
  if (!budgetRenewalFixtureActive() || !bulk()) throw new Error();
  const { multiple, changed, together, idle, split, rotations, projects, shared, account } = localScopes(operation, accountPeriod());
  if (account || operation.type === "begin" || (sources() && operation.type === "beginSources")
    || (sources() && localMode() && operation.type === "beginLocal")) {
    const key = String(operation.scopeKey);
    const current = budgets.get(key);
    const target = operation.target as Record<string, unknown>;
    if (!current || current.resetAtMs !== expiredAt || operation.renewalReview !== current.renewalReview
      || account !== (key === (shared ? compositeKey : accountKey))
      || Object.keys(target).length !== 1 || (account || key === scopeKey ? target.runId !== "run-billing-1"
        : !matchSchedule(key, target.trigger))) throw new Error();
    scan = undefined;
    localTerms = undefined;
    const header = { scopeKey: key, target, renewalReview: current.renewalReview };
    if (account || operation.type === "beginLocal") {
      const terms = operation.terms as LocalTerms;
      if (!terms || terms.expectedResetAtMs !== expiredAt || terms.carryReview !== current.carryReview
        || typeof terms.limitNano !== "string" || !/^[1-9]\d{0,17}$/.test(terms.limitNano)
        || terms.resetAtMs <= Date.now() || terms.resetAtMs > Date.UTC(2099, 0, 1)) throw new Error();
      localTerms = structuredClone(terms);
      const count = accountPeriod()?.endsWith("bulk") ? 130 : shared || terms.carryReview ? 3 : 1;
      scan = { ...header, ...(account ? { accountScope: true as const } : {}), ...(shared ? { allRuns: true as const } : {}),
        ...(projects ? { allProjects: true as const } : {}), ...(rotations ? { allRotations: true as const } : {}),
        ...(idle ? { includeIdleWindows: true as const } : {}),
        ...(split ? { includeSharedCycles: true as const } : {}),
        turns: account ? count : key === scopeKey ? 3 : 133, localPeriod: true,
        ticket: crypto.randomUUID(), checked: 0, expiresAtMs: Date.now() + 300000 };
      return { ...scan, status: "scanning", limit: 1024 };
    }
    if (sources()) {
      const turns = key === scopeKey ? 3 : 133;
      if (operation.type === "begin" && turns <= 128) return { ...header, turns, status: "standard", limit: 1024 };
      scan = { ...header, turns, ticket: crypto.randomUUID(), checked: 0, expiresAtMs: Date.now() + 300000,
        ...(operation.type === "beginSources" ? { separateSources: true as const } : {}) };
      return { ...scan, status: "scanning", limit: 1024 };
    }
    if (signedCycle() === "bulk-limit") {
      return key === scopeKey ? { ...header, status: "limit", turns: 1025, limit: 1024 }
        : { ...header, status: "standard", turns: 2, limit: 1024 };
    }
    scan = { ...header, turns: key === scopeKey ? 131 : 133, ticket: crypto.randomUUID(), checked: 0, expiresAtMs: Date.now() + 300000 };
    return { ...scan, status: "scanning", limit: 1024 };
  }
  if (!scan || operation.ticket !== scan.ticket) throw new Error();
  if (operation.type === "cancel") {
    scan = undefined;
    return { status: "cancelled", ticket: operation.ticket };
  }
  if (operation.type !== "advance" || operation.checked !== scan.checked
    || scan.checked >= scan.turns || scan.expiresAtMs <= Date.now()) throw new Error();
  scan.checked = Math.min(scan.turns, scan.checked + 16);
  if (scan.checked < scan.turns) return { ...scan, status: "scanning", limit: 1024 };
  if (scan.localPeriod && localTerms) {
    if (scan.allRotations && ((together && !scan.includeSharedCycles)
      || (new URLSearchParams(location.search).has("fleetIdle") && !scan.includeIdleWindows))) {
      const { scopeKey, target, renewalReview, turns, includeIdleWindows: scanIdle, includeSharedCycles: scanShared } = scan;
      scan = undefined;
      return { scopeKey, target, renewalReview, turns, localPeriod: true, allRuns: true,
        ...(scanIdle ? { includeIdleWindows: true } : {}), ...(scanShared ? { includeSharedCycles: true } : {}),
        accountScope: true, allProjects: true, allRotations: true, status: "absent", limit: 1024 };
    }
    if (changed && scan.allProjects && !scan.allRotations) {
      const { scopeKey, target, renewalReview, turns } = scan;
      scan = undefined;
      return { scopeKey, target, renewalReview, turns, localPeriod: true, allRuns: true,
        accountScope: true, allProjects: true, status: "absent", limit: 1024 };
    }
    if (multiple && scan.allRuns && !scan.allProjects) {
      const { scopeKey, target, renewalReview, turns } = scan;
      scan = undefined;
      return { scopeKey, target, renewalReview, turns, localPeriod: true, allRuns: true,
        accountScope: true, status: "absent", limit: 1024 };
    }
    const boundary = localExample(scan, localTerms);
    if (scan.includeIdleWindows && boundary.logins && new URLSearchParams(window.location.search).get("idleClaims") === "missing") {
      Reflect.deleteProperty(boundary.logins[1], "otherClaims");
    }
    if (localMode() === "stale" && !localStale) {
      localStale = true;
      if (boundary.cycleReviews) boundary.cycleReviews[0].portions[1].firstRevision = "5";
      else if (boundary.logins) boundary.logins[1].activatedAtMs = boundary.logins[0].expiresAtMs - 1;
      else boundary.accounts[0].reports[1].startMs++;
    }
    return { ...scan, status: "ready", limit: 1024, boundary };
  }
  if (sources()) {
    if (!scan.separateSources || signedCycle() === "sources-mismatch") {
      const { scopeKey: key, target, turns, renewalReview, separateSources } = scan;
      scan = undefined;
      return { scopeKey: key, target, turns, renewalReview, status: "absent", limit: 1024,
        ...(separateSources ? { separateSources } : {}) };
    }
    return { ...scan, status: "ready", limit: 1024, boundary: sourceExample(scan) };
  }
  const source = scan.scopeKey === scopeKey ? { accounts: structuredClone(sampleGroup) } : {
    accountAlias: "1234567890abcdef", planId: "example-plan", previousRevision: "2", revision: "1",
    coverage: { occurrences: 21, turns: scan.turns },
  };
  return {
    ...scan, status: "ready", limit: 1024, boundary: { ...source,
      provider: "codex", previousStartMs: Date.UTC(2019, 0, 1), startMs: expiredAt, endMs: sampleEnd,
      review: bulkReview(scan.scopeKey),
    },
  };
}

function acceptScan(scope: string, signed: Record<string, unknown>) {
  if (!scan || scan.localPeriod || scan.scopeKey !== scope || scan.checked !== scan.turns || scan.expiresAtMs <= Date.now()) return false;
  const { ticket, turns, target } = scan;
  const source = scan.separateSources && sourceExample(scan);
  scan = undefined;
  const batch = signed.batch as Record<string, unknown> | undefined;
  if (!batch || Object.keys(batch).length !== 2 || batch.ticket !== ticket || batch.turns !== turns
    || signed.review !== (source ? source.review : bulkReview(scope)) || signed.confirmed !== true) return false;
  if (source) {
    const expected = source.sources.map(({ reported: _displayOnly, ...row }) => ({ ...row, confirmed: true }));
    if (JSON.stringify(signed.sourceConsents) !== JSON.stringify(expected)) return false;
    return scope === scopeKey ? Object.keys(signed).length === 5 && signed.runId === target.runId
      : Object.keys(signed).length === 6 && JSON.stringify(signed.trigger) === JSON.stringify(target.trigger)
        && JSON.stringify(signed.coverage) === JSON.stringify(source.coverage);
  }
  return scope === scopeKey ? Object.keys(signed).length === 5 && signed.runId === target.runId
    && JSON.stringify(signed.accounts) === JSON.stringify(sampleGroup)
    : Object.keys(signed).length === 5 && JSON.stringify(signed.trigger) === JSON.stringify(target.trigger)
      && JSON.stringify(signed.coverage) === JSON.stringify({ occurrences: 21, turns });
}

function triggerCycle(action: Record<string, unknown>) {
  const record = matchSchedule(action.scopeKey, action.trigger);
  const budget = budgets.get(String(action.scopeKey));
  if (!budgetRenewalFixtureActive() || !record || !budget || "runId" in action
    || action.renewalReview !== budget.renewalReview || budget.resetAtMs !== expiredAt) throw new Error();
  const source = record.kind === "webhook" ? { accounts: structuredClone(accounts) }
    : { accountAlias: "1234567890abcdef", planId: "example-plan", previousRevision: "2", revision: "1" };
  return {
    status: "triggerBoundary", trigger: action.trigger, scopeKey: action.scopeKey, renewalReview: action.renewalReview,
    boundary: sources() || ("accounts" in source && action.includeAccounts !== true) ? null : {
      ...source, provider: "codex", previousStartMs: Date.UTC(2019, 0, 1), startMs: expiredAt, endMs: sampleEnd,
      coverage: { ...record.coverage }, review: record.review,
    },
  };
}

function cycleFor(action: Record<string, unknown>) {
  const dates = { provider: "codex", previousStartMs: Date.UTC(2019, 0, 1), startMs: expiredAt, endMs: sampleEnd };
  if (signedCycle() === "group") {
    if (action.includeAccounts !== true || (action.scopeKey !== scopeKey && action.scopeKey !== triggerScopeKey)) return null;
    return { ...dates, accounts: structuredClone(accounts), review: sharedReview(action.scopeKey) };
  }
  return sources() || signedCycle() === "absent" ? null : {
    ...dates, accountAlias: "1234567890abcdef", planId: "example-plan",
    previousRevision: "2", revision: "1", review: sampleReview,
  };
}

export function cycleExample(action: Record<string, unknown>) {
  if (action.type === "triggerBoundary") return triggerCycle(action);
  const index = action.scopeKey === scopeKey ? "1" : action.scopeKey === compositeKey ? "2"
    : accountPeriod() && action.scopeKey === accountKey ? "9"
    : action.scopeKey === triggerScopeKey ? "3" : undefined;
  if (!budgetRenewalFixtureActive() || !signedCycle() || action.runId !== "run-billing-1" || !index
    || action.renewalReview !== index.repeat(64)) throw new Error();
  return {
    status: "boundary", runId: action.runId, scopeKey: action.scopeKey, renewalReview: action.renewalReview,
    boundary: cycleFor(action),
  };
}

export function handleAutomationFixture(command: string, params: Record<string, unknown>, requestId: string) {
  if (new URLSearchParams(window.location.search).get("fleetFixture") === "webhook-receipts") {
    return webhookFixture(command, params, requestId);
  }
  if (!budgetRenewalFixtureActive()) return undefined;
  if (command === "trigger.list") return { ok: true, requestId, result: { triggers: [
    { id: "cron-run-billing-1", kind: "cron", projectId: "billing-api", timezone: "UTC", schedule: "0 9 * * *", objective: "Current recurring work", enabled: true, budgetScopeKey: triggerScopeKey, blockedReason: null, credentialRequirementPending: false, credentialReviewRequired: false },
    ...(sources() || signedCycle() === "trigger" ? schedules.slice(1).map(({ id, kind, projectId }) => ({
      id, kind, projectId, timezone: "UTC", schedule: kind === "cron" ? "0 9 * * *" : "webhook",
      objective: kind === "cron" ? "Archived origin with invoices" : "Inbound release check",
      enabled: kind === "cron", budgetScopeKey: "trigger:" + id, blockedReason: null, credentialRequirementPending: false,
      credentialReviewRequired: false,
    })) : []),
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
  if (command === "budget.status" && params.compositeForRun === "run-billing-1") {
    const scopes = accountPeriod() && independentMode() && independentMode() !== "duplicate" ? [accountKey]
      : accountPeriod() ? [compositeKey, accountKey] : [compositeKey];
    const result = { runId: params.compositeForRun, scopes, more: false };
    if (damageOnce("policies")) return { ...rejected("orch.error.invalidBudget"), ok: true, result };
    return { ok: true, requestId, result };
  }
  if (typeof params.scopeKey !== "string") return rejected("orch.error.previewOnly");
  if (params.scopeKey === accountKey && !accountPeriod()) return rejected("orch.error.previewOnly");
  const budget = budgets.get(params.scopeKey);
  if (!budget) return rejected("orch.error.previewOnly");
  if (command === "budget.status") {
    const result = projectBudgetHistory(structuredClone(budget), params);
    if (!result) return rejected("orch.error.budgetClosingChanged");
    if (params.scopeKey === scopeKey && budget.renewalReview === "1".repeat(64)
      && new URLSearchParams(window.location.search).get("closingCorrection") === "1") {
      budgets.set(scopeKey, { ...budget, historicalSettledNano: "1750000000", lateSettledCarryNano: "750000000",
        periodAdjustments: { [Date.UTC(2019, 0, 1)]: { ...budget.periodAdjustments[Date.UTC(2019, 0, 1)],
          settledNano: "1750000000", increaseNano: "750000000" } },
        renewalReview: "5".repeat(64) });
    }
    if (params.scopeKey === scopeKey && damageOnce("balance")) return { ok: true, requestId: "earlier", result };
    return { ok: true, requestId: params.scopeKey === accountKey && independentMode() === "earlier" ? "earlier" : requestId, result };
  }

  // Model only the explicit renewal wire, not ordinary policy writes or any
  // provider behavior. Preserve the fixture ledger on every rejected receipt.
  const { renewExpectedResetAtMs, resetAtMs, limitNano } = params;
  if (params.scopeKey === archivedScopeKey && Object.keys(params).length === 2 && typeof limitNano === "string" && /^[1-9]\d{0,17}$/.test(limitNano) && budget.resetAtMs > Date.now()) {
    budgets.set(archivedScopeKey, { ...budget, limitNano });
    const stale = damageOnce("schedule");
    if (!stale && damageOnce("schedule-unknown")) {
      return { ok: false, requestId, error: {
        code: "EFFECT_UNKNOWN", retryable: false, messageKey: "orch.error.effectUnknown",
      } };
    }
    return { ok: true, requestId: stale ? "earlier" : requestId, result: { scopeKey: archivedScopeKey, limitNano } };
  }
  const composite = params.scopeKey === compositeKey || params.scopeKey === accountKey;
  if (params.renewalReview !== budget.renewalReview) return rejected("orch.error.budgetClosingChanged");
  const carry = !!budget.carryReview;
  if (params.carryReview !== budget.carryReview) return rejected("orch.error.budgetClosingChanged");
  const signed = params.subscriptionBoundary as Record<string, unknown> | undefined;
  const schedule = matchSchedule(params.scopeKey, signed?.trigger);
  const grouped = schedule ? schedule.kind === "webhook" : signedCycle() === "group";
  const large = sources() || signedCycle() === "bulk";
  let review = scan?.separateSources ? sourceExample(scan).review : large ? bulkReview(params.scopeKey) : schedule?.review ?? (grouped ? sharedReview(params.scopeKey) : sampleReview);
  let local;
  if (signed && scan?.localPeriod && localTerms) {
    const current = scan;
    scan = undefined;
    if (current.scopeKey !== params.scopeKey || current.renewalReview !== params.renewalReview
      || current.checked !== current.turns || current.expiresAtMs <= Date.now()
      || resetAtMs !== localTerms.resetAtMs || limitNano !== localTerms.limitNano
      || !confirmLocal(current, signed, localTerms)) return rejected("orch.error.budgetClosingChanged");
    local = localExample(current, localTerms).receipt;
    review = local.review;
    localTerms = undefined;
  } else if (signed && large) {
    if (resetAtMs !== sampleEnd || !acceptScan(params.scopeKey, signed)) return rejected("orch.error.budgetClosingChanged");
  } else if (signed) {
    const match = schedule
      ? !("runId" in signed) && JSON.stringify(signed.coverage) === JSON.stringify(schedule.coverage)
      : (composite || params.scopeKey === scopeKey || params.scopeKey === triggerScopeKey)
        && (grouped ? !composite : signedCycle() === "1" || (signedCycle() === "trigger" && params.scopeKey === scopeKey))
        && signed.runId === "run-billing-1";
    if (!match || Object.keys(signed).length !== 3 + Number(!!schedule) + Number(grouped)
      || (grouped && JSON.stringify(signed.accounts) !== JSON.stringify(accounts))
      || signed.review !== review || signed.confirmed !== true || resetAtMs !== sampleEnd) {
      return rejected("orch.error.budgetClosingChanged");
    }
  }
  if (Object.keys(params).length !== (composite ? 6 : 5) + Number(carry) + Number(!!signed) || (composite && params.inheritComposite !== true)
    || renewExpectedResetAtMs !== budget.resetAtMs || budget.resetAtMs > Date.now()
    || typeof resetAtMs !== "number" || !Number.isSafeInteger(resetAtMs) || resetAtMs <= Date.now()
    || typeof limitNano !== "string" || !/^[1-9]\d{0,17}$/.test(limitNano)
    || budget.previousPeriodUnresolved || (!carry && (budget.reservedNano !== "0" || budget.unknownNano !== "0"))) {
    return rejected("orch.error.budgetResetRequired");
  }
  const closedPeriod = { previousWarned80: budget.warned80, previousResetAtMs: budget.resetAtMs, nextResetAtMs: resetAtMs,
    closingReservedNano: budget.reservedNano, closingUnknownNano: budget.unknownNano,
    previousLimitNano: budget.limitNano, closingSettledNano: budget.settledNano, closingLateCarryNano: budget.lateSettledCarryNano };
  const held = BigInt(budget.reservedNano) + BigInt(budget.unknownNano);
  const renewed = { ...budget, renewalReview: "6".repeat(64), carryReview: undefined, actorRecoveryRequired: false,
    previousPeriodUnresolved: carry, warned80: held >= BigInt(limitNano) - BigInt(limitNano) / 5n, resetAtMs, limitNano, settledNano: "0", lateSettledCarryNano: "0",
    historicalSettledNano: (BigInt(budget.historicalSettledNano) + BigInt(budget.settledNano)).toString(),
    blocked: carry, blockReason: carry ? "orch.error.budgetPreviousPeriodUnresolved" : undefined,
    closedPeriods: [closedPeriod, ...budget.closedPeriods],
    periodAdjustments: {
      ...Object.fromEntries(Object.entries(budget.periodAdjustments)
        .map(([key, value]) => [key, { ...value, increaseNano: "0", creditNano: "0" }])),
      [budget.resetAtMs]: { settledNano: budget.settledNano, increaseNano: "0", creditNano: "0",
        reservedNano: budget.reservedNano, unknownNano: budget.unknownNano },
    } };
  budgets.set(params.scopeKey, renewed);
  return { ok: true, requestId, ...(damageOnce("renewal") ? { error: rejected("orch.error.invalidBudget").error } : {}), result: {
    ...projectBudgetHistory(structuredClone(renewed), {}, true), ...(signed ? { subscriptionBoundaryReview: review } : {}),
    ...(local ? { subscriptionRollover: local } : {}),
  } };
}
