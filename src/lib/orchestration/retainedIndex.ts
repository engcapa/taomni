import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import { protectedCheckout, validateCheckoutInspection, type Inspection, type Protected } from "./retainedCheckout";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";

export type IndexAction =
  | { type: "inspect"; worktreeId: string }
  | { type: "dismiss"; review: string }
  | { type: "compare"; worktreeId: string; review: string; confirmed: true };

interface IndexScope {
  recorded: boolean;
  hold: null | "overlap" | "unresolved";
  limitBytes: 131072;
}

export interface IndexInspection extends Inspection {
  indexScope: IndexScope;
  checkpointAtMs: number;
  gitStatusChecked: false;
}

interface Counts {
  unchanged: number;
  contentOnly: number;
  modeOnly: number;
  contentAndMode: number;
  indexOnly: number;
  diskOnly: number;
}

export interface IndexReport extends ArchiveTarget {
  status: "indexReport";
  worktreeId: string;
  inspection: string;
  review: null;
  indexScope: IndexScope;
  checkpointAtMs: number;
  gitStatusChecked: false;
  gitLocked: boolean;
  quarantined: true;
  expiresAtMs: number;
  comparedAtMs: number;
  previousAtMs: number | null;
  files: number;
  bytes: number;
  omittedDirectories: number;
  staging: {
    original: "unavailable" | "exact" | "metadata" | "changed";
    stagingMatchesPublished: boolean;
    diskMatchesPublished: boolean;
    entries: number;
    counts: Counts;
  };
}

async function ask<T>(target: ArchiveTarget, action: IndexAction) {
  if (!validId(target.runId) || !target.generation) throw new Error();
  const result = await invoke<T & ArchiveTarget>("orchestration_artifact_retirement", {
    request: { generation: target.generation, runId: target.runId,
      command: { type: "cleanup", operation: { type: "retainedIndex", action } } },
  });
  if (!result || result.generation !== target.generation || result.runId !== target.runId) throw new Error();
  return result;
}

function validScope(scope: IndexScope) {
  return fields(scope, 3) && scope.limitBytes === 131072 && typeof scope.recorded === "boolean"
    && (scope.hold === null || scope.hold === "unresolved" || scope.hold === "overlap");
}

function validate(target: ArchiveTarget, item: IndexInspection) {
  if (!fields(item, 21) || !validScope(item.indexScope)) throw new Error();
  const { indexScope: _scope, ...original } = item;
  validateCheckoutInspection(target, original, true);
}

export async function inspectIndex(target: ArchiveTarget, checkout: Checkout) {
  if (!validId(checkout.worktreeId) || !validId(checkout.taskId)) throw new Error();
  const view = await ask<IndexInspection | Protected>(target, { type: "inspect", worktreeId: checkout.worktreeId });
  if (view.status === "protected") return protectedCheckout(view, checkout.worktreeId);
  validate(target, view);
  if (view.worktreeId !== checkout.worktreeId || view.taskId !== checkout.taskId || !checkout.quarantined
    || checkout.state === "observed") throw new Error();
  return view;
}

function count(n: number) {
  return Number.isSafeInteger(n) && n >= 0 && n <= 128;
}

function verifyCounts(data: IndexReport) {
  const s = data.staging;
  if (!fields(s, 5) || !count(s.entries) || !fields(s.counts, 6)
    || typeof s.stagingMatchesPublished !== "boolean" || typeof s.diskMatchesPublished !== "boolean"
    || (data.indexScope.recorded
      ? s.original !== "exact" && s.original !== "metadata" && s.original !== "changed"
      : s.original !== "unavailable")) throw new Error();
  const { unchanged, contentOnly, modeOnly, contentAndMode, indexOnly, diskOnly } = s.counts;
  if (![unchanged, contentOnly, modeOnly, contentAndMode, indexOnly, diskOnly].every(count)) throw new Error();
  const common = unchanged + contentOnly + modeOnly + contentAndMode;
  const different = common !== unchanged || !!indexOnly || !!diskOnly;
  if (common + indexOnly !== s.entries || common + diskOnly !== data.files
    || (s.diskMatchesPublished && (data.omittedDirectories !== 0 || (different && s.stagingMatchesPublished)))
    || (!different && !data.omittedDirectories && s.stagingMatchesPublished !== s.diskMatchesPublished)) throw new Error();
}

export async function compareIndex(target: ArchiveTarget, view: IndexInspection) {
  validate(target, view);
  const result = await ask<IndexReport | Protected>(target, {
    type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true,
  });
  if (result.status === "protected") return protectedCheckout(result, view.worktreeId);
  if (!fields(result, 18) || result.status !== "indexReport" || result.inspection !== view.review || result.review !== null
    || result.worktreeId !== view.worktreeId || result.quarantined !== true || result.gitLocked !== view.gitLocked
    || result.gitStatusChecked !== false || result.checkpointAtMs !== view.checkpointAtMs
    || result.previousAtMs !== view.previousAtMs || result.expiresAtMs !== view.expiresAtMs
    || !time(result.comparedAtMs) || result.comparedAtMs < view.expiresAtMs - 60000 || result.comparedAtMs > Date.now()
    || result.expiresAtMs <= Date.now() || !validScope(result.indexScope)
    || result.indexScope.hold !== view.indexScope.hold || result.indexScope.recorded !== view.indexScope.recorded
    || !count(result.files) || !count(result.omittedDirectories) || result.files + result.omittedDirectories > view.limitEntries
    || !Number.isSafeInteger(result.bytes) || result.bytes < 0 || result.bytes > view.limitBytes
    || (result.files === 0 && result.bytes !== 0)) throw new Error();
  verifyCounts(result);
  return result;
}

export async function dismissIndex(target: ArchiveTarget, review: string) {
  if (!uuid(review)) throw new Error();
  const result = await ask<{ status: "dismissed"; review: string }>(target, { type: "dismiss", review });
  if (!fields(result, 4) || result.status !== "dismissed" || result.review !== review) throw new Error();
}
