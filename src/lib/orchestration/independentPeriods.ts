import { invoke } from "@tauri-apps/api/core";
import { billingIdentifier } from "./billingTerms";
import { accountProvider, validReport, type LocalAccount } from "./periodRollover";
import { advancePeriod, checkedProgress, PERIOD_LIMIT, samePeriodTarget, type PeriodProgress } from "./periodScan";
import { validWindowComparison, type BillingWindow, type WindowComparison } from "./periodWindows";
import { fields, uuid } from "./workerOperation";

export type IndependentTarget = {
  runId: string; scopeKey: string; renewalReview: string; resetAtMs: number;
};

export type IndependentAccount = Omit<LocalAccount, "review"> & {
  state: "current" | "ended" | "gap" | "frozen" | "missing" | "ambiguous" | "running" | "mismatch" | "eligible" | "expiredUnused";
  current: boolean; gap: boolean; reference?: string;
};

export type IndependentRoute = Pick<IndependentTarget, "scopeKey" | "renewalReview" | "resetAtMs">
  & Pick<IndependentAccount, "accountAlias" | "provider"> & { endMs: number; reference: string };

type PriorUsage = { settledNano: string; turns: number; periods: number };

export type Retirement = boolean | "inactive" | "lapsed" | "paidExpiry" | "expiredRoster";

export type UnusedAccount = {
  lapsed?: boolean;
  earlier?: PriorUsage & { remainingNano: string };
  accountAlias: string; provider: string; issuerAlias: string; limitNano: string; resetAtMs: number; sourceReview: string;
};

export type IndependentEvidence = {
  unusedAccounts?: UnusedAccount[];
  inactiveAccounts?: UnusedAccount[];
  lapsedAccounts?: UnusedAccount[];
  expiredRoster?: true;
  endedPayers?: string[];
  exhaustedPayers?: { accountAlias: string; limitNano: string; resetAtMs: number }[];
  expiredPayers?: { accountAlias: string; resetAtMs: number }[];
  accounts: IndependentAccount[]; asOfMs: number; comparison: WindowComparison;
  priorUsage?: PriorUsage;
  payerHistory?: { accountAlias: string; earlier: PriorUsage | null }[];
  frozen: boolean; ambiguous: boolean; gap: boolean; allCurrent: boolean; previousFunding?: string;
};

export type IndependentChoice = {
  progress: PeriodProgress;
  account: IndependentAccount;
};

type Reply = IndependentEvidence & PeriodProgress & Omit<IndependentTarget, "runId"> & {
  target: { runId: string }; limit: number; status: string; selecting: boolean; route: IndependentRoute;
};

type Outcome = { status: "limit" | "absent"; turns: number }
  | { status: "scanning"; progress: PeriodProgress }
  | { status: "compared"; progress: PeriodProgress; evidence: IndependentEvidence }
  | { status: "selected"; route: IndependentRoute; asOfMs: number; progress: PeriodProgress };

const digest = (v: unknown) => typeof v === "string" && /^[0-9a-f]{64}$/.test(v);
const date = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 8.64e15;
const allowed = ["eligible", "running", "frozen", "mismatch", "missing", "expiredUnused"];

function matchesHistory(row: IndependentAccount, windows: BillingWindow[], asOf: number) {
  if (!windows.length || !Array.isArray(row.reports) || !row.reports.length || row.reports.length > 32
    || row.reports[0]?.startMs !== windows[0].startMs) return false;
  let priorEnd = windows[0].startMs;
  let gap = false;
  for (const report of row.reports) {
    if (!report || !date(report.startMs) || report.startMs < priorEnd || report.issuedAtMs > asOf
      || !validReport(report, report.startMs)) return false;
    gap ||= report.startMs !== priorEnd;
    priorEnd = report.endMs;
  }
  if (row.gap !== gap || row.current !== (priorEnd > asOf)
    || (row.current && priorEnd <= Date.now())) return false;
  return windows.every((w) => {
    const report = row.reports.find((r) => r.startMs === w.startMs);
    return w.provider === row.provider && w.issuerAlias === row.issuerAlias && w.planId === row.planId
      && !w.newer && !w.unmatched && !w.afterReset && w.comparison !== "scopeHigher"
      && w.currency === row.currency && !!report && report.endMs === w.endMs && report.revision === w.revision
      && report.observedAtMs === w.observedAtMs && report.usedNano === w.usedNano
      && report.grantedNano === w.grantedNano && report.remainingNano === w.remainingNano;
  });
}

function validPast(used: PriorUsage | undefined, turns: number) {
  return !!used && fields(used, 3) && typeof used.settledNano === "string" && /^[1-9]\d{0,17}$/.test(used.settledNano)
    && Number.isSafeInteger(used.turns) && Number.isSafeInteger(used.periods)
    && used.periods >= 1 && used.periods <= 31 && used.turns >= used.periods && used.turns + turns <= PERIOD_LIMIT;
}

export function departures(e: IndependentEvidence) {
  return e.lapsedAccounts ?? e.inactiveAccounts ?? e.unusedAccounts;
}

export function originalPayers(e: IndependentEvidence) {
  return e.payerHistory ? e.payerHistory.length + (departures(e)?.length ?? 0) : undefined;
}

// The original policy must already have passed its canonical limit checks.
export function validPriorBalance(row: UnusedAccount, turns: number) {
  const past = row.earlier;
  if (!past || !fields(past, 4)
    || !Number.isSafeInteger(past.turns) || !Number.isSafeInteger(past.periods)
    || past.periods < 1 || past.periods > 32 || past.turns < past.periods || past.turns + turns > PERIOD_LIMIT
    || typeof past.settledNano !== "string" || !/^[1-9][0-9]{0,17}$/.test(past.settledNano)
    || typeof past.remainingNano !== "string" || !/^[1-9][0-9]{0,17}$/.test(past.remainingNano)
    || BigInt(past.settledNano) + BigInt(past.remainingNano) !== BigInt(row.limitNano)) return false;
  return true;
}

function validDepartures(view: IndependentEvidence, reset: number, turns: number) {
  const lapsed = Object.hasOwn(view, "lapsedAccounts");
  let ended = false;
  const unused = departures(view);
  let paid = false;
  if (!Array.isArray(unused) || unused.length < 1 || unused.length > 6 || !Array.isArray(view.payerHistory)
    || view.payerHistory.length + unused.length > 7 || !Array.isArray(view.accounts)) return false;
  const names = new Set(view.accounts.map((a) => a?.accountAlias));
  const proofs = new Set<string>();
  let previous = "";
  for (const row of unused) {
    if (!row || typeof row !== "object") return false;
    const history = Object.hasOwn(row, "earlier");
    if (lapsed !== Object.hasOwn(row, "lapsed")
      || (lapsed && row.lapsed !== (row.resetAtMs <= view.asOfMs))) return false;
    if (row.lapsed) ended = true;
    if (!fields(row, 6 + Number(history) + Number(lapsed)) || !["claude-code", "codex", "google-gemini", "deepseek"].includes(row.provider)
      || typeof row.accountAlias !== "string" || !/^[0-9a-f]{16}$/.test(row.accountAlias) || row.accountAlias <= previous
      || typeof row.issuerAlias !== "string" || !/^[0-9a-f]{16}$/.test(row.issuerAlias)
      || typeof row.limitNano !== "string" || !/^[1-9][0-9]{0,17}$/.test(row.limitNano)
      || !date(row.resetAtMs) || row.resetAtMs < reset || !digest(row.sourceReview)
      || (row.lapsed ? row.resetAtMs > Date.now() : row.resetAtMs <= Date.now())
      || row.sourceReview === view.previousFunding || names.has(row.accountAlias) || proofs.has(row.sourceReview)) return false;
    if (history) {
      const past = row.earlier;
      if ((!lapsed && !view.inactiveAccounts) || !past || !validPriorBalance(row, turns)) return false;
      turns += past.turns;
      paid = true;
    }
    previous = row.accountAlias;
    proofs.add(row.sourceReview);
  }
  return lapsed ? ended : paid === Object.hasOwn(view, "inactiveAccounts");
}

// Display every issuer period, including periods with no turn on this run.
// An internal gap cannot be silently converted to an ended subscription.
export function liveSpentEnds(view: IndependentEvidence) {
  return (view.exhaustedPayers ?? []).filter((row) => row.resetAtMs > view.asOfMs).map((row) => row.resetAtMs);
}

export function requiredExits(view: IndependentEvidence) {
  const mandatory = new Set([...(view.expiredPayers ?? []), ...(view.exhaustedPayers ?? [])].map((p) => p.accountAlias));
  return view.accounts.map((row) => row.accountAlias).filter((alias) => mandatory.has(alias));
}

function validExhausted(view: IndependentEvidence, reset: number) {
  if (!Object.hasOwn(view, "exhaustedPayers")) return true;
  const spent = view.exhaustedPayers;
  if (!view.payerHistory || !Array.isArray(spent) || !spent.length || spent.length >= view.accounts.length) return false;
  let previous = "";
  for (const row of spent) {
    if (!row || !fields(row, 3) || typeof row.accountAlias !== "string" || row.accountAlias <= previous
      || !date(row.resetAtMs) || row.resetAtMs < reset || typeof row.limitNano !== "string"
      || !/^[1-9][0-9]{0,17}$/.test(row.limitNano)) return false;
    const index = view.accounts.findIndex((a) => a.accountAlias === row.accountAlias);
    const report = view.accounts[index]?.reports.at(-1);
    const elapsed = view.expiredPayers?.find((p) => p.accountAlias === row.accountAlias);
    if (!report || row.resetAtMs > report.endMs
      || (elapsed ? elapsed.resetAtMs !== row.resetAtMs : row.resetAtMs <= view.asOfMs)) return false;
    const windows = view.comparison.windows.filter((w) => w.accountAlias === row.accountAlias);
    const current = windows[0];
    if (windows.length !== 1 || current.held || current.unmatched || current.newer || current.afterReset
      || current.startMs !== report.startMs || current.endMs !== report.endMs) return false;
    const earlier = BigInt(view.payerHistory[index].earlier?.settledNano ?? 0);
    const limit = BigInt(row.limitNano);
    // A non-USD bill cannot be checked by guessing an exchange rate.
    // Check its confirmed USD debit again in the individual consent.
    if (earlier >= limit || (current.currency === "USD" && earlier + BigInt(current.netNano) !== limit)) return false;
    previous = row.accountAlias;
  }
  return requiredExits(view).length < view.accounts.length;
}

export function validIndependentEvidence(view: IndependentEvidence, reset: number, turns: number) {
  const hasPredecessor = Object.hasOwn(view, "previousFunding");
  const group = Object.hasOwn(view, "payerHistory");
  const unused = Object.hasOwn(view, "unusedAccounts");
  const inactive = Object.hasOwn(view, "inactiveAccounts");
  const lapsed = Object.hasOwn(view, "lapsedAccounts");
  const retiring = unused || inactive || lapsed;
  const expiredRoster = retiring && Object.hasOwn(view, "expiredPayers");
  const ended = Object.hasOwn(view, "endedPayers");
  if (ended && (!Object.hasOwn(view, "expiredPayers") || !Array.isArray(view.endedPayers)
    || !view.endedPayers.length || view.allCurrent !== false)) return false;
  if (Object.hasOwn(view, "expiredRoster") !== expiredRoster || (expiredRoster && view.expiredRoster !== true)) return false;
  if (Object.hasOwn(view, "expiredPayers")) {
    const expired = view.expiredPayers;
    if (!group || !Array.isArray(view.accounts) || !Array.isArray(expired)
      || !expired.length || expired.length >= view.accounts.length) return false;
    let last = "";
    for (const row of expired) {
      if (!row || !fields(row, 2) || typeof row.accountAlias !== "string" || row.accountAlias <= last
        || !date(row.resetAtMs) || row.resetAtMs < reset || row.resetAtMs > view.asOfMs
        || !view.accounts.some((account) => account?.accountAlias === row.accountAlias)) return false;
      last = row.accountAlias;
    }
  }
  if (retiring && (!group || Number(unused) + Number(inactive) + Number(lapsed) !== 1
    || !validDepartures(view, reset, turns))) return false;
  if (Object.hasOwn(view, "priorUsage") && (group || !hasPredecessor || !validPast(view.priorUsage, turns))) return false;
  if (group && (!hasPredecessor || !Array.isArray(view.payerHistory)
    || view.payerHistory.length < (retiring ? 1 : 2) || view.payerHistory.length > 7)) return false;
  if (hasPredecessor && (!digest(view.previousFunding) || view.allCurrent !== !ended || view.frozen || view.ambiguous || view.gap)) return false;
  if (!date(view.asOfMs) || view.asOfMs < reset || view.asOfMs > Date.now()
    || !validWindowComparison(view.comparison, reset, turns, false)
    || (hasPredecessor ? view.comparison.accounts !== (view.payerHistory?.length ?? 1) : view.comparison.accounts < 2) || !Array.isArray(view.accounts)
    || view.accounts.length !== view.comparison.accounts
    || typeof view.frozen !== "boolean" || typeof view.ambiguous !== "boolean"
    || (!view.frozen && view.comparison.windows.some((w) => w.held))) return false;
  let prior = "";
  let count = 0;
  const references = new Set<string>();
  const closed: string[] = [];
  let combined = turns + (departures(view) ?? []).reduce((n, row) => n + (row.earlier?.turns ?? 0), 0);
  for (const [index, row] of view.accounts.entries()) {
    if (!row || !fields(row, row.state === "eligible" ? 10 : 9) || row.accountAlias <= prior
      || !matchesHistory(row, view.comparison.windows.filter((w) => w.accountAlias === row.accountAlias), view.asOfMs)) return false;
    if (group) {
      const billed = view.payerHistory![index];
      if (!billed || !fields(billed, 2) || billed.accountAlias !== row.accountAlias) return false;
      if (billed.earlier !== null) {
        if (!validPast(billed.earlier, combined)) return false;
        combined += billed.earlier.turns;
      }
    }
    if (ended && !row.current) {
      const limit = view.expiredPayers?.find((p) => p.accountAlias === row.accountAlias);
      if (!limit || limit.resetAtMs > row.reports.at(-1)!.endMs) return false;
      closed.push(row.accountAlias);
    }
    const state = !row.current ? "ended" : view.gap ? "gap" : view.ambiguous ? "ambiguous"
      : view.frozen ? "frozen" : view.allCurrent || ended ? "current" : undefined;
    if (state ? state !== row.state : !allowed.includes(row.state)) return false;
    if (row.state === "eligible") {
      if (!row.reference || !digest(row.reference) || references.has(row.reference)) return false;
      references.add(row.reference);
    } else if ("reference" in row) return false;
    count += row.reports.length;
    prior = row.accountAlias;
  }
  if (ended && (view.endedPayers!.length !== closed.length
    || closed.some((alias, index) => view.endedPayers![index] !== alias))) return false;
  return count <= 32 && validExhausted(view, reset) && view.gap === view.accounts.some((row) => row.gap)
    && view.allCurrent === (!view.gap && view.accounts.every((row) => row.current));
}

async function request<T>(generation: string, operation: Record<string, unknown>) {
  const view = await invoke<{ generation: string; result: T }>("orchestration_subscription_balance", {
    request: { generation, action: { type: "independentPeriods", operation } },
  });
  if (!fields(view, 2) || !generation || view.generation !== generation) throw new Error();
  return view.result;
}

export async function cancelIndependent(generation: string, ticket: string) {
  if (!uuid(ticket)) throw new Error();
  const reply = await request<{ status: string; ticket: string }>(generation, { type: "cancel", ticket });
  if (!fields(reply, 2) || reply.status !== "cancelled" || reply.ticket !== ticket) throw new Error();
}

export async function inspectIndependent(generation: string, target: IndependentTarget,
  previous?: PeriodProgress, choice?: IndependentChoice, previousFunding?: string, previousAccounts?: number, retiring: Retirement = false,
  includeEnded = false): Promise<Outcome> {
  const { runId, scopeKey, renewalReview, resetAtMs } = target;
  if (!billingIdentifier(runId) || scopeKey !== "run:" + runId || !digest(renewalReview)
    || !date(resetAtMs) || !resetAtMs || resetAtMs > Date.now()) throw new Error();
  const prior = previousFunding !== undefined;
  const group = previousAccounts !== undefined;
  const roster = retiring === "expiredRoster";
  if (includeEnded && !roster && retiring !== "paidExpiry") throw new Error();
  if ((retiring && !group) || (roster && (previousAccounts ?? 0) < 3)
    || (typeof retiring !== "boolean" && retiring !== "inactive" && retiring !== "lapsed" && retiring !== "paidExpiry" && !roster)) throw new Error();
  if (group && (!prior || !Number.isSafeInteger(previousAccounts) || previousAccounts < 2 || previousAccounts > 7)) throw new Error();
  if (prior && (choice || !digest(previousFunding))) throw new Error();
  const anchor = choice?.progress;
  const account = choice?.account;
  const end = account?.reports.at(-1)?.endMs;
  if (choice && (!anchor || !uuid(anchor.ticket) || anchor.expiresAtMs <= Date.now()
    || account?.state !== "eligible" || !end || end <= Date.now() || !digest(account.reference))) throw new Error();
  const view = await request<Reply>(generation, previous ? advancePeriod(previous) : anchor && account ? {
    type: "select", ticket: anchor.ticket, accountAlias: account.accountAlias, reference: account.reference, confirmed: true,
  } : group ? { type: roster ? "recheckExpiredRoster" : retiring === "paidExpiry" ? "recheckExpiredPayers" : retiring === "lapsed" ? "recheckLapsed"
    : retiring === "inactive" ? "recheckInactive" : retiring ? "recheckUnused" : "recheckGroup", runId, scopeKey, renewalReview, previousFunding, previousAccounts,
    ...(includeEnded ? { includeEndedSubscriptions: true } : {}) }
    : prior ? { type: "recheck", runId, scopeKey, renewalReview, previousFunding }
    : { type: "begin", runId, scopeKey, renewalReview });
  if (!view || view.scopeKey !== scopeKey || view.renewalReview !== renewalReview || view.resetAtMs !== resetAtMs
    || !samePeriodTarget(view.target, target) || view.limit !== PERIOD_LIMIT
    || !Number.isSafeInteger(view.turns) || view.turns < 0
    || (previous && previous.turns !== view.turns)
    || (anchor && (anchor.turns !== view.turns || anchor.ticket !== view.ticket
      || anchor.expiresAtMs !== view.expiresAtMs))) throw new Error();
  const { status, turns } = view;
  if (!choice && fields(view, 7)) {
    if (status === "limit" && !previous && turns > PERIOD_LIMIT) return { status, turns };
    if (status === "absent" && (previous || turns < 2)) return { status, turns };
    throw new Error();
  }
  if (turns < (roster ? 2 : retiring && retiring !== "paidExpiry" ? 1 : previousAccounts ?? (prior ? 1 : 2))) throw new Error();
  const progress = checkedProgress(view, previous);
  if (status === "scanning" && progress.checked < turns && fields(view, 11)
    && view.selecting === !!choice) return { status, progress };
  if (!previous || progress.checked !== turns || !date(view.asOfMs) || view.asOfMs < resetAtMs
    || view.asOfMs > Date.now()) throw new Error();
  const expected = roster ? 22 : retiring ? 20 : group ? 19 : prior ? 18 : 17;
  const matches = roster ? view.expiredRoster === true && !!departures(view)
    : !Object.hasOwn(view, "expiredRoster") && Object.hasOwn(view, "unusedAccounts") === (retiring === true)
      && Object.hasOwn(view, "inactiveAccounts") === (retiring === "inactive")
      && Object.hasOwn(view, "lapsedAccounts") === (retiring === "lapsed");
  if (!choice && matches && status === "compared" && fields(view, expected + Number(Object.hasOwn(view, "priorUsage")) + Number(includeEnded)
    + Number(Object.hasOwn(view, "exhaustedPayers")))
    && Object.hasOwn(view, "endedPayers") === includeEnded
    && Object.hasOwn(view, "payerHistory") === group
    && Object.hasOwn(view, "expiredPayers") === (roster || retiring === "paidExpiry")
    && originalPayers(view) === previousAccounts
    && view.previousFunding === previousFunding && validIndependentEvidence(view, resetAtMs, turns)) {
    const { accounts, comparison, allCurrent, frozen, ambiguous, gap, asOfMs } = view;
    return { status, progress, evidence: { accounts, comparison, allCurrent, frozen, ambiguous, gap, asOfMs,
      ...(prior ? { previousFunding } : {}), ...(view.payerHistory ? { payerHistory: view.payerHistory } : {}),
      ...(view.unusedAccounts ? { unusedAccounts: view.unusedAccounts } : {}),
      ...(view.lapsedAccounts ? { lapsedAccounts: view.lapsedAccounts } : {}),
      ...(roster ? { expiredRoster: true as const } : {}),
      ...(view.expiredPayers ? { expiredPayers: view.expiredPayers } : {}),
      ...(view.exhaustedPayers ? { exhaustedPayers: view.exhaustedPayers } : {}),
      ...(view.endedPayers ? { endedPayers: view.endedPayers } : {}),
      ...(view.inactiveAccounts ? { inactiveAccounts: view.inactiveAccounts } : {}),
      ...(view.priorUsage ? { priorUsage: view.priorUsage } : {}) } };
  }
  const { route } = view;
  if (account && status === "selected" && fields(view, 12) && fields(route, 7)
    && route.accountAlias === account.accountAlias && route.provider === account.provider
    && route.endMs === end && route.endMs > Date.now() && route.reference === account.reference
    && digest(route.renewalReview) && route.renewalReview !== renewalReview
    && typeof route.scopeKey === "string" && route.resetAtMs <= view.asOfMs
    && accountProvider(route.scopeKey, runId, route.resetAtMs) === account.provider) {
    return { status, route, asOfMs: view.asOfMs, progress };
  }
  throw new Error();
}
