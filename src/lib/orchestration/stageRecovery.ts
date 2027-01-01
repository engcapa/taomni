// Only the original desktop selects an archived checkout and a displayed
// ordinal. Neither the source path nor a destination is an input.
import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import type { Checkout } from "./worktreeRecovery";
import { fields, time, uuid } from "./workerOperation";
import { stageIssued, stageTimeValid, withinStageWindow } from "./stageWindow";

export interface RecoveryOwner extends ArchiveTarget { subscriptionId: string }
export const conflictSides = ["base", "ours", "theirs"] as const;
export type ConflictSide = typeof conflictSides[number];
export function isConflictSide(value: string): value is ConflictSide {
  return conflictSides.some((entry) => entry === value);
}
export type ReceiptDecision =
  | { type: "inspect" }
  | { type: "review"; position: number; review: string; confirmed: true; acknowledgeExisting: true }
  | { type: "register"; position: number; review: string; confirmed: true; acknowledgePublic: true;
    acknowledgeReceiptOnly: true; displayDigest: string }
  | { type: "dismiss"; review: string };

export type RecoveryAction =
  | { type: "reconcile"; worktreeId: string; operationId: string; decision: ReceiptDecision }
  | { type: "inspect"; worktreeId: string }
  | { type: "review"; worktreeId: string; review: string; confirmed: true; position: number }
  | { type: "save"; worktreeId: string; review: string; confirmed: true; position: number;
    operationId: string; acknowledgePublic: true; acknowledgePrivateCopy: true }
  | { type: "dismiss"; review: string };

interface Source extends RecoveryOwner {
  worktreeId: string;
  format: 2 | 3 | 4;
  position: number;
  quarantined: true;
}

export interface StageScope extends Source {
  status: "scope";
  taskId: string;
  dispatchId: string;
  preservedAtMs: number;
  expiresAtMs: number;
  limitBytes: 8192;
  stored: string | null;
  review: string;
}

export interface UnconfirmedStage extends RecoveryOwner {
  status: "uncertain";
  worktreeId: string;
  operationId: string;
}
export type UnavailableStage = (RecoveryOwner & { worktreeId: string; status: "unavailable" }) | UnconfirmedStage;

interface Item extends Source {
  bytes: number;
  operationId: string;
  onlyStaged: boolean;
}

export interface StagePreview extends Item {
  status: "preview" | "opened";
  expiresAtMs: number;
  inspection: string;
  review: string | null;
  storedAtMs: number | null;
  text: string;
}

export interface StageReceipt extends Item {
  status: "saved";
  review: string;
  storedAtMs: number;
  sourceChanged: false;
}

function same(owner: RecoveryOwner, reply: RecoveryOwner) {
  return owner.generation === reply.generation && owner.runId === reply.runId && owner.subscriptionId === reply.subscriptionId;
}

// Lost Save and registration replies allow a fresh inspection only.
// Retain operation metadata and local digests, never the text or tickets.
export interface StageReadback extends Item {
  purpose: "save" | "registration";
  taskId: string;
  dispatchId: string;
  preservedAtMs: number;
  expiresAtMs: number;
  side?: ConflictSide;
}
interface ReadbackDigests {
  text: string;
  tickets: string[];
}
const signatures = new WeakMap<StageReadback, Promise<ReadbackDigests | null>>();
const originalCopy = new WeakMap<StageScope | ReceiptScope, StageReadback>();

export function stageReadback(source: StageScope, view: StagePreview, side?: ConflictSide) {
  const issued = previews.get(view);
  if (!issued?.unknown || issued.scope !== source || issued.side !== side) return;
  issued.unknown = false;
  return rememberReadback(source, view, side);
}

function rememberReadback(source: StageScope | ReceiptScope, view: StagePreview | ReceiptPreview, side?: ConflictSide) {
  if (!view.review || typeof globalThis.crypto?.subtle?.digest !== "function") return;
  const { generation, runId, subscriptionId, taskId, dispatchId, worktreeId, position, format, preservedAtMs, expiresAtMs } = source;
  const { operationId, bytes, onlyStaged } = view;
  const item: StageReadback = Object.freeze({
    generation, runId, subscriptionId, taskId, dispatchId, worktreeId, position, format, preservedAtMs, expiresAtMs,
    operationId, bytes, onlyStaged, side, quarantined: true,
    purpose: source.status === "receiptScope" ? "registration" : "save",
  });
  // After two interrupted decisions, neither inspection nor either approval
  // can be borrowed for the final, read-only check.
  const ancestor = originalCopy.get(source);
  signatures.set(item, Promise.all([
    textDigest(view.text), textDigest(source.review), textDigest(view.review), ancestor && signatures.get(ancestor),
  ]).then(([text, inspection, approval, earlier]) => {
    if (ancestor && earlier?.text !== text) return null;
    return { text, tickets: [inspection, approval, ...(earlier?.tickets ?? [])] };
  }).catch(() => null));
  return item;
}

async function requireFreshTicket(original: StageReadback, ticket: { review: string; expiresAtMs: number }) {
  const [expected, id] = await Promise.all([signatures.get(original), textDigest(ticket.review)]);
  if (!expected || expected.tickets.includes(id) || !stageTimeValid(ticket)) {
    throw new Error();
  }
}

function matchingSource(original: StageReadback, fresh: StageScope | ReceiptScope) {
  return same(original, fresh) && fresh.worktreeId === original.worktreeId && fresh.taskId === original.taskId
    && fresh.dispatchId === original.dispatchId && fresh.format === original.format && fresh.position === original.position
    && fresh.preservedAtMs === original.preservedAtMs && fresh.expiresAtMs >= original.expiresAtMs;
}

async function verifyReadback(original: StageReadback, view: StagePreview | ReceiptPreview) {
  const expected = await signatures.get(original);
  if (!expected || view.operationId !== original.operationId || view.onlyStaged !== original.onlyStaged
    || view.bytes !== original.bytes || await textDigest(view.text) !== expected.text
    || !stageTimeValid(view)) throw new Error();
}

// The ordinary scope and each conflict side are bound to the issuing
// inspection object. A copied set of fields cannot claim either decision.
const uncertain = new WeakMap<UnconfirmedStage, {
  taskId: string; archivedAtMs: number; side?: ConflictSide; original?: StageReadback;
}>();
const scopes = new WeakMap<StageScope, TicketBinding>();
const previews = new WeakMap<StagePreview, TicketBinding & { scope: StageScope; unknown?: boolean }>();

// A rejected local check or failed digest never submitted an approval.
// A missing or conflicting response after dispatch requires a fresh inspection.
export function stageResultUnknown(view: StagePreview | ReceiptPreview) {
  const decision = view.status === "receiptPreview" ? readbacks.get(view) : previews.get(view);
  return decision?.unknown === true;
}

async function send<T extends RecoveryOwner>(owner: RecoveryOwner, side: ConflictSide | undefined, action: RecoveryAction) {
  const { runId, generation, subscriptionId } = owner;
  if (!validId(runId) || !generation || !subscriptionId || subscriptionId.length > 128
    || (side !== undefined && !isConflictSide(side))) throw new Error();
  const operation = side === undefined ? { type: "stageRecovery", subscriptionId, action }
    : { type: "conflictRecovery", subscriptionId, action, side };
  const response = await invoke<T & { side?: ConflictSide }>("orchestration_artifact_retirement", {
    request: { runId, generation, command: { type: "cleanup", operation } },
  });
  if (!response || !same(owner, response) || response.side !== side
    || Object.hasOwn(response, "side") !== (side !== undefined)) throw new Error();
  if (side === undefined) return response as T;
  const value: T & { side?: ConflictSide } = { ...response };
  delete value.side;
  return value as T;
}

function validScope(owner: RecoveryOwner, v: StageScope) {
  return fields(v, 15) && same(owner, v) && v.status === "scope" && v.quarantined === true
    && validId(v.worktreeId) && validId(v.dispatchId) && v.worktreeId === "wt-" + v.dispatchId && validId(v.taskId)
    && [2, 3, 4].includes(v.format) && Number.isSafeInteger(v.position) && v.position > 0 && v.position <= 128
    && v.limitBytes === 8192 && stageTimeValid(v)
    && time(v.preservedAtMs) && v.preservedAtMs <= stageIssued(v) && uuid(v.review)
    && (v.stored === null || (v.stored !== v.review && uuid(v.stored)));
}

function publicText(v: Pick<StagePreview, "bytes" | "text">) {
  return typeof v.text === "string" && v.text.length <= 8192 && !!v.text.trim()
    && !/[<>\\/\x60@\u0000-\u0009\u000b-\u001f\u007f-\u009f\u00ad\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff\ud800-\udfff]|\.public\.txt|\.git|-----begin|password|secret|passwd|token|cookie|credential|bearer |sessionid|api[-_]?key|private_key|ssh-|vault:|authorization/iu.test(v.text)
    && v.bytes <= 8192 && new TextEncoder().encode(v.text).byteLength === v.bytes;
}

function bound(scope: StageScope, v: Item) {
  return same(scope, v) && v.worktreeId === scope.worktreeId && v.position === scope.position
    && v.format === scope.format && v.quarantined === true && typeof v.onlyStaged === "boolean"
    && uuid(v.operationId) && v.operationId !== scope.review;
}

function validReview(scope: StageScope, v: StagePreview) {
  if (!fields(v, 16) || !bound(scope, v) || v.inspection !== scope.review || !publicText(v)
    || v.expiresAtMs !== scope.expiresAtMs) return false;
  if (scope.stored === null) {
    return v.status === "preview" && v.storedAtMs === null && uuid(v.review)
      && v.review !== scope.review && v.review !== v.operationId;
  }
  return v.status === "opened" && v.operationId === scope.stored && v.review === null && v.storedAtMs !== null
    && time(v.storedAtMs) && v.storedAtMs >= scope.preservedAtMs && v.storedAtMs <= stageIssued(v);
}

export async function inspectStage(
  owner: RecoveryOwner, row: Checkout, archivedAtMs: number, side?: ConflictSide, original?: StageReadback,
) {
  if (original && (!signatures.has(original) || !same(owner, original) || original.side !== side
    || original.worktreeId !== row.worktreeId || original.taskId !== row.taskId)) throw new Error();
  if (!validId(row.worktreeId) || !validId(row.taskId) || !row.quarantined || row.state !== "protected"
    || !time(archivedAtMs) || archivedAtMs > Date.now()) throw new Error();
  const response = await send<StageScope | UnavailableStage>(owner, side, { type: "inspect", worktreeId: row.worktreeId });
  if (response.worktreeId !== row.worktreeId) throw new Error();
  if (response.status === "unavailable" && fields(response, 5) && !original) return response;
  if (response.status === "uncertain" && fields(response, 6) && uuid(response.operationId)) {
    if (original && (original.purpose === "registration" || response.operationId !== original.operationId)) throw new Error();
    uncertain.set(response, { taskId: row.taskId, archivedAtMs, side, original });
    Object.freeze(response);
    return response;
  }
  if (response.status !== "scope" || !validScope(owner, response) || response.taskId !== row.taskId
    || response.preservedAtMs > archivedAtMs || archivedAtMs > stageIssued(response)) throw new Error();
  Object.freeze(response);
  if (original) {
    await requireFreshTicket(original, response);
    if (response.stored !== original.operationId || !matchingSource(original, response)) {
      // A new, writable scope is not evidence about this attempted save.
      void dismissStage(owner, response.review, side).catch(() => undefined);
      throw new Error();
    }
    originalCopy.set(response, original);
  }
  scopes.set(response, { side, used: false, dismissed: false });
  return response;
}

export async function reviewStage(owner: RecoveryOwner, source: StageScope, side?: ConflictSide) {
  const issued = scopes.get(source);
  if (!issued || issued.side !== side || issued.used || issued.dismissed || !same(owner, source)) throw new Error();
  issued.used = true;
  if (!validScope(owner, source)) throw new Error();
  const response = await send<StagePreview>(owner, side, {
    type: "review", worktreeId: source.worktreeId, review: source.review, position: source.position, confirmed: true,
  });
  if (!validReview(source, response)) throw new Error();
  Object.freeze(response);
  if (issued.dismissed || !stageTimeValid(response)) {
    if (response.review) void dismissStage(owner, response.review, side).catch(() => undefined);
    throw new Error();
  }
  const original = originalCopy.get(source);
  if (original) {
    // An interrupted Save may be reconciled later. A lost registration
    // must itself have been committed inside that registration's window.
    if (response.status !== "opened" || response.storedAtMs === null
      || response.storedAtMs < stageIssued(original)
      || (original.purpose === "registration" && response.storedAtMs >= original.expiresAtMs)) throw new Error();
    await verifyReadback(original, response);
  }
  if (side && (/%pdf-|%%eof|data:|javascript:/i.test(response.text) || response.text.startsWith("MZ")
    || response.text.startsWith("#!"))) throw new Error();
  if (response.status === "preview") previews.set(response, { side, scope: source, used: false, dismissed: false });
  return response;
}

export async function saveStage(
  owner: RecoveryOwner, source: StageScope, proposal: StagePreview, side?: ConflictSide,
) {
  const issued = previews.get(proposal);
  const original = scopes.get(source);
  if (!issued || !original?.used || original.dismissed || issued.scope !== source || issued.side !== side
    || issued.used || issued.dismissed || !same(owner, source)) throw new Error();
  issued.used = true;
  if (!validScope(owner, source) || !validReview(source, proposal) || !proposal.review
    || source.stored !== null || proposal.status !== "preview") throw new Error();
  try {
    const result = await send<StageReceipt>(owner, side, {
      type: "save", worktreeId: source.worktreeId, position: source.position, review: proposal.review,
      operationId: proposal.operationId, confirmed: true, acknowledgePublic: true, acknowledgePrivateCopy: true,
    });
    if (!fields(result, 14) || !bound(source, result) || result.status !== "saved" || result.review !== proposal.review
      || result.operationId !== proposal.operationId || result.bytes !== proposal.bytes || result.onlyStaged !== proposal.onlyStaged
      || result.sourceChanged !== false || !withinStageWindow(source, result.storedAtMs) || result.storedAtMs > Date.now()) throw new Error();
    return result;
  } catch {
    issued.unknown = true;
    throw new Error();
  }
}

export async function dismissStage(owner: RecoveryOwner, ticket: string | StageScope | StagePreview, side?: ConflictSide) {
  const review = typeof ticket === "string" ? ticket : ticket.review;
  if (!review || !uuid(review)) throw new Error();
  if (typeof ticket !== "string") {
    const issued = ticket.status === "scope" ? scopes.get(ticket) : previews.get(ticket);
    if (!issued || issued.dismissed || issued.side !== side || !same(owner, ticket)) throw new Error();
    issued.dismissed = true;
  }
  const result = await send<RecoveryOwner & { status: "dismissed"; review: string }>(owner, side, { type: "dismiss", review });
  if (!fields(result, 5) || result.status !== "dismissed" || result.review !== review) throw new Error();
}

// Reconciliation is intentionally separate from Save. Only a current
// uncertain inspection may enter this flow. There is no destination input.
interface ExistingCopy extends RecoveryOwner {
  operationId: string;
  worktreeId: string;
  quarantined: true;
}
export interface UnprovenCopy extends ExistingCopy {
  status: "unproven";
}
interface VerifiedOrigin extends ExistingCopy {
  format: 2 | 3 | 4;
  position: number;
  review: string;
  authorizedAtMs: number;
  flushedAtMs: number;
}
export interface ReceiptScope extends VerifiedOrigin {
  status: "receiptScope";
  taskId: string;
  dispatchId: string;
  preservedAtMs: number;
  expiresAtMs: number;
  limitBytes: 8192;
}
export interface ReceiptPreview extends VerifiedOrigin {
  status: "receiptPreview";
  inspection: string;
  expiresAtMs: number;
  bytes: number;
  onlyStaged: boolean;
  text: string;
}
export interface RegisteredCopy extends VerifiedOrigin {
  status: "registered";
  bytes: number;
  onlyStaged: boolean;
  filesChanged: false;
  registeredAtMs: number;
}

interface TicketBinding {
  side?: ConflictSide;
  used: boolean;
  dismissed: boolean;
}
const receiptScopes = new WeakMap<ReceiptScope, TicketBinding>();
const readbacks = new WeakMap<ReceiptPreview, TicketBinding & { scope: ReceiptScope; unknown?: boolean }>();

export function registrationReadback(scope: ReceiptScope, view: ReceiptPreview, side?: ConflictSide) {
  const issued = readbacks.get(view);
  if (!issued?.unknown || issued.dismissed || issued.scope !== scope || issued.side !== side) return;
  issued.unknown = false;
  return rememberReadback(scope, view, side);
}

function receiptAction(source: UnconfirmedStage | ExistingCopy, decision: ReceiptDecision): RecoveryAction {
  return { type: "reconcile", worktreeId: source.worktreeId, operationId: source.operationId, decision };
}
function originMatches(scope: ReceiptScope, reply: VerifiedOrigin) {
  return same(scope, reply) && reply.worktreeId === scope.worktreeId && reply.operationId === scope.operationId
    && reply.quarantined === true && reply.position === scope.position && reply.format === scope.format
    && reply.flushedAtMs === scope.flushedAtMs && reply.authorizedAtMs === scope.authorizedAtMs;
}

export async function inspectCopyReceipt(owner: RecoveryOwner, prior: UnconfirmedStage, side?: ConflictSide) {
  const binding = uncertain.get(prior);
  if (!binding || binding.side !== side || !same(owner, prior)) throw new Error();
  uncertain.delete(prior);
  const reply = await send<ReceiptScope | UnprovenCopy>(owner, side, receiptAction(prior, { type: "inspect" }));
  if (reply.operationId !== prior.operationId || reply.worktreeId !== prior.worktreeId || reply.quarantined !== true) throw new Error();
  if (reply.status === "unproven" && fields(reply, 7)) return reply;
  if (reply.status !== "receiptScope" || !fields(reply, 17) || !uuid(reply.review) || reply.review === prior.operationId
    || reply.taskId !== binding.taskId || !validId(reply.dispatchId) || reply.worktreeId !== "wt-" + reply.dispatchId
    || ![2, 3, 4].includes(reply.format) || !Number.isSafeInteger(reply.position) || reply.position < 1 || reply.position > 128
    || !time(reply.preservedAtMs) || reply.preservedAtMs > binding.archivedAtMs
    || !time(reply.authorizedAtMs) || reply.authorizedAtMs < binding.archivedAtMs
    || !time(reply.flushedAtMs) || reply.flushedAtMs < reply.authorizedAtMs || reply.flushedAtMs > stageIssued(reply)
    || !stageTimeValid(reply)
    || reply.limitBytes !== 8192) throw new Error();
  receiptScopes.set(reply, { side, used: false, dismissed: false });
  Object.freeze(reply);
  if (binding.original) {
    await requireFreshTicket(binding.original, reply);
    if (!matchingSource(binding.original, reply) || !withinStageWindow(binding.original, reply.authorizedAtMs)) {
      void dismissCopyReceipt(owner, reply, side).catch(() => undefined);
      throw new Error();
    }
    originalCopy.set(reply, binding.original);
  }
  return reply;
}

export async function reviewCopyReceipt(owner: RecoveryOwner, scope: ReceiptScope, acknowledge: boolean, side?: ConflictSide) {
  const issued = receiptScopes.get(scope);
  if (!issued || issued.side !== side || issued.used || issued.dismissed || !same(owner, scope)
    || acknowledge !== true) throw new Error();
  issued.used = true;
  if (!stageTimeValid(scope)) throw new Error();
  const result = await send<ReceiptPreview>(owner, side, receiptAction(scope, {
    type: "review", review: scope.review, position: scope.position, confirmed: true, acknowledgeExisting: true,
  }));
  if (result.status !== "receiptPreview" || !fields(result, 17) || !originMatches(scope, result) || !uuid(result.review)
    || result.review === scope.review || result.review === scope.operationId || result.inspection !== scope.review
    || result.expiresAtMs !== scope.expiresAtMs
    || typeof result.onlyStaged !== "boolean" || !publicText(result)
    || /%pdf-|%%eof|data:|javascript:/i.test(result.text) || result.text.startsWith("MZ") || result.text.startsWith("#!")) throw new Error();
  readbacks.set(result, { side, scope, used: false, dismissed: false });
  Object.freeze(result);
  if (issued.dismissed || !stageTimeValid(result)) {
    void dismissCopyReceipt(owner, result, side).catch(() => undefined);
    throw new Error();
  }
  const original = originalCopy.get(scope);
  if (original) {
    await requireFreshTicket(original, result);
    try {
      await verifyReadback(original, result);
    } catch {
      issued.dismissed = true;
      void dismissCopyReceipt(owner, result, side).catch(() => undefined);
      throw new Error();
    }
  }
  return result;
}

async function textDigest(raw: string) {
  const input = new TextEncoder().encode(raw);
  try {
    const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", input));
    return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  } finally {
    input.fill(0);
  }
}

export async function copyReceiptDigest(scope: ReceiptScope, view: ReceiptPreview, side?: ConflictSide) {
  return textDigest(JSON.stringify([
    "private-copy-readback.v1",
    [scope.generation, scope.runId, scope.subscriptionId],
    [scope.worktreeId, scope.taskId, scope.dispatchId, scope.operationId, side ?? null, scope.format, scope.position],
    [scope.preservedAtMs, scope.authorizedAtMs, scope.flushedAtMs, scope.expiresAtMs],
    [view.inspection, view.review, view.onlyStaged, view.bytes, await textDigest(view.text)],
  ]));
}

export async function registerCopyReceipt(
  owner: RecoveryOwner, scope: ReceiptScope, view: ReceiptPreview,
  consent: { public: boolean; receiptOnly: boolean }, live: () => boolean, side?: ConflictSide,
) {
  const issued = readbacks.get(view);
  const original = receiptScopes.get(scope);
  if (!issued || !original || !original.used || original.dismissed || issued.scope !== scope
    || issued.side !== side || issued.used || issued.dismissed || !same(owner, scope)
    || consent.public !== true || consent.receiptOnly !== true || !live()) throw new Error();
  issued.used = true;
  if (!stageTimeValid(view)) throw new Error();
  const displayDigest = await copyReceiptDigest(scope, view, side);
  if (!live() || original.dismissed || issued.dismissed || !stageTimeValid(view)) throw new Error();
  try {
    const result = await send<RegisteredCopy>(owner, side, receiptAction(scope, {
      type: "register", review: view.review, position: scope.position, confirmed: true,
      acknowledgePublic: true, acknowledgeReceiptOnly: true, displayDigest,
    }));
    if (result.status !== "registered" || !fields(result, 16) || !originMatches(scope, result) || result.review !== view.review
      || result.onlyStaged !== view.onlyStaged || result.bytes !== view.bytes || result.filesChanged !== false
      || !withinStageWindow(scope, result.registeredAtMs) || result.registeredAtMs > Date.now()) throw new Error();
    return result;
  } catch {
    issued.unknown = live() && !original.dismissed && !issued.dismissed;
    throw new Error();
  }
}

export async function dismissCopyReceipt(owner: RecoveryOwner, item: ReceiptScope | ReceiptPreview, side?: ConflictSide) {
  const issued = item.status === "receiptScope" ? receiptScopes.get(item) : readbacks.get(item);
  if (!issued || issued.side !== side || issued.dismissed || !same(owner, item)) throw new Error();
  issued.dismissed = true;
  const result = await send<RecoveryOwner & {
    status: string; review: string; operationId: string; worktreeId: string;
  }>(owner, side, receiptAction(item, { type: "dismiss", review: item.review }));
  if (!fields(result, 7) || result.status !== "dismissed" || result.review !== item.review
    || result.operationId !== item.operationId || result.worktreeId !== item.worktreeId) throw new Error();
}
