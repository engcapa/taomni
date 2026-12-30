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
const second = "Updated twice";
const multi = { ...target, multiple: true };
const path = "/?fleetFixture=note-owner&versions=1&versionHistory=1&versionRedo=1";
let state = { generation: "g" };
const prefix = "fleet-note-version-";
const id = (name: string) => screen.getByTestId(prefix + name);
const query = (name: string) => screen.queryByTestId(prefix + name);
const see = (name: string) => screen.findByTestId(prefix + name);
const click = (name: string) => fireEvent.click(id(name));
const fill = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const operations = () => invoke.mock.calls.map(([, args]) => args.request?.owner?.version?.type);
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
    ...target, capabilities: ["notes.ownerVersion", "notes.ownerWrite", "notes.ownerHistory", "notes.ownerRedo"] }, true);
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

const history = (name: string) => screen.getByTestId("fleet-note-history-" + name);
const timeline = (name: string) => screen.getByTestId("fleet-note-timeline-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-note-timeline-" + name);
const review = { ...multi, timeline: true };

function open() {
  timeline("open").focus();
  fireEvent.click(timeline("open"));
  expect(id("history")).toHaveFocus();
}

async function choose(undo: number, redo: number) {
  click("history");
  const picker = await see("choice") as HTMLSelectElement;
  await waitFor(() => expect(picker).toHaveFocus());
  expect(picker.options).toHaveLength(2);
  const value = picker.options[1].value;
  fill("choice", value);
  expect(history("depth")).toHaveTextContent(String(undo));
  expect(timeline("depth")).toHaveTextContent(String(redo));
  expect(id("read")).not.toBeChecked();
  expect(id("edit")).toBeDisabled();
  expect(id("undo")).toBeDisabled();
  expect(timeline("redo")).toBeDisabled();
  click("read");
  if (undo) expect(id("undo")).toBeEnabled();
  else expect(id("undo")).toBeDisabled();
  if (redo) expect(timeline("redo")).toBeEnabled();
  else expect(timeline("redo")).toBeDisabled();
  return value;
}

async function compare(undo: number, redo: number, before: string, after: string) {
  const current = await choose(undo, redo);
  click("edit");
  expect(await see("body")).toHaveValue(before);
  expect(id("body")).toHaveFocus();
  fill("body", after);
  click("preview");
  expect(await see("proposed")).toHaveTextContent(after);
  expect(id("close")).toHaveFocus();
  return current;
}

function approve() {
  for (const box of [id("public"), id("backup"), timeline("consent")]) {
    expect(box).not.toBeChecked();
    expect(id("apply")).toBeDisabled();
    fireEvent.click(box);
  }
  expect(id("apply")).toBeEnabled();
  click("apply");
}

async function save(undo: number, redo: number, expected: string) {
  approve();
  const result = await see("receipt");
  expect(result).toHaveTextContent("Undo copies · " + undo);
  expect(result).toHaveTextContent("Redo copies · " + redo);
  expect(loadNotes()[0].body).toBe(expected);
  expect(absent("list")).toBeNull();
  expect(query("proposed")).toBeNull();
}

async function start() {
  const original = await create();
  render(<FleetNoteVersions />);
  open();
  expect(id("limits")).toHaveTextContent("16 KiB");
  expect(history("boundary")).toHaveTextContent("every later copy");
  expect(await compare(0, 0, body, proposal)).toBe(original.operationId);
  await save(1, 0, proposal);
  const edited = await choose(1, 0);
  click("undo");
  expect(await see("proposed")).toHaveTextContent("Line two");
  expect(history("target")).toHaveTextContent(original.operationId);
  await save(0, 1, body);
  return edited;
}

it("reviews only the next body, keeps the current public note and requires new consent on every step", async () => {
  const edited = await start();
  click("close");
  await waitFor(() => expect(timeline("open")).toHaveFocus());
  open();
  const earlier = await choose(0, 1);
  expect(id("rows")).not.toHaveTextContent(proposal);
  fireEvent.click(timeline("redo"));
  expect(await see("proposed")).toHaveTextContent(proposal);
  expect(query("body")).toBeNull();
  expect(id("original")).toHaveTextContent("Line two");
  expect(timeline("target")).toHaveTextContent(edited);
  expect(timeline("list")).not.toHaveTextContent(proposal);
  expect(timeline("counts")).toHaveTextContent("Redo copies after confirmation · 0");
  expect(history("counts")).toHaveTextContent("Undo copies after confirmation · 1");
  expect(id("apply")).toHaveTextContent("Redo one version");
  expect(id("close")).toHaveFocus();
  await save(1, 0, proposal);
  expect(id("receipt")).toHaveTextContent("One version redone");
  const sent = invoke.mock.calls.map(([, a]) => a.request?.owner)
    .filter((v) => v?.version?.type === "commit" && v.version.mode === "redo");
  expect(sent).toHaveLength(1);
  expect(sent[0]).toMatchObject({ type: "versionTimeline", acknowledgeRedo: true,
    version: { confirmed: true, acknowledgePublic: true, acknowledgeHistory: true, editorIdle: true, versionId: earlier },
    reviewed: { nextCount: 1, redo: { entries: [{ versionId: edited }], nextCount: 0 } },
  });
  for (const privateText of [title, proposal, "Line two", loadNotes()[0].id]) {
    expect(JSON.stringify(sent)).not.toContain(privateText);
  }
  const fresh = await choose(1, 0);
  expect([edited, earlier]).not.toContain(fresh);
  click("undo");
  expect(await see("proposed")).toHaveTextContent("Line two");
  expect(history("target")).toHaveTextContent(earlier);
  await save(0, 1, body);
});

it("shows every discarded forward ID and requires explicit branch consent after a cancelled edit", async () => {
  await create();
  render(<FleetNoteVersions />);
  open();
  await compare(0, 0, body, proposal);
  await save(1, 0, proposal);
  await compare(1, 0, proposal, second);
  await save(2, 0, second);
  const latest = await choose(2, 0);
  click("undo");
  await see("proposed");
  await save(1, 1, proposal);
  const middle = await choose(1, 1);
  click("undo");
  await see("proposed");
  await save(0, 2, body);
  const branch = "A different public conclusion";
  const earliest = await compare(0, 2, body, branch);
  const entries = timeline("list").children;
  expect(entries).toHaveLength(2);
  expect(entries[0]).toHaveTextContent(middle);
  expect(entries[1]).toHaveTextContent(latest);
  expect(timeline("evicted")).toHaveTextContent("removes all 2 later copies");
  expect(id("apply")).toHaveAttribute("data-variant", "danger");
  expect(id("close")).toHaveFocus();
  expect(id("modal")).toHaveTextContent("loss of all later copies");
  expect(id("modal")).not.toHaveTextContent(proposal);
  expect(id("modal")).not.toHaveTextContent(second);
  fireEvent.click(timeline("consent"));
  click("back");
  await waitFor(() => expect(id("choice")).toBeEnabled());
  expect(loadNotes()[0].body).toBe(body);
  expect(operations().at(-1)).toBe("dismiss");
  expect(await compare(0, 2, body, branch)).toBe(earliest);
  await save(1, 0, branch);
  await choose(1, 0);
  click("undo");
  await see("proposed");
  expect(history("target")).toHaveTextContent(earliest);
  await save(0, 1, body);
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  expect(await see("proposed")).toHaveTextContent(branch);
  expect(timeline("list")).not.toHaveTextContent(latest);
  expect(timeline("list")).not.toHaveTextContent(middle);
});

it("does not show a forward action to legacy routes or a changed owner, window, subscription or Vault epoch", async () => {
  const original = await start();
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  const earlier = ["notes.ownerVersion", "notes.ownerHistory", "notes.ownerWrite"];
  act(() => fleet.setState({ capabilities: earlier }));
  expect(absent("open")).toBeNull();
  expect(query("modal")).toBeNull();
  act(() => fleet.setState({ capabilities: [...earlier, "notes.ownerRedo"] }));
  fireEvent.click(history("open"));
  expect(timeline("hint")).toHaveTextContent("Public note undo and redo");
  click("history");
  const menu = await see("choice") as HTMLSelectElement;
  expect(menu.options).toHaveLength(1);
  expect(id("rows")).not.toHaveTextContent(original);
  expect(absent("redo")).toBeNull();
  click("close");
  open();
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(query("modal")).toBeNull();
  open();
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  act(() => fleet.setState({ subscriptionId: "another" }));
  expect(query("modal")).toBeNull();
  act(() => fleet.setState({ windowLabel: "settings" }));
  expect(absent("open")).toBeNull();
  expect(operations().filter((x) => x === "commit")).toHaveLength(2);
  expect(loadNotes()[0].body).toBe(body);
});

it("discards redo on an editor mount, recovered floating draft or a newly dirty input without overwriting it", async () => {
  await start();
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  act(() => { const leave = enterNotesEditor()!; leave(); });
  expect(id("error")).toHaveTextContent("An editor or a recovered draft");
  expect(query("apply")).toBeNull();
  const current = loadNotes()[0];
  const raw = JSON.stringify({ [current.id]: { title, body: "Keep this draft", saved: { title, body } } });
  localStorage.setItem(keys[3], raw);
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await waitFor(() => expect(id("choice")).toBeEnabled());
  expect(localStorage.getItem(keys[3])).toBe(raw);
  expect(query("apply")).toBeNull();
  localStorage.removeItem(keys[3]);
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  act(() => documents.getState().edit({ id: current.id, title, body }, { body: "Unrelated unsaved work" }));
  expect(documents.getState().documents[current.id].body).toBe("Unrelated unsaved work");
  expect(localStorage.getItem(keys[2])).toContain("Unrelated unsaved work");
  expect(query("apply")).toBeNull();
  expect(absent("plan")).toBeNull();
  expect(loadNotes()[0].body).toBe(body);
  expect(operations().filter((x) => x === "commit")).toHaveLength(2);
});

it("handles an unknown redo receipt by rereading Notes without sending the decision twice", async () => {
  await start();
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  window.history.replaceState({}, "", path + "&lostReceipt=1");
  approve();
  expect(await see("unknown")).toHaveTextContent("Result unknown");
  expect(query("receipt")).toBeNull();
  expect(query("apply")).toBeNull();
  expect(absent("list")).toBeNull();
  expect(loadNotes()[0].body).toBe(proposal);
  await choose(1, 0);
  expect(query("unknown")).toBeNull();
  expect(id("rows")).toHaveTextContent("One version redone");
  expect(operations().filter((x) => x === "commit")).toHaveLength(3);
});

it("keeps composition and cancellation distinct, and clears the proposal at timeout in both locales", async () => {
  await start();
  await choose(0, 1);
  click("edit");
  await see("body");
  fill("body", "公开正文");
  for (const key of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true, ...key });
  }
  expect(query("apply")).toBeNull();
  fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true });
  expect(await see("proposed")).toHaveTextContent("公开正文");
  act(() => setLocale("zh-CN"));
  expect(id("modal")).toHaveTextContent("公开笔记的撤销与重做");
  expect(id("limits")).toHaveTextContent("备份只携带当前正文");
  expect(timeline("evicted")).toHaveTextContent("移除全部 1 份后续副本");
  expect(id("modal")).toHaveTextContent("无法再重做");
  act(() => setLocale("en"));
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_001);
  try { approve(); } finally { now.mockRestore(); }
  expect(id("error")).toHaveTextContent("This review expired");
  expect(query("apply")).toBeNull();
  expect(absent("plan")).toBeNull();
  expect(loadNotes()[0].body).toBe(body);
});

async function current() {
  const page = await noteVersions(review);
  return page.items.find((row) => row.state === "reviewable")!;
}

it("can inherit a legacy update but cannot use an older request or omit the separate forward consent", async () => {
  const root = await create();
  const row = (await noteVersions(target)).items[0];
  const legacy = await applyVersion(target, await previewVersion(target, await openVersion(target, row, "update"), proposal));
  const before = await current();
  expect(before.versionId).toBe(legacy.operationId);
  const undo = await openVersion(review, before, "undo");
  expect(undo.retention?.entries[0].versionId).toBe(root.operationId);
  const calls = invoke.mock.calls.length;
  await expect(applyVersion(review, undo)).rejects.toThrow();
  await expect(applyVersion(multi, undo, true)).rejects.toThrow();
  await expect(applyVersion(target, undo)).rejects.toThrow();
  await expect(noteVersions({ ...target, timeline: true })).rejects.toThrow();
  expect(invoke.mock.calls.length).toBe(calls);
  const applied = await applyVersion(review, undo, true);
  expect(applied).toMatchObject({ nextKept: true, previousKept: false, status: "restored" });
  const next = await current();
  expect(next).toMatchObject({ versionId: applied.operationId, undoDepth: 0, redoDepth: 1 });
  const redo = await openVersion(review, next, "redo");
  expect(redo.after).toBe(proposal);
  expect(Object.isFrozen(redo)).toBe(true);
  expect(Object.isFrozen(redo.retention?.redo?.entries[0])).toBe(true);
  const attempts = invoke.mock.calls.length;
  await expect(applyVersion(review, structuredClone(redo), true)).rejects.toThrow();
  await expect(applyVersion(review, { ...redo, after: "x".repeat(proposal.length) }, true)).rejects.toThrow();
  expect(invoke.mock.calls.length).toBe(attempts);
  await expect(previewVersion(review, redo, second)).rejects.toThrow();
  const result = await applyVersion(review, redo, true);
  expect(result).toMatchObject({ status: "redone", nextKept: false, previousKept: true });
  await expect(applyVersion(review, redo, true)).rejects.toThrow();
  expect(loadNotes()[0].body).toBe(proposal);
});

it("never shows forged forward counts, selected versions, text substitutions, or stale receipts as valid", async () => {
  await create();
  const row = await current();
  const edit = await previewVersion(review, await openVersion(review, row, "update"), proposal);
  await applyVersion(review, edit, true);
  const update = await current();
  const rollback = await openVersion(review, update, "undo");
  await applyVersion(review, rollback, true);
  const earlier = await current();
  const page = await noteVersions(review);
  for (const patch of [{ redoDepth: undefined }, { redoDepth: -1 }, { redoDepth: 0.5 }, { redoDepth: 5 },
    { redoDepth: 3, undoDepth: 2 }, { state: "unverified" }, { state: "retired" },
    { kind: "update" }, { kind: "redo", undoDepth: 0 }, { noteId: crypto.randomUUID() }]) {
    invoke.mockResolvedValueOnce({ ...page, items: [{ ...earlier, ...patch }] });
    await expect(noteVersions(review)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(page);
  await expect(noteVersions(multi)).rejects.toThrow();
  const redo = await openVersion(review, earlier, "redo");
  for (const patch of [{ after: "x" }, { hasNext: false }, { mode: "undo" }, { noteId: "foreign" },
    { retention: { ...redo.retention, redo: undefined } }, { versionId: update.versionId }]) {
    invoke.mockResolvedValueOnce({ ...redo, ...patch });
    await expect(openVersion(review, earlier, "redo")).rejects.toThrow();
  }
  const result = await applyVersion(review, redo, true);
  for (const mismatch of [{ nextKept: true }, { previousKept: false }, { status: "restored" }, { mode: "update" },
    { review: crypto.randomUUID() }, { retention: { ...result.retention, redo: { ...result.retention?.redo, evicted: 1 } } }]) {
    invoke.mockResolvedValueOnce(structuredClone(redo));
    const snapshot = await openVersion(review, earlier, "redo");
    invoke.mockResolvedValueOnce({ ...result, ...mismatch });
    await expect(applyVersion(review, snapshot, true)).rejects.toThrow();
    expect(operations().at(-1)).toBe("commit");
    const count = invoke.mock.calls.length;
    await expect(applyVersion(review, snapshot, true)).rejects.toThrow();
    expect(invoke.mock.calls.length).toBe(count);
  }
  expect(loadNotes()[0].body).toBe(proposal);
});

it("keeps cancellation unavailable while a single admitted redo waits for its original receipt", async () => {
  await start();
  await choose(0, 1);
  fireEvent.click(timeline("redo"));
  await see("proposed");
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (cmd: string, args: Record<string, unknown>) => {
    await wait;
    return respond(cmd, args);
  });
  approve();
  expect(timeline("busy")).toHaveTextContent("Wait for the local result");
  expect(id("apply")).toBeDisabled();
  expect(id("close")).toBeDisabled();
  expect(timeline("consent")).toBeDisabled();
  fireEvent.keyDown(id("modal"), { key: "Escape" });
  expect(id("modal")).toBeVisible();
  expect(loadNotes()[0].body).toBe(body);
  await act(async () => { release(); });
  expect(await see("receipt")).toHaveTextContent("One version redone");
  expect(absent("busy")).toBeNull();
  expect(operations().filter((x) => x === "commit")).toHaveLength(3);
  expect(loadNotes()[0].body).toBe(proposal);
});
