import { beforeEach, describe, expect, it } from "vitest";
import { useAppStore } from "../../../stores/appStore";
import { useDocumentStore } from "../../../stores/documentStore";
import { useExplorerStore } from "../../../stores/explorerStore";
import { useNotepadStore } from "../../../stores/notepadStore";
import { createDefaultWorkspace, useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { viewerTabHost } from "./viewerTabHost";

describe("viewerTabHost adapter (V-46)", () => {
  beforeEach(() => {
    localStorage.clear();
    useDocumentStore.setState({ documents: {}, closeRequest: undefined, draftError: undefined });
    useNotepadStore.setState({ docs: {} });
    useExplorerStore.setState({ tabs: [], activeTabId: null });
    useAppStore.setState({ tabs: [], activeTabId: null });
    const ws = createDefaultWorkspace();
    useWorkspacePlatformStore.setState({ workspaces: [ws], activeWorkspaceId: ws.id });
  });

  it("opens untitled docs, lists open docs across hosts, pins left, and rekeys on Save As", () => {
    const id1 = viewerTabHost.openUntitled({ host: "notepad" }, "");
    const id2 = viewerTabHost.openUntitled({ host: "notepad" }, "world");
    expect(id1).toMatch(/^untitled:/);
    expect(id2).toMatch(/^untitled:/);

    const open = viewerTabHost.listOpenDocs({ host: "notepad" });
    expect(open).toHaveLength(2);
    expect(open[0].untitled).toBe(true);

    // Pinning second tab moves it left ahead of first unpinned tab
    viewerTabHost.pinDoc(id2, true);
    const afterPin = viewerTabHost.listOpenDocs({ host: "notepad" });
    expect(afterPin[0].docKey).toBe(id2);
    expect(afterPin[0].pinned).toBe(true);

    // closeMany with keepPinned preserves pinned id2
    viewerTabHost.closeMany([id1, id2], { keepPinned: true, host: "notepad" });
    const remaining = viewerTabHost.listOpenDocs({ host: "notepad" });
    expect(remaining.map((r) => r.docKey)).toEqual([id2]);

    // Rekey on Save As updates Explorer tab path and title cleanly
    viewerTabHost.rekeyDoc(id2, "/preview/saved-note.txt", "saved-note.txt");
    const rekeyed = viewerTabHost.listOpenDocs({ host: "notepad" });
    expect(rekeyed[0]).toMatchObject({ path: "/preview/saved-note.txt", title: "saved-note.txt", untitled: false });
  });

  it("activates and closes workspace file-viewer tabs", () => {
    const ws = useWorkspacePlatformStore.getState().workspaces[0];
    useWorkspacePlatformStore.getState().openViewerTab(ws.id, {
      path: "/preview/ws-doc.txt",
      kind: "text",
      mode: "notepad",
      title: "ws-doc.txt",
    });
    expect(viewerTabHost.activateDoc("/preview/ws-doc.txt", { host: "workspace", workspaceId: ws.id })).toBe(true);
    expect(viewerTabHost.getActiveDoc({ host: "workspace", workspaceId: ws.id })?.path).toBe("/preview/ws-doc.txt");
    expect(viewerTabHost.closeDoc("/preview/ws-doc.txt", { host: "workspace", workspaceId: ws.id })).toBe(true);
    expect(viewerTabHost.listOpenDocs({ host: "workspace", workspaceId: ws.id })).toHaveLength(0);
  });

  it("routes New from a legacy workspace host to Tao Notepad and preserves formatting", () => {
    const ws = useWorkspacePlatformStore.getState().workspaces[0];
    const u1 = viewerTabHost.openUntitled({ host: "workspace", workspaceId: ws.id }, "", {
      title: "Restored.txt",
      encoding: "GBK",
      eol: "CRLF",
    });
    const u2 = viewerTabHost.openUntitled({ host: "workspace", workspaceId: ws.id }, "");
    expect(viewerTabHost.listOpenDocs({ host: "notepad" })).toHaveLength(2);
    expect(useDocumentStore.getState().documents[u1]).toMatchObject({ encoding: "GBK", eol: "CRLF" });

    viewerTabHost.closeMany([u1, u2], { host: "notepad" });
    expect(viewerTabHost.listOpenDocs({ host: "notepad" })).toHaveLength(0);

    // Dirty Tao Notepad tab guards batch close via closeRequest
    const u3 = viewerTabHost.openUntitled({ host: "notepad" }, "unsaved");
    viewerTabHost.closeMany([u3], { host: "notepad" });
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([u3]);
  });
});
