import { liveRecord, readDatabaseHistory, type DatabaseRecord } from "./databaseSession";
import { noteRead, noteSearch, type NoteAction } from "./localPlan";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_note_session");
const utf8 = new TextEncoder();

export const noteStates = {
  reading: "orchestration.notesReading",
  ready: "orchestration.dbReady",
  consumed: "orchestration.dbConsumed",
  cancelling: "orchestration.notesCancelling",
  cancelled: "orchestration.notesCancelled",
  revoked: "orchestration.dbRevoked",
  expired: "orchestration.dbExpired",
  interrupted: "orchestration.notesInterrupted",
  failed: "orchestration.notesFailed",
} as const;

export type NoteRecord = DatabaseRecord & { state: keyof typeof noteStates };
export interface NoteReview {
  review: string;
  expiresAtMs: number;
  target: { action: typeof noteSearch; titles: string[] } | { action: typeof noteRead; title: string; body: string };
}

function plain(value: unknown, max: number): value is string {
  return typeof value === "string" && !!value.trim() && value.length <= max
    && utf8.encode(value).length <= max && !value.includes("://")
    && !/[\u0000-\u0008\u000b-\u001f\u007f-\u009f<>\u200b-\u200d\u202a-\u202e\u2066-\u2069\ufeff\ud800-\udfff]/u.test(value);
}

export function validNoteQuery(query: unknown): query is string {
  return plain(query, 256) && query.trim() === query && !/[\n\t]/.test(query);
}

function projection(target: NoteReview["target"], query: string, action: NoteAction) {
  if (!target || target.action !== action) return false;
  if (target.action === noteRead) {
    return fields(target, 3) && target.title === query && plain(target.body, 16 * 1024);
  }
  if (action !== noteSearch || !fields(target, 2) || !Array.isArray(target.titles)
    || target.titles.length < 1 || target.titles.length > 8) return false;
  return target.titles.every((name) => validNoteQuery(name) && name.includes(query))
    && new Set(target.titles).size === target.titles.length;
}

export async function previewNotes(binding: OperationBinding, action: NoteAction, query: string): Promise<NoteReview> {
  if (!binding.dispatchId || !validNoteQuery(query)) throw new Error();
  const reply = await api.request<NoteReview & { status: string }>(binding, { type: "selectNotes", query }, 4);
  if (reply.status !== "review" || !uuid(reply.review) || !time(reply.expiresAtMs)
    || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 60000
    || !projection(reply.target, query, action)) throw new Error();
  return { review: reply.review, target: reply.target, expiresAtMs: reply.expiresAtMs };
}

export async function noteHistory(binding: OperationBinding) {
  const rows = await readDatabaseHistory(binding, api.request);
  if (!rows.every((item): item is NoteRecord => Object.hasOwn(noteStates, item.state))) throw new Error();
  return rows;
}

export const liveNote = liveRecord;
export const revokeNote = api.cancel;

export function decideNote(binding: OperationBinding, offer: NoteReview, share: boolean) {
  if (!binding.dispatchId || offer.expiresAtMs <= Date.now()) throw new Error();
  return api.decide(binding, offer.review, share, false, share ? "notes" : undefined);
}
