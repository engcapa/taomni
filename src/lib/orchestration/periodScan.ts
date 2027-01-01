import { invoke } from "@tauri-apps/api/core";
import { fields, uuid } from "./workerOperation";

type Trigger = { id: string; kind: string; projectId: string };
type Target = { runId: string } | { trigger: Trigger };
export type PeriodRequest = Target & { scopeKey: string; renewalReview: string };
export type PeriodProgress = { ticket: string; checked: number; turns: number; expiresAtMs: number };
type Result<T> = { status: "standard" | "absent" | "limit"; turns: number }
  | { status: "scanning"; progress: PeriodProgress }
  | { status: "ready"; progress: PeriodProgress; boundary: T };
type Reply<T> = PeriodProgress & {
  separateSources?: true;
  status: string; scopeKey: string; renewalReview: string; target: Target; limit: number; boundary: T;
};

export const PERIOD_LIMIT = 1024;
const PAGE = 16;
const SCAN_LIFETIME_MS = 300_000;

// Match the Core lease's half-open wall-clock interval. A suspended
// renderer can deliver a button click before its expiry timer fires.
function openLease({ ticket, turns, expiresAtMs }: PeriodProgress) {
  const now = Date.now();
  return uuid(ticket) && Number.isSafeInteger(turns) && turns >= 0 && turns <= PERIOD_LIMIT
    && Number.isSafeInteger(expiresAtMs) && expiresAtMs > now && expiresAtMs <= now + SCAN_LIFETIME_MS;
}

export function advancePeriod(progress: PeriodProgress) {
  const { ticket, checked, turns } = progress;
  // Only a nonterminal page has a next request. The final short page
  // and a completed full page are both receipts, never resume positions.
  if (!openLease(progress) || !Number.isSafeInteger(checked) || checked < 0
    || checked >= turns || checked % PAGE !== 0) throw new Error();
  return { type: "advance", ticket, checked } as const;
}

export function samePeriodTarget(target: Target, selected: PeriodRequest) {
  if (!fields(target, 1)) return false;
  return "runId" in selected ? "runId" in target && target.runId === selected.runId
    : "trigger" in target && fields(target.trigger, 3) && target.trigger.id === selected.trigger.id
      && target.trigger.kind === selected.trigger.kind && target.trigger.projectId === selected.trigger.projectId;
}

async function request<T>(generation: string, operation: Record<string, unknown>) {
  const raw = await invoke<{ generation: string; result: T }>("orchestration_subscription_balance", {
    request: { generation, action: { type: "periodScan", operation } },
  });
  if (!fields(raw, 2) || generation !== raw.generation) throw new Error();
  return raw.result;
}

export async function cancelPeriod(generation: string, ticket: string) {
  if (!uuid(ticket)) throw new Error();
  const result = await request<{ status: string; ticket: string }>(generation, { type: "cancel", ticket });
  if (!fields(result, 2) || result.status !== "cancelled" || result.ticket !== ticket) throw new Error();
}

export function checkedProgress(value: PeriodProgress, previous?: PeriodProgress) {
  const { ticket, turns, checked, expiresAtMs } = value;
  if (!openLease(value)
    || (previous && (previous.ticket !== ticket || previous.expiresAtMs !== expiresAtMs || previous.turns !== turns))
    || checked !== (previous ? Math.min(turns, previous.checked + PAGE) : 0)) throw new Error();
  return { ticket, turns, checked, expiresAtMs };
}

// Each step must belong to the same profile, exact funding target and
// closing ledger. Progress receipts never carry dates or signed projections.
export async function scanPeriod<T>(generation: string, selected: PeriodRequest, previous?: PeriodProgress, separate = false): Promise<Result<T>> {
  const { scopeKey, renewalReview } = selected;
  const target = "runId" in selected ? { runId: selected.runId } : { trigger: selected.trigger };
  const result = await request<Reply<T>>(generation, previous
    ? advancePeriod(previous)
    : { type: separate ? "beginSources" : "begin", target, scopeKey, renewalReview });
  if (!result || result.scopeKey !== scopeKey || result.renewalReview !== renewalReview || !samePeriodTarget(result.target, selected)
    || (separate ? result.separateSources !== true : "separateSources" in result)
    || result.limit !== PERIOD_LIMIT || !Number.isSafeInteger(result.turns) || result.turns < 0
    || (previous && previous.turns !== result.turns)) throw new Error();
  const { status, turns, checked } = result;
  const extra = Number(separate);
  if (fields(result, 6 + extra)) {
    if (!separate && !previous && status === "standard" && turns <= 128) return { status, turns };
    if (!previous && status === "limit" && turns > PERIOD_LIMIT) return { status, turns };
    if ((previous || (separate && turns < 2)) && status === "absent") return { status, turns };
    throw new Error();
  }
  if (turns < (separate ? 2 : 129)) throw new Error();
  const progress = checkedProgress(result, previous);
  if (status === "scanning" && checked < turns && fields(result, 9 + extra)) return { status, progress };
  if (status === "ready" && checked === turns && fields(result, 10 + extra) && result.boundary) {
    return { status, progress, boundary: result.boundary };
  }
  throw new Error();
}
