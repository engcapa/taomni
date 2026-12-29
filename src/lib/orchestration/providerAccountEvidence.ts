import { invoke } from "@tauri-apps/api/core";
import { billingCurrency } from "./billingTerms";
import { validNano } from "./nanoUsd";
import type { Catalog, Identity, Provider } from "./providerAccounts";
import { fields } from "./workerOperation";

type Invoice = {
  revision: string;
  meteredAtMs: number;
  currency: string;
  totalNano: string;
  budgetNano: string;
};

export type AccountTurn = {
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

const size = 8;
const count = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
const digest = (s: string) => typeof s === "string" && /^[a-f0-9]{64}$/.test(s);
const sequence = (s: string) => validNano(s) && s !== "0" && BigInt(s) < 1n << 63n;

function charge(bill: Invoice, row: AccountTurn) {
  return row.bound && fields(bill, 5) && sequence(bill.revision)
    && Number.isSafeInteger(bill.meteredAtMs) && bill.meteredAtMs >= 0 && bill.meteredAtMs <= Date.now()
    && billingCurrency(bill.currency) && validNano(bill.totalNano) && validNano(bill.budgetNano)
    && (bill.currency !== "USD" || bill.totalNano === bill.budgetNano)
    && (row.status !== "settled" || bill.budgetNano === row.settledNano);
}

function validTurn(row: AccountTurn, target: Identity) {
  if (!fields(row, 13) || !digest(row.turnRef) || !sequence(row.credentialGeneration)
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

function validPage(page: AccountPage, catalog: Catalog, target: Identity, previous?: AccountPage) {
  if (!fields(page, 9) || page.generation !== catalog.generation || page.provider !== catalog.provider
    || page.review !== catalog.review || page.slotRef !== target.slotRef || page.accountAlias !== target.accountAlias
    || page.offset !== (previous?.next?.offset ?? 0) || !count(page.total)
    || (previous && (previous.total !== page.total || page.offset >= page.total))
    || !Array.isArray(page.items) || page.items.length !== Math.min(size, page.total - page.offset)) return false;
  const known = new Set(previous?.items.map((row) => row.turnRef));
  for (const item of page.items) {
    if (!validTurn(item, target) || known.has(item.turnRef)) return false;
    known.add(item.turnRef);
  }
  if (page.offset + page.items.length === page.total) return page.next === null;
  return !!page.next && fields(page.next, 2) && page.next.offset === page.offset + size
    && digest(page.next.checkpoint) && page.next.checkpoint !== previous?.next?.checkpoint;
}

export async function readAccountEvidence(catalog: Catalog, target: Identity, previous?: AccountPage): Promise<AccountPage> {
  if (!catalog.items.some((row) => row.slotRef === target.slotRef)
    || (previous && (!previous.next || previous.generation !== catalog.generation || previous.review !== catalog.review
      || previous.slotRef !== target.slotRef || previous.provider !== catalog.provider))) throw new Error();
  const page = await invoke<AccountPage>("orchestration_provider_accounts", {
    request: {
      generation: catalog.generation, provider: catalog.provider,
      evidence: { slotRef: target.slotRef, review: catalog.review, cursor: previous?.next ?? null },
    },
  });
  if (!validPage(page, catalog, target, previous)) throw new Error();
  return page;
}
