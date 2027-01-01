import { invoke } from "@tauri-apps/api/core";
import { safePath, validId, type ArchiveTarget } from "./artifactRetirement";
import { fields, time, uuid } from "./workerOperation";

export type Decision = "closeReceipt" | "recordAbsence";
export type Operation = { type: "list"; after: string | null }
  | { type: "inspect"; worktreeId: string }
  | { type: "dismiss"; review: string }
  | { type: "apply"; worktreeId: string; review: string; decision: Decision; confirmed: true };

interface Identity { worktreeId: string; taskId: string; quarantined: boolean }

export interface Checkout extends Identity { state: "check" | "observed" | "protected" }
export interface Inventory extends ArchiveTarget { status: "list"; archivedAtMs: number; more: boolean; items: Checkout[] }
export interface Review extends Identity, ArchiveTarget {
  status: "review";
  decision: Decision;
  dispatchId: string;
  review: string;
  expiresAtMs: number;
  startedAtMs: number;
  verifiedAtMs: number | null;
  repoRoot: string;
  checkout: string;
  branch: string;
  head: string;
}
interface Receipt extends Identity {
  status: "receiptClosed" | "absenceRecorded";
  dispatchId: string;
  decision: Decision;
  review: string;
  filesChanged: false;
}

// Core reserves a single approval slot before probing Git. Retain the
// issued page and receipt by identity, never by a copied set of fields.
type Slot = { ticket?: Review };
const pages = new WeakMap<Inventory, Slot>();
const tickets = new WeakMap<Review, Inventory>();
const lifetime = 60_000;
const recorded = (value: number) => value === 0 || time(value);

async function ask<T>(target: ArchiveTarget, operation: Operation) {
  const { runId, generation } = target;
  if (!validId(runId) || typeof generation !== "string" || !generation) throw new Error();
  const reply = await invoke<T & ArchiveTarget>("orchestration_artifact_retirement", {
    request: { runId, generation, command: { type: "cleanup", operation } },
  });
  if (!sameOwner({ runId, generation }, reply) || !sameOwner(target, reply)) throw new Error();
  return reply;
}

function sameOwner(target: ArchiveTarget, reply: ArchiveTarget) {
  return !!reply && target.runId === reply.runId && target.generation === reply.generation;
}

function checkPage(target: ArchiveTarget, reply: Inventory, after = "") {
  if (!fields(reply, 6) || !sameOwner(target, reply) || reply.status !== "list" || !Array.isArray(reply.items)
    || !recorded(reply.archivedAtMs) || reply.archivedAtMs > Date.now() || typeof reply.more !== "boolean"
    || reply.items.length > 10 || (reply.more && reply.items.length !== 10)) throw new Error();
  let last = after;
  for (const item of reply.items) {
    if (!fields(item, 4) || !validId(item.taskId) || !validId(item.worktreeId) || item.worktreeId <= last
      || typeof item.quarantined !== "boolean" || !["check", "protected", "observed"].includes(item.state)) throw new Error();
    last = item.worktreeId;
  }
}

function slotFor(target: ArchiveTarget, page: Inventory) {
  const slot = pages.get(page);
  if (!slot || !sameOwner(target, page)) throw new Error();
  return slot;
}

function originalPage(target: ArchiveTarget, review: Review) {
  const page = tickets.get(review);
  if (!page || slotFor(target, page).ticket !== review) throw new Error();
  return page;
}

export async function listCheckouts(target: ArchiveTarget, page?: Inventory): Promise<Inventory> {
  if (page) {
    checkPage(target, page);
    if (slotFor(target, page).ticket || !page.more) throw new Error();
    pages.delete(page);
  }
  const after = page?.items.at(-1)?.worktreeId ?? null;
  const reply = await ask<Inventory>(target, { type: "list", after });
  checkPage(target, reply, after ?? "");
  if (page && reply.archivedAtMs !== page.archivedAtMs) throw new Error();
  const issued = { ...reply, items: reply.items.map((item) => Object.freeze({ ...item })) };
  Object.freeze(issued.items);
  Object.freeze(issued);
  pages.set(issued, {});
  return issued;
}

function path(value: string) {
  return safePath(value) && !/[\u061c\u2060-\u206f]/.test(value) && new TextEncoder().encode(value).length <= 4096
    && !value.split(/[\\/]/).some((part) => part === ".." || part === ".");
}

export async function inspectCheckout(target: ArchiveTarget, item: Checkout, page: Inventory): Promise<Review | null> {
  checkPage(target, page);
  slotFor(target, page);
  if (!page.items.includes(item) || item.state !== "check") throw new Error();
  // Even a refused replacement supersedes the earlier inspection.
  const slot: Slot = {};
  pages.set(page, slot);
  const result = await ask<Review | { status: "protected"; worktreeId: string }>(target,
    { type: "inspect", worktreeId: item.worktreeId });
  if (slotFor(target, page) !== slot || result.worktreeId !== item.worktreeId) throw new Error();
  if (result.status === "protected" && fields(result, 4)) return null;
  if (result.status !== "review" || result.taskId !== item.taskId || result.quarantined !== item.quarantined) throw new Error();
  checkReview(page, result);
  const review = Object.freeze({ ...result });
  slot.ticket = review;
  tickets.set(review, page);
  return review;
}

function checkReview(page: Inventory, result: Review) {
  // The 60 s deadline starts before Git checks the original repository.
  // All three timestamps must already be known at that instant.
  const now = Date.now();
  const inspected = result.expiresAtMs - lifetime;
  if (!fields(result, 16) || !sameOwner(page, result) || result.status !== "review"
    || !validId(result.worktreeId) || !validId(result.taskId) || typeof result.quarantined !== "boolean"
    || !uuid(result.review) || !time(result.expiresAtMs) || inspected > now || result.expiresAtMs <= now
    || page.archivedAtMs > inspected
    || !validId(result.dispatchId) || result.worktreeId !== "wt-" + result.dispatchId
    || !path(result.repoRoot) || !path(result.checkout) || result.repoRoot === result.checkout
    || !result.checkout.replaceAll("\\", "/").endsWith("/" + page.runId + "/" + result.dispatchId)
    || typeof result.branch !== "string" || result.branch.length > 256 || !/^(taomni|race)\//.test(result.branch)
    || !result.branch.split("/").every(validId) || typeof result.head !== "string" || !/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/.test(result.head)
    || /^0+$/.test(result.head) || !recorded(result.startedAtMs) || result.startedAtMs > inspected
    || (result.verifiedAtMs === null ? result.decision !== "recordAbsence"
      : !recorded(result.verifiedAtMs) || result.verifiedAtMs < result.startedAtMs || result.verifiedAtMs > inspected
        || result.decision !== "closeReceipt")) throw new Error();
}

export async function dismissCheckout(target: ArchiveTarget, item: Review) {
  // An expired decision may still be withdrawn from its original slot.
  const page = originalPage(target, item);
  tickets.delete(item);
  pages.set(page, {});
  const result = await ask<{ status: "dismissed"; review: string }>(target, { type: "dismiss", review: item.review });
  if (!fields(result, 4) || result.status !== "dismissed" || result.review !== item.review) throw new Error();
}

export async function reconcileCheckout(target: ArchiveTarget, item: Review) {
  const page = originalPage(target, item);
  checkReview(page, item);
  // Core claims before checking the filesystem. A lost reply cannot
  // authorize another attempt, even if the same checkout is listed again.
  tickets.delete(item);
  pages.delete(page);
  const result = await ask<Receipt>(target, {
    type: "apply", worktreeId: item.worktreeId, review: item.review, decision: item.decision, confirmed: true,
  });
  if (!fields(result, 10) || result.status !== (item.decision === "closeReceipt" ? "receiptClosed" : "absenceRecorded")
    || result.worktreeId !== item.worktreeId || result.taskId !== item.taskId || result.dispatchId !== item.dispatchId
    || result.review !== item.review || result.filesChanged !== false || result.decision !== item.decision
    || result.quarantined !== item.quarantined) throw new Error();
  return result.status;
}
