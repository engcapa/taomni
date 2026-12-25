import { beforeEach, describe, expect, it, vi } from "vitest";
import { useExplorerStore } from "./explorerStore";
import { useDocumentStore } from "./documentStore";
import { notepadBackupWrite } from "../lib/notepad/ipc";
import type { Tab } from "../types";

vi.mock("../lib/notepad/ipc", async (original) => ({
  ...await original<typeof import("../lib/notepad/ipc")>(),
  notepadBackupWrite: vi.fn(async ({ content, ...entry }) => ({
    ...entry, id: entry.docId, size: content.length, updatedAt: 1,
  })),
}));

const folder: Tab = { id: "folder", type: "file-browser", title: "docs", closable: true, fileBrowser: { initialPath: "/docs", explorer: true } };
const viewer: Tab = { id: "viewer", type: "file-viewer", title: "notes.txt", closable: true, fileViewer: { path: "/docs/notes.txt", kind: "text", source: "local" } };

beforeEach(() => {
  localStorage.clear();
  useExplorerStore.setState({ tabs: [], activeTabId: null });
  useDocumentStore.setState({ documents: {}, closeRequest: undefined });
});

describe("dedicated Explorer tab state", () => {
  it("opens viewers beside their source and preserves navigation metadata", () => {
    const store = useExplorerStore.getState();
    store.openTab(folder);
    store.openTab(viewer, true);
    expect(useExplorerStore.getState().tabs.map((tab) => tab.id)).toEqual(["folder", "viewer"]);
    useExplorerStore.getState().updateExplorerPath("folder", "/docs/sub", "sub");
    useExplorerStore.getState().updateViewerMode("viewer", "source");
    expect(useExplorerStore.getState().tabs[0]).toMatchObject({ title: "sub", fileBrowser: { initialPath: "/docs/sub" } });
    expect(useExplorerStore.getState().tabs[1].fileViewer?.mode).toBe("source");
    useExplorerStore.getState().moveTab("viewer", 0);
    expect(useExplorerStore.getState().activeTabId).toBe("viewer");
  });

  it("closes viewers and selects a neighbouring remaining tab", () => {
    const store = useExplorerStore.getState();
    store.openTab(folder);
    store.openTab(viewer, true);
    store.closeTab("viewer");
    expect(useExplorerStore.getState()).toMatchObject({ tabs: [folder], activeTabId: "folder" });
    store.closeTab("folder");
    expect(useExplorerStore.getState()).toMatchObject({ tabs: [], activeTabId: null });
  });

  it("defers dirty Markdown viewer closure to the shared save/discard guard", async () => {
    const fileViewer = { path: "/docs/notes.md", kind: "markdown" as const };
    useExplorerStore.getState().openTab({ ...viewer, fileViewer });
    await useDocumentStore.getState().open(fileViewer.path);
    useDocumentStore.setState((state) => {
      const document = Object.values(state.documents)[0];
      if (!document) return state;
      return { documents: { ...state.documents, [document.key]: { ...document, loading: false, dirty: true, content: "draft" } } };
    });
    useExplorerStore.getState().closeTab("viewer");
    expect(useExplorerStore.getState().tabs).toHaveLength(1);
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([fileViewer.path]);
    useDocumentStore.getState().closeRequest?.cancel?.();
    useDocumentStore.setState({ closeRequest: undefined });
    useExplorerStore.getState().closeTab("viewer");
    useDocumentStore.getState().closeRequest?.proceed();
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
  });

  it("prompts before closing a dirty untitled draft or local text file in File Explorer", async () => {
    const untitledPath = "untitled:explorer-draft-1";
    useDocumentStore.getState().createUntitled(untitledPath, { content: "unsaved draft" });
    useExplorerStore.getState().openTab({
      id: "explorer-untitled",
      type: "file-viewer",
      title: "Untitled 1",
      closable: true,
      fileViewer: { path: untitledPath, kind: "text", mode: "notepad", source: "local", untitled: true, title: "Untitled 1" },
    });

    useExplorerStore.getState().closeTab("explorer-untitled");
    expect(useExplorerStore.getState().tabs).toHaveLength(1);
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([untitledPath]);
    useDocumentStore.getState().closeRequest?.cancel?.();
    useDocumentStore.setState({ closeRequest: undefined });
    expect(useExplorerStore.getState().tabs).toHaveLength(1);

    useExplorerStore.getState().closeTab("explorer-untitled");
    const untitledRequest = useDocumentStore.getState().closeRequest!;
    useDocumentStore.setState({ closeRequest: undefined });
    untitledRequest.proceed();
    expect(useExplorerStore.getState().tabs).toHaveLength(0);

    await useDocumentStore.getState().open(viewer.fileViewer!.path);
    useDocumentStore.setState((state) => {
      const document = state.documents[viewer.fileViewer!.path];
      if (!document) return state;
      return { documents: { ...state.documents, [document.key]: { ...document, loading: false, dirty: true, content: "edited" } } };
    });
    useExplorerStore.getState().openTab(viewer);
    useExplorerStore.getState().closeTab("viewer");
    expect(useExplorerStore.getState().tabs).toHaveLength(1);
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([viewer.fileViewer!.path]);
  });

  it("prompts before closing dirty untitled drafts and local files in the Tao Notepad workspace", async () => {
    const untitledPath = "untitled:notepad-workspace-draft";
    useDocumentStore.getState().createUntitled(untitledPath, { content: "notepad draft" });
    useExplorerStore.getState().openTab({
      id: "notepad-untitled",
      type: "file-viewer",
      title: "Untitled 1",
      closable: true,
      fileWorkspace: "notepad",
      fileViewer: { path: untitledPath, kind: "text", mode: "notepad", source: "local", untitled: true, title: "Untitled 1" },
    });

    useExplorerStore.getState().closeTab("notepad-untitled");
    expect(useExplorerStore.getState().tabs).toHaveLength(1);
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([untitledPath]);
    expect(notepadBackupWrite).not.toHaveBeenCalled();
    useDocumentStore.getState().closeRequest?.cancel?.();
    useDocumentStore.setState({ closeRequest: undefined });
    expect(useExplorerStore.getState().tabs).toHaveLength(1);

    await useDocumentStore.getState().open(viewer.fileViewer!.path);
    useDocumentStore.setState((state) => {
      const document = state.documents[viewer.fileViewer!.path];
      if (!document) return state;
      return { documents: { ...state.documents, [document.key]: { ...document, loading: false, dirty: true, content: "notepad edited" } } };
    });
    useExplorerStore.getState().openTab({ ...viewer, id: "notepad-local", fileWorkspace: "notepad" });

    useExplorerStore.getState().closeTabs(["notepad-untitled", "notepad-local"]);
    expect(useExplorerStore.getState().tabs).toHaveLength(2);
    expect(useDocumentStore.getState().closeRequest?.paths).toEqual([untitledPath, viewer.fileViewer!.path]);
    const batchRequest = useDocumentStore.getState().closeRequest!;
    useDocumentStore.setState({ closeRequest: undefined });
    batchRequest.proceed();
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
  });
});
