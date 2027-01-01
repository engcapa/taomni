import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { applyOwnerNote, noteBody, noteHistory, noteTitle, reviewNewNote, type NoteReview } from "../../../lib/orchestration/noteOwner";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useNotesContentStore as documents } from "../../../stores/notesContentStore";
import { useNotesTaskStore as tasks } from "../../../stores/notesTaskStore";
import { hasProtectedNoteDraft } from "../../../stores/notesContentRecovery";
import { NOTE_TAGS_STORAGE_KEY, NOTES_STORAGE_KEY, invokeNotes, loadNotes, loadNoteTags } from "../../../stubs/commands/notes";
import { noteOwnerFixture } from "../../../stubs/commands/orchestrationNoteOwner";
import { FleetNoteOwner } from "../FleetNoteOwner";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const initial = window.location.href;
const locale = getLocale();
const target = { generation: "g", subscriptionId: "sub" };
const title = "Public summary";
const body = "First paragraph\nLine two";
let state = { generation: "g" };
const prefix = "fleet-note-owner-";
const id = (name: string) => screen.getByTestId(prefix + name);
const query = (name: string) => screen.queryByTestId(prefix + name);
const see = (name: string) => screen.findByTestId(prefix + name);
const click = (name: string) => fireEvent.click(id(name));
const fill = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const operations = () => invoke.mock.calls.map(([, args]) => args.request.owner.type);
const keys = [NOTES_STORAGE_KEY, NOTE_TAGS_STORAGE_KEY, "taomni.notes.drafts.v1", "taomni.notes.drafts.v1.floating"];
const respond = (cmd: string, args: Record<string, unknown>) => {
  expect(cmd).toBe("orchestration_note_session");
  return noteOwnerFixture(args, state);
};

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=note-owner");
  setLocale("en");
  state = { generation: "g" };
  fleet.setState({ ...fleet.getInitialState(), connected: true, loading: false, windowLabel: "main",
    ...target, capabilities: ["notes.ownerWrite"] }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked", requiresUnlock: false }, true);
  documents.setState(documents.getInitialState(), true);
  tasks.setState(tasks.getInitialState(), true);
  for (const key of keys) localStorage.removeItem(key);
  invoke.mockReset().mockImplementation(respond);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.history.replaceState({}, "", initial);
  setLocale(locale);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  documents.setState(documents.getInitialState(), true);
  tasks.setState(tasks.getInitialState(), true);
  for (const key of keys) localStorage.removeItem(key);
});

function open() {
  render(<FleetNoteOwner />);
  id("open").focus();
  click("open");
  expect(id("title")).toHaveFocus();
}
function enter() {
  fill("title", title);
  fill("body", body);
}
async function review() {
  enter();
  click("review");
  await see("preview");
  expect(id("cancel")).toHaveFocus();
  expect(id("confirm")).toBeDisabled();
}
async function create() {
  await review();
  click("consent");
  click("confirm");
  await see("receipt");
  return loadNotes()[0];
}
async function select() {
  click("history");
  const choose = await see("choice") as HTMLSelectElement;
  expect(choose).toHaveFocus();
  expect(id("read")).toBeDisabled();
  fill("choice", choose.options[1].value);
  expect(id("consent")).not.toBeChecked();
  click("consent");
  click("read");
}

it("creates a separate public note and archives only that version after two independent owner decisions", async () => {
  const original = await invokeNotes<{ id: string }>("notes_create", { input: { title: "Existing", body: "Private draft" } });
  const before = loadNotes()[0];
  documents.getState().edit({ id: original.id, title: before.title, body: before.body }, { body: "Unsent changes" });
  const previous = localStorage.getItem(keys[2]);
  open();
  expect(id("scope")).toHaveTextContent("back up Notes");
  expect(id("scope")).toHaveTextContent("agent-public");
  const saved = await create();
  expect(id("receipt")).toHaveTextContent("Created in Notes");
  expect(saved).toMatchObject({ title, body, source_uri: null, archived_at: null, steps: [] });
  expect(saved.tag_ids).toEqual([loadNoteTags()[0].id]);
  expect(loadNoteTags()[0].name).toBe("agent-public");
  expect(loadNotes()[1]).toEqual(before);
  await select();
  expect(await see("preview")).toHaveTextContent("Archive this exact note");
  expect(id("preview")).toHaveTextContent(title);
  expect(id("preview")).toHaveTextContent("Line two");
  expect(id("consent")).not.toBeChecked();
  expect(id("confirm")).toBeDisabled();
  click("consent");
  click("confirm");
  expect(await see("receipt")).toHaveTextContent("Archived in Notes");
  const archived = loadNotes()[0];
  expect(archived).toMatchObject({ id: saved.id, title, body });
  expect(archived.archived_at).toBeGreaterThan(0);
  expect(loadNotes()[1]).toEqual(before);
  expect(localStorage.getItem(keys[2])).toBe(previous);
  expect(documents.getState().documents[original.id]).toMatchObject({ dirty: true, body: "Unsent changes" });
  click("history");
  expect(await see("rows")).toHaveTextContent("Archived once");
  expect(id("rows")).not.toHaveTextContent(title);
  expect((id("choice") as HTMLSelectElement).options).toHaveLength(1);
  expect(operations()).toEqual(["draft", "apply", "history", "reviewArchive", "apply", "history"]);
  const calls = invoke.mock.calls.map(([, args]) => args.request);
  for (const req of calls) expect(Object.keys(req).sort()).toEqual(["generation", "owner", "subscriptionId"]);
  for (const req of calls.slice(1)) {
    expect(JSON.stringify(req)).not.toContain(title);
    expect(JSON.stringify(req)).not.toContain(saved.id);
  }
  fireEvent.keyDown(id("cancel"), { key: "Escape" });
  expect(query("modal")).toBeNull();
  expect(id("open")).toHaveFocus();
});

it("allows preview only on intentional Enter or modified Enter and cancels without persisting draft text", async () => {
  open();
  click("review");
  expect(id("error")).toBeVisible();
  expect(id("title")).toHaveAttribute("aria-invalid", "true");
  enter();
  for (const flags of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { shiftKey: true }]) {
    fireEvent.keyDown(id("title"), { key: "Enter", ...flags });
    fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true, ...flags });
  }
  fireEvent.keyDown(id("body"), { key: "Enter" });
  fireEvent.keyDown(id("body"), { key: "Escape", isComposing: true });
  expect(operations()).toEqual([]);
  fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true });
  expect(await see("preview")).toHaveTextContent(title);
  click("consent");
  click("back");
  await waitFor(() => expect(id("title")).toHaveFocus());
  expect(id("body")).toHaveValue(body);
  fireEvent.keyDown(id("title"), { key: "Enter" });
  await see("preview");
  expect(id("consent")).not.toBeChecked();
  click("cancel");
  expect(operations()).toEqual(["draft", "dismiss", "draft", "dismiss"]);
  expect(loadNotes()).toEqual([]);
  expect(localStorage.getItem(keys[2])).toBeNull();
  expect(id("open")).toHaveFocus();
});

it("rejects unsuitable text locally and does not recreate an existing or archived title", async () => {
  for (const input of ["", " leading", "trailing ", "two\nlines", "中".repeat(86), "www.example.org"]) {
    expect(noteTitle(input)).toBe(false);
  }
  for (const input of ["", " ", "a".repeat(16385), "<img>", "a\u202eb", "[link]", "https://invalid", "name@site"]) {
    expect(noteBody(input)).toBe(false);
  }
  expect(noteTitle("中".repeat(85))).toBe(true);
  expect(noteBody("a".repeat(16384))).toBe(true);
  open();
  const saved = await create();
  await invokeNotes("notes_archive", { id: saved.id, archived: true });
  click("new");
  enter();
  click("review");
  expect(await see("error")).toHaveTextContent("Review unavailable");
  expect(query("confirm")).toBeNull();
  expect(loadNotes()).toHaveLength(1);
});

it("keeps a recovered floating draft and refuses any malformed recovery store on archive", async () => {
  open();
  const saved = await create();
  const otherWindow = JSON.stringify({ [saved.id]: { body: "Unsaved" } });
  localStorage.setItem(keys[3], otherWindow);
  await select();
  expect(await see("error")).toHaveTextContent("unsaved or unresolved");
  expect(query("confirm")).toBeNull();
  expect(localStorage.getItem(keys[3])).toBe(otherWindow);
  localStorage.setItem(keys[3], "{bad");
  expect(hasProtectedNoteDraft(saved.id)).toBe(true);
  expect(loadNotes()[0].archived_at).toBeNull();
  expect(operations().filter((s) => s === "apply")).toHaveLength(1);
});

it("withdraws an archive while an editor starts typing and keeps that draft even after the review closes", async () => {
  open();
  const note = await create();
  await select();
  await see("preview");
  click("consent");
  act(() => documents.getState().edit(note, { body: "Pending change" }));
  expect(await see("error")).toHaveTextContent("unsaved or unresolved");
  expect(query("confirm")).toBeNull();
  click("cancel");
  expect(documents.getState().documents[note.id].body).toBe("Pending change");
  expect(loadNotes()[0]).toMatchObject({ body, archived_at: null });
  expect(operations().at(-1)).toBe("dismiss");
});

it("checks task writes at review and recovery storage again immediately before archive", async () => {
  open();
  const note = await create();
  await select();
  await see("preview");
  act(() => tasks.setState({ pending: { [note.id]: 1 } }));
  expect(await see("error")).toHaveTextContent("unsaved or unresolved");
  act(() => tasks.setState({ pending: {} }));
  click("consent");
  click("read");
  await see("preview");
  click("consent");
  localStorage.setItem(keys[2], JSON.stringify({ [note.id]: { body: "Pending after review" } }));
  click("confirm");
  expect(await see("error")).toHaveTextContent("unsaved or unresolved");
  expect(loadNotes()[0].archived_at).toBeNull();
});

it("expires the review and clears the one-time approval before another draft", async () => {
  open();
  await review();
  click("consent");
  // Reopen with a bounded deadline to exercise the actual timer.
  click("back");
  await waitFor(() => expect(id("title")).toHaveFocus());
  invoke.mockImplementationOnce(async (cmd, args) => ({ ...await respond(cmd, args), expiresAtMs: Date.now() + 100 }));
  click("review");
  await see("preview");
  expect(id("confirm")).toBeDisabled();
  expect(await see("error")).toHaveTextContent("expired");
  expect(query("confirm")).toBeNull();
  expect(loadNotes()).toEqual([]);
});

it("requires a live owner capability and discards late responses after subscription and Vault changes", async () => {
  open();
  await review();
  act(() => fleet.setState({ subscriptionId: "other" }));
  expect(query("preview")).toBeNull();
  expect(operations().at(-1)).toBe("dismiss");
  click("open");
  await review();
  act(() => vault.setState({ transitionPending: true }));
  expect(query("modal")).toBeNull();
  expect(query("open")).toBeNull();
  act(() => {
    vault.setState({ transitionPending: false, securityEpoch: 3 });
    fleet.setState({ capabilities: ["notes.write", "notes.read"] });
  });
  expect(query("open")).toBeNull();
  act(() => fleet.setState({ capabilities: ["notes.ownerWrite"] }));
  click("open");
  let release!: (data: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { release = resolve; }));
  enter();
  click("review");
  const args = invoke.mock.calls.at(-1)?.[1];
  act(() => fleet.setState({ connected: false }));
  await act(async () => { release(await respond("orchestration_note_session", args)); });
  expect(query("modal")).toBeNull();
  expect(loadNotes()).toEqual([]);
});

it.each(["create", "archive"])("R2206 clears the approved %s and its draft on a transient loss of authority", async (kind) => {
  open();
  if (kind === "archive") {
    await create();
    await select();
    await see("preview");
  } else await review();
  click("consent");
  const confirm = id("confirm");
  expect(confirm).toBeEnabled();
  invoke.mockClear();
  await act(async () => {
    fleet.setState({ capabilities: ["notes.ownerVersion"] });
    fleet.setState({ capabilities: ["notes.ownerWrite"] });
    fireEvent.click(confirm);
  });
  expect(operations()).toEqual(["dismiss"]);
  expect(query("modal")).toBeNull();
  expect(document.body).not.toHaveTextContent(title);
  if (kind === "archive") expect(loadNotes()[0]).toMatchObject({ title, body, archived_at: null });
  else expect(loadNotes()).toEqual([]);
  click("open");
  expect(id("title")).toHaveValue("");
  expect(id("body")).toHaveValue("");
  expect(query("confirm")).toBeNull();
});

it("R2206 keeps the current draft while unrelated version capabilities change", () => {
  open();
  enter();
  act(() => fleet.setState({ capabilities: ["notes.ownerWrite", "notes.ownerVersion"] }));
  expect(id("title")).toHaveValue(title);
  expect(id("body")).toHaveValue(body);
  expect(operations()).toEqual([]);
});

it("requires verified scope, time, identity and projection before confirmation or release", async () => {
  const draft = { title, body };
  const view = await reviewNewNote(target, draft);
  const invalid = [{ generation: "other" }, { subscriptionId: "other" }, { extra: body }, { title: "different" },
    { tag: "other" }, { noteId: crypto.randomUUID() }, { expiresAtMs: 1 }, { createdBy: crypto.randomUUID() }];
  for (const patch of invalid) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(reviewNewNote(target, draft)).rejects.toThrow();
  }
  const reply = await applyOwnerNote(target, view);
  for (const patch of [{ review: crypto.randomUUID() }, { noteId: "a" }, { contentsOverwritten: true }, { deleted: true },
    { localOnly: false }, { operationId: crypto.randomUUID() }, { createdBy: "other" }, { status: "archived" }, { body }]) {
    invoke.mockResolvedValueOnce({ ...reply, ...patch });
    await expect(applyOwnerNote(target, view)).rejects.toThrow();
  }
  const row = (await noteHistory(target)).items[0];
  invoke.mockResolvedValueOnce({ ...target, status: "history", more: false, items: [row, row] });
  await expect(noteHistory(target)).rejects.toThrow();
  await expect(applyOwnerNote(target, { ...view, noteId: "bad" } as NoteReview)).rejects.toThrow();
});

it("recovers a missing create reply from paired history without an automatic retry", async () => {
  open();
  await review();
  invoke.mockImplementationOnce(async (cmd, args) => {
    await respond(cmd, args);
    throw new Error("interrupted");
  });
  click("consent");
  click("confirm");
  expect(await see("uncertain")).toHaveTextContent("Result unknown");
  expect(loadNotes()).toHaveLength(1);
  expect(query("new")).toBeNull();
  expect(query("confirm")).toBeNull();
  click("history");
  expect(await see("rows")).toHaveTextContent("Created and unchanged");
  expect(query("uncertain")).toBeNull();
  expect(operations()).toEqual(["draft", "apply", "history"]);
});

it("keeps changed and unverified rows protected across pages", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=note-owner&history=1");
  open();
  click("history");
  expect(await see("rows")).toHaveTextContent("Approval only");
  expect(id("rows")).toHaveTextContent("Changed since creation");
  expect(id("read")).toBeDisabled();
  click("next");
  await waitFor(() => expect(query("next")).toBeNull());
  expect((id("choice") as HTMLSelectElement).options).toHaveLength(1);
  expect(id("read")).toBeDisabled();
  expect(operations()).toEqual(["history", "history"]);
});

it("keeps an independently recovered cache intact when the main editor has not adopted it", async () => {
  const recovered = JSON.stringify({ prior: { title: "Independent", body: "Waiting", saved: { title: "Independent", body: "Old" } } });
  localStorage.setItem(keys[2], recovered);
  open();
  enter();
  click("review");
  expect(await see("error")).toHaveTextContent("unsaved or unresolved");
  expect(query("confirm")).toBeNull();
  expect(localStorage.getItem(keys[2])).toBe(recovered);
  expect(loadNotes()).toEqual([]);
});
