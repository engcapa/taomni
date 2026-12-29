import { billingProvider, type BillingProvider } from "./billingProvider";
import { invoke } from "@tauri-apps/api/core";
import { billingCurrency, billingIdentifier } from "./billingTerms";
import { validNano } from "./nanoUsd";
import { checkedProgress, PERIOD_LIMIT, type PeriodProgress } from "./periodScan";
import { fields, uuid } from "./workerOperation";

export type Balance = {
  cycleRef: string;
  provider: BillingProvider;
  accountAlias: string;
  planId: string;
  revision: string;
  currency: string;
  cycleStartMs: number;
  cycleEndMs: number;
  observedAtMs: number;
  issuedAtMs: number;
  grantedNano: string;
  usedNano: string;
  remainingNano: string;
};

export type Detail = {
  status: "verified";
  turns: number;
  newer: number;
  held: number;
  coveredNano: string;
  aboveReported: boolean;
} | { status: "unverified" | "tooMany" };

export type Summary = {
  balance: Balance;
  previous: Balance | null;
  replay: boolean;
  detail: Detail;
};
export type Review = { status: "review"; review: string; expiresAtMs: number; summary: Summary };
type Cursor = { before: string; watermark: string };
export type Page = { status: "history"; items: Balance[]; unverified: number; cursor: Cursor | null };
export type SubscriptionInput = {
  generation: string;
  statement: string;
  issuer: string;
  account: string;
  expected: Omit<Balance, "cycleRef" | "accountAlias">;
};

const endpoint = "orchestration_subscription_balance";
const positive = (v: unknown): v is string => validNano(v) && v !== "0" && BigInt(v) <= 9223372036854775807n;
const millis = (v: number) => Number.isSafeInteger(v) && v >= 0 && v <= 8.64e15;
const count = (v: number, max: number) => Number.isInteger(v) && v >= 0 && v <= max;

function amounts(b: SubscriptionInput["expected"]) {
  return billingProvider(b.provider) && billingCurrency(b.currency) && positive(b.revision)
    && billingIdentifier(b.planId) && [b.cycleStartMs, b.cycleEndMs, b.observedAtMs, b.issuedAtMs].every(millis)
    && b.cycleStartMs < b.cycleEndMs && b.cycleStartMs <= b.observedAtMs && b.observedAtMs <= b.cycleEndMs
    && b.observedAtMs <= b.issuedAtMs && [b.grantedNano, b.usedNano, b.remainingNano].every(validNano)
    && BigInt(b.grantedNano) - BigInt(b.usedNano) === BigInt(b.remainingNano);
}

export function parseSubscription(generation: string, statement: string): SubscriptionInput | undefined {
  if (!generation || !statement || new TextEncoder().encode(statement).length > 16384) return;
  try {
    const envelope = JSON.parse(statement);
    if (!fields(envelope, 2) || typeof envelope.payload !== "string" || typeof envelope.signatureHex !== "string"
      || !/^[a-fA-F0-9]{128}$/.test(envelope.signatureHex)) return;
    const raw = JSON.parse(envelope.payload);
    if (!fields(raw, 14) || !fields(raw.identity, 7) || raw.profileGeneration !== generation
      || ![raw.reportId, raw.dispatchId, raw.identity.account, raw.identity.instance, raw.identity.proofId,
        raw.identity.keyId, raw.identity.issuer].every(billingIdentifier)
      || !Number.isSafeInteger(raw.identity.generation) || raw.identity.generation <= 0 || !Number.isSafeInteger(raw.revision)) return;
    const { provider, issuer, account } = raw.identity;
    const expected = {
      provider, planId: raw.planId, revision: String(raw.revision), currency: raw.currency,
      cycleStartMs: raw.cycleStartMs, cycleEndMs: raw.cycleEndMs, observedAtMs: raw.observedAtMs,
      issuedAtMs: raw.issuedAtMs, grantedNano: raw.grantedNano, usedNano: raw.usedNano, remainingNano: raw.remainingNano,
    };
    if (amounts(expected)) return { generation, statement, issuer, account, expected };
  } catch {
    return undefined;
  }
}

async function digest(parts: unknown[]) {
  const bytes = new TextEncoder().encode(JSON.stringify(parts));
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(hash, (value) => value.toString(16).padStart(2, "0")).join("");
}

// These checks correlate the receipt with the owner input. Only the primary
// writer verifies the issuer signature, session identity and stored revisions.
async function expectedBalance(input: SubscriptionInput): Promise<Balance> {
  const { generation, issuer, account, expected } = input;
  const binding = [generation, issuer, expected.provider, account];
  const accountAlias = (await digest(binding)).slice(0, 16);
  const series = await digest([...binding, expected.planId]);
  return { ...expected, accountAlias, cycleRef: await digest([series, expected.cycleStartMs]) };
}

function valid(b: Balance) {
  return fields(b, 13) && amounts(b) && typeof b.accountAlias === "string" && /^[0-9a-f]{16}$/.test(b.accountAlias)
    && typeof b.cycleRef === "string" && /^[0-9a-f]{64}$/.test(b.cycleRef);
}

function same(a: Balance, b: Balance) {
  return valid(a) && valid(b) && (Object.keys(a) as (keyof Balance)[]).every((key) => a[key] === b[key]);
}

function local(entry: Balance, detail: Detail, limit = 256) {
  if (detail?.status === "tooMany" || detail?.status === "unverified") return fields(detail, 1);
  return detail?.status === "verified" && fields(detail, 6) && validNano(detail.coveredNano)
    && count(detail.turns, limit) && count(detail.newer, detail.turns) && count(detail.held, detail.turns)
    && (detail.turns > 0 || detail.coveredNano === "0")
    && detail.aboveReported === (BigInt(detail.coveredNano) > BigInt(entry.usedNano));
}

function verified(summary: Summary, expected: Balance) {
  if (!fields(summary, 4) || !same(summary.balance, expected) || typeof summary.replay !== "boolean"
    || !local(expected, summary.detail)) return false;
  const old = summary.previous;
  if (old === null) return !summary.replay;
  if (summary.replay) return same(old, expected);
  return valid(old) && old.cycleRef === expected.cycleRef && old.provider === expected.provider
    && old.accountAlias === expected.accountAlias && old.planId === expected.planId && old.currency === expected.currency
    && old.cycleStartMs === expected.cycleStartMs && old.cycleEndMs === expected.cycleEndMs
    && old.observedAtMs <= expected.observedAtMs && old.issuedAtMs <= expected.issuedAtMs
    && BigInt(old.revision) < BigInt(expected.revision);
}

async function request<T>(generation: string, action: Record<string, unknown>) {
  const reply = await invoke<{ generation: string; result: T }>(endpoint, { request: { generation, action } });
  if (!fields(reply, 2) || reply.generation !== generation) throw new Error();
  return reply.result;
}

export async function balanceHistory(generation: string, cursor: Cursor | null = null) {
  const page = await request<Page>(generation, { type: "history", cursor });
  if (!fields(page, 4) || page.status !== "history" || !Array.isArray(page.items) || !page.items.every(valid)
    || !count(page.unverified, 12 - page.items.length) || new Set(page.items.map((b) => b.cycleRef)).size !== page.items.length) {
    throw new Error();
  }
  const next = page.cursor;
  if (next !== null && (!fields(next, 2) || !positive(next.watermark) || !positive(next.before)
    || BigInt(next.before) > BigInt(next.watermark) || page.items.length + page.unverified !== 12
    || (cursor && (cursor.watermark !== next.watermark || BigInt(next.before) >= BigInt(cursor.before))))) throw new Error();
  return page;
}

export async function compareBalance(generation: string, balance: Balance) {
  const result = await request<{ status: string; balance: Balance; detail: Detail }>(generation, {
    type: "compare", cycleRef: balance.cycleRef, revision: balance.revision,
  });
  if (!fields(result, 3) || result.status !== "compared" || !same(result.balance, balance)
    || !local(balance, result.detail)) throw new Error();
  return result.detail;
}

export async function reviewBalance(input: SubscriptionInput) {
  const [expected, result] = await Promise.all([
    expectedBalance(input),
    request<Review>(input.generation, { type: "review", statement: input.statement }),
  ]);
  const now = Date.now();
  if (!fields(result, 4) || result.status !== "review" || !uuid(result.review) || !millis(result.expiresAtMs)
    || result.expiresAtMs <= now || result.expiresAtMs > now + 120000 || !verified(result.summary, expected)) throw new Error();
  return result;
}

export async function dismissBalance(generation: string, review: string) {
  const result = await request<{ status: string; review: string }>(generation, { type: "dismiss", review });
  if (!fields(result, 2) || result.status !== "dismissed" || result.review !== review) throw new Error();
}

export async function applyBalance(input: SubscriptionInput, ticket: Review) {
  if (Date.now() >= ticket.expiresAtMs) throw new Error();
  const result = await request<{ status: string; review: string; summary: Summary }>(input.generation, {
    type: "apply", review: ticket.review, confirmed: true, statement: input.statement,
  });
  if (!fields(result, 3) || result.status !== "applied" || result.review !== ticket.review) throw new Error();
  return matchedSummary(result.summary, ticket.summary);
}

function matchedSummary(result: Summary, expected: Summary) {
  if (!verified(result, expected.balance)) throw new Error();
  const { previous, detail } = result;
  const prior = expected.previous;
  if (result.replay !== expected.replay
    || (previous && prior ? !same(previous, prior) : previous !== prior)
    || detail.status !== expected.detail.status
    || Object.entries(detail).some(([key, value]) => Reflect.get(expected.detail, key) !== value)) throw new Error();
  return result;
}

export type ReportSource = Pick<Balance, "provider" | "accountAlias"> & { sourceRef: string };
export type ReportReview = Review & { source: ReportSource };

function validSource(source: ReportSource) {
  return fields(source, 3) && billingProvider(source.provider)
    && typeof source.accountAlias === "string" && /^[0-9a-f]{16}$/.test(source.accountAlias)
    && typeof source.sourceRef === "string" && /^[0-9a-f]{64}$/.test(source.sourceRef);
}

function matchingSource(source: ReportSource, expected: ReportSource) {
  return validSource(source) && validSource(expected) && source.sourceRef === expected.sourceRef
    && source.provider === expected.provider && source.accountAlias === expected.accountAlias;
}

export async function reportSources(generation: string) {
  const result = await request<{ status: string; items: ReportSource[] }>(generation, {
    type: "inbox", operation: { type: "sources" },
  });
  if (!fields(result, 2) || result.status !== "sources" || !Array.isArray(result.items) || result.items.length > 64) throw new Error();
  const aliases = new Set<string>();
  let previous = "";
  for (const source of result.items) {
    if (!validSource(source) || source.sourceRef <= previous) throw new Error();
    const key = source.provider + "/" + source.accountAlias;
    if (aliases.has(key)) throw new Error();
    previous = source.sourceRef;
    aliases.add(key);
  }
  return result.items;
}

// The renderer never specifies a path or receives an envelope. Independently
// check that the projection belongs to the exact selected, known source.
export async function reviewReport(generation: string, source: ReportSource) {
  if (!validSource(source)) throw new Error();
  const result = await request<ReportReview | { status: "waiting"; source: ReportSource }>(generation, {
    type: "inbox", operation: { type: "review", sourceRef: source.sourceRef },
  });
  if (!result || !matchingSource(result.source, source)) throw new Error();
  if (result.status === "waiting" && fields(result, 2)) return null;
  const now = Date.now();
  if (result.status !== "review" || !fields(result, 5) || !uuid(result.review) || !millis(result.expiresAtMs)
    || result.expiresAtMs <= now || result.expiresAtMs > now + 120000) throw new Error();
  const balance = result.summary?.balance;
  if (!valid(balance) || !verified(result.summary, balance) || result.summary.replay
    || balance.accountAlias !== source.accountAlias || balance.provider !== source.provider
    || balance.cycleStartMs > now || balance.cycleEndMs < result.expiresAtMs || balance.issuedAtMs > now) throw new Error();
  return result;
}

export async function applyReport(generation: string, source: ReportSource, ticket: ReportReview) {
  if (!matchingSource(ticket.source, source) || !uuid(ticket.review) || Date.now() >= ticket.expiresAtMs) throw new Error();
  const result = await request<{ status: string; source: ReportSource; review: string; summary: Summary; recorded: Balance }>(generation, {
    type: "inbox", operation: { type: "apply", sourceRef: source.sourceRef, review: ticket.review, confirmed: true },
  });
  if (!fields(result, 5) || result.status !== "applied" || result.review !== ticket.review
    || !matchingSource(result.source, source) || !same(result.recorded, ticket.summary.balance)) throw new Error();
  return matchedSummary(result.summary, ticket.summary);
}

type ComparisonReply = PeriodProgress & {
  status: string; cycleRef: string; revision: string; limit: number; balance: Balance; detail: Detail;
};
type ComparisonStep = { status: "limit"; turns: number }
  | { status: "scanning"; progress: PeriodProgress }
  | { status: "compared"; detail: Extract<Detail, { status: "verified" }> };

export async function comparisonStep(generation: string, balance: Balance, prior?: PeriodProgress): Promise<ComparisonStep> {
  if (!valid(balance)) throw new Error();
  const result = await request<ComparisonReply>(generation, { type: "comparisonScan", operation: prior
    ? { type: "advance", checked: prior.checked, ticket: prior.ticket }
    : { type: "begin", cycleRef: balance.cycleRef, revision: balance.revision } });
  if (!result || result.cycleRef !== balance.cycleRef || result.revision !== balance.revision
    || result.limit !== PERIOD_LIMIT || !Number.isSafeInteger(result.turns)) throw new Error();
  if (result.status === "limit" && !prior && fields(result, 5) && result.turns > PERIOD_LIMIT) {
    return { status: "limit", turns: result.turns };
  }
  const progress = checkedProgress(result, prior);
  if (result.status === "scanning" && fields(result, 8) && progress.checked < progress.turns) {
    return { status: "scanning", progress };
  }
  if (result.status !== "compared" || !fields(result, 10) || progress.checked !== progress.turns
    || !same(result.balance, balance) || !local(balance, result.detail, PERIOD_LIMIT)
    || result.detail.status !== "verified" || result.detail.turns !== progress.turns) throw new Error();
  return { status: "compared", detail: result.detail };
}

export async function cancelComparison(generation: string, ticket: string) {
  if (!uuid(ticket)) throw new Error();
  const result = await request<{ status: string; ticket: string }>(generation, {
    type: "comparisonScan", operation: { type: "cancel", ticket },
  });
  if (!fields(result, 2) || result.status !== "cancelled" || result.ticket !== ticket) throw new Error();
}
