import { invoke } from "@tauri-apps/api/core";
import { validNano } from "./nanoUsd";
import { checkedProgress, PERIOD_LIMIT, samePeriodTarget, type PeriodProgress, type PeriodRequest } from "./periodScan";
import { validWindowComparison, type BillingWindow, type WindowComparison } from "./periodWindows";
import { fields } from "./workerOperation";

export type LocalTerms = {
  expectedResetAtMs: number;
  resetAtMs: number;
  limitNano: string;
  carryReview?: string;
};

type Report = Pick<BillingWindow, "startMs" | "endMs" | "revision" | "observedAtMs" | "usedNano" | "grantedNano" | "remainingNano"> & {
  issuedAtMs: number;
};
export type LocalAccount = Pick<BillingWindow, "provider" | "issuerAlias" | "accountAlias" | "planId" | "currency"> & {
  reports: Report[];
  review: string;
};

export type RolloverReceipt = {
  accountScope?: true;
  review: string;
  turns: number;
  accounts: number;
  reports: number;
  held: number;
  resetAtMs: number;
  limitNano: string;
};

export type LocalOffer = {
  review: string;
  terms: LocalTerms;
  accounts: LocalAccount[];
  comparison: WindowComparison;
  receipt: RolloverReceipt;
};

type Reply = PeriodProgress & {
  accountScope?: true;
  status: string; scopeKey: string; renewalReview: string; limit: number;
  localPeriod: true; target: Parameters<typeof samePeriodTarget>[0]; boundary: LocalOffer;
};

type Outcome = { status: "absent" | "limit"; turns: number }
  | { status: "scanning"; progress: PeriodProgress }
  | { status: "ready"; progress: PeriodProgress; offer: LocalOffer };

const digest = (value: unknown) => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
const date = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 8.64e15;

// A principal, provider, local environment and exact run must all be
// present before offering a review of this specific composite policy.
export function accountProvider(scope: string, runId: string, reset: number): BillingWindow["provider"] | undefined {
  const match = /^acct:[a-zA-Z0-9._:-]{1,128}\|src:(claude-code|codex)\|env:local\|run:([a-zA-Z0-9._:-]{1,128})\|reset:([1-9]\d{0,15})$/.exec(scope);
  if (!match || match[2] !== runId || !date(reset) || Number(match[3]) > reset) return undefined;
  return match[1] === "codex" ? "codex" : "claude-code";
}

export function validLocalTerms(terms: LocalTerms) {
  return fields(terms, terms?.carryReview ? 4 : 3) && date(terms.expectedResetAtMs)
    && terms.expectedResetAtMs > 0 && terms.expectedResetAtMs <= Date.now()
    && date(terms.resetAtMs) && terms.resetAtMs > Date.now()
    && validNano(terms.limitNano) && terms.limitNano !== "0"
    && (!("carryReview" in terms) || digest(terms.carryReview));
}

function validReport(report: Report, previousEnd: number) {
  return fields(report, 8) && report.startMs === previousEnd && date(report.endMs) && report.endMs > previousEnd
    && date(report.observedAtMs) && date(report.issuedAtMs) && report.issuedAtMs <= Date.now()
    && report.observedAtMs >= previousEnd && report.observedAtMs <= Math.min(report.endMs, report.issuedAtMs)
    && validNano(report.revision) && report.revision !== "0" && BigInt(report.revision) <= 9223372036854775807n
    && [report.usedNano, report.remainingNano, report.grantedNano].every(validNano)
    && BigInt(report.grantedNano) === BigInt(report.usedNano) + BigInt(report.remainingNano);
}

export function matchesRollover(actual?: RolloverReceipt, expected?: RolloverReceipt) {
  if (!expected) return actual === undefined;
  const bound = expected.accountScope === true;
  return !!actual && fields(actual, bound ? 8 : 7)
    && (bound ? actual.accountScope === true : !("accountScope" in actual))
    && actual.review === expected.review
    && actual.reports === expected.reports && actual.turns === expected.turns && actual.accounts === expected.accounts
    && actual.held === expected.held && actual.resetAtMs === expected.resetAtMs && actual.limitNano === expected.limitNano;
}

// Every billed window must match one exact report in a single uninterrupted
// account series. Unused periods can bridge it to the signed current window.
export function validLocalOffer(offer: LocalOffer, terms: LocalTerms, turns: number, trigger: boolean,
  provider?: BillingWindow["provider"]) {
  if (!fields(offer, 5) || !digest(offer.review) || !validLocalTerms(terms) || !validLocalTerms(offer.terms)
    || offer.terms.expectedResetAtMs !== terms.expectedResetAtMs || offer.terms.limitNano !== terms.limitNano
    || offer.terms.resetAtMs !== terms.resetAtMs || offer.terms.carryReview !== terms.carryReview
    || !validWindowComparison(offer.comparison, terms.expectedResetAtMs, turns, trigger)
    || !Array.isArray(offer.accounts) || offer.accounts.length !== offer.comparison.accounts
    || (provider ? trigger || offer.accounts.length !== 1 || offer.accounts[0]?.provider !== provider
      : offer.accounts.length < 2)) return false;
  const reviews = new Set([offer.review]);
  const reports: Report[] = [];
  let different = false;
  let held = 0;
  let previous = "";
  for (const account of offer.accounts) {
    if (!fields(account, 7) || !digest(account.review) || reviews.has(account.review)
      || typeof account.accountAlias !== "string" || account.accountAlias <= previous
      || !Array.isArray(account.reports) || !account.reports.length || reports.length + account.reports.length > 32) return false;
    previous = account.accountAlias;
    reviews.add(account.review);
    const rows = offer.comparison.windows.filter((row) => row.accountAlias === account.accountAlias);
    if (!rows.length) return false;
    let end = rows[0].startMs;
    for (const item of account.reports) {
      if (!validReport(item, end)) return false;
      different ||= reports.some((other) => other.endMs > end && other.startMs < item.endMs
        && (other.startMs !== end || other.endMs !== item.endMs));
      reports.push(item);
      end = item.endMs;
    }
    if (end < terms.resetAtMs) return false;
    for (const row of rows) {
      if (row.provider !== account.provider || row.issuerAlias !== account.issuerAlias
        || row.currency !== account.currency || row.planId !== account.planId || row.unmatched || row.afterReset
        || row.newer || row.comparison === "scopeHigher" || !account.reports.some((item) =>
          item.startMs === row.startMs && item.endMs === row.endMs && item.observedAtMs === row.observedAtMs
          && item.revision === row.revision && item.grantedNano === row.grantedNano
          && item.usedNano === row.usedNano && item.remainingNano === row.remainingNano)) return false;
      held += row.held;
    }
  }
  return (!!provider || different) && (held > 0) === !!terms.carryReview && matchesRollover(offer.receipt, {
    ...(provider ? { accountScope: true as const } : {}),
    review: offer.review, accounts: offer.accounts.length, turns, reports: reports.length,
    held, resetAtMs: terms.resetAtMs, limitNano: terms.limitNano,
  });
}

export async function inspectRollover(generation: string, target: PeriodRequest, terms: LocalTerms,
  previous?: PeriodProgress): Promise<Outcome> {
  if (!validLocalTerms(terms)) throw new Error();
  const { scopeKey, renewalReview } = target;
  const provider = "runId" in target ? accountProvider(scopeKey, target.runId, terms.expectedResetAtMs) : undefined;
  if (scopeKey.startsWith("acct:") && !provider) throw new Error();
  const extra = Number(!!provider);
  const minimum = provider ? 1 : 2;
  const operation = previous
    ? { type: "advance", ticket: previous.ticket, checked: previous.checked }
    : { type: provider ? "beginAccount" : "beginLocal", target: "runId" in target ? { runId: target.runId } : { trigger: target.trigger },
      scopeKey, renewalReview, terms };
  const raw = await invoke<{ generation: string; result: Reply }>("orchestration_subscription_balance", {
    request: { generation, action: { type: "periodScan", operation } },
  });
  if (!fields(raw, 2) || raw.generation !== generation || !raw.result) throw new Error();
  const view = raw.result;
  const { status, turns } = view;
  if (view.localPeriod !== true || view.scopeKey !== scopeKey || view.renewalReview !== renewalReview
    || (provider ? view.accountScope !== true : "accountScope" in view)
    || !samePeriodTarget(view.target, target) || view.limit !== PERIOD_LIMIT
    || !Number.isSafeInteger(turns) || turns < 0 || (previous && previous.turns !== turns)) throw new Error();
  if (fields(view, 7 + extra)) {
    if (!previous && status === "limit" && turns > PERIOD_LIMIT) return { status, turns };
    if (status === "absent" && (previous || turns < minimum)) return { status, turns };
    throw new Error();
  }
  const progress = checkedProgress(view, previous);
  if (turns < minimum) throw new Error();
  if (status === "scanning" && fields(view, 10 + extra) && progress.checked < turns) return { status, progress };
  if (status !== "ready" || !previous || progress.checked !== turns || !fields(view, 11 + extra)
    || !validLocalOffer(view.boundary, terms, turns, "trigger" in target, provider)) throw new Error();
  return { status, progress, offer: view.boundary };
}

export function localDecision(offer: LocalOffer, target: PeriodRequest, progress: PeriodProgress,
  approved: string[], carry: boolean) {
  const provider = "runId" in target ? accountProvider(target.scopeKey, target.runId, offer.terms.expectedResetAtMs) : undefined;
  if ((target.scopeKey.startsWith("acct:") && !provider)
    || !validLocalOffer(offer, offer.terms, progress.turns, "trigger" in target, provider)
    || carry !== !!offer.terms.carryReview || approved.length !== offer.accounts.length
    || progress.expiresAtMs <= Date.now() || progress.checked !== progress.turns
    || !offer.accounts.every((account) => approved.includes(account.review))) return undefined;
  return {
    ...("runId" in target ? { runId: target.runId } : { trigger: target.trigger,
      coverage: { occurrences: offer.comparison.occurrences, turns: progress.turns } }),
    ...(provider ? { accountScope: true as const } : {}),
    review: offer.review, confirmed: true,
    batch: { ticket: progress.ticket, turns: progress.turns },
    localPeriod: offer.terms,
    accountConsents: offer.accounts.map(({ accountAlias, review }) => ({ accountAlias, review, confirmed: true })),
    ...(carry ? { carryConfirmed: true } : {}),
  };
}
