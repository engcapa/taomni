import type { OrchestrationResponse, OrchestrationTask } from "./ipc";
import type { DatabaseRecord } from "./databaseSession";

export const handoffFields = ["operation", "durationBucket", "errorCategory", "taskState"] as const;
const postgresFields = [...handoffFields, "readIssue"] as const;
const mysqlFields = [...handoffFields, "mysqlReadIssue"] as const;
const mariadbFields = [...handoffFields, "mariadbReadIssue"] as const;
export type HandoffField = typeof postgresFields[number] | typeof mysqlFields[number] | typeof mariadbFields[number];

export function isReadIssue(field: HandoffField) {
  return field === "readIssue" || field === "mysqlReadIssue" || field === "mariadbReadIssue";
}

// A completed delivery can outlive the dispatch. Its field names must still
// agree with the engine and the exact two permissions of the source task.
export function handoffSourceFields(source: OrchestrationTask): readonly HandoffField[] {
  const scope = source.requestedScope;
  if (source.handoffSource !== true || source.planOnly || source.parentTaskId || !Array.isArray(scope) ||
    scope.length !== 2 || !scope.includes("worktree:read")) return handoffFields;
  if (scope.includes("db.postgres.describe")) return postgresFields;
  if (scope.includes("db.mysql.describe")) return mysqlFields;
  if (scope.includes("db.mariadb.describe")) return mariadbFields;
  return handoffFields;
}

export function selectableHandoffFields(source: OrchestrationTask, purpose: string): readonly HandoffField[] {
  if (purpose !== "diagnose" || source.state !== "running" || source.dispatchState !== "active" ||
    source.slotHeld !== true || !source.activeDispatchId) return handoffFields;
  return handoffSourceFields(source);
}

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
  readIssue: ["postgresRoute", "postgresPermissions"],
  mysqlReadIssue: ["mysqlRoute", "mysqlPermissions"],
  mariadbReadIssue: ["mariadbRoute", "mariadbPermissions"],
  operation: ["workspaceRead", "workspaceChange", "modelRequest", "database", "files", "revisionControl", "connection", "other"],
  durationBucket: ["underMinute", "oneToTenMinutes", "tenToSixtyMinutes", "hourOrLonger"],
  errorCategory: ["noneRecorded", "uncertain", "timeout", "denied", "limit", "unclassified"],
  taskState: ["pending", "ready", "running", "waiting_input", "blocked_dependency", "completed", "failed", "circuit_broken", "cancelled"],
} as const;
export type HandoffCode = typeof codes[HandoffField][number];

export type HandoffItem = {
  itemId: HandoffField;
  content: HandoffCode;
  kind: "task_fact" | "read_receipt";
  label: "internal";
  priority: 1;
};

type SourceRead = {
  operationId: string;
  dispatchId: string;
  startedAtMs: number;
  finishedAtMs: number;
};

export type HandoffPreview = {
  sourceRead?: SourceRead;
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

// Mirror handoff_review.rs and handoff_fields.rs using the original owner
// snapshot. Only the finite category leaves this function. In particular,
// neither a failure string nor a scope entry is copied into the preview.
const codeScopes = new Set(["worktree:read", "worktree:write", "worktree:exec", "model.request"]);

export function handoffSourceAllowed(task: OrchestrationTask) {
  return task.handoffSource === true && Array.isArray(task.requestedScope)
    && task.requestedScope.every((s) => typeof s === "string" && (codeScopes.has(s)
      || /^(?:db|hbase|redis|git|storage|fs|sftp|ssh|tunnel|terminal|workspace)\.[^\s]+$/.test(s)));
}

function operation(scope: string[]): HandoffCode {
  const kinds = new Set<HandoffCode>();
  for (const action of scope) {
    if (action === "worktree:read") continue;
    if (action === "worktree:write") kinds.add("workspaceChange");
    else if (action === "model.request") kinds.add("modelRequest");
    else {
      switch (action.split(".", 1)[0]) {
        case "db": case "hbase": case "redis": kinds.add("database"); break;
        case "fs": case "sftp": case "storage": kinds.add("files"); break;
        case "git": kinds.add("revisionControl"); break;
        case "ssh": case "tunnel": case "terminal": kinds.add("connection"); break;
        default: kinds.add("other");
      }
    }
  }
  if (!kinds.size && scope.includes("worktree:read")) return "workspaceRead";
  return kinds.size === 1 ? [...kinds][0] : "other";
}

function errorCategory(reason: string | null | undefined): HandoffCode | null {
  if (reason == null) return "noneRecorded";
  if (typeof reason !== "string") return null;
  switch (reason) {
    case "EFFECT_UNKNOWN": case "EXIT_UNVERIFIED": case "WORKER_LOST": return "uncertain";
    case "TIMEOUT": case "WORKER_TIMEOUT": case "DEADLINE_EXCEEDED": return "timeout";
    case "POLICY_DENIED": case "PERMISSION_DENIED": case "CAPABILITY_DENIED": return "denied";
    case "BUDGET_EXCEEDED": case "RATE_LIMITED": return "limit";
    default: return "unclassified";
  }
}

function matchesTaskFact(source: OrchestrationTask, item: HandoffItem) {
  switch (item.itemId) {
    case "operation": return item.content === operation(source.requestedScope ?? []);
    case "taskState": return item.content === source.state;
    case "errorCategory": return item.content === errorCategory(source.failureReason);
    case "durationBucket": {
      const elapsed = source.updatedAtMs - source.createdAtMs;
      return item.content === (elapsed < 60_000 ? "underMinute" : elapsed < 600_000 ? "oneToTenMinutes"
        : elapsed < 3_600_000 ? "tenToSixtyMinutes" : "hourOrLonger");
    }
    // Verify these against history in matchesHandoffRead. A task snapshot
    // alone cannot establish the outcome of a Worker read.
    case "readIssue": case "mysqlReadIssue": case "mariadbReadIssue": return true;
  }
}

// An existing delivery can be shown after the receiver finishes. Only a
// new transfer requires current dispatch eligibility as well.
export function handoffRecipientIdentity(source: OrchestrationTask, row: OrchestrationTask) {
  return handoffSourceAllowed(source) && row.runId === source.runId && row.id !== source.id &&
    Array.isArray(row.requestedScope) && row.requestedScope.every((s) => codeScopes.has(s)) &&
    !row.parentTaskId && !row.planOnly && !row.operationId && ["Codex", "Claude Code", "ACP · Gemini"].includes(row.agentId);
}

export function handoffTarget(source: OrchestrationTask, row: OrchestrationTask) {
  if (row.handoffTarget !== true || !handoffRecipientIdentity(source, row)) return false;
  return row.state === "ready" && !row.activeDispatchId && row.attemptCount === 0 ||
    row.state === "running" && !!row.activeDispatchId && row.slotHeld === true && row.dispatchState === "active";
}

export function handoffRoute(source: OrchestrationTask, target: OrchestrationTask, purpose: HandoffPurpose) {
  if (!handoffTarget(source, target) || source.handoff?.deliveryState === "pending" ||
    ![source.revision, target.revision].every((v) => /^[1-9]\d*$/.test(v) && Number.isSafeInteger(Number(v))) ||
    (purpose !== "diagnose" && purpose !== "review")) return null;
  return {
    runId: source.runId, sourceTaskId: source.id, sourceRevision: source.revision, targetThread: target.id,
    targetRevision: target.revision, targetDispatch: target.activeDispatchId ?? "new", purpose,
  };
}

export function handoffSelection(source: OrchestrationTask, target: OrchestrationTask,
  purpose: HandoffPurpose, fields: HandoffField[]): HandoffSelection | null {
  const available = selectableHandoffFields(source, purpose);
  const route = handoffRoute(source, target, purpose);
  if (!route || !fields.length || fields.some((field, i) => !available.includes(field) ||
    (i > 0 && available.indexOf(field) <= available.indexOf(fields[i - 1])))) return null;
  return { ...route, fields };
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
    raw.itemId === field && raw.kind === (isReadIssue(field) ? "read_receipt" : "task_fact") && raw.label === "internal" && raw.priority === 1 &&
    typeof raw.content === "string" && (codes[field] as readonly string[]).includes(raw.content);
}

function validRead(value: unknown, source: OrchestrationTask, expires: number, now: number) {
  const dispatch = source.activeDispatchId;
  if (!dispatch || !shape(value, ["operationId", "dispatchId", "startedAtMs", "finishedAtMs"]) ||
    value.dispatchId !== dispatch ||
    !identifier(value.operationId, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)) return false;
  const { startedAtMs: start, finishedAtMs: end } = value;
  return typeof start === "number" && Number.isSafeInteger(start) && typeof end === "number" &&
    Number.isSafeInteger(end) && start > 0 && source.createdAtMs <= start && start <= end && end <= now &&
    expires - start <= 90_000;
}

export function readHandoffPreview(response: OrchestrationResponse<unknown>, id: string,
  expected: HandoffSelection, agent: string, now: number, source: OrchestrationTask): HandoffPreview | null {
  if ("portable" in expected || !Array.isArray(expected.fields) || !expected.fields.length ||
    !source || !handoffSourceAllowed(source) || source.id !== expected.sourceTaskId ||
    source.runId !== expected.runId || source.revision !== expected.sourceRevision ||
    ![source.createdAtMs, source.updatedAtMs, now].every(Number.isSafeInteger) ||
    source.createdAtMs < 0 || source.updatedAtMs < source.createdAtMs || source.updatedAtMs > now ||
    !expected.fields.every((field) => selectableHandoffFields(source, expected.purpose).includes(field))) return null;
  const reads = expected.fields.filter(isReadIssue);
  if (reads.length > 1) return null;
  const diagnostic = reads.length === 1;
  if (!response || typeof response !== "object") return null;
  const p = response.result;
  if (response.requestId !== id || response.ok !== true || response.error != null ||
    !shape(p, ["handoffId", "sourceTaskId", "sourceRevision", "targetThread", "targetAgent",
      "expiresAtMs", "previewHash", "selectedItems", "omittedRanges", "totalBytes", "budgetBytes",
      "deliveryState", "selection", ...(diagnostic ? ["sourceRead"] : [])]) ||
    !identifier(p.handoffId, /^ho-[a-f0-9]{32}$/) || !identifier(p.previewHash, /^[0-9a-f]{64}$/) ||
    p.sourceTaskId !== expected.sourceTaskId || p.sourceRevision !== Number(expected.sourceRevision) ||
    p.targetThread !== expected.targetThread || p.targetAgent !== agent || !selectionMatches(p.selection, expected) ||
    typeof p.expiresAtMs !== "number" || !Number.isSafeInteger(p.expiresAtMs) ||
    p.expiresAtMs <= now || p.expiresAtMs > now + 120_000 ||
    (diagnostic && (expected.purpose !== "diagnose" || !validRead(p.sourceRead, source, p.expiresAtMs, now))) ||
    p.deliveryState !== "awaiting_confirmation" || p.budgetBytes !== 256 ||
    !Array.isArray(p.omittedRanges) || p.omittedRanges.length || !Array.isArray(p.selectedItems) ||
    p.selectedItems.length !== expected.fields.length) return null;
  let bytes = 0;
  for (const [index, field] of expected.fields.entries()) {
    const item: unknown = p.selectedItems[index];
    if (!itemMatches(item, field) || !matchesTaskFact(source, item)) return null;
    bytes += item.content.length;
  }
  if (!bytes || bytes > p.budgetBytes || bytes !== p.totalBytes) return null;
  return p as HandoffPreview;
}

export function handoffDecision(p: Pick<HandoffPreview, "handoffId" | "targetThread" | "previewHash" | "selection">,
  deliveryMode: HandoffMode) {
  return {
    handoffId: p.handoffId, targetThread: p.targetThread, previewHash: p.previewHash,
    runId: p.selection.runId, deliveryMode,
  };
}

// The owner receives a bounded, typed history sorted by update time and
// then row ID. An older dispatch can finish after this read. Compare starts
// first, and use the returned ordering for ties. Core rechecks the original
// audit record, action, lease and insertion order inside its write transaction.
export function matchesHandoffRead(preview: HandoffPreview, rows: DatabaseRecord[], now: number) {
  const read = preview.sourceRead;
  const items = preview.selectedItems.filter((item) => isReadIssue(item.itemId));
  if (!read || items.length !== 1 || preview.selection.purpose !== "diagnose" ||
    !Number.isSafeInteger(now) || now < read.finishedAtMs || now >= preview.expiresAtMs) return false;
  const item = items[0];
  if (item.kind !== "read_receipt" || !preview.selection.fields.includes(item.itemId)) return false;
  const index = rows.findIndex((row) => row.operationId === read.operationId);
  const row = rows[index];
  if (!row || row.dispatchId !== read.dispatchId || row.startedAtMs !== read.startedAtMs ||
    row.updatedAtMs !== read.finishedAtMs || row.expiresAtMs !== preview.expiresAtMs ||
    (row.state !== "permissions" && row.state !== "route")) return false;
  if (rows.some((other, i) => i !== index && (other.operationId === row.operationId ||
    other.startedAtMs > row.startedAtMs || (other.startedAtMs === row.startedAtMs && i < index &&
      (other.dispatchId === row.dispatchId || other.updatedAtMs === row.updatedAtMs))))) return false;
  // The same database wire protocol does not imply the same engine.
  // Each diagnostic field has its own ordered route/permission pair.
  return isReadIssue(item.itemId) && item.content === codes[item.itemId][row.state === "route" ? 0 : 1];
}

export function readHandoffReceipt(response: OrchestrationResponse<unknown>, id: string, handoff: string,
  mode: HandoffMode): HandoffReceipt | null {
  if (!response || typeof response !== "object") return null;
  const p = response.result;
  if (response.requestId !== id || response.ok !== true || response.error != null ||
    !shape(p, ["handoffId", "deliveryState", "deliveryId"]) || p.handoffId !== handoff ||
    (mode === "native" ? p.deliveryState !== "pending" || !identifier(p.deliveryId, /^del-[0-9a-f]{32}$/)
      : p.deliveryState !== "rejected" || p.deliveryId !== "")) return null;
  return p as HandoffReceipt;
}
