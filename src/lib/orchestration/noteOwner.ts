// Owner drafts use a closed request envelope, independent of task,
// dispatch, note selectors and the Worker's read-only command set.
import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export interface NoteOwner {
  generation: string;
  subscriptionId: string;
}

export interface OwnerDraft {
  title: string;
  body: string;
}

interface Identity {
  operationId: string;
  createdBy: string;
}

export interface NoteReview extends Identity, NoteOwner, OwnerDraft {
  status: "review";
  kind: "create" | "archive";
  review: string;
  tag: "agent-public";
  expiresAtMs: number;
  originalAtMs: number | null;
  noteId: string | null;
}

export interface OwnerReceipt extends Identity, NoteOwner {
  status: "created" | "archived";
  noteId: string;
  review: string;
  authorizedAtMs: number;
  contentsOverwritten: false;
  deleted: false;
  localOnly: true;
  tag: "agent-public";
}

export interface NoteHistoryEntry extends Identity {
  authorizedAtMs: number;
  state: "created" | "archived" | "changed" | "unverified";
}

export interface NoteHistory extends NoteOwner {
  status: "history";
  items: NoteHistoryEntry[];
  more: boolean;
}

const bad = /[<>@!~*|\[\]\x60\u0000-\u0009\u000b-\u001f\u007f-\u009f\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff\ud800-\udfff]|:\/\/|www\.|^\s*#/imu;
const utf8 = new TextEncoder();

export function noteTitle(title: unknown): title is string {
  return typeof title === "string" && !!title && title.length <= 256 && utf8.encode(title).length <= 256
    && title.trim() === title && !title.includes("\n") && !bad.test(title);
}

export function noteBody(body: unknown): body is string {
  return typeof body === "string" && body.length <= 16384 && !!body.trim()
    && utf8.encode(body).length <= 16384 && !bad.test(body);
}

async function send<T>(target: NoteOwner, owner: { type: string; [key: string]: unknown }, size: number) {
  const { generation, subscriptionId } = target;
  if (!generation || !subscriptionId) throw new Error();
  const result = await invoke<T & NoteOwner>("orchestration_note_session", { request: { generation, subscriptionId, owner } });
  if (!fields(result, size + 2) || result.generation !== generation || result.subscriptionId !== subscriptionId) throw new Error();
  return result;
}

function validEntry(row: NoteHistoryEntry) {
  return fields(row, 4) && uuid(row.operationId) && uuid(row.createdBy)
    && time(row.authorizedAtMs) && row.authorizedAtMs <= Date.now()
    && ["created", "archived", "changed", "unverified"].includes(row.state)
    && (row.operationId === row.createdBy || row.state === "archived" || row.state === "unverified");
}

export async function noteHistory(target: NoteOwner, cursor?: NoteHistoryEntry) {
  if (cursor && !validEntry(cursor)) throw new Error();
  const reply = await send<NoteHistory>(target, { type: "history", ...(cursor ? { after: cursor.operationId } : {}) }, 3);
  if (reply.status !== "history" || typeof reply.more !== "boolean" || !Array.isArray(reply.items)
    || reply.items.length > 10 || (reply.more && reply.items.length !== 10)) throw new Error();
  let prior = cursor;
  const seen = new Set<string>();
  for (const item of reply.items) {
    if (!validEntry(item) || seen.has(item.operationId) || (prior && (prior.authorizedAtMs < item.authorizedAtMs
      || (prior.authorizedAtMs === item.authorizedAtMs && prior.operationId <= item.operationId)))) throw new Error();
    seen.add(item.operationId);
    prior = item;
  }
  return reply;
}

function valid(target: NoteOwner, view: NoteReview) {
  const now = Date.now();
  return fields(view, 13) && view.status === "review" && view.generation === target.generation
    && view.subscriptionId === target.subscriptionId && noteTitle(view.title) && noteBody(view.body)
    && view.tag === "agent-public" && uuid(view.review) && uuid(view.operationId) && uuid(view.createdBy)
    && view.review !== view.operationId && view.review !== view.createdBy
    && time(view.expiresAtMs) && view.expiresAtMs > now && view.expiresAtMs <= now + 60000
    && (view.kind === "create" ? view.operationId === view.createdBy && view.noteId === null && view.originalAtMs === null
      : view.kind === "archive" && view.operationId !== view.createdBy && uuid(view.noteId)
        && view.originalAtMs !== null && time(view.originalAtMs) && view.originalAtMs <= view.expiresAtMs - 60000);
}

export async function reviewNewNote(target: NoteOwner, { title, body }: OwnerDraft) {
  if (!noteTitle(title) || !noteBody(body)) throw new Error();
  const reply = await send<NoteReview>(target, { type: "draft", title, body }, 11);
  if (!valid(target, reply) || reply.kind !== "create" || reply.title !== title || reply.body !== body) throw new Error();
  return reply;
}

export async function reviewArchive(target: NoteOwner, row: NoteHistoryEntry) {
  if (!validEntry(row) || row.state !== "created") throw new Error();
  const reply = await send<NoteReview>(target, { type: "reviewArchive", createdBy: row.operationId, confirmed: true }, 11);
  if (!valid(target, reply) || reply.kind !== "archive" || reply.createdBy !== row.operationId
    || reply.originalAtMs !== row.authorizedAtMs) throw new Error();
  return reply;
}

export async function applyOwnerNote(target: NoteOwner, view: NoteReview) {
  if (!valid(target, view)) throw new Error();
  const { review, operationId, createdBy } = view;
  const receipt = await send<OwnerReceipt>(target, {
    type: "apply", review, operationId, createdBy, confirmed: true, acknowledgePublic: true,
  }, 10);
  if (receipt.status !== (view.kind === "archive" ? "archived" : "created")
    || receipt.review !== review || receipt.operationId !== operationId || receipt.createdBy !== createdBy
    || receipt.tag !== "agent-public" || receipt.contentsOverwritten !== false || receipt.deleted !== false
    || receipt.localOnly !== true || !uuid(receipt.noteId) || (view.kind === "archive" && receipt.noteId !== view.noteId)
    || !time(receipt.authorizedAtMs) || receipt.authorizedAtMs < view.expiresAtMs - 60000
    || receipt.authorizedAtMs >= view.expiresAtMs || receipt.authorizedAtMs > Date.now()) throw new Error();
  return receipt;
}

export async function discardNote(target: NoteOwner, review: string) {
  if (!uuid(review)) throw new Error();
  const reply = await send<{ status: "dismissed"; review: string }>(target, { type: "dismiss", review }, 2);
  if (reply.status !== "dismissed" || reply.review !== review) throw new Error();
}
