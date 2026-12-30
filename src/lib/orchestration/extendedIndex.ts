import { invoke } from "@tauri-apps/api/core";
import { validId, type ArchiveTarget } from "./artifactRetirement";
import {
  protectedCheckout, validateCheckoutInspection, type Inspection, type Protected, type RetainedAction,
} from "./retainedCheckout";
import { fields, time, uuid } from "./workerOperation";
import type { Checkout } from "./worktreeRecovery";

export type IndexVersion = 3 | 4;

interface Scope<V extends IndexVersion = 3> {
  recorded: boolean;
  hold: null | "overlap" | "unresolved";
  limitBytes: 131072;
  format: V;
  observedAtMs: number | null;
}

export interface ExtendedInspection<V extends IndexVersion = 3> extends Inspection {
  indexScope: Scope<V>;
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

export interface IndexDetail {
  position: number;
  role: "ordinary" | "skipped" | "intent" | "disk";
  state: keyof Category | "present" | "missing" | "diskOnly";
}

export interface ExtendedReport<V extends IndexVersion = 3> extends Measurement {
  status: `indexV${V}Report`;
  inspection: string;
  review: string | null;
  indexScope: Scope<V>;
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
  } & (V extends 4 ? { details: IndexDetail[] } : { details?: never });
}

export interface ExtendedReceipt<V extends IndexVersion = 3> extends Measurement {
  status: `indexV${V}Observed`;
  format: V;
  taskId: string;
  dispatchId: string;
  review: string;
  recordedAtMs: number;
  cleanupPending: true;
}

const count = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 128;
function category(group: Category) {
  if (!fields(group, 5) || ![group.unchanged, group.contentOnly, group.modeOnly, group.contentAndMode, group.indexOnly].every(count)) {
    throw new Error();
  }
  return group.unchanged + group.contentOnly + group.modeOnly + group.contentAndMode + group.indexOnly;
}

function categories(): Category {
  return { unchanged: 0, contentOnly: 0, modeOnly: 0, contentAndMode: 0, indexOnly: 0 };
}

// No file names, object IDs, mode bits, paths or record offsets cross this
// boundary. Require ordered positions and reconcile the entire projection
// with the original independent category counts before showing any item.
function verifyDetails(rows: IndexDetail[] | undefined, expected: Coverage) {
  if (!Array.isArray(rows) || rows.length > 256 || Object.keys(rows).length !== rows.length) throw new Error();
  const actual: Coverage = { ordinary: categories(), skipped: categories(), intentPresent: 0, intentMissing: 0, diskOnly: 0 };
  for (const [i, row] of rows.entries()) {
    if (!fields(row, 3) || row.position !== i + 1 || typeof row.state !== "string") throw new Error();
    const { role, state } = row;
    if (role === "disk" && state === "diskOnly") {
      ++actual.diskOnly;
    } else if (actual.diskOnly) {
      throw new Error();
    } else if (role === "intent" && state === "present") {
      ++actual.intentPresent;
    } else if (role === "intent" && state === "missing") {
      ++actual.intentMissing;
    } else if ((role === "ordinary" || role === "skipped")
      && (state === "unchanged" || state === "contentOnly" || state === "modeOnly"
        || state === "contentAndMode" || state === "indexOnly")) {
      ++actual[role][state];
    } else throw new Error();
  }
  if (actual.intentPresent !== expected.intentPresent || actual.intentMissing !== expected.intentMissing
    || actual.diskOnly !== expected.diskOnly) throw new Error();
  for (const role of ["ordinary", "skipped"] as const) {
    for (const state of Object.keys(actual[role]) as (keyof Category)[]) {
      if (actual[role][state] !== expected[role][state]) throw new Error();
    }
  }
}

function blocked(result: { status: string }): result is Protected {
  return result.status === "protected";
}

// Fix the format at the caller's explicit entry point. Never dispatch
// based on the untrusted receipt or silently fall back to another reader.
export function indexApi<V extends IndexVersion>(version: V) {
  if (version !== 3 && version !== 4) throw new Error();

  async function ask<T>(target: ArchiveTarget, subscriptionId: string, action: RetainedAction, reviewedEntries?: IndexDetail[]): Promise<T & ArchiveTarget> {
    if (!validId(target.runId) || !target.generation || !subscriptionId || subscriptionId.length > 128) throw new Error();
    const operation = version === 4
      ? { type: "retainedIndexV4", subscriptionId, action, ...(reviewedEntries ? { reviewedEntries } : {}) }
      : { type: "retainedIndexV3", subscriptionId, action };
    const raw = await invoke<ArchiveTarget & { subscriptionId: string }>("orchestration_artifact_retirement", {
      request: { runId: target.runId, generation: target.generation,
        command: { type: "cleanup", operation } },
    });
    if (!raw || raw.generation !== target.generation || raw.runId !== target.runId || raw.subscriptionId !== subscriptionId) throw new Error();
    const { subscriptionId: _, ...result } = raw;
    return result as T & ArchiveTarget;
  }

  function validScope(scope: Scope<V>, started: number) {
    return fields(scope, 5) && scope.format === version && scope.limitBytes === 131072 && typeof scope.recorded === "boolean"
      && (scope.hold === null || scope.hold === "unresolved" || scope.hold === "overlap")
      && (scope.observedAtMs === null || (scope.recorded && time(scope.observedAtMs)
        && scope.observedAtMs >= started && scope.observedAtMs <= Date.now()));
  }

  function validate(target: ArchiveTarget, item: ExtendedInspection<V>) {
    if (!fields(item, 21) || !validScope(item.indexScope, item.startedAtMs)) throw new Error();
    const { indexScope: _, ...original } = item;
    validateCheckoutInspection(target, original, true);
  }

  async function inspect(target: ArchiveTarget, row: Checkout, subscription: string) {
    if (!validId(row.worktreeId) || !validId(row.taskId)) throw new Error();
    const result = await ask<ExtendedInspection<V> | Protected>(target, subscription, { type: "inspect", worktreeId: row.worktreeId });
    if (blocked(result)) return protectedCheckout(result, row.worktreeId);
    validate(target, result);
    if (!row.quarantined || row.state === "observed" || result.worktreeId !== row.worktreeId || result.taskId !== row.taskId) throw new Error();
    return result;
  }

  function validateCoverage(result: ExtendedReport<V>) {
    const s = result.staging;
    if (!fields(s, version === 4 ? 6 : 5) || !count(s.staged) || !fields(s.coverage, 5)
      || typeof s.knownEntriesMatchPublished !== "boolean" || typeof s.diskMatchesPublished !== "boolean"
      || (result.indexScope.recorded
        ? s.original !== "exact" && s.original !== "metadata" && s.original !== "changed"
        : s.original !== "unavailable")) throw new Error();
    const { ordinary, skipped, intentPresent, intentMissing, diskOnly } = s.coverage;
    if (![intentPresent, intentMissing, diskOnly].every(count) || category(ordinary) + category(skipped) !== s.staged
      || s.staged + intentPresent + intentMissing > 128
      || s.staged - ordinary.indexOnly - skipped.indexOnly + diskOnly + intentPresent !== result.files) throw new Error();
    if (version === 4) verifyDetails(s.details, s.coverage);
    // Intent-only entries never count as staged content. An intent present
    // on disk necessarily makes the raw tree differ from the staged rows.
    const different = ordinary.unchanged + skipped.unchanged !== s.staged || diskOnly > 0 || intentPresent > 0;
    if ((s.diskMatchesPublished && (result.omittedDirectories !== 0 || (different && s.knownEntriesMatchPublished)))
      || (!different && !result.omittedDirectories && s.knownEntriesMatchPublished !== s.diskMatchesPublished)) throw new Error();
  }

  function verify(target: ArchiveTarget, view: ExtendedInspection<V>, result: ExtendedReport<V>) {
    if (!fields(result, 19) || result.status !== (version === 4 ? "indexV4Report" : "indexV3Report") || result.inspection !== view.review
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

  async function compare(target: ArchiveTarget, view: ExtendedInspection<V>, subscription: string) {
    validate(target, view);
    const result = await ask<ExtendedReport<V> | Protected>(target, subscription, {
      type: "compare", worktreeId: view.worktreeId, review: view.review, confirmed: true,
    });
    if (blocked(result)) return protectedCheckout(result, view.worktreeId);
    verify(target, view, result);
    return result;
  }

  async function keep(target: ArchiveTarget, view: ExtendedInspection<V>, data: ExtendedReport<V>, subscription: string) {
    validate(target, view);
    verify(target, view, data);
    if (!data.review) throw new Error();
    const result = await ask<ExtendedReceipt<V> | Protected>(target, subscription, {
      type: "keep", worktreeId: view.worktreeId, review: data.review, confirmed: true,
    }, version === 4 ? data.staging.details?.map(({ position, role, state }) => ({ position, role, state })) : undefined);
    if (blocked(result)) return protectedCheckout(result, view.worktreeId);
    if (!fields(result, 15) || result.status !== (version === 4 ? "indexV4Observed" : "indexV3Observed")
      || result.format !== version
      || result.worktreeId !== view.worktreeId || result.taskId !== view.taskId || result.dispatchId !== view.dispatchId
      || result.review !== data.review || result.checkpointAtMs !== view.checkpointAtMs
      || result.gitLocked !== view.gitLocked || result.quarantined !== true || result.cleanupPending !== true
      || result.files !== data.files || result.bytes !== data.bytes || !time(result.recordedAtMs)
      || result.recordedAtMs < data.comparedAtMs || result.recordedAtMs >= view.expiresAtMs || result.recordedAtMs > Date.now()) throw new Error();
    return result;
  }

  async function dismiss(target: ArchiveTarget, review: string, subscription: string) {
    if (!uuid(review)) throw new Error();
    const result = await ask<{ status: "dismissed"; review: string }>(target, subscription, { type: "dismiss", review });
    if (!fields(result, 4) || result.status !== "dismissed" || result.review !== review) throw new Error();
  }

  return { inspect, compare, keep, dismiss };
}

export const {
  inspect: inspectExtended, compare: compareExtended, keep: keepExtended, dismiss: dismissExtended,
} = indexApi(3);

export const {
  inspect: inspectCompressed, compare: compareCompressed, keep: keepCompressed, dismiss: dismissCompressed,
} = indexApi(4);
