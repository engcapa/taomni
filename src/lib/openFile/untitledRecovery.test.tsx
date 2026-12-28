import { cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { NotepadBackupEntry } from "../notepad/ipc";
import type { Tab } from "../../types";

const docId = "untitled:previous";
const entry: NotepadBackupEntry = {
  id: "native-previous", docId, path: null, name: "From backup", encoding: "UTF-8",
  bom: false, eol: "CRLF", savedHash: "", updatedAt: 1223, size: 6,
};
const viewer: Tab = {
  id: "explorer-viewer-previous", type: "file-viewer", title: "Existing draft", closable: true,
  fileViewer: { path: docId, mode: "notepad", kind: "text", source: "local", untitled: true },
};
const backup = { entry, content: "native" };
const { list, read, session } = vi.hoisted(() => ({ list: vi.fn(), read: vi.fn(), session: vi.fn() }));

vi.mock("../notepad/ipc", async (original) => ({
  ...await original<typeof import("../notepad/ipc")>(),
  notepadBackupList: list,
  notepadBackupRead: read,
}));
vi.mock("../notepad/persistence/sessionManager", () => ({ loadSessionFromDisk: session }));

beforeEach(() => {
  vi.resetModules();
  localStorage.clear();
  list.mockReset().mockResolvedValue([entry]);
  read.mockReset().mockResolvedValue(backup);
  session.mockReset().mockResolvedValue(null);
});
afterEach(async () => {
  cleanup();
  const { cancelWorkspacePlatformPersistence } = await import("../../stores/workspacePlatformPersistence");
  cancelWorkspacePlatformPersistence();
});

async function setup() {
  // Keep the initial Vite transform of the real open-file graph outside
  // Testing Library's deadline for the asynchronous recovery assertions.
  await import("./index");
  const { useExplorerTabRecovery } = await import("../explorer/useExplorerTabRecovery");
  const { useViewerRecovery, VIEWER_TABS_KEY } = await import("./useViewerRecovery");
  const { useExplorerStore } = await import("../../stores/explorerStore");
  const { useAppStore } = await import("../../stores/appStore");
  const { useDocumentStore } = await import("../../stores/documentStore");
  const { useNotepadPreferences } = await import("../../stores/notepadPreferences");
  useNotepadPreferences.setState({ restoreSessionOnStartup: true });
  useExplorerStore.setState({ tabs: [], activeTabId: null, activeDocumentTabs: {} });
  useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "home" });
  useDocumentStore.setState({ documents: {} });
  const start = () => renderHook(() => {
    useExplorerTabRecovery();
    useViewerRecovery();
  });
  return { start, app: useAppStore, explorer: useExplorerStore, docs: useDocumentStore, VIEWER_TABS_KEY };
}

it("keeps a background Explorer draft in its original tab until opened", async () => {
  const { start, app, explorer, docs } = await setup();
  const folder: Tab = {
    id: "folder", type: "file-browser", title: "docs", closable: true, fileBrowser: { initialPath: "/docs" },
  };
  localStorage.setItem("taomni.explorer.tabs.v1", JSON.stringify({
    tabs: [folder, viewer], activeTabId: viewer.id, foreground: null,
  }));
  start();
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(explorer.getState().tabs.map(tab => tab.id)).toEqual([folder.id, viewer.id]);
  expect(app.getState().activeSideTab).toBe("home");
  expect(read).not.toHaveBeenCalled();
  await docs.getState().open(docId);
  expect(docs.getState().documents[docId]).toMatchObject({ content: "native", dirty: true, eol: "CRLF" });
  expect(read).toHaveBeenCalledExactlyOnceWith(entry.id);
});

it("recognizes a restored main viewer even before its document mounts", async () => {
  const { start, app, explorer, VIEWER_TABS_KEY } = await setup();
  localStorage.setItem(VIEWER_TABS_KEY, JSON.stringify({ tabs: [viewer], activeTabId: null }));
  start();
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(app.getState().tabs.map(tab => tab.id)).toEqual([viewer.id]);
  expect(explorer.getState().tabs).toEqual([]);
  expect(read).not.toHaveBeenCalled();
});

it("restores an unclaimed backup once as an editable Notepad tab", async () => {
  const { start, explorer, docs } = await setup();
  list.mockResolvedValue([entry, entry]);
  start();
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(explorer.getState().tabs).toMatchObject([{ fileWorkspace: "notepad", fileViewer: { path: docId } }]);
  expect(docs.getState().documents[docId]).toMatchObject({ content: "native", dirty: true, eol: "CRLF" });
  expect(read).toHaveBeenCalledExactlyOnceWith(entry.id);
});

it("does not overwrite a newer edit or publish another tab when the disk read arrives late", async () => {
  const { start, explorer, docs } = await setup();
  let complete!: (result: typeof backup) => void;
  read.mockReturnValue(new Promise<typeof backup>(resolve => { complete = resolve; }));
  start();
  await waitFor(() => expect(read).toHaveBeenCalled());
  explorer.getState().openTab(viewer);
  docs.getState().createUntitled(docId, { content: "new draft", dirty: true });
  complete(backup);
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(explorer.getState().tabs).toEqual([viewer]);
  expect(docs.getState().documents[docId]).toMatchObject({ content: "new draft", dirty: true });
});

it("rejects a backup whose entry no longer identifies the document that was listed", async () => {
  const { start, explorer, docs } = await setup();
  read.mockResolvedValue({ entry: { ...entry, docId: "untitled:other" }, content: "other" });
  start();
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(explorer.getState().tabs).toEqual([]);
  expect(docs.getState().documents).toEqual({});
});

it("does not recreate a recovered draft closed while the backup list was pending", async () => {
  const { start, explorer } = await setup();
  let complete!: (result: NotepadBackupEntry[]) => void;
  list.mockReturnValue(new Promise<NotepadBackupEntry[]>(resolve => { complete = resolve; }));
  explorer.getState().openTab(viewer);
  start();
  await waitFor(() => expect(list).toHaveBeenCalled());
  explorer.getState().closeTab(viewer.id);
  complete([entry]);
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(explorer.getState().tabs).toEqual([]);
  expect(read).not.toHaveBeenCalled();
});

it("drops late results when automatic recovery is switched off during the read", async () => {
  const { start, explorer, docs } = await setup();
  const { useNotepadPreferences } = await import("../../stores/notepadPreferences");
  let complete!: (result: typeof backup) => void;
  read.mockReturnValue(new Promise<typeof backup>(resolve => { complete = resolve; }));
  start();
  await waitFor(() => expect(read).toHaveBeenCalled());
  useNotepadPreferences.setState({ restoreSessionOnStartup: false });
  complete(backup);
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(explorer.getState().tabs).toEqual([]);
  expect(docs.getState().documents).toEqual({});
});

it("respects an existing viewer in an inactive workspace before the editor mounts", async () => {
  const { start, explorer, app } = await setup();
  const { useWorkspacePlatformStore } = await import("../../stores/workspacePlatformStore");
  const platform = useWorkspacePlatformStore.getState();
  const original = platform.createWorkspace({ name: "Original" });
  const existing = platform.openViewerTab(original.id, viewer.fileViewer!);
  const other = platform.createWorkspace({ name: "Foreground" });
  platform.setActiveWorkspace(other.id);
  start();
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(existing.kind).toBe("viewer");
  expect(platform.getWorkspace(original.id)?.openTabs).toContainEqual(existing);
  expect(useWorkspacePlatformStore.getState().activeWorkspaceId).toBe(other.id);
  expect(app.getState().activeSideTab).toBe("home");
  expect(explorer.getState().tabs).toEqual([]);
  expect(read).not.toHaveBeenCalled();
});

it("keeps a workspace draft beside a retired HTML tab through persisted viewer migration", async () => {
  const { start, app, explorer, docs } = await setup();
  const { useWorkspacePlatformStore, PLATFORM_WORKSPACES_STORAGE_KEY } = await import("../../stores/workspacePlatformStore");
  const platform = useWorkspacePlatformStore.getState();
  const original = platform.createWorkspace({ name: "Recovered" });
  const draft = platform.openViewerTab(original.id, viewer.fileViewer!);
  platform.openViewerTab(original.id, { path: "/reports/old.htm", kind: "html", mode: "taomni", source: "local" });
  const foreground = platform.createWorkspace({ name: "Foreground" });
  window.dispatchEvent(new Event("pagehide"));
  expect(localStorage.getItem(PLATFORM_WORKSPACES_STORAGE_KEY)).toContain(docId);
  platform.reloadFromStorage();
  start();
  await waitFor(() => expect(session).toHaveBeenCalled());
  expect(platform.getWorkspace(original.id)).toMatchObject({ openTabs: [draft], activeTabId: draft.id });
  expect(useWorkspacePlatformStore.getState().activeWorkspaceId).toBe(foreground.id);
  expect(app.getState().activeSideTab).toBe("home");
  expect(explorer.getState().tabs).toEqual([]);
  expect(read).not.toHaveBeenCalled();
  await docs.getState().open(docId);
  expect(read).toHaveBeenCalledExactlyOnceWith(entry.id);
  expect(docs.getState().documents[docId]).toMatchObject({ content: "native", dirty: true });
});
