import { describe, expect, it, vi } from "vitest";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import { editorSwitchBlockReason, runEditorSwitch, type EditorSwitchDeps, type EditorSwitchDocumentState } from "./editorSwitch";

const label = (_zh: string, en: string) => en;

function entry(overrides: Partial<WorkspaceGroupEntry> = {}): WorkspaceGroupEntry {
  return {
    entryKey: "root:r1:package.json",
    ref: { kind: "root", rootId: "r1", path: "package.json" },
    path: "/atlas/package.json",
    docKey: "/atlas/package.json",
    title: "package.json",
    subtitle: "package.json",
    editor: "notepad",
    fileKind: "text",
    ...overrides,
  };
}

const params = (e = entry()) => ({
  workspaceInstanceId: "ws-1",
  workspaceId: "w1",
  groupId: "g-right",
  entry: e,
  targetEditor: "code" as const,
});

function deps(states: EditorSwitchDocumentState[], overrides: Partial<EditorSwitchDeps> = {}) {
  let index = 0;
  return {
    label,
    readState: vi.fn(() => states[Math.min(index++, states.length - 1)] ?? null),
    confirm: vi.fn(async () => "save-and-switch" as const),
    save: vi.fn(async () => null),
    saveAs: vi.fn(async () => undefined),
    cursorLine: vi.fn(() => 5),
    open: vi.fn(async () => ({ kind: "opened" as const, docKey: "/atlas/package.json", viewId: "v", groupId: "g-right" })),
    ...overrides,
  } satisfies EditorSwitchDeps;
}

const clean: EditorSwitchDocumentState = { dirty: false, revision: 3, readOnly: false, largeUnconfirmed: false };
const dirty: EditorSwitchDocumentState = { dirty: true, revision: 4, readOnly: false, largeUnconfirmed: false };

describe("runEditorSwitch (design §2.1 rule 4 / AC-05)", () => {
  it("switches a clean document directly, in the same group, keeping the cursor line", async () => {
    const d = deps([clean]);
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome.kind).toBe("opened");
    expect(d.confirm).not.toHaveBeenCalled();
    expect(d.save).not.toHaveBeenCalled();
    expect(d.open).toHaveBeenCalledWith(expect.objectContaining({
      editor: "code",
      groupId: "g-right",
      preview: false,
      target: { kind: "absolute", path: "/atlas/package.json" },
      location: { kind: "text", line: 5, column: 1 },
    }));
  });

  it("never saves silently: Cancel keeps the original editor and edits", async () => {
    const d = deps([dirty], { confirm: vi.fn(async () => "cancel" as const) });
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome).toEqual({ kind: "cancelled" });
    expect(d.save).not.toHaveBeenCalled();
    expect(d.open).not.toHaveBeenCalled();
  });

  it("Save As saves a copy and stays in Notepad with the original still dirty", async () => {
    const d = deps([dirty], { confirm: vi.fn(async () => "save-as" as const) });
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome).toEqual({ kind: "cancelled" });
    expect(d.saveAs).toHaveBeenCalledTimes(1);
    expect(d.save).not.toHaveBeenCalled();
    expect(d.open).not.toHaveBeenCalled();
  });

  it("offers Save As only when the source editor can save a copy", async () => {
    const d = deps([dirty], { saveAs: undefined, confirm: vi.fn(async () => "cancel" as const) });
    await runEditorSwitch(params(), d);
    expect(d.confirm).toHaveBeenCalledWith(expect.anything(), false);
  });

  it("keeps the original view on save failure with file name, reason and retry", async () => {
    const d = deps([dirty, dirty], { save: vi.fn(async () => "Permission denied") });
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome).toMatchObject({ kind: "failed", code: "save_failed", retryable: true });
    if (outcome.kind === "failed") {
      expect(outcome.detail).toContain("package.json");
      expect(outcome.detail).toContain("Permission denied");
    }
    expect(d.open).not.toHaveBeenCalled();
  });

  it("treats a thrown save as a failure instead of switching", async () => {
    const d = deps([dirty], { save: vi.fn(async () => { throw new Error("disk full"); }) });
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome).toMatchObject({ kind: "failed", code: "save_failed" });
    expect(d.open).not.toHaveBeenCalled();
  });

  it("does not switch when the text changed while saving (revision mismatch)", async () => {
    const d = deps([dirty, { ...clean, revision: 9 }]);
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome).toMatchObject({ kind: "failed", code: "changed_during_save", retryable: true });
    expect(d.open).not.toHaveBeenCalled();
  });

  it("switches only after a save whose revision still matches", async () => {
    const d = deps([dirty, { ...clean, revision: 4 }]);
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome.kind).toBe("opened");
    expect(d.save).toHaveBeenCalledTimes(1);
    expect(d.open).toHaveBeenCalledTimes(1);
  });

  it("blocks read-only, protected, partially loaded and binary sources with a visible reason", async () => {
    expect(editorSwitchBlockReason(entry({ readOnlyReason: "Mail attachment" }), "code", clean, label)).toContain("Mail attachment");
    expect(editorSwitchBlockReason(entry(), "code", { ...clean, readOnly: true }, label)).toBeTruthy();
    expect(editorSwitchBlockReason(entry(), "code", { ...clean, largeUnconfirmed: true }, label)).toContain("Large file");
    expect(editorSwitchBlockReason(entry({ fileKind: "binary", unsupportedBinary: true }), "code", clean, label)).toBeTruthy();
    expect(editorSwitchBlockReason(entry(), "code", clean, label)).toBeUndefined();

    const d = deps([{ ...clean, readOnly: true }]);
    const outcome = await runEditorSwitch(params(), d);
    expect(outcome).toMatchObject({ kind: "failed", code: "switch_blocked", retryable: false });
    expect(d.confirm).not.toHaveBeenCalled();
    expect(d.open).not.toHaveBeenCalled();
  });
});

it("does not save a replacement view after the switch confirmation", async () => {
  const d = deps([dirty], { isCurrent: () => false });
  expect(await runEditorSwitch(params(), d)).toEqual({ kind: "stale" });
  expect(d.save).not.toHaveBeenCalled();
  expect(d.open).not.toHaveBeenCalled();
});

it("invalidates a pending switch when the source changes during path resolution", async () => {
  let state = clean;
  const d = deps([], {
    readState: () => state,
    open: async (request) => {
      expect(request.isCurrent?.()).toBe(true);
      state = dirty;
      expect(request.isCurrent?.()).toBe(false);
      return { kind: "stale" };
    },
  });
  expect(await runEditorSwitch(params(), d)).toEqual({ kind: "stale" });
});
