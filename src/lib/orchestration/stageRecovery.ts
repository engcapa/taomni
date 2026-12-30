// Only the original desktop selects an archived checkout and a displayed
// ordinal. Neither the source path nor a destination is an input.
import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import type { Checkout } from "./worktreeRecovery";
import { fields, time, uuid } from "./workerOperation";

export interface RecoveryOwner extends ArchiveTarget { subscriptionId: string }
export const conflictSides = ["base", "ours", "theirs"] as const;
export type ConflictSide = typeof conflictSides[number];
export function isConflictSide(value: string): value is ConflictSide {
  return conflictSides.some((entry) => entry === value);
}
export type RecoveryAction =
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

export type UnavailableStage = RecoveryOwner & { worktreeId: string } & (
  { status: "unavailable" } | { status: "uncertain"; operationId: string }
);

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

// Keep the wire shape of ordinary stages unchanged. A conflict decision is
// bound to the original in-memory scope and consumed on its first attempt.
const scopes = new WeakMap<StageScope, { side: ConflictSide; used: boolean }>();
const previews = new WeakMap<StagePreview, { side: ConflictSide; scope: StageScope; used: boolean }>();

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
    && v.limitBytes === 8192 && time(v.expiresAtMs) && v.expiresAtMs > Date.now() && v.expiresAtMs <= Date.now() + 60000
    && time(v.preservedAtMs) && v.preservedAtMs <= v.expiresAtMs - 60000 && uuid(v.review)
    && (v.stored === null || (v.stored !== v.review && uuid(v.stored)));
}

function publicText(v: StagePreview) {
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
    || v.expiresAtMs !== scope.expiresAtMs || v.expiresAtMs <= Date.now()) return false;
  if (scope.stored === null) {
    return v.status === "preview" && v.storedAtMs === null && uuid(v.review)
      && v.review !== scope.review && v.review !== v.operationId;
  }
  return v.status === "opened" && v.operationId === scope.stored && v.review === null && v.storedAtMs !== null
    && time(v.storedAtMs) && v.storedAtMs >= scope.preservedAtMs && v.storedAtMs <= v.expiresAtMs - 60000;
}

export async function inspectStage(owner: RecoveryOwner, row: Checkout, archivedAtMs: number, side?: ConflictSide) {
  if (!validId(row.worktreeId) || !validId(row.taskId) || !row.quarantined || row.state !== "protected"
    || !time(archivedAtMs) || archivedAtMs > Date.now()) throw new Error();
  const response = await send<StageScope | UnavailableStage>(owner, side, { type: "inspect", worktreeId: row.worktreeId });
  if (response.worktreeId !== row.worktreeId) throw new Error();
  if (response.status === "unavailable" && fields(response, 5)) return response;
  if (response.status === "uncertain" && fields(response, 6) && uuid(response.operationId)) return response;
  if (response.status !== "scope" || !validScope(owner, response) || response.taskId !== row.taskId
    || response.preservedAtMs > archivedAtMs) throw new Error();
  if (side) {
    scopes.set(response, { side, used: false });
    Object.freeze(response);
  }
  return response;
}

export async function reviewStage(owner: RecoveryOwner, source: StageScope, side?: ConflictSide) {
  if (!validScope(owner, source)) throw new Error();
  const issued = scopes.get(source);
  if (issued?.side !== side || issued?.used) throw new Error();
  if (issued) issued.used = true;
  const response = await send<StagePreview>(owner, side, {
    type: "review", worktreeId: source.worktreeId, review: source.review, position: source.position, confirmed: true,
  });
  if (!validReview(source, response)) throw new Error();
  if (side) {
    if (/%pdf-|%%eof|data:|javascript:/i.test(response.text) || response.text.startsWith("MZ")
      || response.text.startsWith("#!")) throw new Error();
    if (response.status === "preview") previews.set(response, { side, scope: source, used: false });
    Object.freeze(response);
  }
  return response;
}

export async function saveStage(
  owner: RecoveryOwner, source: StageScope, proposal: StagePreview, side?: ConflictSide,
) {
  if (!validScope(owner, source) || !validReview(source, proposal) || !proposal.review
    || source.stored !== null || proposal.status !== "preview") throw new Error();
  const issued = previews.get(proposal);
  if (scopes.get(source)?.side !== side || issued?.side !== side || issued?.used
    || (issued && issued.scope !== source)) throw new Error();
  if (issued) issued.used = true;
  const result = await send<StageReceipt>(owner, side, {
    type: "save", worktreeId: source.worktreeId, position: source.position, review: proposal.review,
    operationId: proposal.operationId, confirmed: true, acknowledgePublic: true, acknowledgePrivateCopy: true,
  });
  if (!fields(result, 14) || !bound(source, result) || result.status !== "saved" || result.review !== proposal.review
    || result.operationId !== proposal.operationId || result.bytes !== proposal.bytes || result.onlyStaged !== proposal.onlyStaged
    || result.sourceChanged !== false || !time(result.storedAtMs) || result.storedAtMs < source.expiresAtMs - 60000
    || result.storedAtMs >= source.expiresAtMs || result.storedAtMs > Date.now()) throw new Error();
  return result;
}

export async function dismissStage(owner: RecoveryOwner, review: string, side?: ConflictSide) {
  if (!uuid(review)) throw new Error();
  const result = await send<RecoveryOwner & { status: "dismissed"; review: string }>(owner, side, { type: "dismiss", review });
  if (!fields(result, 5) || result.status !== "dismissed" || result.review !== review) throw new Error();
}
