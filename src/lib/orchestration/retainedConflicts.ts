import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import type { Category, IndexDetail } from "./extendedIndex";
import { checkoutProbeStart, protectedCheckout, validateCheckoutInspection, type Inspection, type Protected } from "./retainedCheckout";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";

export type ConflictAction =
  | { type: "inspect"; worktreeId: string }
  | { type: "compare"; review: string; worktreeId: string; confirmed: true }
  | { type: "dismiss"; review: string };

export type ConflictStorage = "loose" | "packed" | "packedOfs" | "packedRef";

export const conflictOperations = {
  loose: "retainedConflicts",
  packed: "retainedPackedConflicts",
  packedOfs: "retainedPackedOfsConflicts",
  packedRef: "retainedPackedRefConflicts",
} as const satisfies Record<ConflictStorage, string>;

export interface ConflictScope {
  recorded: true;
  hold: "unresolved";
  limitBytes: 131072;
  conflicts: {
    format: 2 | 3 | 4;
    records: number;
    groups: number;
    blobs: number;
    heads?: number;
    storage?: "packed" | "packedOfs" | "packedRef";
    mode: "index" | "merge" | "autoMerge" | "multiMerge" | "multiMergeAuto" | "cherryPick" | "cherryPickAuto" | "revert" | "revertAuto";
  };
}

export type Side = keyof Category | "absent";
export interface Unmerged {
  role: "unmerged";
  position: number;
  base: Side;
  ours: Side;
  theirs: Side;
}
export type ConflictEntry = IndexDetail | Unmerged;

export interface ConflictInspection extends Inspection {
  checkpointAtMs: number;
  previousAtMs: null;
  gitStatusChecked: false;
  indexScope: ConflictScope;
}

export interface ConflictReport extends ArchiveTarget {
  status: "conflictsReport";
  worktreeId: string;
  inspection: string;
  review: null;
  expiresAtMs: number;
  comparedAtMs: number;
  files: number;
  bytes: number;
  gitLocked: boolean;
  previousAtMs: null;
  quarantined: true;
  checkpointAtMs: number;
  omittedDirectories: 0;
  gitStatusChecked: false;
  indexScope: ConflictScope;
  entries: ConflictEntry[];
}

export interface OfsConflictScope extends ConflictScope {
  conflicts: ConflictScope["conflicts"] & { storage: "packedOfs" };
}
export interface OfsConflictInspection extends ConflictInspection {
  indexScope: OfsConflictScope;
}
export interface OfsConflictReport extends ConflictReport {
  indexScope: OfsConflictScope;
}

export interface RefConflictScope extends ConflictScope {
  conflicts: ConflictScope["conflicts"] & { storage: "packedRef" };
}
// REF deliberately never receives worktree/repository paths, branch or head.
export interface RefConflictInspection extends Omit<ConflictInspection, "checkout" | "repoRoot" | "branch" | "head"> {
  indexScope: RefConflictScope;
}
export interface RefConflictReport extends ConflictReport {
  indexScope: RefConflictScope;
}

type AnyConflictInspection = ConflictInspection | RefConflictInspection;
type InspectionFor<S extends ConflictStorage> = S extends "packedRef" ? RefConflictInspection
  : S extends "packedOfs" ? OfsConflictInspection : ConflictInspection;
type ReportFor<S extends ConflictStorage> = S extends "packedRef" ? RefConflictReport
  : S extends "packedOfs" ? OfsConflictReport : ConflictReport;

const snapshots = new WeakMap<AnyConflictInspection, { owner: string; storage: ConflictStorage; json: string }>();
const range = (n: number, min: number, max: number) => Number.isSafeInteger(n) && n >= min && n <= max;
const validDifference = (v: string) => v === "unchanged" || v === "contentOnly" || v === "modeOnly"
  || v === "contentAndMode" || v === "indexOnly";

function validScope(scope: ConflictScope, storage: ConflictStorage) {
  if (!fields(scope, 4) || !scope.conflicts
    || scope.hold !== "unresolved" || scope.recorded !== true || scope.limitBytes !== 131072) return false;
  const { format, records, groups, blobs, mode, heads } = scope.conflicts;
  const multiple = mode === "multiMerge" || mode === "multiMergeAuto";
  if (!fields(scope.conflicts, (multiple ? 6 : 5) + (storage === "loose" ? 0 : 1))
    || (storage === "loose" ? "storage" in scope.conflicts : scope.conflicts.storage !== storage)
    || (multiple ? typeof heads !== "number" || !range(heads, 2, 8) : "heads" in scope.conflicts)) return false;
  return (format === 2 || format === 3 || format === 4) && range(records, 2, 128)
    && range(groups, 1, Math.floor(records / 2)) && range(blobs, 1, Math.min(records, 3 * groups))
    && (multiple || mode === "index" || mode === "merge" || mode === "autoMerge"
      || mode === "cherryPick" || mode === "cherryPickAuto" || mode === "revert" || mode === "revertAuto");
}

function sameScope(scope: ConflictScope, original: ConflictScope, storage: ConflictStorage) {
  const next = scope?.conflicts;
  const prior = original.conflicts;
  return validScope(scope, storage) && next.storage === prior.storage && next.format === prior.format && next.records === prior.records
    && next.groups === prior.groups && next.blobs === prior.blobs && next.mode === prior.mode && next.heads === prior.heads;
}

function validateEntries(report: ConflictReport) {
  const { entries, files, indexScope } = report;
  const { format, groups, records, blobs } = indexScope.conflicts;
  if (!Array.isArray(entries) || !range(entries.length, groups, 256)) throw new Error();
  let listed = 0;
  let staged = 0;
  let repeated = 0;
  let minimum = 1;
  let conflicts = 0;
  let disk = 0;
  let outside = false;
  for (const [i, item] of entries.entries()) {
    if (!fields(item, item?.role === "unmerged" ? 5 : 3) || item.position !== i + 1) throw new Error();
    if (item.role === "disk" && item.state === "diskOnly") {
      outside = true;
      disk++;
    } else if (outside) {
      throw new Error();
    } else if (item.role === "unmerged") {
      const sides = [item.base, item.ours, item.theirs].filter((v) => v !== "absent");
      if (sides.length < 2 || !sides.every(validDifference)) throw new Error();
      // Every supplied stage compares against the same physical file.
      // An absent side and a missing working file have different meanings.
      if (sides.includes("indexOnly")) {
        if (!sides.every((v) => v === "indexOnly")) throw new Error();
      } else {
        disk++;
      }
      const matching = sides.filter((v) => v === "unchanged" || v === "modeOnly").length;
      if (matching > 0) {
        repeated += matching - 1;
        if (matching < sides.length) minimum = 2;
      }
      listed += sides.length;
      staged += sides.length;
      conflicts++;
    } else if (item.role === "intent" && format !== 2 && (item.state === "present" || item.state === "missing")) {
      listed++;
      if (item.state === "present") disk++;
    } else if ((item.role === "ordinary" || (item.role === "skipped" && format !== 2)) && validDifference(item.state)) {
      listed++;
      if (item.state !== "indexOnly") disk++;
    } else throw new Error();
  }
  if (listed !== records || conflicts !== groups || !range(blobs, minimum, staged - repeated) || disk !== files) throw new Error();
}

async function ask<T>(target: ArchiveTarget, subscriptionId: string, action: ConflictAction, storage: ConflictStorage) {
  if (!validId(target.runId) || !target.generation || !subscriptionId || typeof subscriptionId !== "string"
    || new TextEncoder().encode(subscriptionId).length > 128) throw new Error();
  const result = await invoke<ArchiveTarget & { subscriptionId: string }>("orchestration_artifact_retirement", {
    request: { runId: target.runId, generation: target.generation, command: { type: "cleanup",
      operation: { type: conflictOperations[storage], subscriptionId, action } } },
  });
  if (!result || result.runId !== target.runId || result.generation !== target.generation
    || result.subscriptionId !== subscriptionId) throw new Error();
  const { subscriptionId: _, ...data } = result;
  return data as T & ArchiveTarget;
}

function validateRef(target: ArchiveTarget, view: AnyConflictInspection) {
  const now = Date.now();
  const start = checkoutProbeStart(view.expiresAtMs);
  // Unlike older routes, a REF inspection's exact redacted identity has
  // 17 fields after subscriptionId is checked and stripped by ask().
  if (!fields(view, 17) || ["checkout", "repoRoot", "head", "branch"].some((key) => key in view)
    || view.status !== "inspection" || view.runId !== target.runId || view.generation !== target.generation
    || !validId(view.taskId) || !validId(view.dispatchId) || !validId(view.worktreeId)
    || view.worktreeId !== "wt-" + view.dispatchId || view.quarantined !== true
    || view.limitEntries !== 128 || view.limitBytes !== 16777216 || typeof view.gitLocked !== "boolean"
    || !uuid(view.review) || !time(view.expiresAtMs) || start > now || view.expiresAtMs <= now
    || !time(view.startedAtMs) || view.startedAtMs > start
    || !time(view.checkpointAtMs) || view.checkpointAtMs > view.startedAtMs
    || view.gitStatusChecked !== false || view.previousAtMs !== null
    || !validScope(view.indexScope, "packedRef")) throw new Error();
}

function validate(target: ArchiveTarget, view: AnyConflictInspection, storage: ConflictStorage) {
  if (storage === "packedRef") return validateRef(target, view);
  if (!fields(view, 21) || !("repoRoot" in view) || view.previousAtMs !== null
    || !validScope(view.indexScope, storage)) throw new Error();
  const { indexScope: _, ...identity } = view;
  validateCheckoutInspection(target, identity, true);
}

async function inspect<S extends ConflictStorage>(target: ArchiveTarget, item: Checkout, owner: string, storage: S) {
  if (!validId(item.worktreeId) || !validId(item.taskId)) throw new Error();
  const view = await ask<InspectionFor<S> | Protected>(target, owner, { type: "inspect", worktreeId: item.worktreeId }, storage);
  if (view.status === "protected") return protectedCheckout(view, item.worktreeId);
  validate(target, view, storage);
  if (!item.quarantined || item.state !== "protected" || view.taskId !== item.taskId
    || view.worktreeId !== item.worktreeId) throw new Error();
  snapshots.set(view, { owner, storage, json: JSON.stringify(view) });
  return view;
}

async function compare<S extends ConflictStorage>(target: ArchiveTarget, view: InspectionFor<S>, owner: string, storage: S) {
  const original = snapshots.get(view);
  // A different owner or route cannot consume a healthy local approval.
  if (!original || original.owner !== owner || original.storage !== storage) throw new Error();
  snapshots.delete(view);
  validate(target, view, storage);
  if (original.json !== JSON.stringify(view)) throw new Error();
  const answer = await ask<ReportFor<S> | Protected>(target, owner, {
    type: "compare", review: view.review, worktreeId: view.worktreeId, confirmed: true,
  }, storage);
  if (answer.status === "protected") return protectedCheckout(answer, view.worktreeId);
  if (!fields(answer, 18) || answer.status !== "conflictsReport" || answer.inspection !== view.review
    || answer.worktreeId !== view.worktreeId || answer.review !== null || answer.gitLocked !== view.gitLocked
    || answer.quarantined !== true || answer.previousAtMs !== null || answer.gitStatusChecked !== false
    || answer.checkpointAtMs !== view.checkpointAtMs || answer.expiresAtMs !== view.expiresAtMs
    || answer.expiresAtMs <= Date.now() || !time(answer.comparedAtMs) || answer.comparedAtMs > Date.now()
    || answer.comparedAtMs < view.expiresAtMs - 60000 || answer.omittedDirectories !== 0
    || !range(answer.files, 0, view.limitEntries) || !range(answer.bytes, 0, view.limitBytes)
    || (!answer.files && answer.bytes !== 0) || !sameScope(answer.indexScope, view.indexScope, storage)) throw new Error();
  validateEntries(answer);
  return answer;
}

async function dismiss(target: ArchiveTarget, review: string, owner: string, storage: ConflictStorage) {
  if (!uuid(review)) throw new Error();
  const result = await ask<{ status: string; review: string }>(target, owner, { type: "dismiss", review }, storage);
  if (!fields(result, 4) || result.status !== "dismissed" || result.review !== review) throw new Error();
}

// Distinct APIs avoid implicit fallback, including when a previously recorded
// loose observation is offered to the packed route or vice versa.
export const inspectConflicts = (target: ArchiveTarget, item: Checkout, owner: string) => inspect(target, item, owner, "loose");
export const compareConflicts = (target: ArchiveTarget, view: ConflictInspection, owner: string) => compare(target, view, owner, "loose");
export const dismissConflicts = (target: ArchiveTarget, review: string, owner: string) => dismiss(target, review, owner, "loose");
export const inspectPackedConflicts = (target: ArchiveTarget, item: Checkout, owner: string) => inspect(target, item, owner, "packed");
export const comparePackedConflicts = (target: ArchiveTarget, view: ConflictInspection, owner: string) => compare(target, view, owner, "packed");
export const dismissPackedConflicts = (target: ArchiveTarget, review: string, owner: string) => dismiss(target, review, owner, "packed");

// OFS is a separate original packed-closure proof. Neither its approval
// nor its receipt can be interpreted as the direct-packed or loose mode.
export const inspectOfsConflicts = (target: ArchiveTarget, item: Checkout, owner: string) => inspect(target, item, owner, "packedOfs");
export const compareOfsConflicts = (target: ArchiveTarget, view: OfsConflictInspection, owner: string) => compare(target, view, owner, "packedOfs");
export const dismissOfsConflicts = (target: ArchiveTarget, review: string, owner: string) => dismiss(target, review, owner, "packedOfs");

// REF has a separate redacted original inspection and a distinct exact
// approval route. No old loose, direct or OFS decision is eligible.
export const inspectRefConflicts = (target: ArchiveTarget, item: Checkout, owner: string) => inspect(target, item, owner, "packedRef");
export const compareRefConflicts = (target: ArchiveTarget, view: RefConflictInspection, owner: string) => compare(target, view, owner, "packedRef");
export const dismissRefConflicts = (target: ArchiveTarget, review: string, owner: string) => dismiss(target, review, owner, "packedRef");
