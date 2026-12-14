import { beforeEach, describe, expect, it, vi } from "vitest";
import { defaultWorkspaceLayoutSnapshot, readWorkspaceLayoutSnapshot, writeWorkspaceLayoutSnapshot } from "../workspaceLayoutPersistence";
import { planWorkspaceRestore } from "../workspaceRestoreModel";
import { createSingleLeafLayout } from "../recursiveLayoutTree";
import { layoutEntries, mixedLayoutKey, type LayoutEntries } from "./mixedLayout";

const key = "loose:config";
const ref = { kind: "loose", id: "config", path: "/atlas/package.json" } as const;
const entries: LayoutEntries = { [key]: { ref, editor: "code", explicitEditor: "code" } };
const id = "atlas";
const legacy = "taomni.codeWorkspace.layout.v2.atlas";

function layout() {
  const snapshot = defaultWorkspaceLayoutSnapshot();
  snapshot.layoutTreeV2 = createSingleLeafLayout("primary", [key], key);
  snapshot.editorGroups.primary = { openOrder: [key], activeKey: key, pinnedKeys: [key], previewKey: null };
  return snapshot;
}

describe("mixed layout persistence", () => {
  beforeEach(() => localStorage.clear());

  it("restores loose references and explicit choices without persisting content or transient view metadata", () => {
    const snapshot = layout();
    const safe = layoutEntries(snapshot.editorGroups, {
      [key]: { entryKey: key, ref, path: ref.path, docKey: ref.path, title: "package.json", subtitle: "SECRET",
        editor: "code", explicitEditor: "code", viewIdByGroup: { primary: "SECRET" } },
    });
    writeWorkspaceLayoutSnapshot(id, snapshot, { entries: safe });
    const raw = localStorage.getItem(mixedLayoutKey(id))!;
    expect(raw).not.toContain("SECRET");
    expect(JSON.parse(raw)).toMatchObject({ version: 3, views: {}, entries });
    const restored = readWorkspaceLayoutSnapshot(id)!;
    expect(restored.entries).toEqual(entries);
    expect(planWorkspaceRestore(restored, []).activeTargets[0]?.ref).toEqual(ref);
    expect(restored.editorGroups.primary.pinnedKeys).toEqual([key]);
    writeWorkspaceLayoutSnapshot(id, restored);
    expect(localStorage.getItem(mixedLayoutKey(id))).toBe(raw);
  });

  it("recovers a corrupt layout from the previous valid write and preserves the original v2", () => {
    localStorage.setItem(legacy, JSON.stringify(defaultWorkspaceLayoutSnapshot()));
    writeWorkspaceLayoutSnapshot(id, layout(), { entries });
    writeWorkspaceLayoutSnapshot(id, { ...layout(), bottomDockOpen: true }, { entries });
    localStorage.setItem(mixedLayoutKey(id), "{");
    const recovered = readWorkspaceLayoutSnapshot(id)!;
    expect(recovered.layoutRecovered).toBe(true);
    expect(recovered.entries).toEqual(entries);
    expect(recovered.bottomDockOpen).toBe(false);
    expect(localStorage.getItem(legacy)).toBe(JSON.stringify(defaultWorkspaceLayoutSnapshot()));
  });

  it("rejects mismatched references and reports storage failure without overwriting valid data", () => {
    writeWorkspaceLayoutSnapshot(id, layout(), { entries });
    const previous = localStorage.getItem(mixedLayoutKey(id));
    const onIssue = vi.fn();
    writeWorkspaceLayoutSnapshot(id, layout(), { onIssue, entries: { [key]: {
      ref: { ...ref, id: "wrong" }, editor: "notepad",
    } } });
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => { throw Error("quota"); });
    try {
      writeWorkspaceLayoutSnapshot(id, { ...layout(), bottomDockOpen: true }, { entries, onIssue });
    } finally {
      spy.mockRestore();
    }
    expect(onIssue).toHaveBeenCalledTimes(2);
    expect(localStorage.getItem(mixedLayoutKey(id))).toBe(previous);
  });
});
