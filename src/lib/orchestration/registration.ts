import { invoke } from "@tauri-apps/api/core";
import { safePath, validId, type ArchiveTarget } from "./artifactRetirement";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";

const reasons = [
  "noOrigin", "detached", "otherReceipt", "notQuarantined", "dependency", "unverified",
  "offline", "missing", "partial", "identity", "busy", "linkage", "unsupported", "conflict",
  "unsafeEntry", "limit",
] as const;

export interface Protected extends ArchiveTarget {
  status: "protected";
  worktreeId: string;
  reason: typeof reasons[number];
  previousAtMs: number | null;
}

interface Bound extends ArchiveTarget {
  worktreeId: string;
  quarantined: true;
  gitLocked: boolean;
  retainedAtMs: number | null;
}

export interface Inspection extends Bound {
  status: "registrationInspection";
  taskId: string;
  dispatchId: string;
  startedAtMs: number;
  checkout: string;
  repoRoot: string;
  branch: string;
  head: string;
  review: string;
  expiresAtMs: number;
  previousAtMs: number | null;
}

interface Verified extends Bound {
  checkoutMissingHere: true;
  adminPresent: true;
}

export interface Verification extends Verified {
  status: "registrationReady" | "registrationSame" | "registrationChanged";
  inspection: string;
  review: string | null;
  expiresAtMs: number;
  previousAtMs: number | null;
}

export interface Receipt extends Verified {
  status: "registrationRecorded";
  taskId: string;
  dispatchId: string;
  recordedAtMs: number;
  review: string;
  cleanupPending: true;
  filesChanged: false;
}

export type RegistrationAction =
  | { type: "inspect"; worktreeId: string }
  | { type: "dismiss"; review: string }
  | { type: "verify" | "record"; worktreeId: string; review: string; confirmed: true };

function bound(target: ArchiveTarget, view: ArchiveTarget) {
  return view.generation === target.generation && view.runId === target.runId;
}

async function ask<T extends object>(target: ArchiveTarget, action: RegistrationAction) {
  if (!validId(target.runId) || !target.generation) throw new Error();
  const result = await invoke<T & ArchiveTarget>("orchestration_artifact_retirement", {
    request: { generation: target.generation, runId: target.runId,
      command: { type: "cleanup", operation: { type: "registration", action } } },
  });
  if (!result || !bound(target, result)) throw new Error();
  return result;
}

function blocked(result: Protected, worktreeId: string, view?: Inspection) {
  if (!fields(result, 6) || result.worktreeId !== worktreeId || !reasons.includes(result.reason)
    || (result.previousAtMs !== null && (!time(result.previousAtMs) || result.previousAtMs > Date.now()))
    || (view && result.previousAtMs !== view.previousAtMs)) throw new Error();
  return result;
}

function local(value: string) {
  return safePath(value) && value.startsWith("/") && !/[\\\u061c\u2060-\u206f]/.test(value)
    && !value.slice(1).split("/").some((part) => !part || part === "." || part === "..");
}

function validate(target: ArchiveTarget, view: Inspection) {
  const now = Date.now();
  const start = view.expiresAtMs - 60000;
  if (!fields(view, 17) || view.status !== "registrationInspection" || !bound(target, view)
    || !validId(view.worktreeId) || !validId(view.taskId) || !validId(view.dispatchId)
    || view.worktreeId !== "wt-" + view.dispatchId || view.quarantined !== true
    || typeof view.gitLocked !== "boolean" || !uuid(view.review)
    || !time(view.expiresAtMs) || view.expiresAtMs <= now || start > now
    || !time(view.startedAtMs) || view.startedAtMs > start
    || (view.retainedAtMs !== null && (!time(view.retainedAtMs) || view.retainedAtMs < view.startedAtMs
      || view.retainedAtMs > start))
    || (view.previousAtMs !== null && (!time(view.previousAtMs) || view.previousAtMs > start
      || view.previousAtMs < (view.retainedAtMs ?? view.startedAtMs)))
    || !local(view.checkout) || !local(view.repoRoot) || view.checkout === view.repoRoot
    || view.checkout.startsWith(view.repoRoot + "/") || view.repoRoot.startsWith(view.checkout + "/")
    || !view.checkout.endsWith("/" + target.runId + "/" + view.dispatchId)
    || typeof view.branch !== "string" || view.branch.length > 256 || !/^(taomni|race)\//.test(view.branch)
    || view.branch.split("/").length > 16 || !view.branch.split("/").every(validId)
    || typeof view.head !== "string" || !/^[0-9a-f]{40}$/.test(view.head) || /^0+$/.test(view.head)) throw new Error();
}

function consistent(view: Inspection, data: Verified) {
  return bound(view, data) && data.worktreeId === view.worktreeId && data.quarantined === true
    && data.gitLocked === view.gitLocked && data.checkoutMissingHere === true && data.adminPresent === true
    && data.retainedAtMs === view.retainedAtMs;
}

function validateVerification(view: Inspection, data: Verification) {
  if (!fields(data, 13) || !consistent(view, data) || data.inspection !== view.review
    || data.previousAtMs !== view.previousAtMs || data.expiresAtMs !== view.expiresAtMs
    || data.expiresAtMs <= Date.now()) throw new Error();
  if (data.status === "registrationReady") {
    if (data.previousAtMs !== null || !uuid(data.review) || data.review === data.inspection) throw new Error();
  } else if (data.previousAtMs === null || data.review !== null
    || (data.status !== "registrationChanged" && data.status !== "registrationSame")) throw new Error();
}

export async function inspectRegistration(target: ArchiveTarget, item: Checkout) {
  if (!validId(item.worktreeId) || !validId(item.taskId)) throw new Error();
  const view = await ask<Inspection | Protected>(target, { type: "inspect", worktreeId: item.worktreeId });
  if (view.status === "protected") return blocked(view, item.worktreeId);
  validate(target, view);
  if (item.state === "observed" || !item.quarantined || item.worktreeId !== view.worktreeId
    || item.taskId !== view.taskId) throw new Error();
  return view;
}

export async function verifyRegistration(target: ArchiveTarget, view: Inspection) {
  validate(target, view);
  const data = await ask<Verification | Protected>(target, {
    type: "verify", worktreeId: view.worktreeId, review: view.review, confirmed: true,
  });
  if (data.status === "protected") return blocked(data, view.worktreeId, view);
  validateVerification(view, data);
  return data;
}

export async function recordRegistration(target: ArchiveTarget, view: Inspection, data: Verification) {
  validate(target, view);
  validateVerification(view, data);
  if (data.status !== "registrationReady" || !data.review) throw new Error();
  const receipt = await ask<Receipt | Protected>(target, {
    type: "record", worktreeId: view.worktreeId, review: data.review, confirmed: true,
  });
  if (receipt.status === "protected") return blocked(receipt, view.worktreeId, view);
  if (!fields(receipt, 15) || !consistent(view, receipt) || receipt.status !== "registrationRecorded"
    || receipt.dispatchId !== view.dispatchId || receipt.taskId !== view.taskId || receipt.review !== data.review
    || receipt.filesChanged !== false || receipt.cleanupPending !== true || !time(receipt.recordedAtMs)
    || receipt.recordedAtMs < view.expiresAtMs - 60000 || receipt.recordedAtMs >= view.expiresAtMs
    || receipt.recordedAtMs > Date.now()) throw new Error();
  return receipt;
}

export async function dismissRegistration(target: ArchiveTarget, review: string) {
  if (!uuid(review)) throw new Error();
  const result = await ask<{ status: "dismissed"; review: string }>(target, { type: "dismiss", review });
  if (!fields(result, 4) || result.status !== "dismissed" || result.review !== review) throw new Error();
}
