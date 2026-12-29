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

// The inspector accepts a request identity and a cancellation flag only.
// It cannot mint a restore approval or a CLI protection receipt.
export async function inspectPreviousAgents(signal: AbortSignal) {
  if (signal.aborted) throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
  const requestId = crypto.randomUUID();
  const submit = (cancel: boolean) => invoke<unknown>("backup_inspect", { path: "", agentPrevious: { requestId, cancel } });
  const stop = () => { void submit(true).catch(() => {}); };
  signal.addEventListener("abort", stop, { once: true });
  try {
    const view = await submit(false);
    if (!signal.aborted && validPreviousAgents(view, requestId)) return view;
    throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
  } finally {
    signal.removeEventListener("abort", stop);
  }
}
