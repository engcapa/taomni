// Disposable browser examples only. This path deliberately has no link to
// the native receipt, version guards, file identity or live ACL proof.
import type { NoteHistoryEntry, NoteOwner } from "../../lib/orchestration/noteOwner";
import type { VersionMode, VersionRow, VersionView } from "../../lib/orchestration/noteVersion";
import { projectedHistory, projectedTimeline, retainedSelection, sameSelection, sameRetention, type PreviousBody, type Retention } from "../../lib/orchestration/noteRetention";
import { invokeNotes, loadNotes } from "./notes";

type Creation = NoteHistoryEntry & { original?: string; id?: string };
type Copy = PreviousBody & { body: string };
type Entry = VersionRow & { identity?: string; snapshot?: string; copies?: Copy[]; later?: Copy[]; multiple?: boolean; timeline?: boolean };
interface Book {
  rows: Entry[];
  sequence: number;
  pending?: VersionView;
  interrupted?: boolean;
}

type Request = {
  type: string; versionId: string; createdBy: string; mode: VersionMode; confirmed: boolean;
  review: string; operationId: string; body: string; acknowledgePublic: boolean;
  selected?: VersionView["selected"];
  acknowledgeHistory: boolean; editorIdle: boolean; after?: string;
};

const books = new WeakMap<object, Book>();
const one = "02027b41-f54a-4cd5-98d1-dbc44f7321c1";
const two = "247bfbb5-389a-49c5-a658-365fc417fe82";

export function clearNoteVersionExample(state: object) {
  const existing = books.get(state);
  if (existing) existing.pending = undefined;
}

export async function noteVersionExample(args: Record<string, unknown>, target: NoteOwner, created: Creation[], state: object) {
  const params = new URLSearchParams(location.search);
  if (params.get("fleetFixture") !== "note-owner" || params.get("versions") !== "1") throw new Error();
  const { version: v, type, reviewed, acknowledgeRedo } = (args.request as {
    owner: { version: Request; type: string; reviewed?: Retention; acknowledgeRedo?: boolean };
  }).owner;
  const timeline = type === "versionTimeline";
  const multiple = timeline || type === "versionHistory";
  if ((timeline && params.get("versionRedo") !== "1")
    || (v.mode === "redo" && !timeline)
    || (timeline && v.type === "commit" ? acknowledgeRedo !== true : acknowledgeRedo !== undefined)) throw new Error();
  if ((multiple && params.get("versionHistory") !== "1") || (reviewed && (!multiple || v.type !== "commit"))) {
    throw new Error();
  }
  const book: Book = books.get(state) ?? { rows: [], sequence: 0 };
  books.set(state, book);
  const now = Date.now();
  const notes = loadNotes();
  for (const root of created) {
    if (book.rows.some((entry) => entry.versionId === root.operationId)) continue;
    book.rows.push({ versionId: root.operationId, createdBy: root.createdBy, kind: root.operationId === root.createdBy ? "create" : "archive",
      state: root.state === "created" ? "reviewable" : "retired", authorizedAtMs: root.authorizedAtMs,
      identity: root.id, snapshot: root.original });
  }
  for (const entry of book.rows) {
    if (entry.state === "reviewable" && (!entry.identity || entry.snapshot !== JSON.stringify(notes.find((n) => n.id === entry.identity)))) {
      entry.state = "retired";
      entry.copies = undefined;
      entry.later = undefined;
      entry.snapshot = undefined;
    }
  }
  book.rows.sort((a, b) => b.authorizedAtMs - a.authorizedAtMs || b.versionId.localeCompare(a.versionId));
  const prior = book.pending;
  if (v.type !== "history" && v.type !== "read" && (!prior || !!prior.retention !== multiple || !!prior.retention?.redo !== timeline
    || target.subscriptionId !== prior.subscriptionId || target.generation !== prior.generation || prior.review !== v.review)) {
    throw new Error();
  }
  book.pending = undefined;
  if (v.type === "history") {
    const rows = book.rows.filter((entry) => timeline || !entry.timeline);
    const start = v.after ? rows.findIndex((e) => e.versionId === v.after) + 1 : 0;
    if (v.after && !start) throw new Error();
    const items = rows.slice(start, start + 10).map((entry) => {
      const { versionId, createdBy, authorizedAtMs, kind } = entry;
      const state = !multiple && entry.multiple && entry.state === "reviewable" ? "unverified" : entry.state;
      return { versionId, createdBy, authorizedAtMs, state, kind,
        ...(timeline ? { redoDepth: state === "reviewable" ? entry.later?.length ?? 0 : 0 } : {}),
        ...(multiple ? { undoDepth: state === "reviewable" ? entry.copies?.length ?? 0 : 0 } : {}) };
    });
    return { ...target, status: "versions", more: rows.length > start + items.length, items };
  }
  if (v.type === "dismiss" && prior?.review === v.review) return { ...target, status: "dismissed", review: v.review };
  const base = book.rows.find((entry) => entry.state === "reviewable" && entry.versionId === v.versionId);
  const note = notes.find((n) => n.id === base?.identity);
  if (!base || !note || (!multiple && base.multiple) || (!timeline && base.timeline)) throw new Error();
  const copies = base.copies ?? [];
  const later = base.later ?? [];
  const metadata = (rows: Copy[]) => rows.map(({ versionId, authorizedAtMs, bytes }) => ({ versionId, authorizedAtMs, bytes }));
  const mode = v.type === "preview" || v.type === "previewRetained" ? "update" : v.mode;
  const retention = timeline ? projectedTimeline(mode, note.body, metadata(copies), metadata(later))
    : multiple ? projectedHistory(mode === "undo" ? mode : "update", note.body, metadata(copies)) : undefined;
  if (v.type === "read") {
    if (!v.confirmed || v.createdBy !== base.createdBy || (v.mode === "undo" && !copies.length)
      || (v.mode === "redo" && !later.length)) throw new Error();
    const first = v.mode === "update" ? one : two;
    const operationId = multiple ? "76b36eb0-7081-4e5b-9384-" + String(++book.sequence).padStart(12, "0")
      : book.rows.some((e) => e.versionId === first) ? crypto.randomUUID() : first;
    book.pending = {
      ...target, status: v.mode === "update" ? "source" : "review", versionId: v.versionId, mode: v.mode,
      createdBy: v.createdBy, authorizedAtMs: base.authorizedAtMs, review: crypto.randomUUID(), operationId,
      expiresAtMs: now + 60_000, noteId: note.id, title: note.title, before: note.body,
      after: v.mode === "update" ? null : (v.mode === "undo" ? copies : later)[0]?.body ?? null,
      hasPrevious: copies.length > 0, tag: "agent-public", ...(timeline ? { hasNext: later.length > 0 } : {}),
      ...(retention ? { retention } : {}),
    };
    return structuredClone(book.pending);
  }
  if (!prior || prior.review !== v.review || prior.versionId !== v.versionId || prior.expiresAtMs <= now
    || prior.generation !== target.generation || prior.subscriptionId !== target.subscriptionId) throw new Error();
  if (v.type === "preview" && prior.status === "source" && v.body && v.body !== prior.before) {
    book.pending = { ...prior, review: crypto.randomUUID(), status: "review", after: v.body };
    return structuredClone(book.pending);
  }
  if (v.type === "previewRetained" && prior.status === "source" && v.selected) {
    const { side, index } = v.selected;
    const row = (side === "undo" ? copies : later)[index];
    if (!timeline || params.get("versionRetained") !== "1" || v.confirmed !== true || v.createdBy !== base.createdBy
      || Object.hasOwn(v, "body") || !row || row.body === prior.before || !sameRetention(prior.retention, retention)
      || !sameSelection(v.selected, retainedSelection(retention, side, index))) throw new Error();
    book.pending = { ...prior, review: crypto.randomUUID(), status: "review", after: row.body, selected: v.selected };
    return structuredClone(book.pending);
  }
  if (v.type !== "commit" || !sameSelection(prior.selected, v.selected) || !v.confirmed || !v.acknowledgePublic || !v.acknowledgeHistory || !v.editorIdle
    || prior.mode !== v.mode || prior.operationId !== v.operationId || prior.createdBy !== v.createdBy
    || prior.status !== "review" || !prior.after || !sameRetention(prior.retention, reviewed)
    || !sameRetention(prior.retention, retention)) throw new Error();
  const currentCopy = {
    versionId: base.versionId, authorizedAtMs: base.authorizedAtMs,
    bytes: new TextEncoder().encode(prior.before).length, body: prior.before,
  };
  const next = v.mode === "undo" ? copies.slice(1) : [currentCopy, ...copies];
  const forward = v.mode === "update" ? [] : v.mode === "undo" ? [currentCopy, ...later] : later.slice(1);
  await invokeNotes("notes_save_content", { id: note.id, title: note.title, body: prior.after,
    expectedTitle: note.title, expectedBody: prior.before });
  const root = created.find((entry) => entry.operationId === base.createdBy);
  if (root?.state === "created") root.state = "changed";
  base.state = "unverified";
  base.copies = undefined;
  base.later = undefined;
  base.snapshot = undefined;
  const current = loadNotes().find((n) => n.id === note.id);
  if (current?.body !== prior.after) throw new Error();
  book.rows.push({ versionId: v.operationId, authorizedAtMs: now, kind: v.mode, state: "reviewable",
    createdBy: base.createdBy, identity: note.id, snapshot: JSON.stringify(current),
    multiple, timeline, later: timeline ? forward.slice(0, retention?.redo?.nextCount ?? 0) : undefined,
    copies: next.slice(0, retention?.nextCount ?? (v.mode === "update" ? 1 : 0)) });
  if (params.get("lostReceipt") === "1" && !book.interrupted) {
    book.interrupted = true;
    throw new Error();
  }
  return { ...target, status: v.mode === "update" ? "updated" : v.mode === "redo" ? "redone" : "restored", operationId: v.operationId, versionId: v.versionId,
    mode: v.mode, createdBy: v.createdBy, review: prior.review, noteId: note.id, authorizedAtMs: now,
    ...(retention ? { retention } : {}), ...(timeline ? { nextKept: v.mode === "undo" } : {}),
    ...(prior.selected && { selected: prior.selected }),
    previousKept: v.mode !== "undo", localOnly: true, tag: "agent-public", titleChanged: false, deleted: false };
}
