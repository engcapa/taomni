// The UI can only choose a verified local decision. It cannot pass a
// note ID, title, label, replacement SQL, filesystem path or task.
import { invoke } from "@tauri-apps/api/core";
import { noteBody, noteTitle, type NoteOwner } from "./noteOwner";
import { fields, time, uuid } from "./workerOperation";

export type VersionMode = "update" | "undo";
export interface VersionRow {
  versionId: string;
  createdBy: string;
  authorizedAtMs: number;
  kind: "create" | "archive" | VersionMode;
  state: "reviewable" | "unverified" | "retired";
}

export interface VersionPage extends NoteOwner {
  status: "versions";
  items: VersionRow[];
  more: boolean;
}

interface Decision extends NoteOwner {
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
}

export interface VersionReceipt extends Decision {
  status: "updated" | "restored";
  previousKept: boolean;
  localOnly: true;
  deleted: false;
  titleChanged: false;
}

async function send<T extends NoteOwner>(target: NoteOwner, version: Record<string, unknown>, size: number) {
  const { generation, subscriptionId } = target;
  if (!generation || !subscriptionId) throw new Error();
  const result = await invoke<T>("orchestration_note_session", {
    request: { generation, subscriptionId, owner: { type: "version", version } },
  });
  if (!fields(result, size + 2) || result.generation !== generation || result.subscriptionId !== subscriptionId) {
    throw new Error();
  }
  return result;
}

function validRow(row: VersionRow) {
  return fields(row, 5) && uuid(row.versionId) && uuid(row.createdBy) && time(row.authorizedAtMs)
    && row.authorizedAtMs <= Date.now() && ["create", "archive", "update", "undo"].includes(row.kind)
    && ["reviewable", "retired", "unverified"].includes(row.state)
    && (row.kind === "create") === (row.versionId === row.createdBy)
    && !(row.kind === "archive" && row.state === "reviewable");
}

export async function noteVersions(target: NoteOwner, after?: string) {
  if (after !== undefined && !uuid(after)) throw new Error();
  const result = await send<VersionPage>(target, after ? { type: "history", after } : { type: "history" }, 3);
  if (result.status !== "versions" || !Array.isArray(result.items) || result.items.length > 10
    || typeof result.more !== "boolean" || (result.more && result.items.length !== 10)) throw new Error();
  const seen = new Set<string>();
  let last = Date.now();
  for (const row of result.items) {
    if (!validRow(row) || seen.has(row.versionId) || row.versionId === after || row.authorizedAtMs > last) throw new Error();
    seen.add(row.versionId);
    last = row.authorizedAtMs;
  }
  return result;
}

function valid(target: NoteOwner, view: VersionView) {
  return fields(view, 16) && view.generation === target.generation && view.subscriptionId === target.subscriptionId
    && uuid(view.review) && uuid(view.versionId) && uuid(view.operationId) && uuid(view.createdBy) && uuid(view.noteId)
    && ![view.versionId, view.createdBy, view.review].includes(view.operationId)
    && time(view.authorizedAtMs) && time(view.expiresAtMs) && view.authorizedAtMs <= view.expiresAtMs - 60_000
    && view.expiresAtMs > Date.now() && view.expiresAtMs - Date.now() <= 60_000
    && view.tag === "agent-public" && noteTitle(view.title) && noteBody(view.before)
    && typeof view.hasPrevious === "boolean" && (view.mode === "update" || (view.mode === "undo" && view.hasPrevious))
    && ((view.status === "source" && view.mode === "update" && view.after === null)
      || (view.status === "review" && noteBody(view.after) && view.after !== view.before));
}

export async function openVersion(target: NoteOwner, row: VersionRow, mode: VersionMode) {
  if (!validRow(row) || row.state !== "reviewable" || (mode === "undo" && row.kind !== "update")) throw new Error();
  const view = await send<VersionView>(target, {
    type: "read", versionId: row.versionId, createdBy: row.createdBy, mode, confirmed: true,
  }, 14);
  if (!valid(target, view) || view.mode !== mode || view.status !== (mode === "update" ? "source" : "review")
    || view.versionId !== row.versionId || view.createdBy !== row.createdBy || view.authorizedAtMs !== row.authorizedAtMs
    || view.hasPrevious !== (row.kind === "update")) throw new Error();
  return view;
}

export async function previewVersion(target: NoteOwner, source: VersionView, body: string) {
  if (!valid(target, source) || source.status !== "source" || !noteBody(body) || body === source.before) throw new Error();
  const view = await send<VersionView>(target, {
    type: "preview", versionId: source.versionId, review: source.review, body,
  }, 14);
  if (!valid(target, view) || view.status !== "review" || view.review === source.review || view.after !== body) throw new Error();
  for (const key of ["mode", "versionId", "createdBy", "authorizedAtMs", "expiresAtMs", "operationId",
    "title", "before", "noteId", "hasPrevious"] as const) {
    if (view[key] !== source[key]) throw new Error();
  }
  return view;
}

export async function applyVersion(target: NoteOwner, view: VersionView) {
  if (!valid(target, view) || view.status !== "review") throw new Error();
  const { versionId, createdBy, operationId, review, mode } = view;
  const result = await send<VersionReceipt>(target, {
    type: "commit", versionId, createdBy, operationId, review, mode,
    confirmed: true, acknowledgePublic: true, acknowledgeHistory: true, editorIdle: true,
  }, 13);
  for (const key of ["mode", "versionId", "createdBy", "operationId", "review", "noteId", "tag"] as const) {
    if (result[key] !== view[key]) throw new Error();
  }
  if (result.status !== (mode === "undo" ? "restored" : "updated") || result.previousKept !== (mode === "update")
    || result.deleted !== false || result.titleChanged !== false || result.localOnly !== true
    || !time(result.authorizedAtMs) || result.authorizedAtMs < view.expiresAtMs - 60_000
    || result.authorizedAtMs >= view.expiresAtMs || result.authorizedAtMs > Date.now()) throw new Error();
  return result;
}

export async function dismissVersion(target: NoteOwner, review: string) {
  if (!uuid(review)) throw new Error();
  const reply = await send<NoteOwner & { status: string; review: string }>(target, { type: "dismiss", review }, 2);
  if (reply.status !== "dismissed" || reply.review !== review) throw new Error();
}
