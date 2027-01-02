import { invoke } from "@tauri-apps/api/core";
import { depthFields, validDepth, validReturnHistory, type ReductionPoint, type ReturnDepth } from "./returnPeriods";
import { billingIdentifier } from "./billingTerms";
import { departures, originalPayers, requiredExits, validIndependentEvidence, validPriorBalance, type UnusedAccount, type IndependentEvidence, type IndependentTarget } from "./independentPeriods";
import { advancePeriod, checkedProgress, PERIOD_LIMIT, samePeriodTarget, type PeriodProgress } from "./periodScan";
import { fields, uuid } from "./workerOperation";

type Terms = { limitNano: string; resetAtMs: number };
type AccountUse = {
  settledNano: string; remainingNano: string; turns: number;
} & ({ type: "continue" } | {
  type: "carry" | "leave"; earlierNano: string; earlierTurns: number; earlierPeriods: number;
});
type Returning = UnusedAccount & { reduction?: ReductionPoint };
type Consent = { type: "readmit"; original: Returning; reference: string }
  | { type: "readmitInactive"; original: Returning & { earlier: NonNullable<UnusedAccount["earlier"]> }; reference: string }
  | { type: "unused"; original: UnusedAccount; reference: string }
  | { type: "lapsed"; original: UnusedAccount; reference: string }
  | { type: "inactive"; original: UnusedAccount; reference: string }
  | { accountAlias: string; reference: string } & (
  { type: "exclude" } | (Terms & ({ type: "include" } | AccountUse))
);
type Selection = { exitingAccounts?: string[]; voluntaryPayers?: string[]; combinedExit?: true };
export type Rebuild = IndependentTarget & Selection & ReturnDepth & {
  readmitUnused?: true; readmitInactive?: true; readmitGroup?: true; replacePayer?: true;
  terms: Terms; evidence: IndependentEvidence; turns: number;
};
export type RestrictedReview = PeriodProgress & Selection & {
  review: string; terms: Terms; asOfMs: number; validUntilMs: number; consents: Consent[];
  parent?: { review: string; consents: Consent[] };
};
type Page = PeriodProgress & Omit<IndependentTarget, "runId"> & {
  status: string; target: { runId: string }; terms: Terms; limit: number;
};
type Receipt<T> = Selection & ReturnDepth & Pick<RestrictedReview, "review" | "terms" | "ticket" | "consents"> & {
  endedPayers?: string[];
  exhaustedPayers?: IndependentEvidence["exhaustedPayers"];
  readmittedAccount?: string;
  readmittedAccounts?: string[];
  groupReview?: string;
  retireExpiredPayers?: true; retireLapsed?: true; retireInactive?: true; retireUnused?: true; previousFunding?: string; previousAccounts?: number;
  status: "applied"; operationId: string; scopeKey: string; renewalReview: string; budget: T;
};
type Outcome = { progress: PeriodProgress; offer?: RestrictedReview };

const nano = (v: unknown): v is string => typeof v === "string" && /^[1-9][0-9]{0,17}$/.test(v);
const digest = (v: unknown) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v);
const future = (n: number) => Number.isSafeInteger(n) && Date.now() < n && n <= 8.64e15;
const same = (a: Terms, b: Terms) => fields(a, 2) && a.limitNano === b.limitNano && a.resetAtMs === b.resetAtMs;

export function eligibleForRebuild(e: IndependentEvidence) {
  if (e.previousFunding !== undefined) {
    return digest(e.previousFunding) && (e.endedPayers ? !e.allCurrent && !!e.expiredPayers : e.allCurrent) && !e.gap && !e.frozen && !e.ambiguous
      && e.accounts.length === (e.payerHistory?.length ?? 1)
      && e.accounts.every((account) => e.endedPayers?.includes(account.accountAlias)
        ? !account.current && account.state === "ended"
        : account.current && account.state === "current");
  }
  return !e.gap && !e.frozen && !e.ambiguous && !e.allCurrent && e.accounts.some((a) => !a.current)
    && e.accounts.some((a) => a.current) && e.accounts.every((a) => a.state === (a.current ? "running" : "ended"));
}

export function canReviewReadmission(e: IndependentEvidence) {
  return !!e.previousFunding && eligibleForRebuild(e) && e.accounts.length >= 1 && e.accounts.length < 7
    && !departures(e) && !e.exhaustedPayers && !e.expiredPayers && !e.endedPayers;
}

function validSelection(s: Rebuild) {
  const modes = (["readmitUnused", "readmitInactive", "readmitGroup"] as const).filter((key) => Object.hasOwn(s, key));
  const replacement = Object.hasOwn(s, "replacePayer");
  if (replacement && (s.replacePayer !== true || modes.length !== 1 || s.readmitGroup
    || !Array.isArray(s.exitingAccounts) || s.exitingAccounts.length !== 1)) return false;
  if (modes.length && (modes.length !== 1 || s[modes[0]] !== true
    || (s.readmitGroup && !s.absentPeriods && !s.singleGapPeriods && !s.remainingPeriods && !s.staggeredPeriods
      && !s.repeatedPeriods && s.evidence.accounts.length > 5)
    || !canReviewReadmission(s.evidence) || Object.hasOwn(s, "exitingAccounts") !== replacement
    || Object.hasOwn(s, "voluntaryPayers") || Object.hasOwn(s, "combinedExit"))) return false;
  if (!validDepth(s, s.evidence.accounts.length)) return false;
  const exits = s.exitingAccounts;
  const mandatory = requiredExits(s.evidence);
  if (mandatory.length && (!Array.isArray(exits) || !mandatory.every((id) => exits.includes(id)))) return false;
  if (Object.hasOwn(s, "voluntaryPayers") && (!s.evidence.expiredPayers
    || !Array.isArray(s.voluntaryPayers) || !s.voluntaryPayers.length)) return false;
  if (s.evidence.expiredPayers && !identical(exits?.filter((id) => !mandatory.includes(id)), s.voluntaryPayers ?? [])) return false;
  if (!Object.hasOwn(s, "exitingAccounts")) return true;
  if (!s.evidence.payerHistory || !Array.isArray(exits) || !exits.length || exits.length >= s.evidence.accounts.length) return false;
  const sorted = s.evidence.accounts.map((a) => a.accountAlias).filter((alias) => exits.includes(alias));
  return sorted.length === exits.length && sorted.every((alias, i) => alias === exits[i]);
}

function sameSelection(s: Rebuild, reply: Selection) {
  const mixed = !!(s.exitingAccounts && departures(s.evidence));
  return Object.hasOwn(reply, "combinedExit") === mixed && (!mixed || reply.combinedExit === true)
    && Object.hasOwn(s, "exitingAccounts") === Object.hasOwn(reply, "exitingAccounts")
    && Object.hasOwn(s, "voluntaryPayers") === Object.hasOwn(reply, "voluntaryPayers")
    && identical(s.voluntaryPayers, reply.voluntaryPayers)
    && identical(s.exitingAccounts, reply.exitingAccounts);
}

function validSource(s: Rebuild) {
  return billingIdentifier(s.runId) && s.scopeKey === "run:" + s.runId && digest(s.renewalReview)
    && Number.isSafeInteger(s.resetAtMs) && s.resetAtMs > 0 && s.resetAtMs <= Date.now()
    && nano(s.terms.limitNano) && future(s.terms.resetAtMs) && eligibleForRebuild(s.evidence)
    && validIndependentEvidence(s.evidence, s.resetAtMs, s.turns) && validSelection(s);
}

// Compare the reviewed, bounded JSON projections without assuming the IPC
// transport preserves property order. Arrays retain their issuer ordering.
function identical(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object"
    || Array.isArray(a) !== Array.isArray(b) || Object.keys(a).length !== Object.keys(b).length) return false;
  return Object.entries(a).every(([key, value]) =>
    Object.hasOwn(b, key) && identical(value, (b as Record<string, unknown>)[key]));
}

function permitted(source: Rebuild, value: RestrictedReview) {
  if (!sameSelection(source, value) || !uuid(value.ticket) || !digest(value.review) || value.review === source.evidence.previousFunding || !same(value.terms, source.terms)
    || !Number.isSafeInteger(value.asOfMs) || value.asOfMs < source.evidence.asOfMs || value.asOfMs > Date.now()
    || !future(value.validUntilMs) || !future(value.expiresAtMs)
    || !Array.isArray(value.consents)) return false;
  const extra = value.consents.length - source.evidence.accounts.length;
  const returning = source.readmitGroup || source.readmitUnused || source.readmitInactive;
  const groupSize = source.singleGapPeriods || source.remainingPeriods || source.staggeredPeriods
    ? extra === 1 : extra >= (source.absentPeriods || source.repeatedPeriods ? 1 : 2);
  if (source.readmitGroup ? !groupSize || value.consents.length > 7
    : extra !== (departures(source.evidence)?.length ?? 0) + Number(!!returning)) return false;
  let total = 0n;
  let earliest = Infinity;
  const references = new Set<string>();
  for (const [i, account] of source.evidence.accounts.entries()) {
    const row = value.consents[i];
    if (!row || row.type === "readmit" || row.type === "readmitInactive" || row.type === "unused" || row.type === "inactive" || row.type === "lapsed" || row.accountAlias !== account.accountAlias || !digest(row.reference)
      || references.has(row.reference)) return false;
    references.add(row.reference);
    if (!account.current && !source.evidence.endedPayers?.includes(account.accountAlias)) {
      if (row.type !== "exclude" || !fields(row, 3)) return false;
      continue;
    }
    const usage = source.evidence.payerHistory?.[i]?.earlier ?? source.evidence.priorUsage;
    const exiting = source.exitingAccounts?.includes(row.accountAlias) === true;
    if ((row.type === "leave") !== exiting) return false;
    if (source.evidence.previousFunding && row.type !== (exiting ? "leave" : usage ? "carry" : "continue")) return false;
    if ((row.type !== "include" && row.type !== "continue" && row.type !== "carry" && row.type !== "leave") || !nano(row.limitNano)
      || row.resetAtMs > account.reports.at(-1)!.endMs) return false;
    const spent = source.evidence.exhaustedPayers?.find((item) => item.accountAlias === row.accountAlias);
    if (spent && (row.type !== "leave" || row.limitNano !== spent.limitNano || row.resetAtMs !== spent.resetAtMs)) return false;
    const elapsed = source.evidence.expiredPayers?.find((item) => item.accountAlias === row.accountAlias);
    if (elapsed) {
      if (!exiting || row.resetAtMs !== elapsed.resetAtMs || row.resetAtMs > Date.now()) return false;
    } else {
      if (!future(row.resetAtMs) || row.resetAtMs < source.terms.resetAtMs) return false;
      earliest = Math.min(earliest, row.resetAtMs);
    }
    if (row.type === "include") {
      if (!fields(row, 5)) return false;
      total += BigInt(row.limitNano);
      continue;
    }
    const windows = source.evidence.comparison.windows.filter((w) => w.accountAlias === row.accountAlias);
    const original = account.reports.at(-1)!;
    if (row.type === "carry" && (!usage || !source.evidence.previousFunding || row.earlierNano !== usage.settledNano
      || row.earlierTurns !== usage.turns || row.earlierPeriods !== usage.periods)) return false;
    if (row.type === "leave" && (row.earlierNano !== (usage?.settledNano ?? "0")
      || row.earlierTurns !== (usage?.turns ?? 0) || row.earlierPeriods !== (usage?.periods ?? 0))) return false;
    if (!fields(row, usage || exiting ? 11 : 8) || !nano(row.settledNano)
      || (spent ? row.remainingNano !== "0" : !nano(row.remainingNano))
      || BigInt(usage?.settledNano ?? 0) + BigInt(row.settledNano) + BigInt(row.remainingNano) !== BigInt(row.limitNano)
      || !Number.isSafeInteger(row.turns) || row.turns < 1 || row.turns > source.turns
      || windows.length !== 1 || row.turns !== windows[0].turns || windows[0].held
      || windows[0].afterReset || windows[0].newer || windows[0].unmatched
      || windows[0].startMs !== original.startMs || windows[0].endMs !== original.endMs
      || (windows[0].currency === "USD" && windows[0].netNano !== row.settledNano)) return false;
    // Non-USD windows are in the original unit. Only the verified Core
    // ledger can supply their USD settlement, never a renderer exchange rate.
    if (!exiting) total += BigInt(row.remainingNano);
  }
  for (const [i, original] of (departures(source.evidence) ?? []).entries()) {
    const row = value.consents[source.evidence.accounts.length + i];
    if (!row || (row.type !== "unused" && row.type !== "inactive" && row.type !== "lapsed")
      || (row.type === "lapsed") !== !!source.evidence.lapsedAccounts
      || (row.type === "inactive") !== !!source.evidence.inactiveAccounts || !fields(row, 3) || !identical(row.original, original)
      || !digest(row.reference) || references.has(row.reference) || (!original.lapsed && original.resetAtMs < source.terms.resetAtMs)) return false;
    references.add(row.reference);
    if (!original.lapsed) earliest = Math.min(earliest, original.resetAtMs);
  }
  const { payerHistory, priorUsage } = source.evidence;
  const prior = payerHistory?.reduce((sum, row) => sum + (row.earlier?.turns ?? 0), 0) ?? priorUsage?.turns ?? 0;
  let combined = source.turns + prior;
  let previous = "";
  const history: ReductionPoint[] = [];
  const periods = Object.keys(depthFields(source)).length > 0;
  for (const row of returning ? value.consents.slice(source.evidence.accounts.length) : []) {
    if (!row || (row.type !== "readmit" && row.type !== "readmitInactive")
      || (!source.readmitGroup && (row.type === "readmitInactive") !== !!source.readmitInactive)
      || !fields(row, 3) || !digest(row.reference)
      || row.reference === value.review || references.has(row.reference)) return false;
    const original = row.original;
    const paid = row.type === "readmitInactive";
    if (!original || !fields(original, (paid ? 7 : 6) + Number(periods))
      || Object.hasOwn(original, "reduction") !== periods
      || Object.hasOwn(original, "earlier") !== paid || typeof original.accountAlias !== "string"
      || original.accountAlias <= previous
      || !/^[0-9a-f]{16}$/.test(original.accountAlias) || typeof original.issuerAlias !== "string"
      || !/^[0-9a-f]{16}$/.test(original.issuerAlias) || source.evidence.accounts.some((a) => a.accountAlias === original.accountAlias)
      || !["claude-code", "codex", "google-gemini", "deepseek"].includes(original.provider)
      || !nano(original.limitNano) || !future(original.resetAtMs) || original.resetAtMs < source.terms.resetAtMs
      || !digest(original.sourceReview) || original.sourceReview === source.evidence.previousFunding
      || original.sourceReview === row.reference || original.sourceReview === value.review
      || references.has(original.sourceReview)) return false;
    if (periods) {
      if (!original.reduction) return false;
      history.push(original.reduction);
    }
    previous = original.accountAlias;
    references.add(original.sourceReview);
    references.add(row.reference);
    earliest = Math.min(earliest, original.resetAtMs);
    if (paid) {
      if (!original.earlier || !validPriorBalance(original, combined)) return false;
      combined += original.earlier.turns;
      total += BigInt(original.earlier.remainingNano);
    } else {
      total += BigInt(original.limitNano);
    }
  }
  if (!validReturnHistory(source, source.resetAtMs, source.evidence.accounts.length, history,
    source.evidence.accounts.map((row) => row.accountAlias),
    source.absentPeriods || source.remainingPeriods || source.staggeredPeriods || source.repeatedPeriods
      || source.replacementRemainingPeriods ? returningAliases(value) : [])) return false;
  return value.validUntilMs === earliest && total >= BigInt(source.terms.limitNano);
}

export class RestrictedRenewalDeclined extends Error {}

async function request<T>(generation: string, operation: Record<string, unknown>) {
  const reply = await invoke<{ generation: string; result: T }>("orchestration_subscription_balance", {
    request: { generation, action: { type: "restrictedRenewal", operation } },
  }).catch((error: unknown) => {
    // Only the exact native refusal distinguishes a rejected confirmation
    // from a missing reply, a transport failure or an invalid receipt.
    if (operation.type === "confirm" && error === "orch.error.subscriptionChanged") throw new RestrictedRenewalDeclined();
    throw error;
  });
  if (!fields(reply, 2) || !generation || reply.generation !== generation) throw new Error();
  return reply.result;
}

export async function cancelRestricted(generation: string, ticket: string) {
  if (!uuid(ticket)) throw new Error();
  const r = await request<{ status: string; ticket: string }>(generation, { type: "cancel", ticket });
  if (!fields(r, 2) || r.status !== "cancelled" || r.ticket !== ticket) throw new Error();
}

export async function inspectRestricted(generation: string, source: Rebuild, previous?: PeriodProgress): Promise<Outcome> {
  if (!generation || !validSource(source)) throw new Error();
  const { runId, scopeKey, renewalReview, terms, evidence } = source;
  const prior = evidence.previousFunding;
  const group = originalPayers(evidence);
  const exits = source.exitingAccounts;
  const voluntary = source.voluntaryPayers ? { voluntaryPayers: [...source.voluntaryPayers] } : {};
  const extra = Number(!!source.voluntaryPayers);
  const ended = evidence.endedPayers ? { includeEndedSubscriptions: true } : {};
  const mixed = !!(exits && departures(evidence));
  const r = await request<Page & IndependentEvidence & RestrictedReview>(generation, previous
    ? advancePeriod(previous)
    : source.replacePayer ? {
      type: "replacePayer", runId, scopeKey, renewalReview, terms, previousFunding: prior,
      previousAccounts: evidence.accounts.length, exitingAccounts: exits, readmit: source.readmitInactive ? "inactive" : "unused",
      ...depthFields(source),
    } : source.readmitUnused || source.readmitInactive || source.readmitGroup ? {
      type: source.readmitGroup ? "readmitGroup" : source.readmitInactive ? "readmitInactive" : "readmitUnused",
      runId, scopeKey, renewalReview, terms, previousFunding: prior,
      previousAccounts: evidence.accounts.length, ...depthFields(source) }
    : mixed ? { type: evidence.expiredRoster ? "recheckExpiredRoster" : "recheckMixed", runId, scopeKey, renewalReview, terms, previousFunding: prior,
      previousAccounts: group, exitingAccounts: exits, ...voluntary, ...ended, retire: evidence.lapsedAccounts ? "lapsed" : evidence.inactiveAccounts ? "inactive" : "unused" }
    : departures(evidence) ? { type: evidence.lapsedAccounts ? "recheckLapsed"
      : evidence.inactiveAccounts ? "recheckInactive" : "recheckUnused", runId, scopeKey, renewalReview, terms, previousFunding: prior, previousAccounts: group }
    : exits ? { type: evidence.expiredPayers ? "recheckExpiredPayers" : "recheckSubset", runId, scopeKey, renewalReview, terms, previousFunding: prior,
      previousAccounts: group, exitingAccounts: exits, ...voluntary, ...ended }
    : group ? { type: "recheckGroup", runId, scopeKey, renewalReview, terms, previousFunding: prior, previousAccounts: group }
      : prior ? { type: "recheck", runId, scopeKey, renewalReview, terms, previousFunding: prior }
      : { type: "begin", runId, scopeKey, renewalReview, terms });
  if (!r || !sameSelection(source, r) || !samePeriodTarget(r.target, source) || r.scopeKey !== scopeKey || r.renewalReview !== renewalReview
    || r.resetAtMs !== source.resetAtMs || r.limit !== PERIOD_LIMIT || r.turns !== source.turns
    || r.turns < (prior ? 1 : 2) || !same(r.terms, terms)) throw new Error();
  const progress = checkedProgress(r, previous);
  if (r.status === "scanning" && r.checked < r.turns && fields(r, (mixed ? 13 : exits ? 12 : 11) + extra)) return { progress };
  if (!previous || r.status !== "review" || !fields(r, (evidence.expiredRoster ? 28 : mixed ? 26 : evidence.expiredPayers ? 25 : exits || departures(evidence) ? 24 : group ? 23 : prior ? 22 : 21) + Number(!!evidence.priorUsage) + extra + Number(!!evidence.endedPayers)
    + Number(!!evidence.exhaustedPayers))
    || !identical(evidence.exhaustedPayers, r.exhaustedPayers)
    || !identical(evidence.endedPayers, r.endedPayers)
    || !identical(evidence.inactiveAccounts, r.inactiveAccounts)
    || !identical(evidence.lapsedAccounts, r.lapsedAccounts)
    || evidence.expiredRoster !== r.expiredRoster || !identical(evidence.expiredPayers, r.expiredPayers)
    || !identical(evidence.payerHistory, r.payerHistory) || !identical(evidence.unusedAccounts, r.unusedAccounts)
    || r.previousFunding !== prior || !identical(evidence.priorUsage, r.priorUsage) || r.checked !== r.turns
    || !validIndependentEvidence(r, source.resetAtMs, r.turns) || !eligibleForRebuild(r)
    || !identical(evidence.comparison, r.comparison) || !identical(evidence.accounts, r.accounts)
    || !permitted(source, r)) throw new Error();
  return { progress, offer: { ...progress, review: r.review, terms, asOfMs: r.asOfMs, validUntilMs: r.validUntilMs, consents: r.consents,
    ...voluntary, ...(exits ? { exitingAccounts: [...exits] } : {}), ...(mixed ? { combinedExit: true } : {}) } };
}

export function returningAliases(offer: RestrictedReview) {
  return offer.consents.flatMap((row) => row.type === "readmit" || row.type === "readmitInactive"
    ? [row.original.accountAlias] : []);
}

// Reuse the original rows, including every retained payer. A renderer may
// request fewer returning accounts but never supply new balances or terms.
function selectedRows(offer: RestrictedReview, names: string[]) {
  return offer.consents.filter((row) => (row.type !== "readmit" && row.type !== "readmitInactive")
    || names.includes(row.original.accountAlias));
}

export function returnCapacity(offer: RestrictedReview, names: string[]) {
  return selectedRows(offer, names).reduce((sum, row) => {
    switch (row.type) {
      case "continue": case "carry": return sum + BigInt(row.remainingNano);
      case "readmitInactive": return sum + BigInt(row.original.earlier.remainingNano);
      case "readmit": return sum + BigInt(row.original.limitNano);
      default: throw new Error();
    }
  }, 0n);
}

function mayNarrow(source: Rebuild, offer: RestrictedReview, names: string[]) {
  if (!source.readmitGroup || Object.hasOwn(offer, "parent") || !permitted(source, offer)
    || !Array.isArray(names) || !names.length) return false;
  const original = returningAliases(offer);
  return names.length < original.length && identical(original.filter((key) => names.includes(key)), names)
    && returnCapacity(offer, names) >= BigInt(offer.terms.limitNano);
}

function approvedReview(source: Rebuild, offer: RestrictedReview) {
  if (!Object.hasOwn(offer, "parent")) return permitted(source, offer);
  const { parent, ...current } = offer;
  if (!parent || !fields(parent, 2) || !digest(parent.review) || !Array.isArray(parent.consents)
    || !digest(current.review) || current.review === parent.review || current.review === source.evidence.previousFunding
    || !Array.isArray(current.consents) || current.consents.some((row) => !row)) return false;
  const full = { ...current, review: parent.review, consents: parent.consents };
  const names = returningAliases(current);
  return mayNarrow(source, full, names) && identical(selectedRows(full, names), current.consents)
    && !full.consents.some((c) => c.reference === current.review || ("original" in c && c.original.sourceReview === current.review));
}

export async function narrowRestricted(generation: string, source: Rebuild, offer: RestrictedReview, names: string[]): Promise<RestrictedReview> {
  if (!generation || !validSource(source) || !mayNarrow(source, offer, names)) throw new Error();
  const selected = [...names];
  const reply = await request<{
    status: string; ticket: string; review: string; groupReview: string;
    readmittedAccounts: string[]; terms: Terms; consents: Consent[]; validUntilMs: number;
  }>(generation, {
    type: "narrowReadmission", ticket: offer.ticket, review: offer.review, readmittedAccounts: selected,
  });
  if (!fields(reply, 8) || reply.status !== "narrowed" || reply.ticket !== offer.ticket
    || reply.groupReview !== offer.review || !identical(reply.readmittedAccounts, selected)
    || !same(reply.terms, offer.terms) || reply.validUntilMs !== offer.validUntilMs
    || !identical(reply.consents, selectedRows(offer, selected))) throw new Error();
  const reduced = { ...offer, review: reply.review, consents: reply.consents,
    parent: { review: offer.review, consents: offer.consents } };
  if (!validSource(source) || !approvedReview(source, reduced)) throw new Error();
  return reduced;
}

export async function confirmRestricted<T>(generation: string, source: Rebuild, offer: RestrictedReview) {
  if (!generation || !validSource(source) || !approvedReview(source, offer)) throw new RestrictedRenewalDeclined();
  const { ticket, terms, review, consents } = offer;
  const { scopeKey, renewalReview } = source;
  const previousFunding = source.evidence.previousFunding;
  const previousAccounts = originalPayers(source.evidence);
  const retireLapsed = !!source.evidence.lapsedAccounts;
  const retireExpiredPayers = !!source.evidence.expiredPayers;
  const retireInactive = !!source.evidence.inactiveAccounts;
  const retireUnused = !!source.evidence.unusedAccounts;
  const mixed = !!source.exitingAccounts && (retireLapsed || retireInactive || retireUnused);
  const names = returningAliases(offer);
  const readmitted = !source.readmitGroup && names.length === 1 ? names[0] : undefined;
  const groupReview = offer.parent?.review;
  const group = source.readmitGroup ? names : undefined;
  const r = await request<Receipt<T>>(generation, {
    type: "confirm", ticket, terms, review, consents, scopeKey, renewalReview, confirmed: true, restrictDispatch: true,
    ...(previousFunding ? { previousFunding } : {}),
    ...(readmitted ? { readmittedAccount: readmitted } : {}),
    ...(group ? { readmittedAccounts: group } : {}),
    ...(groupReview ? { groupReview } : {}),
    ...depthFields(source),
    ...(previousAccounts ? { previousAccounts } : {}),
    ...(source.exitingAccounts ? { exitingAccounts: source.exitingAccounts } : {}),
    ...(source.voluntaryPayers ? { voluntaryPayers: source.voluntaryPayers } : {}),
    ...(mixed ? { combinedExit: true } : {}),
    ...(retireUnused ? { retireUnused: true } : {}),
    ...(retireInactive ? { retireInactive: true } : {}),
    ...(retireLapsed ? { retireLapsed: true } : {}),
    ...(retireExpiredPayers ? { retireExpiredPayers: true } : {}),
    ...(source.evidence.endedPayers ? { endedPayers: source.evidence.endedPayers } : {}),
  });
  if (!fields(r, (source.evidence.expiredRoster ? 15 : mixed ? 14 : retireExpiredPayers ? 13 : source.exitingAccounts || retireInactive || retireUnused || retireLapsed ? 12 : previousAccounts ? 11 : previousFunding ? 10 : 9)
    + Number(!!source.voluntaryPayers) + Number(!!source.evidence.endedPayers) + Number(!!source.evidence.exhaustedPayers) + Number(names.length > 0)
    + Number(!!groupReview) + Object.keys(depthFields(source)).length)
    || Object.hasOwn(r, "replacementGapPeriods") !== !!source.replacementGapPeriods
    || r.replacementGapPeriods !== source.replacementGapPeriods
    || Object.hasOwn(r, "replacementRemainingPeriods") !== !!source.replacementRemainingPeriods
    || r.replacementRemainingPeriods !== source.replacementRemainingPeriods
    || Object.hasOwn(r, "singleGapPeriods") !== !!source.singleGapPeriods || r.singleGapPeriods !== source.singleGapPeriods
    || Object.hasOwn(r, "remainingPeriods") !== !!source.remainingPeriods || r.remainingPeriods !== source.remainingPeriods
    || Object.hasOwn(r, "staggeredPeriods") !== !!source.staggeredPeriods || r.staggeredPeriods !== source.staggeredPeriods
    || Object.hasOwn(r, "absentPeriods") !== !!source.absentPeriods || r.absentPeriods !== source.absentPeriods
    || Object.hasOwn(r, "repeatedPeriods") !== !!source.repeatedPeriods || r.repeatedPeriods !== source.repeatedPeriods
    || Object.hasOwn(r, "rejoinedPeriods") !== !!source.rejoinedPeriods || r.rejoinedPeriods !== source.rejoinedPeriods
    || Object.hasOwn(r, "reviewedPeriods") !== !!source.reviewedPeriods || r.reviewedPeriods !== source.reviewedPeriods
    || Object.hasOwn(r, "reductions") !== !!source.reductions || r.reductions !== source.reductions
    || Object.hasOwn(r, "groupReview") !== !!groupReview || r.groupReview !== groupReview
    || Object.hasOwn(r, "readmittedAccounts") !== !!group || !identical(r.readmittedAccounts, group)
    || Object.hasOwn(r, "readmittedAccount") !== !!readmitted || r.readmittedAccount !== readmitted
    || Object.hasOwn(r, "exhaustedPayers") !== !!source.evidence.exhaustedPayers
    || !identical(r.exhaustedPayers, source.evidence.exhaustedPayers)
    || Object.hasOwn(r, "endedPayers") !== !!source.evidence.endedPayers
    || !identical(r.endedPayers, source.evidence.endedPayers)
    || Object.hasOwn(r, "retireExpiredPayers") !== retireExpiredPayers || (retireExpiredPayers && r.retireExpiredPayers !== true)
    || Object.hasOwn(r, "retireLapsed") !== retireLapsed || (retireLapsed && r.retireLapsed !== true)
    || Object.hasOwn(r, "retireInactive") !== retireInactive || (retireInactive && r.retireInactive !== true)
    || Object.hasOwn(r, "retireUnused") !== retireUnused || (retireUnused && r.retireUnused !== true)
    || !sameSelection(source, r) || r.previousAccounts !== previousAccounts
    || Object.hasOwn(r, "previousAccounts") !== (previousAccounts !== undefined)
    || r.previousFunding !== previousFunding || r.status !== "applied" || !uuid(r.operationId) || r.operationId === ticket || r.ticket !== ticket
    || r.review !== review || r.scopeKey !== scopeKey || r.renewalReview !== renewalReview
    || !same(r.terms, terms) || !identical(consents, r.consents) || !future(terms.resetAtMs)
    || Date.now() < offer.asOfMs) throw new Error();
  return { id: r.operationId, budget: r.budget };
}
