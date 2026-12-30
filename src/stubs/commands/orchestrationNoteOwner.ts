import { clearNoteVersionExample, noteVersionExample } from "./orchestrationNoteVersions";
// Browser contract for this explicit disposable fixture only. Use the
// Notes preview's ordinary creator and archive action. Real permission,
// version and durable recovery evidence belongs to native Core.
import type { NoteHistoryEntry, NoteOwner, NoteReview } from "../../lib/orchestration/noteOwner";
import { invokeNotes, loadNoteTags, loadNotes, nowSecsStub, saveNoteTags } from "./notes";

type Entry = NoteHistoryEntry & { original?: string; id?: string };
interface Example {
  pending?: NoteReview;
  entries: Entry[];
}
const books = new WeakMap<object, Example>();
const publicTag = "agent-public";

function open(state: object) {
  let book = books.get(state);
  if (!book) {
    if (!loadNoteTags().some((tag) => tag.name === publicTag)) {
      const now = nowSecsStub();
      saveNoteTags([...loadNoteTags(), {
        name: publicTag, id: crypto.randomUUID(), color: null, created_at: now, updated_at: now,
      }]);
    }
    const entries: Entry[] = [];
    if (new URLSearchParams(location.search).get("history") === "1") {
      for (let i = 1; i <= 11; i++) {
        const operationId = crypto.randomUUID();
        entries.push({ operationId, createdBy: operationId, authorizedAtMs: Date.now() - i * 60000,
          state: i % 2 ? "changed" : "unverified" });
      }
    }
    book = { entries };
    books.set(state, book);
  }
  return book;
}

type Request = NoteOwner & { owner: {
  type: string; after?: string; title: string; body: string; confirmed?: boolean;
  review: string; createdBy: string; operationId: string; acknowledgePublic?: boolean;
} };

export async function noteOwnerFixture(args: Record<string, unknown>, state: { generation: string }) {
  const { generation, subscriptionId, owner } = args.request as Request;
  if (new URLSearchParams(location.search).get("fleetFixture") !== "note-owner" || !subscriptionId
    || state.generation !== generation || !owner || Object.keys(args.request as object).length !== 3) throw new Error();
  const binding = { generation, subscriptionId };
  const book = open(state);
  if (owner.type === "version" || owner.type === "versionHistory" || owner.type === "versionTimeline") {
    book.pending = undefined;
    return noteVersionExample(args, binding, book.entries, state);
  }
  if (["history", "draft", "reviewArchive"].includes(owner.type)) clearNoteVersionExample(state);
  const now = Date.now();
  const latest = (row?: Entry) => loadNotes().find((note) => note.id === row?.id);
  for (const row of book.entries) {
    if (row.state === "created" && JSON.stringify(latest(row)) !== row.original) row.state = "changed";
  }
  if (owner.type === "history") {
    book.pending = undefined;
    const start = owner.after ? book.entries.findIndex((item) => item.operationId === owner.after) + 1 : 0;
    if (owner.after && !start) throw new Error();
    const items = book.entries.slice(start, start + 10).map(({ operationId, createdBy, authorizedAtMs, state }) =>
      ({ operationId, createdBy, authorizedAtMs, state }));
    return { ...binding, status: "history", items, more: book.entries.length > start + items.length };
  }
  const target = book.entries.find((item) => item.operationId === owner.createdBy && item.state === "created");
  const note = latest(target);
  const rows = () => loadNoteTags().filter((tag) => tag.name === publicTag);
  const duplicate = (title: string) => loadNotes().some((n) => n.title.toLowerCase() === title.toLowerCase());
  if (owner.type === "draft" || owner.type === "reviewArchive") {
    book.pending = undefined;
    const create = owner.type === "draft";
    if (rows().length !== 1 || (create ? duplicate(owner.title) : !target || !owner.confirmed || !note)) throw new Error();
    const operationId = create && !book.entries.some((row) => row.id)
      ? "62bdf5cb-511d-439e-8135-8c31bb1c01f2" : crypto.randomUUID();
    book.pending = { ...binding, status: "review", kind: create ? "create" : "archive", review: crypto.randomUUID(),
      operationId, createdBy: create ? operationId : owner.createdBy, tag: publicTag, expiresAtMs: now + 60000,
      noteId: note?.id ?? null, originalAtMs: target?.authorizedAtMs ?? null,
      title: note?.title ?? owner.title, body: note?.body ?? owner.body };
    return { ...book.pending };
  }
  const view = book.pending;
  if (!view || view.subscriptionId !== subscriptionId || view.review !== owner.review) throw new Error();
  book.pending = undefined;
  if (owner.type === "dismiss") return { ...binding, status: "dismissed", review: view.review };
  if (owner.type !== "apply" || !owner.confirmed || !owner.acknowledgePublic || owner.operationId !== view.operationId
    || owner.createdBy !== view.createdBy || now >= view.expiresAtMs || rows().length !== 1) throw new Error();
  const create = view.kind === "create";
  if (create ? duplicate(view.title) : !target || !note || note.id !== view.noteId) throw new Error();
  const saved = create
    ? await invokeNotes<{ id: string }>("notes_create", { input: { title: view.title, body: view.body, tag_ids: [rows()[0].id] } })
    : await invokeNotes<{ id: string }>("notes_archive", { id: view.noteId, archived: true });
  if (target) target.state = "archived";
  const entry: Entry = { operationId: view.operationId, createdBy: view.createdBy, authorizedAtMs: now,
    id: saved.id, state: create ? "created" : "archived" };
  if (create) entry.original = JSON.stringify(latest(entry));
  book.entries.push(entry);
  book.entries.sort((a, b) => b.authorizedAtMs - a.authorizedAtMs || b.operationId.localeCompare(a.operationId));
  return { ...binding, status: entry.state, operationId: view.operationId, createdBy: view.createdBy, review: view.review,
    noteId: entry.id, localOnly: true, authorizedAtMs: now, contentsOverwritten: false, deleted: false, tag: publicTag };
}
