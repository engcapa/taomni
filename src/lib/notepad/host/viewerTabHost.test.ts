import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "../../../stores/appStore";
import { useDocumentStore } from "../../../stores/documentStore";
import { useExplorerStore } from "../../../stores/explorerStore";
import { useNotepadStore } from "../../../stores/notepadStore";
import { createDefaultWorkspace, useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { keepViewerDrafts } from "../../openFile/closeGuard";
import { notepadBackupWrite } from "../ipc";
import { viewerTabHost } from "./viewerTabHost";

vi.mock("../ipc", async (original) => ({
  ...await original<typeof import("../ipc")>(),
  notepadBackupWrite: vi.fn(async ({ content, ...entry }) => ({
    ...entry, id: entry.docId, size: content.length, updatedAt: 1,
  })),
}));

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

  it("routes legacy New to Tao Notepad and prompts before keeping draft text and formatting on batch close", async () => {
    const ws = useWorkspacePlatformStore.getState().workspaces[0];
    const u1 = viewerTabHost.openUntitled({ host: "workspace", workspaceId: ws.id }, "unsaved", {
      title: "Restored.txt",
      encoding: "GBK",
      eol: "CRLF",
    });
    const u2 = viewerTabHost.openUntitled({ host: "workspace", workspaceId: ws.id }, "another draft");
    expect(viewerTabHost.listOpenDocs({ host: "workspace", workspaceId: ws.id })).toHaveLength(0);
    expect(viewerTabHost.listOpenDocs({ host: "notepad" })).toHaveLength(2);
    expect(useDocumentStore.getState().documents[u1]).toMatchObject({ encoding: "GBK", eol: "CRLF" });

    viewerTabHost.closeMany([u1, u2], { host: "notepad" });
    const request = useDocumentStore.getState().closeRequest;
    expect(request?.paths).toEqual([u1, u2]);
    expect(viewerTabHost.listOpenDocs({ host: "notepad" })).toHaveLength(2);
    await expect(keepViewerDrafts(request!.paths)).resolves.toBe(true);
    useDocumentStore.setState({ closeRequest: undefined });
    request!.proceed();
    expect(viewerTabHost.listOpenDocs({ host: "notepad" })).toHaveLength(0);
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({
      docId: u1, name: "Restored.txt", content: "unsaved", encoding: "GBK", eol: "CRLF",
    }));
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({ docId: u2, content: "another draft" }));
  });
});
