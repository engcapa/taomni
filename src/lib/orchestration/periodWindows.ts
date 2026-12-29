import { billingProvider, type BillingProvider } from "./billingProvider";
import { invoke } from "@tauri-apps/api/core";
import { billingCurrency, billingIdentifier } from "./billingTerms";
import { validNano } from "./nanoUsd";
import { checkedProgress, PERIOD_LIMIT, samePeriodTarget, type PeriodProgress, type PeriodRequest } from "./periodScan";
import { fields, uuid } from "./workerOperation";

export type BillingWindow = {
  provider: BillingProvider;
  issuerAlias: string;
  accountAlias: string;
  planId: string;
  currency: string;
  revision: string;
  startMs: number;
  endMs: number;
  observedAtMs: number;
  turns: number;
  held: number;
  unmatched: number;
  newer: number;
  afterReset: number;
  grossNano: string;
  discountNano: string;
  netNano: string;
  throughReportNano: string;
  afterReportNano: string;
  usedNano: string;
  remainingNano: string;
  grantedNano: string;
  comparison: "equal" | "reportHigher" | "scopeHigher";
  differenceNano: string;
};

export type WindowComparison = {
  accounts: number;
  occurrences: number | null;
  windows: BillingWindow[];
};

export type WindowRequest = PeriodRequest & { resetAtMs: number };
type Reply = PeriodProgress & {
  status: string; scopeKey: string; renewalReview: string; resetAtMs: number;
  target: Parameters<typeof samePeriodTarget>[0]; limit: number; comparison: WindowComparison;
};

type Outcome = { status: "absent" | "limit"; turns: number }
  | { status: "scanning"; progress: PeriodProgress }
  | { status: "compared"; progress: PeriodProgress; comparison: WindowComparison };

const count = (value: number, limit: number) => Number.isSafeInteger(value) && value >= 0 && value <= limit;
const alias = (value: string) => typeof value === "string" && /^[0-9a-f]{16}$/.test(value);
const date = (value: number) => count(value, 8_640_000_000_000_000);

function consistent(row: BillingWindow, reset: number) {
  if (!fields(row, 24) || !alias(row.accountAlias) || !alias(row.issuerAlias)
    || !billingProvider(row.provider)
    || !billingIdentifier(row.planId) || !billingCurrency(row.currency)
    || !validNano(row.revision) || row.revision === "0" || BigInt(row.revision) > 9223372036854775807n
    || !date(row.startMs) || !date(row.endMs) || !date(row.observedAtMs) || row.startMs >= row.endMs
    || row.observedAtMs < row.startMs || row.observedAtMs > Math.min(row.endMs, Date.now())
    || !count(row.turns, PERIOD_LIMIT) || row.turns === 0
    || ![row.held, row.unmatched, row.newer, row.afterReset].every((n) => count(n, row.turns))
    || row.held + row.unmatched > row.turns
    || (row.endMs <= reset && row.afterReset !== 0)
    || (row.startMs >= reset && row.afterReset !== row.turns)) return false;
  if (![row.grossNano, row.discountNano, row.netNano, row.throughReportNano, row.afterReportNano,
    row.grantedNano, row.usedNano, row.remainingNano, row.differenceNano].every(validNano)) return false;
  const included = BigInt(row.throughReportNano);
  const later = BigInt(row.afterReportNano);
  const used = BigInt(row.usedNano);
  if (BigInt(row.grossNano) !== BigInt(row.netNano) + BigInt(row.discountNano) + included + later
    || BigInt(row.grantedNano) !== used + BigInt(row.remainingNano)
    || (row.newer === 0 && later !== 0n) || (row.newer === row.turns && included !== 0n)) return false;
  const expected = included === used ? "equal" : included > used ? "scopeHigher" : "reportHigher";
  return row.comparison === expected && BigInt(row.differenceNano) === (included > used ? included - used : used - included);
}

export function validWindowComparison(view: WindowComparison, reset: number, turns: number, trigger: boolean) {
  if (!date(reset) || reset === 0 || !count(turns, PERIOD_LIMIT) || !turns
    || !fields(view, 3) || !Array.isArray(view.windows) || view.windows.length < 1 || view.windows.length > 32
    || !count(view.accounts, 8) || view.accounts === 0
    || (trigger ? view.occurrences === null || !count(view.occurrences, turns) || view.occurrences === 0
      : view.occurrences !== null)) return false;
  let prior: BillingWindow | undefined;
  const aliases = new Map<string, string>();
  let sum = 0;
  for (const row of view.windows) {
    if (!consistent(row, reset)) return false;
    const source = row.provider + "/" + row.issuerAlias;
    if (aliases.has(row.accountAlias) && aliases.get(row.accountAlias) !== source) return false;
    if (prior && (prior.accountAlias > row.accountAlias || (prior.accountAlias === row.accountAlias
      && (prior.planId > row.planId || (prior.planId === row.planId && prior.endMs > row.startMs))))) return false;
    aliases.set(row.accountAlias, source);
    sum += row.turns;
    prior = row;
  }
  return aliases.size === view.accounts && sum === turns;
}

async function request<T>(generation: string, operation: Record<string, unknown>) {
  const raw = await invoke<{ generation: string; result: T }>("orchestration_subscription_balance", {
    request: { generation, action: { type: "periodWindows", operation } },
  });
  if (!fields(raw, 2) || raw.generation !== generation) throw new Error();
  return raw.result;
}

export async function cancelWindows(generation: string, ticket: string) {
  if (!uuid(ticket)) throw new Error();
  const view = await request<{ status: string; ticket: string }>(generation, { type: "cancel", ticket });
  if (!fields(view, 2) || view.status !== "cancelled" || view.ticket !== ticket) throw new Error();
}

export async function compareWindows(generation: string, selected: WindowRequest, previous?: PeriodProgress): Promise<Outcome> {
  const { resetAtMs, scopeKey, renewalReview } = selected;
  const target = "runId" in selected ? { runId: selected.runId } : { trigger: selected.trigger };
  const view = await request<Reply>(generation, previous
    ? { type: "advance", ticket: previous.ticket, checked: previous.checked }
    : { type: "begin", target, scopeKey, renewalReview });
  if (!view || view.scopeKey !== scopeKey || view.renewalReview !== renewalReview || view.resetAtMs !== resetAtMs
    || !date(resetAtMs) || !resetAtMs || resetAtMs > Date.now() || !samePeriodTarget(view.target, selected)
    || view.limit !== PERIOD_LIMIT || !Number.isSafeInteger(view.turns) || view.turns < 0
    || (previous && previous.turns !== view.turns)) throw new Error();
  const { status, turns } = view;
  if (fields(view, 7)) {
    if (!previous && status === "limit" && turns > PERIOD_LIMIT) return { status, turns };
    if (status === "absent" && (previous || turns === 0)) return { status, turns };
    throw new Error();
  }
  const progress = checkedProgress(view, previous);
  if (status === "scanning" && fields(view, 10) && progress.checked < turns) return { status, progress };
  if (status !== "compared" || !previous || progress.checked !== turns || !fields(view, 11)
    || !validWindowComparison(view.comparison, resetAtMs, turns, "trigger" in target)) throw new Error();
  return { status, progress, comparison: view.comparison };
}
