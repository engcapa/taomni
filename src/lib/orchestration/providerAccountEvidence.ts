import { invoke } from "@tauri-apps/api/core";
import { billingCurrency } from "./billingTerms";
import { validNano } from "./nanoUsd";
import type { Catalog, Identity, Provider } from "./providerAccounts";
import { fitsResponseUsage, type ReferenceWindow } from "./responsePriceWindows";
import { fields } from "./workerOperation";

type Invoice = {
  revision: string;
  meteredAtMs: number;
  currency: string;
  totalNano: string;
  budgetNano: string;
};

type MessagesProfile = {
  thinkingReports: number;
  standardTier: number;
  priorityTier: number;
  batchTier: number;
  standardSpeed: number;
  fastSpeed: number;
};

type ResponsesService = {
  default: number;
  flex: number;
  scale: number;
  priority: number;
  fast: number;
  ultrafast: number;
  auto: number;
};

export type ResponseEstimate = { referenceNanoUsd: string; referenceWindows?: ReferenceWindow[] };

type GatewayUsage = {
  requests: number;
  measured: number;
  inputTokens: number | null;
  outputTokens: number | null;
  cacheRead: number | null;
  cacheWrite: number | null;
  responsesService?: ResponsesService;
  responsesEstimate?: ResponseEstimate;
  responsesComparison?: {
    agree: number;
    different: number;
    partial: number;
    service?: ResponsesService;
    referenceNanoUsd?: string;
    referenceWindows?: ReferenceWindow[];
  };
  messagesProfile?: MessagesProfile;
  messagesCache?: { ttl5mTokens: number; ttl1hTokens: number };
  responsesCache?: { tokens: number; ttl30mTokens: number | null; ttl12hTokens: number | null };
  reasoning: number | null;
};

export type AccountTurn = {
  gatewayUsage?: GatewayUsage;
  turnRef: string;
  credentialGeneration: string;
  instanceAlias: string;
  sameCredential: boolean;
  bound: boolean;
  records: number;
  unassignedOnDispatch: boolean;
  scopes: number;
  heldScopes: number;
  status: "reserved" | "unknown" | "mixed" | "settled" | "released";
  maxHoldNano: string | null;
  settledNano: string | null;
  invoice: Invoice | null;
};

type Cursor = { offset: number; checkpoint: string };
export type AccountPage = {
  generation: string;
  provider: Provider;
  review: string;
  slotRef: string;
  accountAlias: string;
  offset: number;
  total: number;
  items: AccountTurn[];
  next: Cursor | null;
};

type SignedRevision = {
  revision: bigint;
  terms: string;
  total: string;
  debit: string;
};

type Origin = {
  accountAlias: string;
  instanceAlias: string;
  credentialGeneration: string;
  signed: SignedRevision | null;
};

// The projection contains no receipt ID. Compare only fields that Core
// fixes for this original turn. Keep neither amounts nor invoice bodies.
async function signedRevision({ turnRef, invoice }: AccountTurn): Promise<SignedRevision | null> {
  if (!invoice) return null;
  const fingerprint = async (field: string, ...values: (string | number)[]) => {
    const data = new TextEncoder().encode(JSON.stringify([turnRef, field, ...values]));
    const bytes = await crypto.subtle.digest("SHA-256", data);
    return Array.from(new Uint8Array(bytes), (v) => v.toString(16).padStart(2, "0")).join("");
  };
  const { revision, meteredAtMs, currency, totalNano, budgetNano } = invoice;
  const [terms, total, debit] = await Promise.all([
    fingerprint("terms", meteredAtMs, currency), fingerprint("total", totalNano), fingerprint("debit", budgetNano),
  ]);
  return { revision: BigInt(revision), terms, total, debit };
}

function consistentRevision(prior: SignedRevision | null, next: SignedRevision | null) {
  if (!prior) return true;
  if (!next || next.revision < prior.revision || next.terms !== prior.terms) return false;
  // A correction keeps the conversion quote. Identical original amounts
  // must still debit the same USD amount, even on a later revision.
  return next.total === prior.total ? next.debit === prior.debit : next.revision > prior.revision;
}

// One mounted inventory. Prepare only validated pages, then commit after
// checking the original reader again. A successor can inspect the same
// account without replacing the pin or the signed history of a turn.
export function createAccountOrigins({ generation, provider, review }: Catalog) {
  const turns = new Map<string, Origin>();
  const counts = new Map<string, number>();
  let serial = 0;
  return {
    clear() {
      serial++;
      turns.clear();
      counts.clear();
    },
    async prepare(page: AccountPage) {
      if (page.generation !== generation || page.provider !== provider || page.review !== review) return;
      const key = ++serial;
      const invoices = await Promise.all(page.items.map(signedRevision));
      if (key !== serial) return;
      const { accountAlias } = page;
      const pending = new Map<string, Origin>();
      let seen = counts.get(accountAlias) ?? 0;
      for (const [index, { turnRef, instanceAlias, credentialGeneration }] of page.items.entries()) {
        const signed = invoices[index];
        const prior = turns.get(turnRef);
        if (!prior) seen++;
        else if (prior.accountAlias !== accountAlias || prior.instanceAlias !== instanceAlias
          || prior.credentialGeneration !== credentialGeneration
          || !consistentRevision(prior.signed, signed)) return;
        if (!prior || prior.signed?.revision !== signed?.revision) {
          pending.set(turnRef, { accountAlias, instanceAlias, credentialGeneration, signed });
        }
      }
      // Bound by the account's ledger, without allocating for unseen pages
      // or evicting older turns on a new read. Reject the whole page first.
      if (seen > page.total) return;
      return () => {
        if (key !== serial) return false;
        serial++;
        for (const [turn, origin] of pending) turns.set(turn, origin);
        counts.set(accountAlias, seen);
        return true;
      };
    },
  };
}

const size = 8;
const count = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
const digest = (s: string) => typeof s === "string" && /^[a-f0-9]{64}$/.test(s);
const sequence = (s: string) => validNano(s) && s !== "0" && BigInt(s) < 1n << 63n;

function charge(bill: Invoice, row: AccountTurn) {
  return row.bound && fields(bill, 5) && sequence(bill.revision)
    && Number.isSafeInteger(bill.meteredAtMs) && bill.meteredAtMs >= 0 && bill.meteredAtMs <= Date.now()
    && billingCurrency(bill.currency) && validNano(bill.totalNano) && validNano(bill.budgetNano)
    && (bill.totalNano === "0") === (bill.budgetNano === "0")
    && (bill.currency !== "USD" || bill.totalNano === bill.budgetNano)
    && (row.status !== "settled" || bill.budgetNano === row.settledNano);
}

function validProfile(value: GatewayUsage) {
  const profile = value.messagesProfile;
  if (!profile || !fields(profile, 6)) return false;
  const { thinkingReports, standardTier, priorityTier, batchTier, standardSpeed, fastSpeed } = profile;
  if (![thinkingReports, standardTier, priorityTier, batchTier, standardSpeed, fastSpeed].every(count)) return false;
  const tiers = standardTier + priorityTier + batchTier;
  const speeds = standardSpeed + fastSpeed;
  return thinkingReports <= value.measured && tiers <= value.measured && speeds <= value.measured
    && thinkingReports + tiers + speeds > 0
    && ((value.reasoning !== null) === (thinkingReports === value.requests));
}

function validResponsesService(service: ResponsesService | undefined, measured: number) {
  if (!service || !fields(service, 7)) return false;
  const { default: standard, flex, scale, priority, fast, ultrafast, auto } = service;
  const reports = [standard, flex, scale, priority, fast, ultrafast, auto];
  if (!reports.every(count)) return false;
  const total = reports.reduce((sum, current) => sum + current, 0);
  return total > 0 && total <= measured;
}

// A signed rate is bounded by one USD per token. Cached and reasoning
// tokens are already included in the totals, even when split by lifetime.
function validPrice(usage: GatewayUsage, service: ResponsesService | undefined, price: Partial<ResponseEstimate>) {
  const { inputTokens, outputTokens, requests } = usage;
  return !!service && service.auto === 0
    && Object.values(service).reduce((a, b) => a + b, 0) === requests
    && inputTokens !== null && outputTokens !== null
    && fitsResponseUsage(price, requests, inputTokens, outputTokens);
}

function validEstimate(usage: GatewayUsage, row: AccountTurn) {
  const estimate = usage.responsesEstimate;
  if (!estimate || !row.bound || row.records !== 0 || row.unassignedOnDispatch || row.invoice !== null
    || (row.status !== "reserved" && row.status !== "unknown") || usage.measured !== usage.requests
    || usage.cacheRead === null || !usage.responsesCache || usage.reasoning === null) return false;
  const split = Object.hasOwn(estimate, "referenceWindows");
  return fields(estimate, split ? 2 : 1)
    && validPrice(usage, usage.responsesService, estimate);
}

function validComparison(usage: GatewayUsage, row: AccountTurn) {
  const result = usage.responsesComparison;
  if (!result || !row.bound || !count(row.records)) return false;
  const { agree, different, partial, service } = result;
  const hasService = Object.hasOwn(result, "service");
  const matched = agree + different + partial;
  const priced = Object.hasOwn(result, "referenceNanoUsd");
  const split = Object.hasOwn(result, "referenceWindows");
  if (split && !priced) return false;
  if (!fields(result, 3 + Number(hasService) + Number(priced) + Number(split)) || ![agree, different, partial].every(count)
    || !matched || matched > usage.requests || matched > row.records || agree + different > usage.measured) return false;
  // A complete match must include recorded input, output, cache reads,
  // aggregate writes and reasoning. A partial match cannot be complete.
  const complete = usage.measured === usage.requests && usage.cacheRead !== null
    && usage.responsesCache !== undefined && usage.reasoning !== null;
  if (complete ? partial > 0 : agree === usage.requests) return false;
  const all = usage.responsesService;
  if (!all) return !hasService && !priced;
  if (hasService && !validResponsesService(service, agree)) return false;
  if (priced && (agree !== usage.requests || !hasService
    || !validPrice(usage, service, result))) return false;
  let outside = 0;
  for (const name of Object.keys(all) as (keyof ResponsesService)[]) {
    const remainder = all[name] - (service?.[name] ?? 0);
    if (remainder < 0) return false;
    outside += remainder;
  }
  return outside <= usage.measured - agree;
}

function validUsage(value: GatewayUsage, provider: Provider, row: AccountTurn) {
  if (!value) return false;
  const profiled = Object.hasOwn(value, "messagesProfile");
  const tiered = Object.hasOwn(value, "responsesService");
  if (tiered && (provider !== "codex" || !validResponsesService(value.responsesService, value.measured))) return false;
  const compared = Object.hasOwn(value, "responsesComparison");
  if (compared && (provider !== "codex" || !validComparison(value, row))) return false;
  const estimated = Object.hasOwn(value, "responsesEstimate");
  if (estimated && (provider !== "codex" || compared || !tiered || !validEstimate(value, row))) return false;
  const created = Object.hasOwn(value, "messagesCache");
  const written = Object.hasOwn(value, "responsesCache");
  if (created && (provider !== "claude-code" || value.measured !== value.requests || value.cacheWrite === null)) return false;
  if (written && (provider !== "codex" || value.measured !== value.requests || value.cacheWrite !== null)) return false;
  if (profiled && (provider !== "claude-code" || !validProfile(value))) return false;
  if (!fields(value, 7 + Number(created) + Number(written) + Number(profiled) + Number(tiered) + Number(compared) + Number(estimated))
    || !count(value.requests) || value.requests < 1 || value.requests > 16
    || !count(value.measured) || value.measured > value.requests) return false;
  const { requests, measured, inputTokens: input, outputTokens: output, cacheRead, cacheWrite, reasoning } = value;
  if ((provider === "google-gemini" || provider === "deepseek") && (requests !== 1 || measured !== 1)) return false;
  if (measured !== requests) return [input, output, cacheRead, cacheWrite, reasoning].every((n) => n === null);
  const within = (n: number | null, max: number): n is number =>
    typeof n === "number" && Number.isSafeInteger(n) && n >= 0 && n <= max;
  if (!within(input, requests * 0xffff_ffff) || !within(output, requests * 65536)
    || (cacheRead !== null && !within(cacheRead, input))) return false;
  // Every Responses request has one u32 total, even when a missing log or
  // price prevents any amount from being shown. Cache and reasoning are subsets.
  if (provider === "codex" && input + output > requests * 0xffff_ffff) return false;
  if (provider === "deepseek") {
    return input > 0 && input <= 393216 && output > 0 && output <= 8192
      && cacheRead !== null && cacheWrite === null && reasoning === null;
  }
  if (provider === "google-gemini") {
    return input > 0 && output > 0 && output <= 8192 && input + output <= 0xffff_ffff
      && cacheWrite === null && (reasoning === null || within(reasoning, output - 1));
  }
  if (provider === "claude-code") {
    if (reasoning !== null && (!profiled || !within(reasoning, output))) return false;
    if (cacheWrite !== null && !within(cacheWrite, input - (cacheRead ?? 0))) return false;
    if (!created) return true;
    const split = value.messagesCache;
    return !!split && fields(split, 2) && cacheWrite !== null && within(split.ttl5mTokens, cacheWrite)
      && within(split.ttl1hTokens, cacheWrite) && split.ttl5mTokens + split.ttl1hTokens === cacheWrite;
  }
  if (written) {
    const writes = value.responsesCache;
    if (!writes || !fields(writes, 3) || !within(writes.tokens, input - (cacheRead ?? 0))) return false;
    const { ttl30mTokens: short, ttl12hTokens: long } = writes;
    if ((short !== null || long !== null)
      && (!within(short, writes.tokens) || !within(long, writes.tokens) || short + long !== writes.tokens)) return false;
  }
  return provider === "codex" && cacheWrite === null && (reasoning === null || within(reasoning, output));
}

function validTurn(row: AccountTurn, target: Identity, provider: Provider) {
  if (!fields(row, row?.gatewayUsage === undefined ? 13 : 14)
    || (row.gatewayUsage !== undefined && !validUsage(row.gatewayUsage, provider, row)) || !digest(row.turnRef) || !sequence(row.credentialGeneration)
    || typeof row.instanceAlias !== "string" || !/^[a-f0-9]{16}$/.test(row.instanceAlias)
    || row.sameCredential !== (row.instanceAlias === target.instanceAlias && row.credentialGeneration === target.credentialGeneration)
    || typeof row.bound !== "boolean" || typeof row.unassignedOnDispatch !== "boolean"
    || !count(row.records) || (!row.bound && row.records > 0)
    || !count(row.scopes) || !row.scopes || !count(row.heldScopes) || row.heldScopes > row.scopes
    || (row.heldScopes ? !validNano(row.maxHoldNano) : row.maxHoldNano !== null)
    || (row.status === "settled" ? !validNano(row.settledNano) : row.settledNano !== null)
    || (row.invoice !== null && !charge(row.invoice, row))) return false;
  if (row.status === "reserved" || row.status === "unknown") return row.scopes === row.heldScopes;
  if (row.status === "settled" || row.status === "released") return row.heldScopes === 0;
  return row.status === "mixed" && row.scopes > 1;
}

// Only a page issued to this reader may advance its cursor. Retain opaque
// references for the open review, never earlier pages, usage rows or invoices.
type Review = {
  owner: string;
  turns: Set<string>;
  checkpoints: Set<string>;
  total?: number;
  cursor?: Cursor;
};
const continuations = new WeakMap<AccountPage, Review>();

function evidenceOwner(catalog: Catalog, target: Identity) {
  const slots = catalog.items.filter((row) => row.slotRef === target.slotRef);
  const selected = slots[0];
  if (slots.length !== 1 || selected.accountAlias !== target.accountAlias
    || selected.instanceAlias !== target.instanceAlias || selected.credentialGeneration !== target.credentialGeneration
    || selected.active !== target.active) throw new Error();
  return JSON.stringify([catalog.generation, catalog.provider, catalog.review, selected.slotRef, selected.accountAlias,
    selected.instanceAlias, selected.credentialGeneration, selected.active]);
}

function takeReview(owner: string, previous?: AccountPage): Review {
  if (!previous) return { owner, turns: new Set(), checkpoints: new Set() };
  const review = continuations.get(previous);
  if (!review?.cursor || review.owner !== owner || review.total !== previous.total
    || review.cursor.offset !== previous.next?.offset || review.cursor.checkpoint !== previous.next.checkpoint
    || previous.offset + size !== review.cursor.offset) throw new Error();
  // Consume before invoking Core. A failed read must restart on page one.
  continuations.delete(previous);
  return review;
}

function validPage(page: AccountPage, catalog: Catalog, target: Identity, review: Review) {
  if (!fields(page, 9) || page.generation !== catalog.generation || page.provider !== catalog.provider
    || page.review !== catalog.review || page.slotRef !== target.slotRef || page.accountAlias !== target.accountAlias
    || page.offset !== (review.cursor?.offset ?? 0) || !count(page.total)
    || (review.cursor && (review.total !== page.total || page.offset >= page.total))
    || !Array.isArray(page.items) || page.items.length !== Math.min(size, page.total - page.offset)) return false;
  for (const item of page.items) {
    if (!validTurn(item, target, catalog.provider) || review.turns.has(item.turnRef)) return false;
    review.turns.add(item.turnRef);
  }
  if (page.offset + page.items.length === page.total) return page.next === null;
  return !!page.next && fields(page.next, 2) && page.next.offset === page.offset + size
    && digest(page.next.checkpoint) && !review.checkpoints.has(page.next.checkpoint);
}

export async function readAccountEvidence(catalog: Catalog, target: Identity, previous?: AccountPage): Promise<AccountPage> {
  if (previous && (previous.generation !== catalog.generation || previous.review !== catalog.review
    || previous.slotRef !== target.slotRef || previous.provider !== catalog.provider
    || previous.accountAlias !== target.accountAlias || !previous.next || !fields(previous.next, 2))) throw new Error();
  const review = takeReview(evidenceOwner(catalog, target), previous);
  const page = await invoke<AccountPage>("orchestration_provider_accounts", {
    request: {
      generation: catalog.generation, provider: catalog.provider,
      evidence: { slotRef: target.slotRef, review: catalog.review, cursor: review.cursor ? { ...review.cursor } : null },
    },
  });
  if (review.owner !== evidenceOwner(catalog, target) || !validPage(page, catalog, target, review)) throw new Error();
  if (page.next) {
    review.total = page.total;
    review.cursor = { ...page.next };
    review.checkpoints.add(page.next.checkpoint);
    continuations.set(page, review);
  }
  return page;
}
