import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { applyOwnerNote, reviewNewNote } from "../../../lib/orchestration/noteOwner";
import {
  applyVersion, noteVersions, openVersion, previewVersion,
} from "../../../lib/orchestration/noteVersion";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useNotesContentStore as documents } from "../../../stores/notesContentStore";
import { useNotesTaskStore as tasks } from "../../../stores/notesTaskStore";
import { enterNotesEditor } from "../../../stores/notesEditorOwnership";
import { NOTE_TAGS_STORAGE_KEY, NOTES_STORAGE_KEY, invokeNotes, loadNotes } from "../../../stubs/commands/notes";
import { noteOwnerFixture } from "../../../stubs/commands/orchestrationNoteOwner";
import { FleetNoteVersions } from "../FleetNoteVersions";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const initial = window.location.href;
const locale = getLocale();
const target = { generation: "g", subscriptionId: "sub" };
const title = "Public summary";
const body = "First public paragraph\nLine two";
const proposal = "A revised public paragraph";
const path = "/?fleetFixture=note-owner&versions=1";
let state = { generation: "g" };
const prefix = "fleet-note-version-";
const id = (name: string) => screen.getByTestId(prefix + name);
const query = (name: string) => screen.queryByTestId(prefix + name);
const see = (name: string) => screen.findByTestId(prefix + name);
const click = (name: string) => fireEvent.click(id(name));
const fill = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const operations = () => invoke.mock.calls.map(([, args]) => args.request.owner.version.type);
const keys = [NOTES_STORAGE_KEY, NOTE_TAGS_STORAGE_KEY, "taomni.notes.drafts.v1", "taomni.notes.drafts.v1.floating"];
const respond = (cmd: string, args: Record<string, unknown>) => {
  if (cmd === "notes_get") return invokeNotes(cmd, args);
  expect(cmd).toBe("orchestration_note_session");
  return noteOwnerFixture(args, state);
};

beforeEach(() => {
  window.history.replaceState({}, "", path);
  setLocale("en");
  state = { generation: "g" };
  fleet.setState({ ...fleet.getInitialState(), connected: true, loading: false, windowLabel: "main",
    ...target, capabilities: ["notes.ownerVersion", "notes.ownerWrite"] }, true);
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

async function create() {
  const result = await applyOwnerNote(target, await reviewNewNote(target, { title, body }));
  invoke.mockClear();
  return result;
}
function open() {
  render(<FleetNoteVersions />);
  id("open").focus();
  click("open");
  expect(id("history")).toHaveFocus();
}
async function choose() {
  click("history");
  const menu = await see("choice") as HTMLSelectElement;
  expect(menu).toHaveFocus();
  expect(id("edit")).toBeDisabled();
  fill("choice", menu.options[1].value);
  expect(id("read")).not.toBeChecked();
  click("read");
}
async function draft() {
  await choose();
  expect(id("undo")).toBeDisabled();
  click("edit");
  expect(await see("body")).toHaveValue(body);
  expect(id("body")).toHaveFocus();
}
async function preview() {
  await draft();
  fill("body", proposal);
  click("preview");
  expect(await see("proposed")).toHaveTextContent(proposal);
  expect(id("close")).toHaveFocus();
  expect(id("apply")).toBeDisabled();
}
function approve() {
  click("public");
  expect(id("apply")).toBeDisabled();
  click("backup");
  expect(id("apply")).toBeEnabled();
  click("apply");
}

it("updates one original public body and restores only the immediate predecessor after a separate review", async () => {
  await invokeNotes("notes_create", { input: { title: "Other", body: "Ordinary text" } });
  const original = await create();
  open();
  expect(id("scope")).toHaveTextContent("agent-public");
  await preview();
  expect(id("original")).toHaveTextContent(title);
  expect(id("original")).toHaveTextContent(original.operationId);
  expect(loadNotes().find((n) => n.id === original.noteId)?.body).toBe(body);
  approve();
  expect(await see("receipt")).toHaveTextContent("Body updated");
  expect(loadNotes().find((n) => n.id === original.noteId)?.body).toBe(proposal);
  expect(loadNotes().find((n) => n.title === "Other")?.body).toBe("Ordinary text");
  await choose();
  expect(id("undo")).toBeEnabled();
  click("undo");
  expect(await see("proposed")).toHaveTextContent("Line two");
  expect(id("original")).toHaveTextContent(proposal);
  expect(query("body")).toBeNull();
  approve();
  expect(await see("receipt")).toHaveTextContent("Previous body restored");
  expect(loadNotes().find((n) => n.id === original.noteId)?.body).toBe(body);
  await choose();
  expect(id("undo")).toBeDisabled();
  expect(operations()).toEqual(["history", "read", "preview", "commit", "history", "read", "commit", "history"]);
  for (const [, args] of invoke.mock.calls) {
    const request = args.request;
    expect(Object.keys(request).sort()).toEqual(["generation", "owner", "subscriptionId"]);
    expect(request.owner.type).toBe("version");
    expect(request.owner.version).not.toHaveProperty("noteId");
    expect(request.owner.version).not.toHaveProperty("title");
    if (request.owner.version.type !== "preview") expect(request.owner.version).not.toHaveProperty("body");
  }
});

it("rejects unsafe and unchanged proposals locally and treats Control Enter only as a comparison", async () => {
  await create();
  open();
  await draft();
  for (const text of [body, "", "https://example.invalid", "<html>", "a".repeat(16385)]) {
    fill("body", text);
    click("preview");
    expect(id("error")).toHaveTextContent("Enter different public plain text");
    expect(id("body")).toHaveAttribute("aria-invalid", "true");
  }
  fill("body", proposal);
  for (const key of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { shiftKey: true }]) {
    fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true, ...key });
  }
  expect(operations()).toEqual(["history", "read"]);
  fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true });
  expect(await see("proposed")).toHaveTextContent(proposal);
  expect(operations()).toEqual(["history", "read", "preview"]);
  click("back");
  await waitFor(() => expect(id("choice")).toBeEnabled());
  expect(id("choice")).toHaveValue("");
  expect(query("public")).toBeNull();
  expect(loadNotes()[0].body).toBe(body);
  click("close");
  await waitFor(() => expect(id("open")).toHaveFocus());
});

it("never displaces a mounted editor, dirty recovery entry or floating draft to prepare a change", async () => {
  const original = await create();
  open();
  await choose();
  const leave = enterNotesEditor()!;
  click("edit");
  expect(id("error")).toHaveTextContent("An editor or a recovered draft");
  expect(operations()).toEqual(["history"]);
  leave();
  for (const key of keys.slice(2)) {
    const raw = JSON.stringify({ [original.noteId]: { title, body: "unsent", saved: { title, body } } });
    localStorage.setItem(key, raw);
    fill("choice", original.operationId);
    click("read");
    click("edit");
    await waitFor(() => expect(id("choice")).toBeEnabled());
    expect(query("body")).toBeNull();
    expect(localStorage.getItem(key)).toBe(raw);
    localStorage.removeItem(key);
  }
  expect(loadNotes()[0].body).toBe(body);
});

it("invalidates an approval on a mount even when the editor closes immediately without saving", async () => {
  await create();
  open();
  await preview();
  act(() => { const leave = enterNotesEditor()!; leave(); });
  expect(query("apply")).toBeNull();
  expect(id("error")).toHaveTextContent("An editor or a recovered draft");
  expect(operations().at(-1)).toBe("dismiss");
  expect(loadNotes()[0].body).toBe(body);
});

it("never discards the original unsaved text on a delayed change to the same buffer", async () => {
  const original = await create();
  open();
  await preview();
  act(() => documents.getState().edit({ id: original.noteId, title, body }, { body: "Unsaved text" }));
  expect(query("apply")).toBeNull();
  expect(documents.getState().documents[original.noteId].body).toBe("Unsaved text");
  expect(localStorage.getItem(keys[2])).toContain("Unsaved text");
  expect(loadNotes()[0].body).toBe(body);
});

it("reports an interrupted receipt as unknown and recovers from history without replaying", async () => {
  window.history.replaceState({}, "", path + "&lostReceipt=1");
  await create();
  open();
  await preview();
  approve();
  expect(await see("unknown")).toHaveTextContent("Result unknown");
  expect(query("receipt")).toBeNull();
  expect(loadNotes()[0].body).toBe(proposal);
  await choose();
  expect(id("undo")).toBeEnabled();
  expect(operations().filter((kind) => kind === "commit")).toHaveLength(1);
});

it("invalidates pending consent on a profile change, Vault transition or lost subscription", async () => {
  await create();
  open();
  await preview();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(query("modal")).toBeNull();
  click("open");
  await preview();
  act(() => fleet.setState({ subscriptionId: "different" }));
  expect(query("modal")).toBeNull();
  act(() => vault.setState({ transitionPending: true }));
  expect(query("open")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  act(() => fleet.setState({ generation: "new", capabilities: ["notes.ownerWrite"] }));
  expect(query("open")).toBeNull();
  expect(loadNotes()[0].body).toBe(body);
});

it("expires a review and keeps both language variants explicit about the limited undo copy", async () => {
  await create();
  open();
  await preview();
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_001);
  try { approve(); } finally { now.mockRestore(); }
  expect(id("error")).toHaveTextContent("This review expired");
  expect(query("apply")).toBeNull();
  act(() => setLocale("zh-CN"));
  expect(id("limits")).toHaveTextContent("笔记备份只包含当前正文");
  expect(id("scope")).toHaveTextContent("只改本机正文");
  expect(loadNotes()[0].body).toBe(body);
});

it("rejects stale source text, widened effects, missing history, forged modes and unknown receipt fields", async () => {
  await create();
  const row = (await noteVersions(target)).items[0];
  const source = await openVersion(target, row, "update");
  const final = await previewVersion(target, source, proposal);
  const result = await applyVersion(target, final);
  for (const patch of [{ noteId: "" }, { generation: "other" }, { before: "<private>" }, { mode: "undo" }, { status: "review" }]) {
    invoke.mockResolvedValueOnce({ ...source, ...patch });
    await expect(openVersion(target, row, "update")).rejects.toThrow();
  }
  for (const patch of [{ title: "other" }, { after: "different" }, { review: source.review }, { noteId: crypto.randomUUID() }]) {
    invoke.mockResolvedValueOnce({ ...final, ...patch });
    await expect(previewVersion(target, source, proposal)).rejects.toThrow();
  }
  for (const patch of [{ titleChanged: true }, { deleted: true }, { previousKept: false }, { extra: "field" }, { mode: "undo" }]) {
    invoke.mockResolvedValueOnce({ ...result, ...patch });
    await expect(applyVersion(target, final)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...target, status: "versions", items: [row, row], more: false });
  await expect(noteVersions(target)).rejects.toThrow();
});
