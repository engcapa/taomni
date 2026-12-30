import { invoke } from "@tauri-apps/api/core";
import type { IndependentAccount, IndependentTarget } from "./independentPeriods";
import { checkedProgress, PERIOD_LIMIT, samePeriodTarget, type PeriodProgress } from "./periodScan";
import { fields, uuid } from "./workerOperation";

export type Participant = Pick<IndependentAccount, "accountAlias" | "issuerAlias" | "provider" | "planId">
  & { revision: string; endMs: number };
export type PreviousLimit = {
  limitNano: string; issuedAtMs: number; resetAtMs: number; startMs: number; endMs: number; revision: string;
};
export type LimitChange = { type: "set" | "replace"; limitNano: string; resetAtMs: number } | { type: "withdraw" };
export type PersonalTarget = IndependentTarget & { participant: Participant; change: LimitChange; turns: number; history?: IndependentAccount["reports"] };
export type LimitTerms = {
  ticket: string; review: string; participant: Participant; action: "set" | "withdraw" | "replace"; previous?: PreviousLimit;
  limitNano: string; resetAtMs: number; validUntilMs: number;
};
export type LimitOffer = LimitTerms & { expiresAtMs: number };
type Page = PeriodProgress & { target: { runId: string }; scopeKey: string; renewalReview: string;
  status: "scanning"; resetAtMs: number; limit: number };
type Review = PeriodProgress & LimitTerms & { target: { runId: string }; scopeKey: string; renewalReview: string;
  status: "review" };
type Outcome = { progress: PeriodProgress; offer?: LimitOffer };

export function participant(row: IndependentAccount): Participant {
  const report = row.reports.at(-1)!;
  return {
    accountAlias: row.accountAlias, issuerAlias: row.issuerAlias, provider: row.provider,
    planId: row.planId, revision: report.revision, endMs: report.endMs,
  };
}

function same(actual: Participant, who: Participant) {
  return fields(actual, 6) && actual.accountAlias === who.accountAlias && actual.issuerAlias === who.issuerAlias
    && actual.provider === who.provider && actual.planId === who.planId && actual.revision === who.revision
    && actual.endMs === who.endMs;
}

function prior(actual: LimitTerms, expected: PersonalTarget) {
  const item = actual.previous;
  if (!expected.history) return !("previous" in actual) && actual.action !== "replace";
  if (!item || !fields(item, 6) || actual.action === "set" || !Array.isArray(expected.history)
    || typeof item.limitNano !== "string" || !/^[1-9][0-9]{0,17}$/.test(item.limitNano)
    || !Number.isSafeInteger(item.issuedAtMs) || !Number.isSafeInteger(item.resetAtMs)
    || item.issuedAtMs < expected.resetAtMs || item.issuedAtMs >= item.resetAtMs || item.resetAtMs > Date.now()
    || item.startMs > item.issuedAtMs || item.endMs < item.resetAtMs || item.endMs > expected.participant.endMs) return false;
  if (actual.action === "withdraw" && (item.resetAtMs !== actual.resetAtMs || item.limitNano !== actual.limitNano)) return false;
  const matches = expected.history.filter((r) => r.startMs === item.startMs && r.endMs === item.endMs
    && r.revision === item.revision);
  return matches.length === 1;
}

function samePrior(a?: PreviousLimit, b?: PreviousLimit) {
  if (!a || !b) return a === b;
  return a.issuedAtMs === b.issuedAtMs && a.resetAtMs === b.resetAtMs && a.limitNano === b.limitNano
    && a.startMs === b.startMs && a.endMs === b.endMs && a.revision === b.revision;
}

function terms(actual: LimitTerms, expected: PersonalTarget) {
  const { change, participant } = expected;
  return prior(actual, expected) && same(actual.participant, participant) && change.type === actual.action && uuid(actual.ticket)
    && typeof actual.review === "string" && /^[0-9a-f]{64}$/.test(actual.review)
    && typeof actual.limitNano === "string" && /^[1-9][0-9]{0,17}$/.test(actual.limitNano)
    && Number.isSafeInteger(actual.validUntilMs) && actual.validUntilMs > Date.now()
    && actual.validUntilMs <= participant.endMs && Number.isSafeInteger(actual.resetAtMs)
    && actual.resetAtMs > expected.resetAtMs && actual.resetAtMs <= participant.endMs
    && (change.type === "withdraw" || (change.limitNano === actual.limitNano && actual.resetAtMs > Date.now()
      && change.resetAtMs === actual.resetAtMs));
}

async function request<T>(generation: string, operation: Record<string, unknown>) {
  const envelope = await invoke<{ generation: string; result: T }>("orchestration_subscription_balance", {
    request: { generation, action: { type: "independentLimit", operation } },
  });
  if (!fields(envelope, 2) || envelope.generation !== generation) throw new Error();
  return envelope.result;
}

export async function cancelLimit(generation: string, ticket: string) {
  if (!uuid(ticket)) throw new Error();
  const reply = await request<{ ticket: string; status: string }>(generation, { type: "cancel", ticket });
  if (!fields(reply, 2) || reply.status !== "cancelled" || reply.ticket !== ticket) throw new Error();
}

export async function reviewLimit(generation: string, source: PersonalTarget, previous?: PeriodProgress): Promise<Outcome> {
  const { runId, scopeKey, renewalReview, participant, change } = source;
  if (!generation || scopeKey !== "run:" + runId || participant.endMs <= Date.now()) throw new Error();
  const reply = await request<Page | Review>(generation, previous
    ? { type: "advance", ticket: previous.ticket, checked: previous.checked }
    : { type: "begin", runId, scopeKey, renewalReview, participant, change });
  if (!reply || !samePeriodTarget(reply.target, source) || reply.scopeKey !== scopeKey || reply.renewalReview !== renewalReview
    || reply.turns !== source.turns || reply.turns < 2) throw new Error();
  const progress = checkedProgress(reply, previous);
  if (reply.status === "scanning" && fields(reply, 10) && reply.limit === PERIOD_LIMIT
    && reply.resetAtMs === source.resetAtMs && progress.checked < progress.turns) return { progress };
  if (!previous || progress.checked !== progress.turns || reply.status !== "review" || !fields(reply, source.history ? 15 : 14)
    || !terms(reply, source)) throw new Error();
  const { ticket, expiresAtMs, action, limitNano, resetAtMs, review, validUntilMs } = reply;
  return { progress, offer: { ticket, expiresAtMs, review, participant, action, limitNano, resetAtMs, validUntilMs,
    ...(reply.previous ? { previous: { ...reply.previous } } : {}) } };
}

export function personalConfirmation(offer: LimitOffer) {
  const { ticket, review, participant, action, limitNano, resetAtMs } = offer;
  return { type: "confirm", ticket, review, participant, action, limitNano, resetAtMs, confirmed: true, preserveRun: true,
    ...(offer.previous ? { previous: { ...offer.previous } } : {}) };
}

export async function confirmLimit(generation: string, source: PersonalTarget, offer: LimitOffer) {
  if (offer.expiresAtMs <= Date.now() || !terms(offer, source)) throw new Error();
  const result = await request<LimitTerms & { status: string; target: { runId: string }; scopeKey: string;
    renewalReview: string; operationId: string }>(generation, personalConfirmation(offer));
  if (!fields(result, source.history ? 13 : 12) || !samePrior(result.previous, offer.previous)
    || !samePeriodTarget(result.target, source) || result.scopeKey !== source.scopeKey
    || result.renewalReview !== source.renewalReview || result.status !== "applied" || result.ticket !== offer.ticket
    || result.review !== offer.review || result.resetAtMs !== offer.resetAtMs || result.limitNano !== offer.limitNano
    || result.validUntilMs !== offer.validUntilMs || !terms(result, source) || !uuid(result.operationId)
    || result.operationId === result.ticket) throw new Error();
  return result.operationId;
}
