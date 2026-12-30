import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import {
  protectedCheckout, validateCheckoutInspection, type Inspection, type Protected, type RetainedAction,
} from "./retainedCheckout";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";

interface Scope {
  recorded: boolean;
  hold: null | "overlap" | "unresolved";
  limitBytes: 131072;
  format: 3;
  observedAtMs: number | null;
}

export interface ExtendedInspection extends Inspection {
  indexScope: Scope;
  checkpointAtMs: number;
  gitStatusChecked: false;
}

export interface Category {
  unchanged: number;
  contentOnly: number;
  modeOnly: number;
  contentAndMode: number;
  indexOnly: number;
}

interface Coverage {
  ordinary: Category;
  skipped: Category;
  intentPresent: number;
  intentMissing: number;
  diskOnly: number;
}

interface Measurement extends ArchiveTarget {
  worktreeId: string;
  checkpointAtMs: number;
  gitLocked: boolean;
  quarantined: true;
  files: number;
  bytes: number;
}

export interface ExtendedReport extends Measurement {
  status: "indexV3Report";
  inspection: string;
  review: string | null;
  indexScope: Scope;
  gitStatusChecked: false;
  expiresAtMs: number;
  comparedAtMs: number;
  previousAtMs: number | null;
  omittedDirectories: number;
  observation: "none" | "same" | "changed";
  staging: {
    original: "unavailable" | "exact" | "metadata" | "changed";
    knownEntriesMatchPublished: boolean;
    diskMatchesPublished: boolean;
    staged: number;
    coverage: Coverage;
  };
}

export interface ExtendedReceipt extends Measurement {
  status: "indexV3Observed";
  format: 3;
  taskId: string;
  dispatchId: string;
  review: string;
  recordedAtMs: number;
  cleanupPending: true;
}

async function ask<T>(target: ArchiveTarget, subscriptionId: string, action: RetainedAction): Promise<T & ArchiveTarget> {
  if (!validId(target.runId) || !target.generation || !subscriptionId || subscriptionId.length > 128) throw new Error();
  const raw = await invoke<ArchiveTarget & { subscriptionId: string }>("orchestration_artifact_retirement", {
    request: { runId: target.runId, generation: target.generation,
      command: { type: "cleanup", operation: { type: "retainedIndexV3", subscriptionId, action } } },
  });
  if (!raw || raw.generation !== target.generation || raw.runId !== target.runId || raw.subscriptionId !== subscriptionId) throw new Error();
  const { subscriptionId: _, ...result } = raw;
  return result as T & ArchiveTarget;
}

function validScope(scope: Scope, started: number) {
  return fields(scope, 5) && scope.format === 3 && scope.limitBytes === 131072 && typeof scope.recorded === "boolean"
    && (scope.hold === null || scope.hold === "unresolved" || scope.hold === "overlap")
    && (scope.observedAtMs === null || (scope.recorded && time(scope.observedAtMs)
      && scope.observedAtMs >= started && scope.observedAtMs <= Date.now()));
}

function validate(target: ArchiveTarget, item: ExtendedInspection) {
  if (!fields(item, 21) || !validScope(item.indexScope, item.startedAtMs)) throw new Error();
  const { indexScope: _, ...original } = item;
  validateCheckoutInspection(target, original, true);
}

export async function inspectExtended(target: ArchiveTarget, row: Checkout, subscription: string) {
  if (!validId(row.worktreeId) || !validId(row.taskId)) throw new Error();
  const result = await ask<ExtendedInspection | Protected>(target, subscription, { type: "inspect", worktreeId: row.worktreeId });
  if (result.status === "protected") return protectedCheckout(result, row.worktreeId);
  validate(target, result);
  if (!row.quarantined || row.state === "observed" || result.worktreeId !== row.worktreeId || result.taskId !== row.taskId) throw new Error();
  return result;
}

const count = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 128;
function category(group: Category) {
  if (!fields(group, 5) || ![group.unchanged, group.contentOnly, group.modeOnly, group.contentAndMode, group.indexOnly].every(count)) {
    throw new Error();
  }
  return group.unchanged + group.contentOnly + group.modeOnly + group.contentAndMode + group.indexOnly;
}

function validateCoverage(result: ExtendedReport) {
  const s = result.staging;
  if (!fields(s, 5) || !count(s.staged) || !fields(s.coverage, 5)
    || typeof s.knownEntriesMatchPublished !== "boolean" || typeof s.diskMatchesPublished !== "boolean"
    || (result.indexScope.recorded
      ? s.original !== "exact" && s.original !== "metadata" && s.original !== "changed"
      : s.original !== "unavailable")) throw new Error();
  const { ordinary, skipped, intentPresent, intentMissing, diskOnly } = s.coverage;
  if (![intentPresent, intentMissing, diskOnly].every(count) || category(ordinary) + category(skipped) !== s.staged
    || s.staged + intentPresent + intentMissing > 128
    || s.staged - ordinary.indexOnly - skipped.indexOnly + diskOnly + intentPresent !== result.files) throw new Error();
  // Intent-only entries never count as staged content. An intent present
  // on disk necessarily makes the raw tree differ from the staged rows.
  const different = ordinary.unchanged + skipped.unchanged !== s.staged || diskOnly > 0 || intentPresent > 0;
  if ((s.diskMatchesPublished && (result.omittedDirectories !== 0 || (different && s.knownEntriesMatchPublished)))
    || (!different && !result.omittedDirectories && s.knownEntriesMatchPublished !== s.diskMatchesPublished)) throw new Error();
}

function verify(target: ArchiveTarget, view: ExtendedInspection, result: ExtendedReport) {
  if (!fields(result, 19) || result.status !== "indexV3Report" || result.inspection !== view.review
    || result.generation !== target.generation || result.runId !== target.runId || result.worktreeId !== view.worktreeId
    || result.quarantined !== true || result.gitLocked !== view.gitLocked || result.gitStatusChecked !== false
    || result.checkpointAtMs !== view.checkpointAtMs || result.previousAtMs !== view.previousAtMs
    || result.expiresAtMs !== view.expiresAtMs || result.expiresAtMs <= Date.now()
    || !time(result.comparedAtMs) || result.comparedAtMs < view.expiresAtMs - 60000 || result.comparedAtMs > Date.now()
    || !validScope(result.indexScope, view.startedAtMs) || result.indexScope.recorded !== view.indexScope.recorded
    || result.indexScope.hold !== view.indexScope.hold || result.indexScope.observedAtMs !== view.indexScope.observedAtMs
    || !count(result.files) || !count(result.omittedDirectories) || result.files + result.omittedDirectories > view.limitEntries
    || !Number.isSafeInteger(result.bytes) || result.bytes < 0 || result.bytes > view.limitBytes
    || (!result.files && result.bytes !== 0)) throw new Error();
  validateCoverage(result);
  const original = result.staging.original === "exact" && result.staging.diskMatchesPublished;
  const previous = result.indexScope.observedAtMs;
  if (previous === null ? result.observation !== "none"
    : previous > result.comparedAtMs || (result.observation !== "changed" && !(result.observation === "same" && original))) {
    throw new Error();
  }
  const offer = original && previous === null && result.previousAtMs === null;
  if (offer ? !uuid(result.review) || result.review === view.review : result.review !== null) throw new Error();
}

export async function compareExtended(target: ArchiveTarget, view: ExtendedInspection, subscription: string) {
  validate(target, view);
  const result = await ask<ExtendedReport | Protected>(target, subscription, {
    type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true,
  });
  if (result.status === "protected") return protectedCheckout(result, view.worktreeId);
  verify(target, view, result);
  return result;
}

export async function keepExtended(target: ArchiveTarget, view: ExtendedInspection, data: ExtendedReport, subscription: string) {
  validate(target, view);
  verify(target, view, data);
  if (!data.review) throw new Error();
  const result = await ask<ExtendedReceipt | Protected>(target, subscription, {
    type: "keep", worktreeId: view.worktreeId, review: data.review, confirmed: true,
  });
  if (result.status === "protected") return protectedCheckout(result, view.worktreeId);
  if (!fields(result, 15) || result.status !== "indexV3Observed" || result.format !== 3
    || result.worktreeId !== view.worktreeId || result.taskId !== view.taskId || result.dispatchId !== view.dispatchId
    || result.review !== data.review || result.checkpointAtMs !== view.checkpointAtMs
    || result.gitLocked !== view.gitLocked || result.quarantined !== true || result.cleanupPending !== true
    || result.files !== data.files || result.bytes !== data.bytes || !time(result.recordedAtMs)
    || result.recordedAtMs < data.comparedAtMs || result.recordedAtMs >= view.expiresAtMs || result.recordedAtMs > Date.now()) throw new Error();
  return result;
}

export async function dismissExtended(target: ArchiveTarget, review: string, subscription: string) {
  if (!uuid(review)) throw new Error();
  const result = await ask<{ status: "dismissed"; review: string }>(target, subscription, { type: "dismiss", review });
  if (!fields(result, 4) || result.status !== "dismissed" || result.review !== review) throw new Error();
}
