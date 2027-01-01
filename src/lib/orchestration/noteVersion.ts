// The UI can only choose a verified local decision. It cannot pass a
// note ID, title, label, replacement SQL, filesystem path or task.
import { invoke } from "@tauri-apps/api/core";
import { noteBody, noteTitle, type NoteOwner } from "./noteOwner";
import { retainedSelection, sameSelection, validRetention, sameRetention, type RetainedSelection, type Retention } from "./noteRetention";
import { fields, time, uuid } from "./workerOperation";

export interface VersionOwner extends NoteOwner { multiple?: boolean; timeline?: boolean; retained?: boolean }
export type VersionMode = "update" | "undo" | "redo";
export interface VersionRow {
  versionId: string;
  createdBy: string;
  authorizedAtMs: number;
  undoDepth?: number;
  redoDepth?: number;
  kind: "create" | "archive" | VersionMode;
  state: "reviewable" | "unverified" | "retired";
}

export interface VersionPage extends NoteOwner {
  status: "versions";
  items: VersionRow[];
  more: boolean;
}

interface Decision extends NoteOwner {
  retention?: Retention;
  selected?: RetainedSelection;
  versionId: string;
  createdBy: string;
  operationId: string;
  review: string;
  noteId: string;
  mode: VersionMode;
  authorizedAtMs: number;
  tag: "agent-public";
}

export interface VersionView extends Decision {
  status: "source" | "review";
  expiresAtMs: number;
  title: string;
  before: string;
  after: string | null;
  hasPrevious: boolean;
  hasNext?: boolean;
}

export interface VersionReceipt extends Decision {
  status: "updated" | "restored" | "redone";
  nextKept?: boolean;
  previousKept: boolean;
  localOnly: true;
  deleted: false;
  titleChanged: false;
}

async function send<T extends NoteOwner>(target: VersionOwner, version: Record<string, unknown>, size: number, reviewed?: Retention) {
  const { generation, subscriptionId } = target;
  if (!generation || !subscriptionId || (target.timeline && target.multiple !== true)) throw new Error();
  const owner = target.timeline === true
    ? { type: "versionTimeline", version, ...(reviewed ? { reviewed, acknowledgeRedo: true } : {}) }
    : target.multiple === true
      ? { type: "versionHistory", version, ...(reviewed ? { reviewed } : {}) }
      : { type: "version", version };
  const result = await invoke<T>("orchestration_note_session", {
    request: { generation, subscriptionId, owner },
  });
  if (!fields(result, size + 2) || result.generation !== generation || result.subscriptionId !== subscriptionId) {
    throw new Error();
  }
  return result;
}

export function canUndo(row: VersionRow) {
  return row.state === "reviewable" && (row.undoDepth === undefined ? row.kind === "update" : row.undoDepth > 0);
}

export function canRedo(row: VersionRow) {
  return row.state === "reviewable" && row.redoDepth !== undefined && row.redoDepth > 0;
}

function validRow(target: VersionOwner, row: VersionRow) {
  if (!fields(row, target.timeline ? 7 : target.multiple ? 6 : 5)) return false;
  if (target.timeline) {
    const depth = row.redoDepth;
    if (!target.multiple || depth === undefined || !Number.isSafeInteger(depth) || depth < 0
      || row.undoDepth === undefined || depth + row.undoDepth > 4) return false;
    if (depth > 0 && (row.state !== "reviewable" || row.kind === "create"
      || row.kind === "archive" || row.kind === "update")) return false;
  } else if (Object.hasOwn(row, "redoDepth") || row.kind === "redo") return false;
  if (target.multiple) {
    const depth = row.undoDepth;
    if (depth === undefined || !Number.isSafeInteger(depth) || depth < 0 || depth > 4) return false;
    if (row.state !== "reviewable" || row.kind === "create" || row.kind === "archive") {
      if (depth !== 0) return false;
    } else if (((row.kind === "update" || row.kind === "redo") && depth === 0) || (row.kind === "undo" && depth === 4)) return false;
  } else if (Object.hasOwn(row, "undoDepth")) return false;
  return uuid(row.versionId) && uuid(row.createdBy) && time(row.authorizedAtMs)
    && row.authorizedAtMs <= Date.now() && ["create", "archive", "update", "undo", "redo"].includes(row.kind)
    && ["reviewable", "retired", "unverified"].includes(row.state)
    && (row.kind === "create") === (row.versionId === row.createdBy)
    && !(row.kind === "archive" && row.state === "reviewable");
}

// Bind each selectable row to the immutable, metadata-only page that
// supplied it. No global catalogue of note IDs or bodies is retained.
const visibleHistory = new WeakMap<VersionRow, VersionPage>();

export async function noteVersions(target: VersionOwner, after?: string) {
  if (after !== undefined && !uuid(after)) throw new Error();
  const result = await send<VersionPage>(target, after ? { type: "history", after } : { type: "history" }, 3);
  if (result.status !== "versions" || !Array.isArray(result.items) || result.items.length > 10
    || typeof result.more !== "boolean" || (result.more && result.items.length !== 10)) throw new Error();
  const seen = new Map<string, VersionRow>();
  const heads = new Set<string>();
  let last = Date.now();
  for (const row of result.items) {
    if (!validRow(target, row) || seen.has(row.versionId) || row.versionId === after || row.authorizedAtMs > last) throw new Error();
    if (row.state === "reviewable") {
      if (heads.has(row.createdBy)) throw new Error();
      heads.add(row.createdBy);
    }
    seen.set(row.versionId, row);
    last = row.authorizedAtMs;
  }
  for (const row of result.items) {
    const root = seen.get(row.createdBy);
    if (root && (root.kind !== "create"
      || (row.state === "reviewable" && root.authorizedAtMs > row.authorizedAtMs))) throw new Error();
  }
  for (const row of result.items) {
    Object.freeze(row);
    if (row.state === "reviewable") visibleHistory.set(row, result);
  }
  Object.freeze(result.items);
  return Object.freeze(result);
}

// Older revision decisions can legitimately be unverified or retired.
// Check their immutable identity when visible. Other pages remain with Core.
function matchesHistory(page: VersionPage, view: VersionView) {
  const rows = page.items;
  if (rows.some((row) => row.versionId === view.operationId || row.createdBy === view.operationId)) return false;
  const root = rows.find((row) => row.versionId === view.createdBy);
  const copies = view.retention;
  if (!copies) return true;
  for (const entry of [...copies.entries, ...(copies.redo?.entries ?? [])]) {
    if (root && entry.authorizedAtMs < root.authorizedAtMs) return false;
    if (entry.versionId !== view.createdBy && rows.some((row) => row.createdBy === entry.versionId)) return false;
    const prior = rows.find((row) => row.versionId === entry.versionId);
    if (prior && (prior.kind === "archive" || prior.createdBy !== view.createdBy
      || prior.authorizedAtMs !== entry.authorizedAtMs)) return false;
  }
  return true;
}

function valid(target: VersionOwner, view: VersionView) {
  const selected = Object.hasOwn(view, "selected");
  if (selected && (!target.timeline || !target.retained || view.mode !== "update" || view.status !== "review"
    || !view.selected || typeof view.after !== "string"
    || new TextEncoder().encode(view.after).length !== view.selected.entry.bytes
    || !sameSelection(view.selected, retainedSelection(view.retention, view.selected.side, view.selected.index)))) return false;
  return fields(view, selected ? 19 : target.timeline ? 18 : target.multiple ? 17 : 16) && view.generation === target.generation && view.subscriptionId === target.subscriptionId
    && uuid(view.review) && uuid(view.versionId) && uuid(view.operationId) && uuid(view.createdBy) && uuid(view.noteId)
    && ![view.versionId, view.createdBy, view.review].includes(view.operationId)
    && ![view.versionId, view.createdBy].includes(view.review)
    && time(view.authorizedAtMs) && time(view.expiresAtMs) && view.authorizedAtMs <= view.expiresAtMs - 60_000
    && view.expiresAtMs > Date.now() && view.expiresAtMs - Date.now() <= 60_000
    && view.tag === "agent-public" && noteTitle(view.title) && noteBody(view.before)
    && typeof view.hasPrevious === "boolean" && (view.mode === "update" || (view.mode === "undo" && view.hasPrevious)
      || (view.mode === "redo" && target.timeline === true && view.hasNext === true))
    && (target.multiple ? validRetention(view, target.timeline) : !Object.hasOwn(view, "retention") && !Object.hasOwn(view, "hasNext"))
    && ((view.status === "source" && view.mode === "update" && view.after === null)
      || (view.status === "review" && noteBody(view.after) && view.after !== view.before));
}

// A timeline confirmation must refer to the exact object rendered to the
// owner. Consume it before crossing IPC, including on an unknown result.
// The native gate still owns all actual authorization and replay checks.
const issuedReviews = new WeakSet<VersionView>();

function issued(target: VersionOwner, view: VersionView) {
  if (target.timeline) {
    const retained = view.retention;
    if (!retained?.redo) throw new Error();
    for (const side of [retained, retained.redo]) {
      for (const item of side.entries) Object.freeze(item);
      Object.freeze(side.entries);
      Object.freeze(side);
    }
    if (view.selected) {
      Object.freeze(view.selected.entry);
      Object.freeze(view.selected);
    }
    Object.freeze(view);
    issuedReviews.add(view);
  }
  return view;
}

export async function openVersion(target: VersionOwner, row: VersionRow, mode: VersionMode) {
  const page = visibleHistory.get(row);
  if (!page || page.generation !== target.generation || page.subscriptionId !== target.subscriptionId
    || !validRow(target, row) || row.state !== "reviewable" || (mode === "undo" && !canUndo(row))
    || (mode === "redo" && (!target.timeline || !canRedo(row)))) throw new Error();
  const view = await send<VersionView>(target, {
    type: "read", versionId: row.versionId, createdBy: row.createdBy, mode, confirmed: true,
  }, target.timeline ? 16 : target.multiple ? 15 : 14);
  if (!valid(target, view) || view.mode !== mode || view.status !== (mode === "update" ? "source" : "review")
    || view.versionId !== row.versionId || view.createdBy !== row.createdBy || view.authorizedAtMs !== row.authorizedAtMs
    || view.hasPrevious !== canUndo(row)
    || (target.timeline && (view.hasNext !== canRedo(row) || view.retention?.redo?.entries.length !== row.redoDepth))
    || (target.multiple && view.retention?.entries.length !== row.undoDepth)) throw new Error();
  if (!matchesHistory(page, view)) {
    void dismissVersion(target, view.review, view).catch(() => undefined);
    throw new Error();
  }
  return issued(target, view);
}

export async function previewVersion(target: VersionOwner, source: VersionView, body: string) {
  if (!noteBody(body) || body === source.before) throw new Error();
  return preview(target, source, body);
}

export async function previewRetained(target: VersionOwner, source: VersionView, side: "undo" | "redo", index: number) {
  if (target.timeline !== true || target.retained !== true) throw new Error();
  return preview(target, source, undefined, retainedSelection(source.retention, side, index));
}

async function preview(target: VersionOwner, source: VersionView, body?: string, selected?: RetainedSelection) {
  if (!valid(target, source) || source.status !== "source") throw new Error();
  if (target.timeline && !issuedReviews.delete(source)) throw new Error();
  const { review, versionId, createdBy } = source;
  const view = await send<VersionView>(target, selected
    ? { type: "previewRetained", versionId, createdBy, review, selected, confirmed: true }
    : { type: "preview", versionId, review, body },
  selected ? 17 : target.timeline ? 16 : target.multiple ? 15 : 14);
  if (!valid(target, view) || view.status !== "review" || view.review === source.review
    || (body !== undefined && view.after !== body) || !sameSelection(view.selected, selected)
    || !sameRetention(view.retention, source.retention)) throw new Error();
  for (const key of ["mode", "versionId", "createdBy", "authorizedAtMs", "expiresAtMs", "operationId",
    "title", "before", "noteId", "hasPrevious", "hasNext"] as const) {
    if (view[key] !== source[key]) throw new Error();
  }
  return issued(target, view);
}

export async function applyVersion(target: VersionOwner, view: VersionView, acknowledgeRedo = false) {
  if (!valid(target, view) || view.status !== "review" || (target.timeline === true) !== acknowledgeRedo) throw new Error();
  if (target.timeline && !issuedReviews.delete(view)) throw new Error();
  const { versionId, createdBy, operationId, review, mode } = view;
  const result = await send<VersionReceipt>(target, {
    type: "commit", versionId, createdBy, operationId, review, mode,
    ...(view.selected && { selected: view.selected }),
    confirmed: true, acknowledgePublic: true, acknowledgeHistory: true, editorIdle: true,
  }, view.selected ? 16 : target.timeline ? 15 : target.multiple ? 14 : 13, view.retention);
  if (Object.hasOwn(result, "selected") !== !!view.selected || !sameSelection(view.selected, result.selected)) throw new Error();
  for (const key of ["mode", "versionId", "createdBy", "operationId", "review", "noteId", "tag"] as const) {
    if (result[key] !== view[key]) throw new Error();
  }
  if (result.status !== (mode === "undo" ? "restored" : mode === "redo" ? "redone" : "updated")
    || result.previousKept !== (mode !== "undo")
    || (target.timeline ? result.nextKept !== (mode === "undo") : Object.hasOwn(result, "nextKept"))
    || !sameRetention(view.retention, result.retention) || result.deleted !== false || result.titleChanged !== false || result.localOnly !== true
    || !time(result.authorizedAtMs) || result.authorizedAtMs < view.expiresAtMs - 60_000
    || result.authorizedAtMs >= view.expiresAtMs || result.authorizedAtMs > Date.now()) throw new Error();
  return result;
}

export async function dismissVersion(target: VersionOwner, review: string, view?: VersionView) {
  if (!uuid(review) || (view && (view.review !== review || view.generation !== target.generation
    || view.subscriptionId !== target.subscriptionId))) throw new Error();
  if (view && target.timeline) issuedReviews.delete(view);
  const reply = await send<NoteOwner & { status: string; review: string }>(target, { type: "dismiss", review }, 2);
  if (reply.status !== "dismissed" || reply.review !== review) throw new Error();
}
