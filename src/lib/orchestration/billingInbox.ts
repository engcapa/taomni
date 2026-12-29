import { billingProvider, type BillingProvider } from "./billingProvider";
import { invoke } from "@tauri-apps/api/core";
import { validPageSummary, type BatchSummary, type Review } from "./billingBatch";
import { fields, uuid } from "./workerOperation";

export type Source = {
  sourceRef: string;
  provider: BillingProvider;
  accountAlias: string;
  headSha256: string;
  sequence: string;
  issuedAtMs: number;
};
type Catalog = { generation: string; status: "sources"; items: Source[]; blocked: number };
export type PageReview = Review & { before: Source; next: Source };
type Applied = Omit<PageReview, "status" | "expiresAtMs"> & { status: "applied" };

const digest = (value: unknown) => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
function valid(source: Source) {
  if (!fields(source, 6) || !digest(source.sourceRef) || !digest(source.headSha256)
    || !billingProvider(source.provider)
    || typeof source.accountAlias !== "string" || !/^[0-9a-f]{16}$/.test(source.accountAlias)
    || typeof source.sequence !== "string" || !/^(0|[1-9][0-9]{0,15})$/.test(source.sequence)
    || !Number.isSafeInteger(Number(source.sequence)) || !Number.isSafeInteger(source.issuedAtMs)
    || source.issuedAtMs < 0 || source.issuedAtMs > Date.now()) return false;
  return source.sequence === "0" ? source.issuedAtMs === 0 && source.headSha256 === "0".repeat(64)
    : source.issuedAtMs > 0 && source.headSha256 !== "0".repeat(64);
}

function same(a: Source, b: Source) {
  return valid(a) && valid(b) && a.provider === b.provider && a.accountAlias === b.accountAlias && a.sourceRef === b.sourceRef;
}

export function exact(a: Source, b: Source) {
  return same(a, b) && a.headSha256 === b.headSha256 && a.sequence === b.sequence && a.issuedAtMs === b.issuedAtMs;
}

export function validPage(page: PageReview | Applied, source: Source, prior?: BatchSummary) {
  return exact(page.before, source) && same(page.next, source)
    && page.next.headSha256 !== source.headSha256 && BigInt(page.next.sequence) === BigInt(source.sequence) + 1n
    && page.next.issuedAtMs >= source.issuedAtMs && validPageSummary(page.summary, prior)
    && page.summary.provider === source.provider && page.summary.accountAlias === source.accountAlias;
}

export function inboxRequest<T>(generation: string, action: Record<string, unknown>): Promise<T> {
  return invoke<T>("orchestration_billing_batch", { request: { type: "inbox", generation, action } });
}

export async function billingSources(generation: string) {
  const value = await inboxRequest<Catalog>(generation, { type: "sources" });
  if (!fields(value, 4) || value.generation !== generation || value.status !== "sources" || !Array.isArray(value.items)
    || !Number.isSafeInteger(value.blocked) || value.blocked < 0 || value.blocked + value.items.length > 64
    || !value.items.every(valid) || new Set(value.items.map((s) => s.sourceRef)).size !== value.items.length
    || new Set(value.items.map((s) => s.provider + s.accountAlias)).size !== value.items.length) throw new Error();
  return { items: value.items, blocked: value.blocked };
}

export async function reviewPage(generation: string, source: Source) {
  if (!valid(source)) throw new Error();
  const page = await inboxRequest<PageReview | { status: "waiting"; before: Source; generation: string }>(
    generation, { type: "review", sourceRef: source.sourceRef, after: source.headSha256 });
  if (!page || page.generation !== generation) throw new Error();
  if (page.status === "waiting") {
    if (!fields(page, 3) || !exact(page.before, source)) throw new Error();
    return null;
  }
  if (page.status !== "review" || !fields(page, 7) || !uuid(page.review) || !Number.isSafeInteger(page.expiresAtMs)
    || page.expiresAtMs <= Date.now() || page.expiresAtMs > Date.now() + 120000 || !validPage(page, source)) throw new Error();
  return page;
}

export async function applyPage(generation: string, source: Source, view: PageReview) {
  if (!fields(view, 7) || !uuid(view.review) || view.generation !== generation || view.status !== "review"
    || !Number.isSafeInteger(view.expiresAtMs) || view.expiresAtMs <= Date.now() || !validPage(view, source)) throw new Error();
  const reply = await inboxRequest<Applied>(generation, { type: "apply", sourceRef: source.sourceRef, after: source.headSha256,
    review: view.review, confirmed: true });
  if (!fields(reply, 6) || reply.status !== "applied" || reply.generation !== generation || reply.review !== view.review
    || !validPage(reply, source, view.summary) || !exact(reply.next, view.next)) throw new Error();
  return reply;
}
