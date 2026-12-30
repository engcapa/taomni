import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { applyOwnerNote, noteHistory, reviewNewNote } from "../../../lib/orchestration/noteOwner";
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
const path = "/?fleetFixture=note-owner&versions=1&versionHistory=1";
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
    ...target, capabilities: ["notes.ownerVersion", "notes.ownerWrite", "notes.ownerHistory"] }, true);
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
const missing = (name: string) => screen.queryByTestId("fleet-note-history-" + name);
function open() {
  const button = history("open");
  button.focus();
  fireEvent.click(button);
  expect(id("history")).toHaveFocus();
}

async function choose(count: number) {
  click("history");
  const picker = await see("choice") as HTMLSelectElement;
  expect(picker).toHaveFocus();
  expect(picker.options).toHaveLength(2);
  const value = picker.options[1].value;
  fill("choice", value);
  expect(history("depth")).toHaveTextContent(String(count));
  expect(id("read")).not.toBeChecked();
  expect(id("edit")).toBeDisabled();
  expect(id("undo")).toBeDisabled();
  click("read");
  if (count) expect(id("undo")).toBeEnabled();
  else expect(id("undo")).toBeDisabled();
  return value;
}

async function compare(count: number, before: string, after: string) {
  const source = await choose(count);
  click("edit");
  expect(await see("body")).toHaveValue(before);
  expect(id("body")).toHaveFocus();
  expect(missing("target")).toBeNull();
  fill("body", after);
  click("preview");
  expect(await see("proposed")).toHaveTextContent(after);
  expect(id("close")).toHaveFocus();
  expect(id("apply")).toBeDisabled();
  return source;
}

function approve() {
  expect(id("public")).not.toBeChecked();
  expect(id("backup")).not.toBeChecked();
  click("public");
  expect(id("apply")).toBeDisabled();
  click("backup");
  expect(id("apply")).toBeEnabled();
  click("apply");
}

async function save(count: number, after: string) {
  approve();
  expect(await see("receipt")).toHaveTextContent("Remaining earlier versions · " + count);
  expect(loadNotes()[0].body).toBe(after);
  expect(missing("list")).toBeNull();
  expect(query("proposed")).toBeNull();
}

async function update() {
  await create();
  render(<FleetNoteVersions />);
  open();
  await compare(0, body, proposal);
  await save(1, proposal);
}

it("lists only prior decisions and restores one body per fresh confirmation even after reopening", async () => {
  const original = await create();
  render(<FleetNoteVersions />);
  open();
  expect(id("limits")).toHaveTextContent("16 KiB");
  expect(history("boundary")).toHaveTextContent("cannot be redone");
  expect(await compare(0, body, proposal)).toBe(original.operationId);
  expect(history("plan")).toHaveTextContent("Earlier versions before this change · 0");
  expect(history("counts")).toHaveTextContent("Versions kept after confirmation · 1");
  expect(missing("list")).toBeNull();
  await save(1, proposal);
  const change = await compare(1, proposal, second);
  expect(history("list")).toHaveTextContent(original.operationId);
  expect(history("list")).not.toHaveTextContent("Line two");
  await save(2, second);
  click("close");
  await waitFor(() => expect(history("open")).toHaveFocus());
  open();
  const latest = await choose(2);
  click("undo");
  expect(await see("proposed")).toHaveTextContent(proposal);
  expect(history("list").children).toHaveLength(2);
  expect(history("list").children[0]).toHaveTextContent(change);
  expect(history("target")).toHaveTextContent(change);
  expect(history("target")).not.toHaveTextContent(original.operationId);
  expect(id("modal")).not.toHaveTextContent("Line two");
  expect(query("body")).toBeNull();
  await save(1, proposal);
  const undo = await choose(1);
  expect([change, latest, original.operationId]).not.toContain(undo);
  click("undo");
  expect(await see("proposed")).toHaveTextContent("Line two");
  expect(history("target")).toHaveTextContent(original.operationId);
  expect(history("counts")).toHaveTextContent("Versions kept after confirmation · 0");
  await save(0, body);
  expect([change, latest, undo, original.operationId]).not.toContain(await choose(0));
  expect(operations().filter((x) => x === "commit")).toHaveLength(4);
  for (const [, args] of invoke.mock.calls) {
    const { request } = args;
    expect(Object.keys(request).sort()).toEqual(["generation", "owner", "subscriptionId"]);
    expect(request.owner.type).toBe("versionHistory");
    if (request.owner.version.type === "commit") {
      expect(request.owner.reviewed.maxCount).toBe(4);
      expect(JSON.stringify(request)).not.toContain(original.noteId);
      for (const text of [title, "Line two", proposal, second]) expect(JSON.stringify(request)).not.toContain(text);
    } else expect(request.owner).not.toHaveProperty("reviewed");
  }
  expect((await noteHistory(target)).items[0].state).toBe("changed");
});

it("shows the exact eviction before any write and leaves all four versions intact when canceled", async () => {
  await update();
  let before = proposal;
  for (const n of [1, 2, 3]) {
    const after = "Draft number " + n;
    await compare(n, before, after);
    await save(n + 1, after);
    before = after;
  }
  const version = await compare(4, before, second);
  expect(history("evicted")).toHaveTextContent("Oldest versions to remove · 1");
  expect(history("counts")).toHaveTextContent("Versions kept after confirmation · 4");
  expect(history("list").children).toHaveLength(4);
  click("public");
  click("back");
  await waitFor(() => expect(id("choice")).toBeEnabled());
  expect(id("choice")).toHaveValue("");
  expect(operations().at(-1)).toBe("dismiss");
  expect(loadNotes()[0].body).toBe(before);
  expect(await compare(4, before, second)).toBe(version);
  const discarded = history("list").children[3].textContent!.split(" · ").at(-1)!;
  await save(4, second);
  await choose(4);
  click("undo");
  expect(await see("proposed")).toHaveTextContent(before);
  expect(history("target")).toHaveTextContent(version);
  expect(history("list")).not.toHaveTextContent(discarded);
  expect(missing("evicted")).toBeNull();
  await save(3, before);
});

it("rejects stale decisions after an editor mount, restored floating draft and later dirty buffer", async () => {
  await update();
  await choose(1);
  click("undo");
  await see("proposed");
  act(() => { const leave = enterNotesEditor()!; leave(); });
  expect(id("error")).toHaveTextContent("An editor or a recovered draft");
  expect(query("apply")).toBeNull();
  expect(missing("list")).toBeNull();
  const current = loadNotes()[0];
  const raw = JSON.stringify({ [current.id]: { title, body: "Unsent", saved: { title, body: proposal } } });
  localStorage.setItem(keys[3], raw);
  await choose(1);
  click("undo");
  await waitFor(() => expect(id("choice")).toBeEnabled());
  expect(localStorage.getItem(keys[3])).toBe(raw);
  expect(query("apply")).toBeNull();
  localStorage.removeItem(keys[3]);
  await choose(1);
  click("undo");
  await see("proposed");
  act(() => documents.getState().edit({ id: current.id, title, body: proposal }, { body: "Keep draft" }));
  expect(documents.getState().documents[current.id].body).toBe("Keep draft");
  expect(localStorage.getItem(keys[2])).toContain("Keep draft");
  expect(query("apply")).toBeNull();
  expect(operations().filter((x) => x === "commit")).toHaveLength(1);
  expect(loadNotes()[0].body).toBe(proposal);
});

it("keeps legacy reviews isolated and treats any change of authority as a dismissal", async () => {
  await update();
  await compare(1, proposal, second);
  act(() => fleet.setState({ capabilities: ["notes.ownerWrite", "notes.ownerVersion"] }));
  expect(missing("open")).toBeNull();
  expect(query("modal")).toBeNull();
  click("open");
  click("history");
  const menu = await see("choice") as HTMLSelectElement;
  expect(menu.options).toHaveLength(1);
  expect(missing("depth")).toBeNull();
  click("close");
  act(() => fleet.setState({ capabilities: ["notes.ownerWrite", "notes.ownerVersion", "notes.ownerHistory"] }));
  open();
  await choose(1);
  click("undo");
  await see("proposed");
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(query("modal")).toBeNull();
  open();
  await compare(1, proposal, second);
  act(() => fleet.setState({ subscriptionId: "different" }));
  expect(query("modal")).toBeNull();
  act(() => fleet.setState({ windowLabel: "settings" }));
  expect(missing("open")).toBeNull();
  expect(loadNotes()[0].body).toBe(proposal);
});

it("reports a lost receipt and requires a new selectable decision without automatically repeating consent", async () => {
  window.history.replaceState({}, "", path + "&lostReceipt=1");
  await create();
  render(<FleetNoteVersions />);
  open();
  const original = await compare(0, body, proposal);
  approve();
  expect(await see("unknown")).toHaveTextContent("Result unknown");
  expect(query("receipt")).toBeNull();
  expect(missing("plan")).toBeNull();
  expect(await choose(1)).not.toBe(original);
  expect(query("unknown")).toBeNull();
  expect(operations().filter((x) => x === "commit")).toHaveLength(1);
  click("undo");
  expect(await see("proposed")).toHaveTextContent("Line two");
  await save(0, body);
});

it("keeps IME separate from comparison, shows the local backup limit in Chinese, and expires the review", async () => {
  await update();
  await choose(1);
  click("edit");
  await see("body");
  fill("body", "公开文本");
  for (const key of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true, ...key });
  }
  expect(query("apply")).toBeNull();
  fireEvent.keyDown(id("body"), { key: "Enter", ctrlKey: true });
  expect(await see("proposed")).toHaveTextContent("公开文本");
  act(() => setLocale("zh-CN"));
  expect(id("limits")).toHaveTextContent("备份只携带当前正文");
  expect(history("boundary")).toHaveTextContent("不能重做");
  expect(history("counts")).toHaveTextContent("确认后保留 · 2");
  act(() => setLocale("en"));
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_001);
  try { approve(); } finally { now.mockRestore(); }
  expect(id("error")).toHaveTextContent("This review expired");
  expect(query("apply")).toBeNull();
  expect(missing("list")).toBeNull();
  expect(loadNotes()[0].body).toBe(proposal);
});

it("accepts an original one-level predecessor once without downgrading its new decision", async () => {
  const root = await create();
  const origin = (await noteVersions(target)).items[0];
  const one = await previewVersion(target, await openVersion(target, origin, "update"), proposal);
  const legacy = await applyVersion(target, one);
  const versions = (await noteVersions(multi)).items;
  const candidate = versions.find((row) => row.state === "reviewable")!;
  expect(candidate.undoDepth).toBe(1);
  expect(candidate.versionId).toBe(legacy.operationId);
  await expect(openVersion(target, candidate, "update")).rejects.toThrow();
  await expect(openVersion(multi, origin, "undo")).rejects.toThrow();
  const source = await openVersion(multi, candidate, "update");
  expect(source.retention?.entries[0].versionId).toBe(root.operationId);
  const next = await previewVersion(multi, source, second);
  const result = await applyVersion(multi, next);
  expect(result.retention?.nextCount).toBe(2);
  await expect(applyVersion(multi, next)).rejects.toThrow();
  await expect(openVersion(multi, candidate, "undo")).rejects.toThrow();
  expect((await noteVersions(target)).items.every((r) => r.state !== "reviewable")).toBe(true);
  expect(loadNotes()[0].body).toBe(second);
});

it("rejects mismatched history capabilities and page counts before displaying a selectable source", async () => {
  await create();
  const page = await noteVersions(multi);
  const first = page.items[0];
  for (const patch of [{ undoDepth: undefined }, { undoDepth: 1 }, { undoDepth: -1 }, { undoDepth: 5 },
    { undoDepth: 0.5 }, { noteId: crypto.randomUUID() }, { kind: "undo", versionId: crypto.randomUUID(), undoDepth: 4 },
    { kind: "update", versionId: crypto.randomUUID(), undoDepth: 0 },
    { kind: "update", versionId: crypto.randomUUID(), undoDepth: 2, state: "retired" }]) {
    invoke.mockResolvedValueOnce({ ...page, items: [{ ...first, ...patch }] });
    await expect(noteVersions(multi)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(page);
  await expect(noteVersions(target)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...page, items: [first, first] });
  await expect(noteVersions(multi)).rejects.toThrow();
  await expect(openVersion(multi, first, "undo")).rejects.toThrow();
  expect(loadNotes()[0].body).toBe(body);
});

it("rejects altered retention on read, preview or receipt and never puts earlier text in a commit", async () => {
  await create();
  const root = (await noteVersions(multi)).items[0];
  const prior = await previewVersion(multi, await openVersion(multi, root, "update"), proposal);
  await applyVersion(multi, prior);
  const latest = (await noteVersions(multi)).items.find((row) => row.state === "reviewable")!;
  const source = await openVersion(multi, latest, "update");
  const preview = await previewVersion(multi, source, second);
  const result = await applyVersion(multi, preview);
  const request = invoke.mock.calls.at(-1)![1].request;
  expect(request.owner.reviewed).toEqual(source.retention);
  expect(JSON.stringify(request)).not.toContain(proposal);
  expect(JSON.stringify(request)).not.toContain("Line two");
  expect(JSON.stringify(request)).not.toContain(second);
  for (const patch of [{ nextCount: 0 }, { maxBytes: 16385 }, { entries: [] }, { evicted: 1 },
    { bytes: 1 }, { versionId: root.versionId }, { entries: [{ ...source.retention!.entries[0], body }] }]) {
    const retention = { ...source.retention, ...patch };
    invoke.mockResolvedValueOnce({ ...source, retention });
    await expect(openVersion(multi, latest, "update")).rejects.toThrow();
    invoke.mockResolvedValueOnce({ ...preview, retention });
    await expect(previewVersion(multi, source, second)).rejects.toThrow();
    invoke.mockResolvedValueOnce({ ...result, retention });
    await expect(applyVersion(multi, preview)).rejects.toThrow();
  }
  const replacement = { ...source.retention, entries: [{ ...source.retention!.entries[0], versionId: crypto.randomUUID() }] };
  invoke.mockResolvedValueOnce({ ...preview, retention: replacement });
  await expect(previewVersion(multi, source, second)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...result, retention: replacement });
  await expect(applyVersion(multi, preview)).rejects.toThrow();
});
