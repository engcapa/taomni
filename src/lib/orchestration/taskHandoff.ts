import type { OrchestrationResponse, OrchestrationTask } from "./ipc";

export const handoffFields = ["operation", "durationBucket", "errorCategory", "taskState"] as const;
export type HandoffField = typeof handoffFields[number];
export type HandoffPurpose = "diagnose" | "review";
export type HandoffMode = "native" | "revoke";
export type HandoffSelection = {
  runId: string;
  sourceTaskId: string;
  sourceRevision: string;
  targetThread: string;
  targetRevision: string;
  targetDispatch: string;
  purpose: HandoffPurpose;
  fields: HandoffField[];
};

const codes = {
  operation: ["workspaceRead", "workspaceChange", "modelRequest", "database", "files", "revisionControl", "connection", "other"],
  durationBucket: ["underMinute", "oneToTenMinutes", "tenToSixtyMinutes", "hourOrLonger"],
  errorCategory: ["noneRecorded", "uncertain", "timeout", "denied", "limit", "unclassified"],
  taskState: ["pending", "ready", "running", "waiting_input", "blocked_dependency", "completed", "failed", "circuit_broken", "cancelled"],
} as const;
export type HandoffCode = typeof codes[HandoffField][number];

export type HandoffItem = {
  itemId: HandoffField;
  content: HandoffCode;
  kind: "task_fact";
  label: "internal";
  priority: 1;
};

export type HandoffPreview = {
  handoffId: string;
  selection: HandoffSelection;
  sourceTaskId: string;
  sourceRevision: number;
  targetThread: string;
  targetAgent: string;
  expiresAtMs: number;
  previewHash: string;
  selectedItems: HandoffItem[];
  omittedRanges: [];
  totalBytes: number;
  budgetBytes: 256;
  deliveryState: "awaiting_confirmation";
};

export type HandoffReceipt = {
  handoffId: string;
  deliveryState: "pending" | "rejected";
  deliveryId: string;
};

function shape(value: unknown, names: readonly string[]): value is Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  return Object.keys(value).length === names.length && names.every((key) => Object.hasOwn(value, key));
}

function identifier(value: unknown, pattern: RegExp) {
  return typeof value === "string" && pattern.test(value);
}

export function handoffTarget(source: OrchestrationTask, row: OrchestrationTask) {
  if (source.handoffSource !== true || row.handoffTarget !== true || row.runId !== source.runId || row.id === source.id ||
    row.parentTaskId || row.planOnly || row.operationId || !["Codex", "Claude Code", "ACP · Gemini"].includes(row.agentId)) return false;
  return row.state === "ready" && !row.activeDispatchId && row.attemptCount === 0 ||
    row.state === "running" && !!row.activeDispatchId && row.slotHeld === true && row.dispatchState === "active";
}

export function handoffSelection(source: OrchestrationTask, target: OrchestrationTask,
  purpose: HandoffPurpose, fields: HandoffField[]): HandoffSelection | null {
  if (!handoffTarget(source, target) || source.handoff?.deliveryState === "pending" ||
    ![source.revision, target.revision].every((v) => /^[1-9]\d*$/.test(v) && Number.isSafeInteger(Number(v))) ||
    !fields.length || fields.some((field, i) => !handoffFields.includes(field) ||
      (i > 0 && handoffFields.indexOf(field) <= handoffFields.indexOf(fields[i - 1]))) ||
    (purpose !== "diagnose" && purpose !== "review")) return null;
  return {
    runId: source.runId, sourceTaskId: source.id, sourceRevision: source.revision, targetThread: target.id,
    targetRevision: target.revision, targetDispatch: target.activeDispatchId ?? "new", purpose, fields,
  };
}

function selectionMatches(raw: unknown, expected: HandoffSelection) {
  const keys = Object.keys(expected) as (keyof HandoffSelection)[];
  if (!shape(raw, keys) || !Array.isArray(raw.fields)) return false;
  const fields = raw.fields;
  return keys.every((name) => name === "fields" || raw[name] === expected[name]) &&
    fields.length === expected.fields.length && expected.fields.every((field, index) => fields[index] === field);
}

function itemMatches(raw: unknown, field: HandoffField): raw is HandoffItem {
  return shape(raw, ["itemId", "kind", "label", "content", "priority"]) &&
    raw.itemId === field && raw.kind === "task_fact" && raw.label === "internal" && raw.priority === 1 &&
    typeof raw.content === "string" && (codes[field] as readonly string[]).includes(raw.content);
}

export function readHandoffPreview(response: OrchestrationResponse<unknown>, id: string,
  expected: HandoffSelection, agent: string, now: number): HandoffPreview | null {
  const p = response.result;
  if (response.requestId !== id || response.ok !== true || response.error != null ||
    !shape(p, ["handoffId", "sourceTaskId", "sourceRevision", "targetThread", "targetAgent",
      "expiresAtMs", "previewHash", "selectedItems", "omittedRanges", "totalBytes", "budgetBytes",
      "deliveryState", "selection"]) ||
    !identifier(p.handoffId, /^ho-[a-f0-9]{32}$/) || !identifier(p.previewHash, /^[0-9a-f]{64}$/) ||
    p.sourceTaskId !== expected.sourceTaskId || p.sourceRevision !== Number(expected.sourceRevision) ||
    p.targetThread !== expected.targetThread || p.targetAgent !== agent || !selectionMatches(p.selection, expected) ||
    typeof p.expiresAtMs !== "number" || !Number.isSafeInteger(p.expiresAtMs) ||
    p.expiresAtMs <= now || p.expiresAtMs > now + 120_000 ||
    p.deliveryState !== "awaiting_confirmation" || p.budgetBytes !== 256 ||
    !Array.isArray(p.omittedRanges) || p.omittedRanges.length || !Array.isArray(p.selectedItems) ||
    p.selectedItems.length !== expected.fields.length) return null;
  let bytes = 0;
  for (const [index, field] of expected.fields.entries()) {
    const item: unknown = p.selectedItems[index];
    if (!itemMatches(item, field)) return null;
    bytes += item.content.length;
  }
  if (!bytes || bytes > p.budgetBytes || bytes !== p.totalBytes) return null;
  return p as HandoffPreview;
}

export function handoffDecision(p: HandoffPreview, deliveryMode: HandoffMode) {
  return {
    handoffId: p.handoffId, targetThread: p.targetThread, previewHash: p.previewHash,
    runId: p.selection.runId, deliveryMode,
  };
}

export function readHandoffReceipt(response: OrchestrationResponse<unknown>, id: string, handoff: string,
  mode: HandoffMode): HandoffReceipt | null {
  const p = response.result;
  if (response.requestId !== id || response.ok !== true || response.error != null ||
    !shape(p, ["handoffId", "deliveryState", "deliveryId"]) || p.handoffId !== handoff ||
    (mode === "native" ? p.deliveryState !== "pending" || !identifier(p.deliveryId, /^del-[0-9a-f]{32}$/)
      : p.deliveryState !== "rejected" || p.deliveryId !== "")) return null;
  return p as HandoffReceipt;
}
