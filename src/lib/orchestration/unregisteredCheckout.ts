// One file-only review under the original quarantine. The IPC projection
// has no path, filename, reference, raw content, inode or current lock bit.
import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";
import type { RegistrationAction } from "./registration";

const reasons = [
  "noBaseline", "filesChanged", "noOrigin", "detached", "otherReceipt", "notQuarantined", "dependency", "unverified",
  "offline", "missing", "partial", "identity", "busy", "linkage", "unsupported", "conflict", "unsafeEntry", "limit",
] as const;

export interface Protected extends ArchiveTarget {
  status: "protected";
  worktreeId: string;
  reason: typeof reasons[number];
  previousAtMs: number | null;
}

interface Historical extends ArchiveTarget {
  worktreeId: string;
  quarantined: true;
  currentLockKnown: false;
  lockedAtBaseline: boolean;
  directoryPresent: boolean;
  retainedAtMs: number;
  files: number;
  bytes: number;
}

export interface Inspection extends Historical {
  status: "unregisteredInspection";
  taskId: string;
  dispatchId: string;
  startedAtMs: number;
  limitEntries: 128;
  limitBytes: 16777216;
  review: string;
  expiresAtMs: number;
  previousAtMs: number | null;
}

interface Compared extends Historical {
  checkoutPresent: true;
  adminMissingHere: true;
  filesChanged: false;
}

export interface Verification extends Compared {
  status: "unregisteredReady" | "unregisteredSame" | "unregisteredChanged";
  inspection: string;
  review: string | null;
  expiresAtMs: number;
  previousAtMs: number | null;
}

export interface Receipt extends Compared {
  status: "unregisteredRecorded";
  taskId: string;
  dispatchId: string;
  recordedAtMs: number;
  review: string;
  cleanupPending: true;
}

function bound(target: ArchiveTarget, row: ArchiveTarget) {
  return row.generation === target.generation && row.runId === target.runId;
}

async function ask<T extends object>(target: ArchiveTarget, action: RegistrationAction) {
  if (!validId(target.runId) || !target.generation) throw new Error();
  const result = await invoke<T & ArchiveTarget>("orchestration_artifact_retirement", {
    request: { generation: target.generation, runId: target.runId,
      command: { type: "cleanup", operation: { type: "unregistered", action } } },
  });
  if (!result || !bound(target, result)) throw new Error();
  return result;
}

function blocked(result: Protected, id: string, view?: Inspection) {
  if (!fields(result, 6) || result.worktreeId !== id || !reasons.includes(result.reason)
    || (result.previousAtMs !== null && (!time(result.previousAtMs) || result.previousAtMs > Date.now()))
    || (view && result.previousAtMs !== view.previousAtMs)) throw new Error();
  return result;
}

function validate(target: ArchiveTarget, row: Inspection) {
  const now = Date.now();
  const start = row.expiresAtMs - 60000;
  if (!fields(row, 19) || row.status !== "unregisteredInspection" || !bound(target, row)
    || !validId(row.worktreeId) || !validId(row.taskId) || !validId(row.dispatchId)
    || row.worktreeId !== "wt-" + row.dispatchId || row.quarantined !== true || row.currentLockKnown !== false
    || typeof row.lockedAtBaseline !== "boolean" || typeof row.directoryPresent !== "boolean"
    || row.limitEntries !== 128 || row.limitBytes !== 16777216 || !Number.isSafeInteger(row.files)
    || row.files < 0 || row.files > row.limitEntries || !Number.isSafeInteger(row.bytes)
    || row.bytes < 0 || row.bytes > row.limitBytes || (row.files === 0 && row.bytes !== 0)
    || !uuid(row.review) || !time(row.expiresAtMs) || row.expiresAtMs <= now || start > now
    || !time(row.startedAtMs) || !time(row.retainedAtMs) || row.retainedAtMs < row.startedAtMs || row.retainedAtMs > start
    || (row.previousAtMs !== null && (!time(row.previousAtMs) || row.previousAtMs < row.retainedAtMs
      || row.previousAtMs > start))) throw new Error();
}

function consistent(view: Inspection, row: Compared) {
  return bound(view, row) && row.worktreeId === view.worktreeId && row.quarantined === true
    && row.lockedAtBaseline === view.lockedAtBaseline && row.currentLockKnown === false
    && row.directoryPresent === view.directoryPresent && row.files === view.files && row.bytes === view.bytes
    && row.retainedAtMs === view.retainedAtMs && row.checkoutPresent === true && row.adminMissingHere === true
    && row.filesChanged === false;
}

function compared(view: Inspection, row: Verification) {
  if (!fields(row, 18) || !consistent(view, row) || row.inspection !== view.review
    || row.expiresAtMs !== view.expiresAtMs || row.expiresAtMs <= Date.now()
    || row.previousAtMs !== view.previousAtMs) throw new Error();
  if (row.status === "unregisteredReady") {
    if (row.previousAtMs !== null || !uuid(row.review) || row.review === row.inspection) throw new Error();
  } else if (row.previousAtMs === null || row.review !== null
    || (row.status !== "unregisteredSame" && row.status !== "unregisteredChanged")) throw new Error();
}

export async function inspectUnregistered(target: ArchiveTarget, item: Checkout) {
  if (!validId(item.taskId) || !validId(item.worktreeId)) throw new Error();
  const row = await ask<Inspection | Protected>(target, { type: "inspect", worktreeId: item.worktreeId });
  if (row.status === "protected") return blocked(row, item.worktreeId);
  validate(target, row);
  if (item.state !== "protected" || !item.quarantined || row.worktreeId !== item.worktreeId
    || row.taskId !== item.taskId) throw new Error();
  return row;
}

export async function verifyUnregistered(target: ArchiveTarget, view: Inspection) {
  validate(target, view);
  const row = await ask<Verification | Protected>(target, {
    type: "verify", worktreeId: view.worktreeId, review: view.review, confirmed: true,
  });
  if (row.status === "protected") return blocked(row, view.worktreeId, view);
  compared(view, row);
  return row;
}

export async function recordUnregistered(target: ArchiveTarget, view: Inspection, result: Verification) {
  validate(target, view);
  compared(view, result);
  if (result.status !== "unregisteredReady" || !result.review) throw new Error();
  const row = await ask<Receipt | Protected>(target, {
    type: "record", worktreeId: view.worktreeId, review: result.review, confirmed: true,
  });
  if (row.status === "protected") return blocked(row, view.worktreeId, view);
  if (!fields(row, 19) || !consistent(view, row) || row.status !== "unregisteredRecorded"
    || row.taskId !== view.taskId || row.dispatchId !== view.dispatchId || row.review !== result.review
    || row.cleanupPending !== true || !time(row.recordedAtMs) || row.recordedAtMs < view.expiresAtMs - 60000
    || row.recordedAtMs >= view.expiresAtMs || row.recordedAtMs > Date.now()) throw new Error();
  return row;
}

export async function dismissUnregistered(target: ArchiveTarget, review: string) {
  if (!uuid(review)) throw new Error();
  const row = await ask<{ status: "dismissed"; review: string }>(target, { type: "dismiss", review });
  if (!fields(row, 4) || row.status !== "dismissed" || row.review !== review) throw new Error();
}
