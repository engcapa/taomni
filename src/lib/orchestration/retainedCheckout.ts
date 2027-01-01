import { invoke } from "@tauri-apps/api/core";
import { safePath, validId, type ArchiveTarget } from "./artifactRetirement";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";

// Core starts the clock before reading the cleanup intent and any earlier
// baseline. The same deadline survives the comparison and the final save.
export const checkoutProbeStart = (expiresAtMs: number) => expiresAtMs - 60_000;

const reasons = [
  "noOrigin", "detached", "otherReceipt", "notQuarantined", "dependency", "unverified",
  "offline", "missing", "baselineMissing", "partial", "identity", "busy", "linkage", "unsupported",
  "conflict", "unsafeEntry", "limit",
] as const;

export interface Protected extends ArchiveTarget {
  status: "protected";
  worktreeId: string;
  reason: typeof reasons[number];
}

interface Bound extends ArchiveTarget {
  checkpointAtMs?: number;
  gitStatusChecked?: false;
  worktreeId: string;
  quarantined: true;
  gitLocked: boolean;
}

export interface Inspection extends Bound {
  status: "inspection";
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
  limitEntries: 128;
  limitBytes: 16777216;
}

interface Quantities { files: number; bytes: number }

export interface Measurement extends Bound, Quantities {
  omittedDirectories?: number;
  status: "matched" | "different" | "same" | "attributesChanged" | "lockChanged";
  inspection: string;
  review: string | null;
  expiresAtMs: number;
  previousAtMs: number | null;
}

export interface Receipt extends Bound, Quantities {
  status: "kept";
  taskId: string;
  dispatchId: string;
  recordedAtMs: number;
  review: string;
  cleanupPending: true;
  filesChanged: false;
}

export type RetainedAction =
  | { type: "inspect"; worktreeId: string }
  | { type: "dismiss"; review: string }
  | { type: "compare" | "keep"; worktreeId: string; review: string; confirmed: true };

async function ask<T>(target: ArchiveTarget, tree: boolean, action: RetainedAction) {
  if (!validId(target.runId) || !target.generation) throw new Error();
  const result = await invoke<T & ArchiveTarget>("orchestration_artifact_retirement", {
    request: { runId: target.runId, generation: target.generation,
      command: { type: "cleanup", operation: { type: tree ? "retainedTree" : "retained", action } } },
  });
  if (!result || !bound(target, result)) throw new Error();
  return result;
}

function bound(target: ArchiveTarget, view: ArchiveTarget) {
  return view.runId === target.runId && view.generation === target.generation;
}

function blocked(item: Protected, id: string) {
  if (!fields(item, 5) || item.worktreeId !== id || !reasons.includes(item.reason)) throw new Error();
  return item;
}

function local(value: string) {
  return safePath(value) && value.startsWith("/") && !/[\\\u061c\u2060-\u206f]/.test(value)
    && new TextEncoder().encode(value).length <= 4096
    && !value.slice(1).split("/").some((part) => !part || part === "." || part === "..");
}

function basis(view: Bound, tree: boolean, sameAs?: Inspection) {
  if (!tree) return !("checkpointAtMs" in view || "gitStatusChecked" in view);
  return view.gitStatusChecked === false && typeof view.checkpointAtMs === "number" && time(view.checkpointAtMs)
    && (!sameAs || view.checkpointAtMs === sameAs.checkpointAtMs);
}

function validate(target: ArchiveTarget, view: Inspection, tree: boolean) {
  const now = Date.now();
  const start = checkoutProbeStart(view.expiresAtMs);
  if (!fields(view, tree ? 20 : 18) || !basis(view, tree)
    || (tree && (view.checkpointAtMs ?? Infinity) > view.startedAtMs) || view.status !== "inspection" || !bound(target, view)
    || !validId(view.taskId) || !validId(view.dispatchId) || !validId(view.worktreeId)
    || view.worktreeId !== "wt-" + view.dispatchId || view.quarantined !== true
    || view.limitEntries !== 128 || view.limitBytes !== 16777216 || typeof view.gitLocked !== "boolean"
    || !uuid(view.review) || !time(view.expiresAtMs) || start > now || view.expiresAtMs <= now
    || !time(view.startedAtMs) || view.startedAtMs > start
    || (view.previousAtMs !== null && (!time(view.previousAtMs) || view.previousAtMs < view.startedAtMs
      || view.previousAtMs > start))
    || !local(view.checkout) || !local(view.repoRoot) || view.checkout === view.repoRoot
    || view.checkout.startsWith(view.repoRoot + "/") || view.repoRoot.startsWith(view.checkout + "/")
    || !view.checkout.endsWith("/" + target.runId + "/" + view.dispatchId)
    || typeof view.branch !== "string" || view.branch.length > 256 || !/^(taomni|race)\//.test(view.branch)
    || !view.branch.split("/").every(validId) || typeof view.head !== "string"
    || !/^[0-9a-f]{40}$/.test(view.head) || /^0+$/.test(view.head)) throw new Error();
}

// Separate read-only reviews share the original checkout identity
// validation. Their receipt shapes and actions are deliberately distinct.
export { blocked as protectedCheckout, validate as validateCheckoutInspection };

function validateMeasurement(view: Inspection, data: Measurement, tree: boolean) {
  if (!fields(data, tree ? 15 : 12) || !basis(data, tree, view)
    || (tree ? (typeof data.omittedDirectories !== "number" || !Number.isSafeInteger(data.omittedDirectories)
      || data.omittedDirectories < 0 || data.omittedDirectories + data.files > view.limitEntries
      || (data.omittedDirectories > 0 && data.status !== "different")) : "omittedDirectories" in data)
    || !bound(view, data) || data.worktreeId !== view.worktreeId
    || data.inspection !== view.review || data.gitLocked !== view.gitLocked || data.quarantined !== true
    || data.expiresAtMs !== view.expiresAtMs || data.previousAtMs !== view.previousAtMs
    || data.expiresAtMs <= Date.now()
    || !Number.isSafeInteger(data.files) || data.files < 0 || data.files > view.limitEntries
    || !Number.isSafeInteger(data.bytes) || data.bytes < 0 || data.bytes > view.limitBytes
    || (data.files === 0 && data.bytes !== 0)) throw new Error();
  if (data.status === "matched") {
    if (view.previousAtMs !== null || !uuid(data.review) || data.review === data.inspection) throw new Error();
  } else if (data.review !== null || (data.status !== "different"
    && (view.previousAtMs === null || (data.status !== "same" && data.status !== "attributesChanged" && data.status !== "lockChanged")))) {
    throw new Error();
  }
}

export async function inspectRetained(target: ArchiveTarget, item: Checkout, tree = false) {
  if (!validId(item.worktreeId) || !validId(item.taskId)) throw new Error();
  const view = await ask<Inspection | Protected>(target, tree, { type: "inspect", worktreeId: item.worktreeId });
  if (view.status === "protected") return blocked(view, item.worktreeId);
  validate(target, view, tree);
  if (!item.quarantined || view.worktreeId !== item.worktreeId || view.taskId !== item.taskId
    || item.state === "observed") throw new Error();
  return view;
}

export async function compareRetained(target: ArchiveTarget, view: Inspection, tree = false) {
  validate(target, view, tree);
  const data = await ask<Measurement | Protected>(target, tree, {
    type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true,
  });
  if (data.status === "protected") return blocked(data, view.worktreeId);
  validateMeasurement(view, data, tree);
  return data;
}

export async function keepRetained(target: ArchiveTarget, view: Inspection, data: Measurement, tree = false) {
  validate(target, view, tree);
  validateMeasurement(view, data, tree);
  if (data.status !== "matched" || !data.review) throw new Error();
  const result = await ask<Receipt | Protected>(target, tree, {
    type: "keep", worktreeId: view.worktreeId, review: data.review, confirmed: true,
  });
  if (result.status === "protected") return blocked(result, view.worktreeId);
  if (!fields(result, tree ? 16 : 14) || !basis(result, tree, view) || result.status !== "kept" || result.review !== data.review
    || result.worktreeId !== view.worktreeId || result.taskId !== view.taskId || result.dispatchId !== view.dispatchId
    || result.filesChanged !== false || result.cleanupPending !== true || result.quarantined !== true
    || result.gitLocked !== view.gitLocked || result.files !== data.files || result.bytes !== data.bytes
    || !time(result.recordedAtMs) || result.recordedAtMs < view.startedAtMs || result.recordedAtMs > Date.now()
    || result.recordedAtMs < checkoutProbeStart(view.expiresAtMs) || result.recordedAtMs >= view.expiresAtMs) throw new Error();
  return result;
}

export async function dismissRetained(target: ArchiveTarget, review: string, tree = false) {
  if (!uuid(review)) throw new Error();
  const result = await ask<{ status: "dismissed"; review: string }>(target, tree, { type: "dismiss", review });
  if (!fields(result, 4) || result.status !== "dismissed" || result.review !== review) throw new Error();
}
