import { invoke } from "@tauri-apps/api/core";
import type { OrchestrationApproval } from "./ipc";
import { fields, time } from "./workerOperation";

interface Binding {
  generation: string;
  subscriptionId: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  approvalId: string;
  revision: "2" | "3";
  ownerRevision: 1;
  previewHash: string;
  createdAtMs: number;
  expiresAtMs: number;
}

export interface SqliteTicket extends Binding {
  targetId: string;
  branch: string;
  expected: "allowed" | "withdrawn" | "expired";
}

type Receipt = Binding & { recordedAtMs: number } & (
  | { state: "pending"; review: string }
  | { state: "inactive" | "consumed" | "withdrawn" | "expired"; review: null }
);

export type SqliteReceipt = Pick<Receipt, "recordedAtMs" | "state" | "review" | "revision">;

const safe = (text: unknown, max: number): text is string => typeof text === "string"
  && text.length > 0 && text.length <= max && !/[\p{Cc}\p{Bidi_Control}]/u.test(text);
const hex = (text: unknown): text is string => typeof text === "string" && /^[a-f0-9]{64}$/.test(text);

// Only versioned entries with a proven owner are eligible. Do not copy
// schema text, a free-form approval reason or unrecognized fields to IPC.
export function sqliteTickets(
  rows: OrchestrationApproval[], generation: string, subscriptionId: string, runId: string, taskId: string,
) {
  const selected: SqliteTicket[] = [];
  if (![generation, subscriptionId, runId, taskId].every((value) => safe(value, 256))) return selected;
  const seen = new Set<string>();
  const duplicate = new Set<string>();
  for (const row of rows) {
    if (seen.has(row.id)) duplicate.add(row.id);
    seen.add(row.id);
    const { id, dispatchId, preview, previewHash, createdAtMs, expiresAtMs, targetId, revision } = row;
    if (row.runId !== runId || row.taskId !== taskId || !safe(dispatchId, 256)
      || !/^appr-[0-9a-f]{32}$/.test(id) || !hex(previewHash)
      || preview?.scope !== "sqlite.table.metadata.once" || preview.receiptVersion !== 1
      || !safe(targetId, 650) || preview.target !== targetId || !safe(preview.branch, 1024)
      || typeof preview.summary !== "string" || !preview.summary || preview.summary.length > 65536
      || row.personOnly !== true || row.ownerRevision !== 1 || row.ownerLabel !== "main"
      || !time(createdAtMs) || expiresAtMs == null || !time(expiresAtMs)
      || expiresAtMs <= createdAtMs || expiresAtMs - createdAtMs > 60_000
      || (revision !== "2" && revision !== "3")) continue;
    const approved = row.decision === "allow" || row.decision === "allowed";
    const expected = approved && row.state === "allowed" && revision === "2" ? "allowed"
      : approved && row.state === "expired" && revision === "3" ? "expired"
      : row.state === "denied" && row.decision === "withdrawn" && revision === "3" ? "withdrawn" : null;
    if (expected) selected.push({
      generation, subscriptionId, runId, taskId, dispatchId, approvalId: id, previewHash,
      ownerRevision: 1, revision, createdAtMs, expiresAtMs, targetId, branch: preview.branch, expected,
    });
  }
  return selected.filter((row) => !duplicate.has(row.approvalId)).sort((left, right) =>
    right.createdAtMs - left.createdAtMs || left.approvalId.localeCompare(right.approvalId));
}

function validate(ticket: SqliteTicket, value: Receipt, withdrawing: boolean) {
  if (!fields(value, 14) || value.generation !== ticket.generation
    || value.subscriptionId !== ticket.subscriptionId || value.runId !== ticket.runId
    || value.taskId !== ticket.taskId || value.dispatchId !== ticket.dispatchId
    || value.approvalId !== ticket.approvalId || value.ownerRevision !== ticket.ownerRevision
    || value.previewHash !== ticket.previewHash || value.createdAtMs !== ticket.createdAtMs
    || value.expiresAtMs !== ticket.expiresAtMs || !time(value.recordedAtMs)
    || value.recordedAtMs < ticket.createdAtMs || value.recordedAtMs >= ticket.expiresAtMs
    || value.recordedAtMs > Date.now() || (value.revision !== "2" && value.revision !== "3")
    || (ticket.expected !== "allowed" && (value.state !== ticket.expected || value.revision !== "3"))
    || (withdrawing && value.state !== "withdrawn")
    || (value.state === "withdrawn" ? value.revision !== "3"
      : value.state !== "expired" && value.revision !== "2")) throw new Error();
  switch (value.state) {
    case "pending":
      if (!hex(value.review) || value.expiresAtMs <= Date.now()) throw new Error();
      break;
    case "expired":
    case "inactive":
    case "consumed":
    case "withdrawn":
      if (value.review !== null) throw new Error();
      break;
    default: throw new Error();
  }
  const { state, recordedAtMs, review, revision } = value;
  return { state, recordedAtMs, review, revision };
}

export async function sqliteReceipt(ticket: SqliteTicket, review?: string): Promise<SqliteReceipt> {
  if (review !== undefined && (!hex(review) || ticket.expected !== "allowed"
    || ticket.expiresAtMs <= Date.now())) throw new Error();
  const sqliteApproval = review === undefined ? { type: "status" } : { type: "withdraw", review, confirmed: true };
  const reply = await invoke<Receipt>("orchestration_database_session", { request: {
    generation: ticket.generation, subscriptionId: ticket.subscriptionId, runId: ticket.runId,
    taskId: ticket.taskId, dispatchId: ticket.dispatchId, approvalId: ticket.approvalId,
    ownerRevision: ticket.ownerRevision, revision: ticket.revision, previewHash: ticket.previewHash,
    createdAtMs: ticket.createdAtMs, expiresAtMs: ticket.expiresAtMs,
    targetId: ticket.targetId, branch: ticket.branch, sqliteApproval,
  } });
  return validate(ticket, reply, review !== undefined);
}
