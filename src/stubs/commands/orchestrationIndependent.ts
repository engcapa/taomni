// Browser-only signed-period examples for the explicit budget-renewal fixture.
// No desktop authorization, persistent write or provider admission is simulated.
import type { IndependentAccount, IndependentEvidence } from "../../lib/orchestration/independentPeriods";
import { localExample } from "./orchestrationLocalPeriod";

type Budget = { renewalReview: string; scopeKey: string; resetAtMs: number; carryReview?: string; restrictedFunding?: { review: string; accounts?: number } };
type Header = Pick<Budget, "scopeKey" | "resetAtMs" | "renewalReview"> & {
  target: { runId: string }; checked: number; turns: number; ticket: string; expiresAtMs: number; limit: number;
};

const inactive = () => new URLSearchParams(location.search).get("unusedLimit") === "inactive";

const paidExpiry = () => new URLSearchParams(location.search).has("paidExpiry");
const lapsed = () => new URLSearchParams(location.search).get("unusedLimit") === "lapsed";
const departure = () => lapsed() ? "lapsed" : inactive() ? "inactive" : "unused";
const retirement = () => lapsed() ? "recheckLapsed" : inactive() ? "recheckInactive" : "recheckUnused";
const elapsed = (header: Header, alias: string) => ({
  accountAlias: alias.repeat(16), provider: "claude-code", issuerAlias: "2".repeat(16), lapsed: true,
  limitNano: "4000000001", resetAtMs: header.resetAtMs, sourceReview: "7".repeat(64),
  ...(new URLSearchParams(location.search).has("lapsedFree") ? {} : {
    earlier: { settledNano: "1500000000", remainingNano: "2500000001", turns: 2, periods: 1 },
  }),
});
const mixed = () => new URLSearchParams(location.search).has("mixedExits");
const exhaustedPayers = () => new URLSearchParams(location.search).has("exhaustedPayers");
const endedPayers = () => paidExpiry() && new URLSearchParams(location.search).has("endedPayers");
const voluntary = () => paidExpiry() && new URLSearchParams(location.search).has("voluntaryPayers");
export const threePayers = () => (mixed() || voluntary()) && new URLSearchParams(location.search).has("thirdPayer");
export const groupSize = () => (threePayers() ? 3 : 2) + Number(mixed());
const expiredRoster = () => mixed() && paidExpiry() && new URLSearchParams(location.search).has("expiredRoster");

let pending: { group: boolean; phase: "reading" | "ready" | "checking"; header: Header; account: string } | undefined;

export function resetIndependentExample() {
  edit = undefined;
  limited = undefined;
  pending = undefined;
}

export function independentMode() {
  return typeof window !== "undefined" ? new URLSearchParams(window.location.search).get("independentPeriods") : null;
}

function evidence(header: Header, account: Budget, mode: string, group = false): IndependentEvidence {
  const { comparison, accounts } = localExample(header, {
    expectedResetAtMs: header.resetAtMs, resetAtMs: Date.UTC(2098, 0, 1), limitNano: "4000000000",
  });
  const gap = mode === "gap";
  const ambiguous = mode === "identity" || mode === "duplicate";
  const frozen = !!account.carryReview;
  const state: IndependentAccount["state"] = gap ? "gap" : ambiguous ? "ambiguous" : frozen ? "frozen"
    : mode === "replace" ? "expiredUnused" : mode === "personal" ? "missing" : mode === "withdraw" || mode === "restricted" ? "running"
    : account.resetAtMs > Date.now() ? "running" : "eligible";
  const [expired, active] = accounts;
  const history = expired.reports.slice(0, 1);
  if (gap) history.push({
    ...expired.reports[1], startMs: Date.UTC(2019, 11, 27), endMs: Date.UTC(2019, 11, 28),
    issuedAtMs: Date.UTC(2019, 11, 28), observedAtMs: Date.UTC(2019, 11, 28),
  });
  active.reports[1].endMs = Date.UTC(2099, 0, 1);
  if (mode === "restricted" && new URLSearchParams(window.location.search).has("paidLimit")) {
    const endMs = active.reports[1].endMs;
    active.currency = "USD";
    active.reports = [{ ...active.reports[0], endMs }];
    Object.assign(comparison.windows[1], { endMs, currency: "USD", grossNano: "1750000001", netNano: "1000000000" });
  }
  const rows = [expired, active].map<IndependentAccount>(({ review: _ignored, ...rest }, index) => index === 0
    ? { ...rest, reports: history, gap, current: false, state: "ended" }
    : { ...rest, current: true, gap: false, state,
      ...(state === "eligible" ? { reference: header.ticket.replaceAll("-", "").repeat(2) } : {}) });
  if (group && !frozen && mode === "restricted" && header.turns === (threePayers() ? 3 : 2)) {
    const endMs = Date.UTC(2099, 0, 1);
    const payers = rows.map<IndependentAccount>((row, i) => {
      Object.assign(comparison.windows[i], { endMs });
      return { ...row, current: true, state: "current", reports: [{ ...row.reports[0], endMs }] };
    });
    if (threePayers()) {
      const accountAlias = "f".repeat(16);
      comparison.accounts = 3;
      comparison.windows[1].turns = 1;
      comparison.windows.push({ ...comparison.windows[1], accountAlias });
      payers.push({ ...payers[1], accountAlias });
    }
    if (endedPayers()) {
      const signedEnd = Date.UTC(2020, 0, 2);
      const row = payers[1];
      payers[1] = { ...row, state: "ended", current: false, reports: [{ ...row.reports[0], endMs: signedEnd }] };
      comparison.windows[1].endMs = signedEnd;
    }
    const payerHistory = payers.map(({ accountAlias }, i) => ({ accountAlias,
      earlier: i === 0 ? null : { settledNano: "1000000000", turns: 2, periods: 1 },
    }));
    const retiring = { accountAlias: "7".repeat(16), provider: "claude-code", issuerAlias: "2".repeat(16),
      limitNano: "4000000001", resetAtMs: Date.UTC(2098, 6, 1), sourceReview: "7".repeat(64) };
    const idle = !mixed() ? {} : lapsed() ? { lapsedAccounts: [elapsed(header, "7")] } : inactive()
      ? { inactiveAccounts: [{ ...retiring, earlier: { settledNano: "1500000000", remainingNano: "2500000001", turns: 2, periods: 1 } }] }
      : { unusedAccounts: [retiring] };
    return { accounts: payers, ...idle, gap, ambiguous, frozen, allCurrent: !endedPayers(), previousFunding: "6".repeat(64),
      ...(exhaustedPayers() ? { exhaustedPayers: [{ accountAlias: payers[1].accountAlias,
        limitNano: "2000000000", resetAtMs: paidExpiry() ? header.resetAtMs : Date.UTC(2098, 6, 1) }] } : {}),
      ...(endedPayers() ? { endedPayers: [payers[1].accountAlias] } : {}),
      ...(expiredRoster() ? { expiredRoster: true as const } : {}),
      ...(paidExpiry() ? { expiredPayers: [{ accountAlias: payers[1].accountAlias, resetAtMs: header.resetAtMs }] } : {}),
      payerHistory, asOfMs: Date.now(), comparison };
  }
  if (header.turns === 1 && mode === "restricted" && !frozen) {
    const row: IndependentAccount = { ...rows[1], state: "current" };
    if (lapsed()) {
      return { accounts: [row], gap, ambiguous, frozen, allCurrent: true, previousFunding: "6".repeat(64),
        payerHistory: [{ accountAlias: row.accountAlias, earlier: null }], lapsedAccounts: [elapsed(header, "1")],
        asOfMs: Date.now(), comparison: { ...comparison, accounts: 1, windows: [{ ...comparison.windows[1], turns: 1 }] } };
    }
    if (inactive()) {
      return { accounts: [row], gap, ambiguous, frozen, allCurrent: true, previousFunding: "6".repeat(64),
        payerHistory: [{ accountAlias: row.accountAlias, earlier: null }],
        inactiveAccounts: [{ accountAlias: "1".repeat(16), provider: "claude-code", issuerAlias: "2".repeat(16),
          earlier: { settledNano: "1500000000", remainingNano: "2500000001", turns: 2, periods: 1 },
          limitNano: "4000000001", resetAtMs: Date.UTC(2098, 6, 1), sourceReview: "7".repeat(64) }],
        asOfMs: Date.now(), comparison: { ...comparison, accounts: 1, windows: [{ ...comparison.windows[1], turns: 1 }] } };
    }
    if (new URLSearchParams(window.location.search).has("unusedLimit")) {
      return { accounts: [row], gap, ambiguous, frozen, allCurrent: true, previousFunding: "6".repeat(64),
        payerHistory: [{ accountAlias: row.accountAlias, earlier: null }],
        unusedAccounts: [{ accountAlias: "1".repeat(16), provider: "claude-code", issuerAlias: "2".repeat(16),
          limitNano: "4000000001", resetAtMs: Date.UTC(2098, 6, 1), sourceReview: "7".repeat(64) }],
        asOfMs: Date.now(), comparison: { ...comparison, accounts: 1, windows: [{ ...comparison.windows[1], turns: 1 }] } };
    }
    const earlier = new URLSearchParams(window.location.search).has("earlierPaid");
    return { accounts: [row], gap, ambiguous, frozen, allCurrent: true, previousFunding: "6".repeat(64),
      ...(earlier ? { priorUsage: { settledNano: "1000000000", turns: 2, periods: 1 } } : {}),
      asOfMs: Date.now(), comparison: { ...comparison, accounts: 1, windows: [{ ...comparison.windows[1], turns: header.turns }] } };
  }
  if (mode === "partial") rows[1].reports[0].usedNano = "0";
  return { accounts: rows, gap, ambiguous, frozen, allCurrent: false, asOfMs: Date.now(), comparison };
}

export function independentFixture(operation: Record<string, unknown>, run: Budget, account: Budget) {
  const mode = independentMode();
  if (!mode || run.resetAtMs > Date.now()) throw new Error();
  const retiring = operation.type === "recheckUnused" || operation.type === "recheckInactive" || operation.type === "recheckLapsed";
  if (retiring && operation.type !== retirement()) throw new Error();
  const roster = operation.type === "recheckExpiredRoster";
  const group = roster || operation.type === "recheckGroup" || operation.type === "recheckExpiredPayers" || retiring;
  if (group && roster !== expiredRoster()) throw new Error();
  if (group && endedPayers() !== (operation.includeEndedSubscriptions === true)) throw new Error();
  if (group && paidExpiry() !== (roster || operation.type === "recheckExpiredPayers")) throw new Error();
  if (group && (roster || retiring) !== new URLSearchParams(location.search).has("unusedLimit")) throw new Error();
  if (operation.type === "begin" || operation.type === "recheck" || group) {
    if (group && (!run.restrictedFunding || operation.previousFunding !== run.restrictedFunding.review
      || operation.previousAccounts !== groupSize() || run.restrictedFunding.accounts !== groupSize())) throw new Error();
    const single = operation.type === "recheck";
    if (single && (mode !== "restricted" || run.carryReview || !run.restrictedFunding
      || run.restrictedFunding.review !== operation.previousFunding)) throw new Error();
    if (run.scopeKey !== operation.scopeKey || run.renewalReview !== operation.renewalReview
      || operation.runId !== "run-billing-1") throw new Error();
    resetIndependentExample();
    const common = { scopeKey: run.scopeKey, target: { runId: "run-billing-1" }, renewalReview: run.renewalReview,
      resetAtMs: run.resetAtMs, limit: 1024 };
    if (mode === "limit") return { ...common, status: "limit", turns: 1025 };
    if (mode === "absent") return { ...common, status: "absent", turns: 1 };
    const short = new URLSearchParams(location.search).get("comparisonWindow") === "short";
    const header = { ...common, turns: single || (retiring && !mixed()) ? 1 : mode === "bulk" ? 131 : account.carryReview ? 4 : group && threePayers() ? 3 : 2,
      ticket: crypto.randomUUID(), checked: 0, expiresAtMs: Date.now() + (short ? 5000 : 300000) };
    pending = { group, phase: "reading", header, account: account.renewalReview };
    return { ...header, status: "scanning", selecting: false };
  }
  const current = pending;
  const header = current?.header;
  if (!current || !header || operation.ticket !== header.ticket || header.expiresAtMs <= Date.now()
    || header.renewalReview !== run.renewalReview || current.account !== account.renewalReview) throw new Error();
  if (operation.type === "cancel") {
    resetIndependentExample();
    return { status: "cancelled", ticket: header.ticket };
  }
  if (operation.type === "select") {
    const row = evidence(header, account, mode).accounts[1];
    if (current.phase !== "ready" || operation.confirmed !== true || operation.accountAlias !== row.accountAlias
      || !row.reference || operation.reference !== row.reference) throw new Error();
    current.phase = "checking";
    header.checked = 0;
    return { ...header, status: "scanning", selecting: true };
  }
  if (current.phase === "ready" || operation.type !== "advance" || operation.checked !== header.checked) throw new Error();
  header.checked = Math.min(header.checked + 16, header.turns);
  const selecting = current.phase === "checking";
  if (header.checked < header.turns) return { ...header, status: "scanning", selecting };
  const view = evidence(header, account, mode, current.group);
  const row = view.accounts[1];
  if (!selecting) {
    current.phase = "ready";
    if (!row?.reference) resetIndependentExample();
    return { ...header, status: "compared", ...view };
  }
  resetIndependentExample();
  if (mode === "changed" || !row.reference) throw new Error();
  const asOfMs = Date.now() - (mode === "priorSelection" ? 300000 : 0);
  return { ...header, status: "selected", asOfMs, route: {
    accountAlias: row.accountAlias, provider: row.provider, endMs: row.reports[1].endMs,
    reference: row.reference, scopeKey: account.scopeKey, resetAtMs: account.resetAtMs,
    renewalReview: mode === "stale" ? "7".repeat(64) : account.renewalReview,
  } };
}

let edit: {
  header: Header; participant: unknown; action: "set" | "withdraw" | "replace"; limitNano: string; resetAtMs: number;
} | undefined;

export function personalLimitFixture(op: Record<string, unknown>) {
  const mode = independentMode();
  if (!["personal", "withdraw", "replace"].includes(mode ?? "")) throw new Error();
  if (op.type === "begin") {
    const who = op.participant as { accountAlias?: string };
    const change = op.change as { type?: string; limitNano: string; resetAtMs: number };
    const action = mode === "replace" ? (change?.type === "withdraw" ? "withdraw" : "replace")
      : mode === "personal" ? "set" : "withdraw";
    if (op.runId !== "run-billing-1" || op.scopeKey !== "run:run-billing-1" || typeof op.renewalReview !== "string"
      || who?.accountAlias !== "e".repeat(16) || change?.type !== action) throw new Error();
    const header: Header = { scopeKey: op.scopeKey, renewalReview: op.renewalReview, target: { runId: op.runId },
      resetAtMs: Date.UTC(2020, 0, 1), checked: 0, turns: 2, limit: 1024, ticket: crypto.randomUUID(),
      expiresAtMs: Date.now() + 299_000 };
    edit = { header, participant: who, action,
      limitNano: action !== "withdraw" ? change.limitNano : "2500000000",
      resetAtMs: action !== "withdraw" ? change.resetAtMs
        : mode === "replace" ? Date.UTC(2020, 0, 8) : Date.UTC(2098, 0, 1) };
    return { ...header, status: "scanning" };
  }
  const next = edit;
  if (!next || op.ticket !== next.header.ticket) throw new Error();
  if (op.type === "cancel") {
    edit = undefined;
    return { status: "cancelled", ticket: op.ticket };
  }
  if (op.type !== "advance" || op.checked !== 0 || next.header.checked !== 0) {
    edit = undefined;
    throw new Error("Native approval required");
  }
  next.header.checked = 2;
  const { target, ticket, scopeKey, renewalReview, checked, turns, expiresAtMs } = next.header;
  return { status: "review", target, ticket, scopeKey, renewalReview, checked, turns, expiresAtMs,
    participant: next.participant, action: next.action, limitNano: next.limitNano, resetAtMs: next.resetAtMs,
    ...(mode === "replace" ? { previous: { startMs: Date.UTC(2019, 11, 9), endMs: Date.UTC(2020, 0, 9),
      revision: "7", issuedAtMs: Date.UTC(2020, 0, 3), resetAtMs: Date.UTC(2020, 0, 8), limitNano: "2500000000" } } : {}),
    validUntilMs: Date.UTC(2099, 0, 1), review: "9".repeat(64) };
}

type FullReturn = { retained: bigint; consents: unknown[] };
let limited: {
  singleGap?: "paid" | "unused"; remainingHistory?: "paid" | "unused"; staggered?: boolean; absentHistory?: boolean;
  repeatedHistory?: boolean; rejoinedHistory?: boolean; retainedHistory?: boolean; series?: boolean;
  full?: FullReturn; returnPayer?: "paid" | "unused" | "all"; exitingAccounts?: string[]; voluntaryPayers?: string[];
  group: boolean; header: Header; terms: { limitNano: string; resetAtMs: number };
} | undefined;

// Model the review only. A signed rollover or managed dispatch requires
// the real writer and is deliberately unavailable to a browser example.
export function restrictedFixture(op: Record<string, unknown>, run: Budget, account: Budget) {
  // Three older paying accounts exercise the selection boundary only.
  if ((threePayers() && !voluntary()) || independentMode() !== "restricted" || run.resetAtMs > Date.now()) throw new Error();
  const roster = op.type === "recheckExpiredRoster";
  const combined = roster || op.type === "recheckMixed";
  if (combined && (!mixed() || op.retire !== departure())) throw new Error();
  const retiring = combined || op.type === "recheckUnused" || op.type === "recheckInactive" || op.type === "recheckLapsed";
  if (!combined && retiring && op.type !== retirement()) throw new Error();
  const expired = roster || op.type === "recheckExpiredPayers";
  const replacement = op.type === "replacePayer";
  if (replacement && (op.previousAccounts !== 2 || !["unused", "inactive"].includes(String(op.readmit)))) throw new Error();
  const returnPayer = replacement ? op.readmit === "inactive" ? "paid" : "unused"
    : op.type === "readmitGroup" ? "all"
    : op.type === "readmitInactive" ? "paid" : op.type === "readmitUnused" ? "unused" : undefined;
  const query = new URLSearchParams(location.search);
  const requested = query.get("reviewDuration");
  const duration = requested && /^(8|9|10|11|12)$/.test(requested) ? Number(requested) : undefined;
  const absentDuration = query.get("absentReturn") === "extended" ? duration ?? 8 : 5;
  const repeated = query.get("repeatedReturn");
  const lastRepeated = repeated === "last-paid" || repeated === "last-unused";
  if (lastRepeated && returnPayer && !Object.hasOwn(op, "repeatedPeriods")) throw new Error();
  const staggered = Object.hasOwn(op, "staggeredPeriods");
  const remaining = query.get(staggered ? "staggeredReturn" : "remainingReturn");
  if (staggered || Object.hasOwn(op, "remainingPeriods")) {
    if (returnPayer !== "all" || op.previousAccounts !== 2
      || (staggered ? op.staggeredPeriods !== (duration ?? 3) : op.remainingPeriods !== (duration ?? 2))
      || (remaining !== "paid" && remaining !== "unused")
      || query.has(staggered ? "remainingReturn" : "staggeredReturn")
      || (staggered && Object.hasOwn(op, "remainingPeriods"))
      || ["singleGapPeriods", "replacementGapPeriods", "reductions", "reviewedPeriods", "rejoinedPeriods", "repeatedPeriods", "absentPeriods"]
        .some((key) => Object.hasOwn(op, key))) throw new Error();
  } else if (returnPayer && (remaining !== null || query.has("staggeredReturn"))) throw new Error();
  const jointReplacement = Object.hasOwn(op, "replacementRemainingPeriods");
  if (jointReplacement && (!replacement || op.replacementRemainingPeriods !== 2 || query.get("replacementRemaining") !== "2"
    || ["replacementGapPeriods", "singleGapPeriods", "remainingPeriods", "staggeredPeriods", "reductions",
      "reviewedPeriods", "rejoinedPeriods", "repeatedPeriods", "absentPeriods"].some((key) => Object.hasOwn(op, key)))) throw new Error();
  if (returnPayer && query.has("replacementRemaining") && !jointReplacement) throw new Error();
  const replacingEarlier = Object.hasOwn(op, "replacementGapPeriods");
  if (replacingEarlier && (!replacement || op.replacementGapPeriods !== 3 || query.get("replacementGap") !== "3"
    || ["singleGapPeriods", "reductions", "reviewedPeriods", "rejoinedPeriods", "repeatedPeriods", "absentPeriods"]
      .some((key) => Object.hasOwn(op, key)))) throw new Error();
  if (replacement && query.has("replacementGap") && !replacingEarlier) throw new Error();
  const singleGap = replacingEarlier ? returnPayer : query.get("singleGap");
  if (Object.hasOwn(op, "singleGapPeriods") && (returnPayer !== "all" || op.singleGapPeriods !== 3
    || (singleGap !== "paid" && singleGap !== "unused") || op.previousAccounts !== 2
    || ["reductions", "reviewedPeriods", "rejoinedPeriods", "repeatedPeriods", "absentPeriods"]
      .some((key) => Object.hasOwn(op, key)))) throw new Error();
  if (Object.hasOwn(op, "absentPeriods") && (returnPayer !== "all" || op.absentPeriods !== absentDuration
    || ["reductions", "reviewedPeriods", "rejoinedPeriods", "repeatedPeriods"].some((key) => Object.hasOwn(op, key))
    || op.previousAccounts !== 2 || !query.has("absentReturn"))) throw new Error();
  if (Object.hasOwn(op, "repeatedPeriods") && (returnPayer !== "all" || op.repeatedPeriods !== (duration ?? 5)
    || Object.hasOwn(op, "reductions") || Object.hasOwn(op, "reviewedPeriods") || op.previousAccounts !== 2
    || Object.hasOwn(op, "rejoinedPeriods") || !query.has("repeatedReturn"))) throw new Error();
  if (Object.hasOwn(op, "rejoinedPeriods") && (returnPayer !== "all" || op.rejoinedPeriods !== (duration ?? 2)
    || Object.hasOwn(op, "reductions") || Object.hasOwn(op, "reviewedPeriods") || op.previousAccounts !== 2
    || !query.has("partialReturn"))) throw new Error();
  if (Object.hasOwn(op, "reviewedPeriods") && (returnPayer !== "all" || op.reviewedPeriods !== (duration ?? 2)
    || Object.hasOwn(op, "reductions") || !query.has("unchangedGroup"))) throw new Error();
  if (Object.hasOwn(op, "reductions") && (returnPayer !== "all" || op.reductions !== 2 || !query.has("previousCuts"))) throw new Error();
  if (returnPayer && (!query.has("returnPayer") || (query.get("returnPayer") === "paid") !== (returnPayer === "paid")
    || (query.get("returnPayer") === "all") !== (returnPayer === "all")
    || !run.restrictedFunding
    || op.previousFunding !== run.restrictedFunding.review || op.previousAccounts !== run.restrictedFunding.accounts
    || (op.exitingAccounts !== undefined) !== replacement || op.voluntaryPayers !== undefined)) throw new Error();
  if (returnPayer || expired || op.type === "begin" || op.type === "recheck" || op.type === "recheckGroup" || op.type === "recheckSubset" || retiring) {
    if (endedPayers() !== (op.includeEndedSubscriptions === true)) throw new Error();
    if (roster !== expiredRoster() || retiring !== new URLSearchParams(location.search).has("unusedLimit")) throw new Error();
    const subset = replacement || expired || combined || op.type === "recheckSubset";
    if (expired !== paidExpiry() || (expired && (!Array.isArray(op.exitingAccounts)
      || !op.exitingAccounts.includes("e".repeat(16))))) throw new Error();
    if ((op.type === "recheckGroup" || subset || retiring) && (!run.restrictedFunding || op.previousFunding !== run.restrictedFunding.review
      || op.previousAccounts !== groupSize() || run.restrictedFunding.accounts !== groupSize())) throw new Error();
    if (op.type === "recheck" && (!run.restrictedFunding || op.previousFunding !== run.restrictedFunding.review)) throw new Error();
    if (op.scopeKey !== run.scopeKey || op.runId !== "run-billing-1" || op.renewalReview !== run.renewalReview
      || run.carryReview || account.carryReview) throw new Error();
    const terms = op.terms as { limitNano: string; resetAtMs: number };
    const header = { scopeKey: run.scopeKey, target: { runId: op.runId }, renewalReview: run.renewalReview,
      resetAtMs: run.resetAtMs, checked: 0, turns: op.type === "recheck" || (returnPayer && op.previousAccounts === 1) || (retiring && !mixed()) ? 1 : threePayers() ? 3 : 2, limit: 1024, ticket: crypto.randomUUID(),
      expiresAtMs: Date.now() + 299_000 };
    const entries = op.exitingAccounts;
    if (exhaustedPayers() && (!subset || !Array.isArray(entries) || !entries.includes("e".repeat(16)))) throw new Error();
    const extra = op.voluntaryPayers;
    if (extra !== undefined && (!voluntary() || !threePayers() || !Array.isArray(extra) || extra.length !== 1
      || !["1".repeat(16), "f".repeat(16)].includes(extra[0]))) throw new Error();
    if (subset && (!Array.isArray(entries) || entries.length !== (extra ? 2 : 1)
      || (extra ? JSON.stringify(entries) !== JSON.stringify([extra[0], "e".repeat(16)].sort())
        : !["1".repeat(16), "e".repeat(16)].includes(entries[0])))) throw new Error();
    const selected = subset ? { exitingAccounts: (entries as string[]).slice(),
      ...(extra ? { voluntaryPayers: (extra as string[]).slice() } : {}) } : {};
    limited = { ...selected,
      singleGap: (replacingEarlier || op.singleGapPeriods === 3)
        && (singleGap === "paid" || singleGap === "unused") ? singleGap : undefined,
      absentHistory: op.absentPeriods === absentDuration,
      staggered, remainingHistory: jointReplacement ? returnPayer === "paid" ? "paid" : "unused"
        : remaining === "paid" || remaining === "unused" ? remaining : undefined,
      repeatedHistory: op.repeatedPeriods === (duration ?? 5),
      rejoinedHistory: jointReplacement || staggered || op.rejoinedPeriods === (duration ?? 2) || op.remainingPeriods === (duration ?? 2),
      retainedHistory: op.reviewedPeriods === (duration ?? 2), series: op.reductions === 2, returnPayer, group: op.type === "recheckGroup" || subset || mixed()
      || (returnPayer !== undefined && op.previousAccounts === 2), header, terms };
    return { ...header, terms, ...selected, ...(combined ? { combinedExit: true } : {}), status: "scanning" };
  }
  if (!limited || op.ticket !== limited.header.ticket) throw new Error();
  const { header, terms, group, series, singleGap: gap, retainedHistory, rejoinedHistory, repeatedHistory,
    remainingHistory, staggered: separateExits, absentHistory, full, exitingAccounts, voluntaryPayers, returnPayer: limitedReturn } = limited;
  limited = undefined;
  if (op.type === "cancel") return { status: "cancelled", ticket: header.ticket };
  const end = Date.UTC(2098, 6, 1);
  if (op.type === "narrowReadmission") {
    const names = op.readmittedAccounts;
    if (!full || op.review !== "8".repeat(64) || limitedReturn !== "all"
      || !Array.isArray(names) || names.length !== 1 || Object.keys(op).length !== 4) throw new Error();
    const index = ["7".repeat(16), "9".repeat(16)].indexOf(names[0]);
    if (index < 0 || full.retained + [2500000001n, 1250000000n][index] < BigInt(terms.limitNano)) throw new Error();
    limited = { group, header, terms, returnPayer: limitedReturn };
    return { status: "narrowed", ticket: header.ticket, groupReview: op.review, review: "e".repeat(64),
      terms, readmittedAccounts: names, validUntilMs: end,
      consents: [...full.consents.slice(0, -2), full.consents.at(index - 2)] };
  }
  const paid = new URLSearchParams(window.location.search).has("paidLimit");
  const earlier = paid && header.turns === 1 && new URLSearchParams(window.location.search).has("earlierPaid");
  const after = group ? 2 : 1;
  const view = evidence(header, account, "restricted", group);
  const finalRepeat = lastRepeated && repeatedHistory;
  const sole = finalRepeat || !!gap || !!remainingHistory || (absentHistory && query.get("absentReturn") === "single");
  const absentChain = (latest: 1 | 5) => {
    if (!absentHistory) return {};
    const prior = (step: number, before: number, after: number) => ({
      closedAtMs: Date.UTC(2019, 12 - step, 1), approvedAtMs: Date.UTC(2019, 12 - step, 2), before, after,
    });
    const offset = absentDuration - 5;
    const leftAgain = (step: number) => ({
      accountAlias: "7".repeat(16), leftStepsBack: step + offset, latestExit: 1 + offset,
    });
    const periods = [
      ...Array.from({ length: offset }, (_, i) => prior(i + 1, 2, 2)),
      prior(1 + offset, 3, 2),
      { ...prior(2 + offset, 2, 3), pastReturns: [leftAgain(3)] },
      prior(3 + offset, 3, 2),
      { ...prior(4 + offset, 1, 3), pastReturns: [
        leftAgain(5), { accountAlias: view.accounts[1].accountAlias, leftStepsBack: 5 + offset },
      ] },
      prior(5 + offset, sole ? 3 : 4, 1),
    ];
    const stepsBack = latest + offset;
    const { closedAtMs, approvedAtMs } = periods[stepsBack - 1];
    return { reduction: { stepsBack, closedAtMs, approvedAtMs, periods } };
  };
  const continuousHistory = () => {
    if (gap) {
      const periods = [0, 1, 2].map((i) => ({
        before: i === 2 ? after + 1 : after, after,
        closedAtMs: Date.UTC(2019, 11 - i, 1), approvedAtMs: Date.UTC(2019, 11 - i, 2),
      }));
      const { closedAtMs, approvedAtMs } = periods[2];
      return { reduction: { stepsBack: 3, closedAtMs, approvedAtMs, periods } };
    }
    if (!repeatedHistory && !rejoinedHistory && !retainedHistory) return {};
    const length = repeatedHistory ? 5 : separateExits ? 3 : 2;
    const offset = (duration ?? length) - length;
    const step = (index: number, before: number, after: number, exit?: number) => ({
      before, after,
      closedAtMs: Date.UTC(2019, 11 - index, 1),
      approvedAtMs: Date.UTC(2019, 11 - index, 2),
      ...(exit ? { rejoined: [{ accountAlias: view.accounts[1].accountAlias, leftStepsBack: exit + offset }] } : {}),
    });
    const periods = Array.from({ length: offset }, (_, i) => step(i, after, after));
    if (repeatedHistory) {
      periods.push(step(offset, 1, 2, 2), step(offset + 1, 2, 1), step(offset + 2, 2, 2),
        step(offset + 3, 1, 2, 5), step(offset + 4, finalRepeat ? 3 : 4, 1));
    } else if (separateExits) {
      const restoredPayerLeftFirst = remainingHistory === "paid";
      periods.push(step(offset, 1, 2, restoredPayerLeftFirst ? 3 : 2), step(offset + 1, 2, 1), step(offset + 2, 3, 2));
    } else if (rejoinedHistory) {
      periods.push(step(offset, 1, 2, 2), step(offset + 1, remainingHistory ? 3 : 4, 1));
    } else {
      periods.push(step(offset, after + 2, after), step(offset + 1, after + 2, after + 2));
    }
    const stepsBack = offset + (retainedHistory ? 1 : separateExits && remainingHistory === "paid" ? 2 : length);
    const { closedAtMs, approvedAtMs } = periods[stepsBack - 1];
    return { reduction: { stepsBack, closedAtMs, approvedAtMs, periods } };
  };
  const history = continuousHistory();
  const previousDebit = limitedReturn === "paid" || (limitedReturn === "all" && gap !== "unused"
    && remainingHistory !== "unused" && !(finalRepeat && repeated === "last-unused"));
  const extraPayer = limitedReturn ? [{ type: previousDebit ? "readmitInactive" : "readmit", reference: "a".repeat(64), original: {
    accountAlias: "7".repeat(16), issuerAlias: "2".repeat(16), provider: "claude-code",
    limitNano: "4000000001", resetAtMs: end, sourceReview: "c".repeat(64),
    ...history,
    ...absentChain(1),
    ...(series ? { reduction: { stepsBack: 1, closedAtMs: Date.UTC(2019, 11, 1), approvedAtMs: Date.UTC(2019, 11, 2) } } : {}),
    ...(previousDebit ? { earlier: { settledNano: "1500000000", remainingNano: "2500000001", periods: 2, turns: 3 } } : {}),
  } }] : [];
  const unspent = limitedReturn === "all" && !sole ? [{ type: "readmit", reference: "d".repeat(64), original: {
    accountAlias: "9".repeat(16), issuerAlias: "5".repeat(16), provider: "codex",
    limitNano: "1250000000", resetAtMs: end, sourceReview: "b".repeat(64),
    ...structuredClone(history),
    ...absentChain(5),
    ...(series ? { reduction: { stepsBack: 2, closedAtMs: Date.UTC(2019, 10, 1), approvedAtMs: Date.UTC(2019, 10, 2) } } : {}),
  } }] : [];
  const retained = group ? 5000000002n : earlier ? 2000000001n : paid ? 3000000001n : 4000000001n;
  if (op.type !== "advance" || op.checked !== 0 || header.checked !== 0
    || !/^[1-9]\d{0,17}$/.test(terms.limitNano) || BigInt(terms.limitNano) > retained
      + (previousDebit ? 2500000001n : limitedReturn ? 4000000001n : 0n) + (unspent.length ? 1250000000n : 0n)
    || terms.resetAtMs > end) throw new Error("Native approval required");
  header.checked = header.turns;
  const capacity = threePayers() && !voluntaryPayers ? 5000000002n
    : exitingAccounts?.includes("1".repeat(16)) ? 2000000001n : 3000000001n;
  const restored = limitedReturn === "paid" ? 2500000001n : limitedReturn === "unused" ? 4000000001n : 0n;
  if (exitingAccounts && BigInt(terms.limitNano) > capacity + restored) {
    throw new Error("The retained payer cannot cover this total");
  }
  limited = { group, header, terms, exitingAccounts, voluntaryPayers, returnPayer: limitedReturn };
  const leaving = view.lapsedAccounts ?? view.inactiveAccounts ?? view.unusedAccounts;
  if (leaving && !mixed()) return { ...header, terms, ...view, status: "review", review: "8".repeat(64),
    validUntilMs: end, consents: [
      { type: "continue", accountAlias: view.accounts[0].accountAlias, reference: "f".repeat(64),
        limitNano: "4000000001", settledNano: "1000000000", remainingNano: "3000000001", turns: 1, resetAtMs: end },
      { type: departure(), original: leaving[0], reference: "a".repeat(64) },
    ] };
  const result = { ...header, terms, ...view, ...(exitingAccounts ? { exitingAccounts } : {}),
    status: "review", review: "8".repeat(64), validUntilMs: end,
    ...(exitingAccounts && leaving ? { combinedExit: true } : {}),
    ...(voluntaryPayers ? { voluntaryPayers } : {}),
    consents: [...view.accounts.map((a, i) => ({ accountAlias: a.accountAlias, reference: String(i).repeat(64),
      ...(exitingAccounts?.includes(a.accountAlias) ? { type: "leave", limitNano: i === 1 && exhaustedPayers() ? "2000000000" : "4000000001",
        settledNano: "1000000000", earlierNano: i === 0 ? "0" : "1000000000", earlierPeriods: i ? 1 : 0, earlierTurns: i ? 2 : 0,
        remainingNano: i === 0 ? "3000000001" : i === 1 && exhaustedPayers() ? "0" : "2000000001", turns: 1, resetAtMs: paidExpiry() && i === 1 ? header.resetAtMs : end }
        : !a.current ? { type: "exclude" } : earlier || (group && i > 0) ? { type: "carry", limitNano: "4000000001",
        settledNano: "1000000000", earlierNano: "1000000000", earlierPeriods: 1, earlierTurns: 2,
        remainingNano: "2000000001", turns: 1, resetAtMs: end } : paid ? { type: "continue", limitNano: "4000000001",
        settledNano: "1000000000", remainingNano: "3000000001", turns: 1, resetAtMs: end }
        : { type: "include", limitNano: "4000000001", resetAtMs: end }) })),
    ...extraPayer, ...unspent,
    ...(leaving ? [{ type: departure(), original: leaving[0], reference: "a".repeat(64) }] : [])] };
  if (limitedReturn === "all" && !sole) limited.full = { retained, consents: result.consents };
  return result;
}
