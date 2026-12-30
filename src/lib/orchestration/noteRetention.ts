// The owner reviews a bounded list of previous decision IDs and byte
// counts. The original public text is never accepted as a rollback input.
import { fields, time, uuid } from "./workerOperation";

export interface PreviousBody {
  versionId: string;
  authorizedAtMs: number;
  bytes: number;
}

export interface Retention {
  entries: PreviousBody[];
  bytes: number;
  nextCount: number;
  nextBytes: number;
  evicted: number;
  maxCount: 4;
  maxBytes: 16384;
}

interface Checked {
  versionId: string;
  operationId: string;
  review: string;
  createdBy: string;
  hasPrevious: boolean;
  authorizedAtMs: number;
  before: string;
  after: string | null;
  mode: "update" | "undo";
  retention?: Retention;
}

const encoder = new TextEncoder();
const lengthOf = (value: string) => encoder.encode(value).byteLength;
const sum = (numbers: number[]) => numbers.reduce((a, b) => a + b, 0);

// This calculation checks the native declaration, including any eviction
// of a whole oldest version. It does not grant access to the note.
export function projectedHistory(mode: Checked["mode"], before: string, entries: PreviousBody[]): Retention {
  const widths = entries.map((e) => e.bytes);
  const next = mode === "update" ? [lengthOf(before), ...widths] : widths.slice(1);
  let evicted = 0;
  while (next.length > 4 || sum(next) > 16384) {
    next.pop();
    ++evicted;
  }
  return { entries, bytes: sum(widths), nextCount: next.length, nextBytes: sum(next), evicted, maxCount: 4, maxBytes: 16384 };
}

export function sameRetention(a: Retention | undefined, b: Retention | undefined) {
  if (!a || !b) return a === b;
  if (!fields(a, 7) || !fields(b, 7) || !Array.isArray(a.entries) || !Array.isArray(b.entries)
    || a.entries.length !== b.entries.length || a.entries.length > 4
    || a.bytes !== b.bytes || a.nextCount !== b.nextCount || a.nextBytes !== b.nextBytes
    || a.evicted !== b.evicted || a.maxCount !== b.maxCount || a.maxBytes !== b.maxBytes) return false;
  for (const [i, row] of a.entries.entries()) {
    const peer = b.entries[i];
    if (!fields(row, 3) || !fields(peer, 3) || row.versionId !== peer.versionId
      || row.authorizedAtMs !== peer.authorizedAtMs || row.bytes !== peer.bytes) return false;
  }
  return true;
}

export function validRetention(view: Checked) {
  const policy = view.retention;
  if (!policy || !fields(policy, 7) || !Array.isArray(policy.entries) || policy.entries.length > 4
    || policy.bytes > 16384 || policy.maxCount !== 4 || policy.maxBytes !== 16384
    || view.hasPrevious !== (policy.entries.length !== 0)
    || (view.versionId === view.createdBy && policy.entries.length !== 0)) return false;
  const seen = new Set([view.versionId, view.operationId, view.review]);
  let latest = view.authorizedAtMs;
  for (const [position, row] of policy.entries.entries()) {
    if (!fields(row, 3) || !uuid(row.versionId) || seen.has(row.versionId)
      || (view.createdBy === row.versionId && position !== policy.entries.length - 1)
      || !Number.isSafeInteger(row.bytes) || row.bytes < 1 || row.bytes > 16384
      || !time(row.authorizedAtMs) || row.authorizedAtMs > latest) return false;
    latest = row.authorizedAtMs;
    seen.add(row.versionId);
  }
  if (view.mode === "undo" && (!view.after || lengthOf(view.after) !== policy.entries[0]?.bytes)) return false;
  return sameRetention(policy, projectedHistory(view.mode, view.before, policy.entries));
}
