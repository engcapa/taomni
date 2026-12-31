// The owner reviews a bounded list of previous decision IDs and byte
// counts. The original public text is never accepted as a rollback input.
import { fields, time, uuid } from "./workerOperation";

export interface PreviousBody {
  versionId: string;
  authorizedAtMs: number;
  bytes: number;
}

export interface RetainedSelection {
  side: "undo" | "redo";
  index: number;
  entry: PreviousBody;
}

export function retainedSelection(retention: Retention | undefined, side: "undo" | "redo", index: number) {
  if (!retention?.redo || !Number.isSafeInteger(index) || index < 0 || index >= retention.maxCount) throw new Error();
  const entry = (side === "undo" ? retention : side === "redo" ? retention.redo : undefined)?.entries[index];
  if (!entry) throw new Error();
  return Object.freeze({ side, index, entry });
}

export function sameSelection(a: RetainedSelection | undefined, b: RetainedSelection | undefined) {
  if (a === undefined || b === undefined) return a === b;
  return fields(a, 3) && fields(b, 3) && fields(a.entry, 3) && fields(b.entry, 3)
    && a.index === b.index && a.side === b.side && a.entry.versionId === b.entry.versionId
    && a.entry.bytes === b.entry.bytes && a.entry.authorizedAtMs === b.entry.authorizedAtMs;
}

export interface HistorySide {
  entries: PreviousBody[];
  bytes: number;
  nextCount: number;
  nextBytes: number;
  evicted: number;
}

export interface Retention extends HistorySide {
  redo?: HistorySide;
  maxCount: 4;
  maxBytes: 16384;
}

interface Checked {
  versionId: string;
  operationId: string;
  review: string;
  createdBy: string;
  hasPrevious: boolean;
  hasNext?: boolean;
  authorizedAtMs: number;
  before: string;
  after: string | null;
  mode: "update" | "undo" | "redo";
  retention?: Retention;
}

const encoder = new TextEncoder();
const lengthOf = (value: string) => encoder.encode(value).byteLength;
const sum = (numbers: number[]) => numbers.reduce((a, b) => a + b, 0);

// This calculation checks the native declaration, including any eviction
// of a whole oldest version. It does not grant access to the note.
export function projectedHistory(mode: "update" | "undo", before: string, entries: PreviousBody[]): Retention {
  const widths = entries.map((e) => e.bytes);
  const next = mode === "update" ? [lengthOf(before), ...widths] : widths.slice(1);
  let evicted = 0;
  while (next.length > 4 || sum(next) > 16384) {
    next.pop();
    ++evicted;
  }
  return { entries, bytes: sum(widths), nextCount: next.length, nextBytes: sum(next), evicted, maxCount: 4, maxBytes: 16384 };
}

// The two directions share one private byte and count budget. Preserve
// the inverse step before the farthest entries on either side.
export function projectedTimeline(mode: Checked["mode"], before: string, entries: PreviousBody[], later: PreviousBody[]) {
  const earlierWidths = entries.map((e) => e.bytes);
  const laterWidths = later.map((e) => e.bytes);
  const width = lengthOf(before);
  const undo = mode === "undo" ? earlierWidths.slice(1) : [width, ...earlierWidths];
  const redo = mode === "update" ? [] : mode === "redo" ? laterWidths.slice(1) : [width, ...laterWidths];
  const older = undo.length;
  const newer = mode === "update" ? later.length : redo.length;
  const [inverse, rest] = mode === "undo" ? [redo, undo] : [undo, redo];
  while (undo.length + redo.length > 4 || sum(undo) + sum(redo) > 16384) {
    if (inverse.length > 1) inverse.pop();
    else if (rest.length > 0) rest.pop();
    else throw new Error();
  }
  const forward: HistorySide = {
    entries: later, bytes: sum(laterWidths), nextCount: redo.length, nextBytes: sum(redo), evicted: newer - redo.length,
  };
  return {
    entries, bytes: sum(earlierWidths), nextCount: undo.length, nextBytes: sum(undo), evicted: older - undo.length,
    redo: forward, maxCount: 4 as const, maxBytes: 16384 as const,
  };
}

function sameSide(a: HistorySide, b: HistorySide) {
  if (!Array.isArray(a.entries) || !Array.isArray(b.entries) || a.entries.length !== b.entries.length
    || a.entries.length > 4 || a.bytes !== b.bytes || a.nextCount !== b.nextCount
    || a.nextBytes !== b.nextBytes || a.evicted !== b.evicted) return false;
  for (const [i, row] of a.entries.entries()) {
    const peer = b.entries[i];
    if (!fields(row, 3) || !fields(peer, 3) || row.versionId !== peer.versionId
      || row.authorizedAtMs !== peer.authorizedAtMs || row.bytes !== peer.bytes) return false;
  }
  return true;
}

export function sameRetention(a: Retention | undefined, b: Retention | undefined) {
  if (!a || !b) return a === b;
  const forward = Object.hasOwn(a, "redo");
  const count = forward ? 8 : 7;
  if (Object.hasOwn(b, "redo") !== forward || !fields(a, count) || !fields(b, count)
    || a.maxCount !== b.maxCount || a.maxBytes !== b.maxBytes || !sameSide(a, b)) return false;
  if (!forward) return true;
  return !!a.redo && !!b.redo && fields(a.redo, 5) && fields(b.redo, 5) && sameSide(a.redo, b.redo);
}

function validSide(view: Checked, side: HistorySide, seen: Set<string>, forward: boolean) {
  let latest = view.authorizedAtMs;
  for (const [position, row] of side.entries.entries()) {
    if (!fields(row, 3) || !uuid(row.versionId) || seen.has(row.versionId)
      || (view.createdBy === row.versionId && (forward || position !== side.entries.length - 1))
      || !Number.isSafeInteger(row.bytes) || row.bytes < 1 || row.bytes > 16384
      || !time(row.authorizedAtMs) || row.authorizedAtMs > latest) return false;
    latest = row.authorizedAtMs;
    seen.add(row.versionId);
  }
  return true;
}

export function validRetention(view: Checked, timeline = false) {
  const policy = view.retention;
  if (!policy || !fields(policy, timeline ? 8 : 7) || !Array.isArray(policy.entries) || policy.entries.length > 4
    || policy.bytes > 16384 || policy.maxCount !== 4 || policy.maxBytes !== 16384
    || view.hasPrevious !== (policy.entries.length !== 0)
    || (view.versionId === view.createdBy && policy.entries.length !== 0)) return false;
  const seen = new Set([view.versionId, view.operationId, view.review]);
  if (!validSide(view, policy, seen, false)) return false;
  if (view.mode === "undo" && (!view.after || lengthOf(view.after) !== policy.entries[0]?.bytes)) return false;
  if (!timeline) {
    return view.mode !== "redo" && !Object.hasOwn(view, "hasNext") && !Object.hasOwn(policy, "redo")
      && sameRetention(policy, projectedHistory(view.mode, view.before, policy.entries));
  }
  const redo = policy.redo;
  if (!redo || !fields(redo, 5) || !Array.isArray(redo.entries) || redo.entries.length + policy.entries.length > 4
    || redo.bytes + policy.bytes > 16384 || view.hasNext !== (redo.entries.length !== 0)
    || (view.versionId === view.createdBy && view.hasNext)
    || !validSide(view, redo, seen, true) || lengthOf(view.before) > 16384) return false;
  if (view.mode === "redo" && (!view.after || lengthOf(view.after) !== redo.entries[0]?.bytes)) return false;
  return sameRetention(policy, projectedTimeline(view.mode, view.before, policy.entries, redo.entries));
}
