import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useRecentFilesStore } from "../../stores/app/recentFiles";
import type { FileViewerTabInfo } from "../../types";
import { isDocumentWorkspace, type DocumentWorkspace } from "../documentWorkspaces";
import { isDelimitedFile } from "./classifyFile";
import { documentProvider } from "./documentProvider";
import { documentPathKey } from "./pathIdentity";

export function openDocumentWorkspace(workspace: DocumentWorkspace, viewer: FileViewerTabInfo, title: string): string {
  let id = activateDocumentWorkspaceTab(workspace, viewer.path);
  if (!id) {
    id = `document-${crypto.randomUUID()}`;
    useExplorerStore.getState().openTab({ id, type: "file-viewer", title, closable: true, fileViewer: viewer, fileWorkspace: workspace }, true);
    useAppStore.getState().setActiveSideTab(workspace);
  }
  if (!viewer.readOnlyReason && !viewer.untitled) useRecentFilesStore.getState().recordRecent(viewer.path);
  return id;
}

export function activateDocumentWorkspaceTab(workspace: DocumentWorkspace, path: string): string | undefined {
  const store = useExplorerStore.getState();
  const key = documentPathKey(path);
  const existing = store.tabs.find((tab) => tab.fileWorkspace === workspace && tab.fileViewer
    && documentPathKey(tab.fileViewer.path) === key);
  if (!existing) return undefined;
  store.setActiveTab(existing.id);
  useAppStore.getState().setActiveSideTab(workspace);
  return existing.id;
}

export function workspaceForViewer(viewer: FileViewerTabInfo): DocumentWorkspace | undefined {
  if (viewer.mode === "notepad" || viewer.mode === "source") return "notepad";
  if (viewer.kind === "text" && !isDelimitedFile(viewer.path)) return "notepad";
  const document = viewer.kind === "document";
  const slug = documentProvider(viewer.path, document, document)?.slug;
  return slug && isDocumentWorkspace(slug) ? slug : undefined;
}
