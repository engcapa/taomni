import { invoke } from "@tauri-apps/api/core";

const canonical = /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/;
const members = ["orchestration.db", "orchestration.db-wal", "orchestration.db-shm", "orchestration.db-journal"];
export const previousPageSize = 10;

export interface PreviousAgentCopy {
  id: string;
  files: string[];
  databaseBytes: string;
  changeFiles: string[];
  changeDirectory: boolean;
  outerReadShared: boolean;
}

export interface PreviousAgentHistory {
  scope: "agent-previous-list";
  requestId: string;
  copies: PreviousAgentCopy[];
  empty: number;
  blocked: number;
}

function identifier(id: unknown): id is string {
  return typeof id === "string" && id.length === 36 && canonical.test(id);
}

function shape(item: unknown, expected: string): item is Record<string, unknown> {
  return !!item && typeof item === "object" && !Array.isArray(item) && Object.keys(item).sort().join(" ") === expected;
}

function subset(value: unknown, names: string[]): value is string[] {
  if (!Array.isArray(value) || value.length > names.length) return false;
  let index = -1;
  for (const field of value) {
    if (typeof field !== "string") return false;
    const current = names.indexOf(field);
    if (current <= index) return false;
    index = current;
  }
  return true;
}

function entry(item: unknown): item is PreviousAgentCopy {
  return shape(item, "changeDirectory changeFiles databaseBytes files id outerReadShared")
    && identifier(item.id) && typeof item.databaseBytes === "string"
    && /^[1-9][0-9]{0,19}$/.test(item.databaseBytes)
    && BigInt(item.databaseBytes) <= 0xffffffffffffffffn
    && subset(item.files, members) && item.files[0] === members[0]
    && subset(item.changeFiles, item.files)
    && typeof item.changeDirectory === "boolean" && typeof item.outerReadShared === "boolean";
}

export function validPreviousAgents(value: unknown, id: string): value is PreviousAgentHistory {
  if (!identifier(id) || !shape(value, "blocked copies empty requestId scope")
    || value.scope !== "agent-previous-list" || value.requestId !== id || !Array.isArray(value.copies)
    || typeof value.empty !== "number" || !Number.isInteger(value.empty) || value.empty < 0
    || typeof value.blocked !== "number" || !Number.isInteger(value.blocked) || value.blocked < 0
    || value.copies.length + value.empty + value.blocked > 512) return false;
  let last = "";
  for (const item of value.copies) {
    if (!entry(item) || item.id <= last) return false;
    last = item.id;
  }
  return true;
}

export interface RestoreParentEntry {
  id: string;
  files: string[];
  databaseBytes: string;
  numberedFiles: number;
  numberedBytes: string;
  changeDirectory: boolean;
}

export interface RestoreParentHistory {
  scope: "agent-restore-parent-list";
  requestId: string;
  parents: RestoreParentEntry[];
  empty: number;
  needsPrevious: number;
  blocked: number;
  backupsReadShared: boolean;
}

function count(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function bytes(value: unknown) {
  return typeof value === "string" && /^(0|[1-9][0-9]{0,19})$/.test(value)
    && BigInt(value) <= 0xffffffffffffffffn;
}

function parentEntry(value: unknown): value is RestoreParentEntry {
  return shape(value, "changeDirectory databaseBytes files id numberedBytes numberedFiles")
    && identifier(value.id) && bytes(value.databaseBytes) && value.databaseBytes !== "0"
    && subset(value.files, members) && value.files[0] === members[0]
    && count(value.numberedFiles) && value.numberedFiles <= 256 && bytes(value.numberedBytes)
    && (value.numberedFiles > 0 || value.numberedBytes === "0") && typeof value.changeDirectory === "boolean";
}

export function validRestoreParents(value: unknown, id: string): value is RestoreParentHistory {
  if (!identifier(id) || !shape(value, "backupsReadShared blocked empty needsPrevious parents requestId scope")
    || value.scope !== "agent-restore-parent-list" || value.requestId !== id || !Array.isArray(value.parents)
    || typeof value.backupsReadShared !== "boolean" || !count(value.blocked) || !count(value.empty)
    || !count(value.needsPrevious)) return false;
  const total = value.parents.length + value.blocked + value.empty + value.needsPrevious;
  if (total > 512 || (value.backupsReadShared && total !== 0)) return false;
  let last = "";
  for (const row of value.parents) {
    if (!parentEntry(row) || row.id <= last) return false;
    last = row.id;
  }
  return true;
}

// Use separate scopes and exact cancellation even on a late reply. The
// previous-copy wire format stays unchanged for callers of the old mode.
async function inspect<T>(signal: AbortSignal, accept: (view: unknown, id: string) => view is T, lookup?: "restoreParents") {
  if (signal.aborted) throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
  const requestId = crypto.randomUUID();
  const submit = (cancel: boolean) => invoke<unknown>("backup_inspect", {
    path: "", agentPrevious: lookup ? { requestId, cancel, lookup } : { requestId, cancel },
  });
  const stop = () => { void submit(true).catch(() => {}); };
  signal.addEventListener("abort", stop, { once: true });
  try {
    const view = await submit(false);
    if (!signal.aborted && accept(view, requestId)) return view;
    throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
  } finally {
    signal.removeEventListener("abort", stop);
  }
}

export function inspectPreviousAgents(signal: AbortSignal) {
  return inspect(signal, validPreviousAgents);
}

export function inspectRestoreParents(signal: AbortSignal) {
  return inspect(signal, validRestoreParents, "restoreParents");
}
