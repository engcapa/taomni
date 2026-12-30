// Disposable browser examples only. This path deliberately has no link to
// the native receipt, version guards, file identity or live ACL proof.
import type { NoteHistoryEntry, NoteOwner } from "../../lib/orchestration/noteOwner";
import type { VersionMode, VersionRow, VersionView } from "../../lib/orchestration/noteVersion";
import { invokeNotes, loadNotes } from "./notes";

type Creation = NoteHistoryEntry & { original?: string; id?: string };
type Entry = VersionRow & { identity?: string; snapshot?: string; previous?: string };
interface Book {
  rows: Entry[];
  pending?: VersionView;
  interrupted?: boolean;
}

type Request = {
  type: string; versionId: string; createdBy: string; mode: VersionMode; confirmed: boolean;
  review: string; operationId: string; body: string; acknowledgePublic: boolean;
  acknowledgeHistory: boolean; editorIdle: boolean; after?: string;
};

const books = new WeakMap<object, Book>();
const one = "02027b41-f54a-4cd5-98d1-dbc44f7321c1";
const two = "247bfbb5-389a-49c5-a658-365fc417fe82";

export async function noteVersionExample(args: Record<string, unknown>, target: NoteOwner, created: Creation[], state: object) {
  const params = new URLSearchParams(location.search);
  if (params.get("fleetFixture") !== "note-owner" || params.get("versions") !== "1") throw new Error();
  const { version: v } = (args.request as { owner: { version: Request } }).owner;
  const book: Book = books.get(state) ?? { rows: [] };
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
      entry.previous = undefined;
    }
  }
  book.rows.sort((a, b) => b.authorizedAtMs - a.authorizedAtMs || b.versionId.localeCompare(a.versionId));
  const prior = book.pending;
  book.pending = undefined;
  if (v.type === "history") {
    const start = v.after ? book.rows.findIndex((e) => e.versionId === v.after) + 1 : 0;
    if (v.after && !start) throw new Error();
    const items = book.rows.slice(start, start + 10).map(({ versionId, createdBy, authorizedAtMs, state, kind }) =>
      ({ versionId, createdBy, authorizedAtMs, state, kind }));
    return { ...target, status: "versions", more: book.rows.length > start + items.length, items };
  }
  if (v.type === "dismiss" && prior?.review === v.review) return { ...target, status: "dismissed", review: v.review };
  const base = book.rows.find((entry) => entry.state === "reviewable" && entry.versionId === v.versionId);
  const note = notes.find((n) => n.id === base?.identity);
  if (!base || !note) throw new Error();
  if (v.type === "read") {
    if (!v.confirmed || v.createdBy !== base.createdBy || (v.mode === "undo" && !base.previous)) throw new Error();
    const first = v.mode === "update" ? one : two;
    const operationId = book.rows.some((e) => e.versionId === first) ? crypto.randomUUID() : first;
    book.pending = {
      ...target, status: v.mode === "update" ? "source" : "review", versionId: v.versionId, mode: v.mode,
      createdBy: v.createdBy, authorizedAtMs: base.authorizedAtMs, review: crypto.randomUUID(), operationId,
      expiresAtMs: now + 60_000, noteId: note.id, title: note.title, before: note.body,
      after: v.mode === "update" ? null : base.previous ?? null, hasPrevious: !!base.previous, tag: "agent-public",
    };
    return { ...book.pending };
  }
  if (!prior || prior.review !== v.review || prior.versionId !== v.versionId || prior.expiresAtMs <= now
    || prior.generation !== target.generation || prior.subscriptionId !== target.subscriptionId) throw new Error();
  if (v.type === "preview" && prior.status === "source" && v.body && v.body !== prior.before) {
    book.pending = { ...prior, review: crypto.randomUUID(), status: "review", after: v.body };
    return { ...book.pending };
  }
  if (v.type !== "commit" || !v.confirmed || !v.acknowledgePublic || !v.acknowledgeHistory || !v.editorIdle
    || prior.mode !== v.mode || prior.operationId !== v.operationId || prior.createdBy !== v.createdBy
    || prior.status !== "review" || !prior.after) throw new Error();
  await invokeNotes("notes_save_content", { id: note.id, title: note.title, body: prior.after,
    expectedTitle: note.title, expectedBody: prior.before });
  base.state = "unverified";
  base.previous = undefined;
  const current = loadNotes().find((n) => n.id === note.id);
  if (current?.body !== prior.after) throw new Error();
  book.rows.push({ versionId: v.operationId, authorizedAtMs: now, kind: v.mode, state: "reviewable",
    createdBy: base.createdBy, identity: note.id, snapshot: JSON.stringify(current),
    previous: v.mode === "update" ? note.body : undefined });
  if (params.get("lostReceipt") === "1" && !book.interrupted) {
    book.interrupted = true;
    throw new Error();
  }
  return { ...target, status: v.mode === "update" ? "updated" : "restored", operationId: v.operationId, versionId: v.versionId,
    mode: v.mode, createdBy: v.createdBy, review: prior.review, noteId: note.id, authorizedAtMs: now,
    previousKept: v.mode === "update", localOnly: true, tag: "agent-public", titleChanged: false, deleted: false };
}
