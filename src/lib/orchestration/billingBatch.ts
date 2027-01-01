import { billingProvider, type BillingProvider } from "./billingProvider";
import { checkedExchange, verifiesPrior, type Exchange } from "./billingSettlement";
import { billingCurrency, billingIdentifier as identifier } from "./billingTerms";
import { invoke } from "@tauri-apps/api/core";
import { validBilledCeiling, type BilledCeiling } from "./chargeCeiling";
import { validNano } from "./nanoUsd";
import { fields, uuid } from "./workerOperation";

type Amount = {
  revision: string;
  totalNano: string;
  budgetNano: string;
  grossNano: string;
  discountNano: string;
  coveredNano: string | null;
};
type Expected = Amount & { receiptId: string; dispatchId: string };
type ExpectedWithQuote = Expected & { exchange?: Exchange };
type Item = Expected & { held: boolean; ceiling: BilledCeiling | null; prior: Amount | null; replay: boolean };
type Group = {
  provider: BillingProvider;
  currency: string;
  cycleStartMs: number;
  cycleEndMs: number;
  planId: string | null;
};
type Totals = {
  totalNano: string;
  budgetNano: string;
  newNano: string;
  addedNano: string;
  reducedNano: string;
  held: number;
  breaches: number;
};

export interface BatchSummary extends Group {
  accountAlias: string;
  items: Item[];
  totals: Totals;
}

export type BatchInput = { generation: string; statements: string[]; group: Group; expected: ExpectedWithQuote[] };
export type Review = { status: "review"; generation: string; review: string; expiresAtMs: number; summary: BatchSummary };
type Applied = { status: "applied"; generation: string; review: string; summary: BatchSummary };

const endpoint = "orchestration_billing_batch";

function equalGroup(a: Group, b: Group) {
  return a.provider === b.provider && a.currency === b.currency && a.planId === b.planId
    && a.cycleStartMs === b.cycleStartMs && a.cycleEndMs === b.cycleEndMs;
}

// Check the shape and the receipt we expect. Only Core authenticates the
// provider, authenticates the quote and resolves the live reservation.
export function parseBillingBatch(generation: string, input: string): BatchInput | undefined {
  const encoder = new TextEncoder();
  if (!generation || input.length > 131104 || encoder.encode(input).length > 131104) return;
  const statements = input.replace(/\r?\n$/, "").split(/\r?\n/);
  if (statements.length < 2 || statements.length > 16) return;
  let group: Group | undefined;
  let identity: string | undefined;
  const turns = new Set<string>();
  const receipts = new Set<string>();
  const expected: ExpectedWithQuote[] = [];
  let size = 0;
  try {
    for (const raw of statements) {
      const bytes = encoder.encode(raw).length;
      size += bytes;
      if (!bytes || bytes > 16384 || size > 131072 || raw.includes("\r")) return;
      const envelope = JSON.parse(raw);
      if (!fields(envelope, 2) || typeof envelope.payload !== "string" || typeof envelope.signatureHex !== "string"
        || !/^[a-fA-F0-9]{128}$/.test(envelope.signatureHex)) return;
      const data = JSON.parse(envelope.payload);
      const { receiptId, dispatchId, reservationTurnId, revision, totalNano, cycleStartMs, cycleEndMs, meteredAtMs } = data;
      const { provider, account, issuer, keyId } = data.identity;
      const planId = data.subscription?.planId ?? null;
      const current: Group = { provider, currency: data.currency, cycleStartMs, cycleEndMs, planId };
      const key = JSON.stringify([account, issuer, keyId]);
      const turn = JSON.stringify([dispatchId, reservationTurnId]);
      if (!billingProvider(provider) || data.profileGeneration !== generation
        || ![receiptId, dispatchId, reservationTurnId, account, issuer, keyId].every(identifier)
        || (data.subscription != null && !identifier(planId))
        || !billingCurrency(data.currency)
        || ![cycleStartMs, cycleEndMs, meteredAtMs, revision].every(Number.isSafeInteger)
        || revision < 1 || cycleStartMs < 0 || cycleStartMs > meteredAtMs || meteredAtMs >= cycleEndMs
        || cycleEndMs > 8640000000000000 || !validNano(totalNano)
        || !validNano(data.grossNano) || !validNano(data.discountNano)
        || (data.subscription != null && !validNano(data.subscription.coveredNano))
        || BigInt(data.grossNano) - BigInt(data.discountNano) - BigInt(data.subscription?.coveredNano ?? "0") !== BigInt(totalNano)
        || (group && (!equalGroup(group, current) || identity !== key)) || receipts.has(receiptId) || turns.has(turn)) return;
      const exchange = data.currency === "USD" ? undefined : checkedExchange(data);
      if (data.currency !== "USD" && !exchange) return;
      const budgetNano = data.currency === "USD" ? totalNano : data.usdSettlement?.totalNano;
      if (!validNano(budgetNano) || (data.currency === "USD" && data.usdSettlement != null)) return;
      expected.push({ receiptId, dispatchId, revision: String(revision), totalNano, budgetNano,
        ...(exchange && { exchange }),
        grossNano: data.grossNano, discountNano: data.discountNano, coveredNano: data.subscription?.coveredNano ?? null });
      group = current;
      identity = key;
      turns.add(turn);
      receipts.add(receiptId);
    }
  } catch {
    return;
  }
  if (group) return { statements, generation, group, expected };
}

function equalAmounts(a: Amount, b: Amount) {
  return a.revision === b.revision && a.totalNano === b.totalNano && a.budgetNano === b.budgetNano
    && a.grossNano === b.grossNano && a.discountNano === b.discountNano && a.coveredNano === b.coveredNano;
}

function validItem(item: Item, expected: ExpectedWithQuote, usd: boolean) {
  if (!fields(item, 12) || item.receiptId !== expected.receiptId || item.dispatchId !== expected.dispatchId
    || !equalAmounts(item, expected)
    || typeof item.held !== "boolean" || typeof item.replay !== "boolean"
    || item.ceiling === undefined || !validBilledCeiling(item.ceiling, item.budgetNano)) return false;
  const prior = item.prior;
  if (prior === null) return !item.replay;
  if (!fields(prior, 6) || !validNano(prior.revision) || prior.revision === "0"
    || !validNano(prior.totalNano) || !validNano(prior.budgetNano) || (usd && prior.totalNano !== prior.budgetNano)
    || !validNano(prior.grossNano) || !validNano(prior.discountNano)
    || (item.coveredNano === null ? prior.coveredNano !== null : !validNano(prior.coveredNano))
    || BigInt(prior.grossNano) - BigInt(prior.discountNano) - BigInt(prior.coveredNano ?? "0") !== BigInt(prior.totalNano)) return false;
  if (expected.exchange && !verifiesPrior(prior, expected.exchange)) return false;
  return item.replay ? equalAmounts(prior, item)
    : BigInt(prior.revision) < BigInt(item.revision);
}

export function validBillingSummary(summary: BatchSummary, input: Pick<BatchInput, "expected" | "group">) {
  if (!fields(summary, 8) || !equalGroup(summary, input.group) || typeof summary.accountAlias !== "string"
    || !/^[0-9a-f]{16}$/.test(summary.accountAlias) || !Array.isArray(summary.items)
    || summary.items.length !== input.expected.length || !fields(summary.totals, 7)) return false;
  let total = 0n, budget = 0n, added = 0n, reduced = 0n, fresh = 0n;
  let held = 0, breaches = 0;
  for (const [position, item] of summary.items.entries()) {
    if (!validItem(item, input.expected[position], summary.currency === "USD")) return false;
    const next = BigInt(item.budgetNano);
    total += BigInt(item.totalNano);
    budget += next;
    if (item.prior) {
      const delta = next - BigInt(item.prior.budgetNano);
      if (delta > 0n) added += delta;
      else reduced -= delta;
    } else {
      fresh += next;
    }
    if (item.held) held++;
    if (item.ceiling?.breached) breaches++;
  }
  const sums = summary.totals;
  return [sums.totalNano, sums.budgetNano, sums.newNano, sums.addedNano, sums.reducedNano].every(validNano)
    && sums.totalNano === String(total) && sums.budgetNano === String(budget) && sums.newNano === String(fresh)
    && sums.addedNano === String(added) && sums.reducedNano === String(reduced) && sums.held === held && sums.breaches === breaches;
}

function unchanged(before: BatchSummary, current: BatchSummary) {
  // The group, input identities, incoming amounts, row order and totals
  // are validated independently. Compare every earlier value and hold too.
  return before.accountAlias === current.accountAlias && before.items.every((a, i) => {
    const b = current.items[i];
    return a.replay === b.replay && a.held === b.held && (a.prior && b.prior ? equalAmounts(a.prior, b.prior) : a.prior === b.prior)
      && a.ceiling?.totalNanoUsd === b.ceiling?.totalNanoUsd && a.ceiling?.breached === b.ceiling?.breached;
  });
}

// File-backed imports have no raw invoice text in the renderer. Validate
// every field before using the reviewed values as the receipt expectation.
export function validPageSummary(summary: BatchSummary, prior?: BatchSummary) {
  if (!fields(summary, 8) || !billingProvider(summary.provider)
    || !billingCurrency(summary.currency) || (summary.planId !== null && !identifier(summary.planId))
    || !Number.isSafeInteger(summary.cycleStartMs) || !Number.isSafeInteger(summary.cycleEndMs)
    || summary.cycleStartMs < 0 || summary.cycleEndMs <= summary.cycleStartMs || summary.cycleEndMs > 8640000000000000
    || !Array.isArray(summary.items) || !summary.items.length || summary.items.length > 16) return false;
  const ids = new Set<string>();
  for (const item of summary.items) {
    if (!fields(item, 12) || !identifier(item.dispatchId) || !identifier(item.receiptId) || ids.has(item.receiptId)
      || !validNano(item.revision) || item.revision === "0" || BigInt(item.revision) > BigInt(Number.MAX_SAFE_INTEGER)
      || !validNano(item.totalNano) || !validNano(item.budgetNano) || !validNano(item.grossNano) || !validNano(item.discountNano)
      || (summary.planId === null ? item.coveredNano !== null : !validNano(item.coveredNano))
      || (summary.currency === "USD" && item.totalNano !== item.budgetNano)
      || BigInt(item.grossNano) - BigInt(item.discountNano) - BigInt(item.coveredNano ?? "0") !== BigInt(item.totalNano)) return false;
    ids.add(item.receiptId);
  }
  const expected = prior ?? summary;
  return validBillingSummary(summary, { expected: expected.items, group: expected })
    && (!prior || unchanged(prior, summary));
}

export async function reviewBillingBatch(input: BatchInput) {
  const { generation, statements } = input;
  const result = await invoke<Review>(endpoint, { request: { type: "review", generation, statements } });
  if (!fields(result, 5) || result.status !== "review" || !uuid(result.review) || result.generation !== generation
    || !Number.isSafeInteger(result.expiresAtMs) || result.expiresAtMs <= Date.now() || result.expiresAtMs > Date.now() + 120000
    || !validBillingSummary(result.summary, input)) throw new Error();
  return result;
}

export async function applyBillingBatch(input: BatchInput, accepted: Review) {
  const { generation, statements } = input;
  const { review } = accepted;
  if (accepted.generation !== generation || !uuid(review) || accepted.expiresAtMs <= Date.now()
    || !validBillingSummary(accepted.summary, input)) throw new Error();
  const result = await invoke<Applied>(endpoint, { request: { type: "apply", generation, statements, review, confirmed: true } });
  if (!fields(result, 4) || result.status !== "applied" || result.review !== review || result.generation !== generation
    || !validBillingSummary(result.summary, input) || !unchanged(accepted.summary, result.summary)) throw new Error();
  return result.summary;
}

export async function dismissBillingBatch({ generation, review }: Review) {
  if (!uuid(review)) throw new Error();
  const result = await invoke<{ status: string; generation: string; review: string }>(
    endpoint, { request: { type: "dismiss", generation, review } });
  if (!fields(result, 3) || result.status !== "dismissed" || result.generation !== generation || result.review !== review) {
    throw new Error();
  }
}
