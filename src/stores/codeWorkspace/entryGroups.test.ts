import { beforeEach, describe, expect, it } from "vitest";
import { workspaceDocumentSessions } from "../../lib/openFile/documentSessions";
import {
  documentViewStatusKey,
  selectDocumentViewStatus,
  useWorkspaceDocumentViewStatusStore,
  type WorkspaceDocumentViewStatus,
} from "./documentViewStatus";
import { groupsContainingEntry, pickEntryGroup, pickOwnerGroup } from "./entryGroups";

const ui = (activeEditorGroupId: string) => ({
  activeEditorGroupId,
  editorGroups: {
    left: { id: "left", openOrder: ["a", "doc"] },
    right: { id: "right", openOrder: ["doc"] },
    bottom: { id: "bottom", openOrder: ["b"] },
  },
});

describe("entryGroups (TASK-05 host targeting)", () => {
  beforeEach(() => {
    workspaceDocumentSessions.clear();
  });

  it("targets the requesting group, then the active group, then any group showing the entry", () => {
    expect(groupsContainingEntry(ui("left"), "doc")).toEqual(["left", "right"]);
    expect(pickEntryGroup(ui("left"), "doc", "right")).toBe("right");
    expect(pickEntryGroup(ui("right"), "doc")).toBe("right");
    expect(pickEntryGroup(ui("bottom"), "doc")).toBe("left");
    expect(pickEntryGroup(ui("left"), "doc", "bottom")).toBe("left");
    expect(pickEntryGroup(ui("left"), "missing")).toBeUndefined();
  });

  it("locates the group holding the writable original view, not merely the first other group", () => {
    const session = workspaceDocumentSessions.claim({ docKey: "/atlas/guide.pdf", path: "/atlas/guide.pdf", editor: "module" });
    session.attachView({ viewId: "v-right", groupId: "right", writable: true });
    session.attachView({ viewId: "v-left", groupId: "left", writable: false });
    // Caller is a third, read-only copy: the writer in "right" wins over "left" (store order).
    const three = { ...ui("bottom"), editorGroups: { ...ui("bottom").editorGroups, bottom: { id: "bottom", openOrder: ["doc"] } } };
    expect(pickOwnerGroup(three, "doc", "/atlas/guide.pdf", "bottom")).toBe("right");
    // Without session information the first other group is the fallback.
    expect(pickOwnerGroup(ui("right"), "doc", "/atlas/other.pdf", "right")).toBe("left");
    expect(pickOwnerGroup(ui("right"), "b", "/atlas/other.pdf", "bottom")).toBeUndefined();
  });
});

describe("documentViewStatus store", () => {
  const status: WorkspaceDocumentViewStatus = {
    workspaceInstanceId: "ws",
    groupId: "g",
    viewId: "v",
    docKey: "/a.json",
    line: 5,
    column: 30,
    selectionChars: 0,
    selectionLineBreaks: 0,
    encoding: "UTF-8",
    eol: "LF",
    languageId: "JSON",
    dirty: true,
    readOnly: false,
  };

  beforeEach(() => useWorkspaceDocumentViewStatusStore.setState({ byKey: {} }));

  it("publishes per view, skips identical updates and clears on dispose", () => {
    const store = useWorkspaceDocumentViewStatusStore.getState();
    store.publish(status);
    const first = useWorkspaceDocumentViewStatusStore.getState().byKey;
    store.publish({ ...status });
    expect(useWorkspaceDocumentViewStatusStore.getState().byKey).toBe(first);
    expect(selectDocumentViewStatus(useWorkspaceDocumentViewStatusStore.getState(), "ws", "g", "v")?.line).toBe(5);
    expect(selectDocumentViewStatus(useWorkspaceDocumentViewStatusStore.getState(), "ws", "other", "v")).toBeNull();
    store.clear("ws", "g", "v");
    expect(useWorkspaceDocumentViewStatusStore.getState().byKey[documentViewStatusKey("ws", "g", "v")]).toBeUndefined();
  });
});
