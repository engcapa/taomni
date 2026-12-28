import { relativePathWithinRoot, looseIdForPath } from "../components/editor/workspace/model/paths";
import { workspaceFileTabId, workspaceFileTabRef } from "../lib/workspaceFileTarget";
import {
  commitWorkspacePendingLocalHtml, isRetiredPreviewViewer, rollbackWorkspacePendingLocalHtml,
  stageWorkspacePendingLocalHtml, workspacePendingRef,
} from "../lib/openFile/localHtmlRecovery";
import type { PlatformWorkspace, WorkspaceIsolatedTab } from "./workspacePlatformStore";

/**
 * Convert durable local viewer records only. Never turn a temporary attachment
 * or a protected viewer into a writable project path during upgrade.
 *
 * Legacy HTML preview viewer tabs are not carried into the new workspace: they
 * become explicit pending local references (`needsOpen`) so the first launch
 * never runs author scripts. Source/Notepad HTML tabs keep the file-tab
 * `preferredEditor: "notepad"` path. Temporary HTML copies are dropped.
 */
export function migrateLocalViewerTabs(workspace: PlatformWorkspace): PlatformWorkspace {
  if (!workspace.openTabs.some((tab) => tab.kind === "viewer" && tab.fileViewer)) return workspace;
  const openTabs: WorkspaceIsolatedTab[] = [];
  const seen = new Set<string>();
  let activeTabId = workspace.activeTabId;
  let removedActive = false;
  for (const tab of workspace.openTabs) {
    const viewer = tab.kind === "viewer" ? tab.fileViewer : undefined;
    let item = tab;
    if (viewer && isRetiredPreviewViewer(viewer)) {
      const source = viewer.source ?? "local";
      if (source === "local" && viewer.path) {
        const pending = workspacePendingRef(viewer.path, "workspace-tabs", {
          source,
          readOnlyReason: viewer.readOnlyReason,
        });
        if (pending) stageWorkspacePendingLocalHtml(pending);
      }
      if (tab.id === workspace.activeTabId) removedActive = true;
      continue;
    }
    if (viewer?.path && (!viewer.source || viewer.source === "local") && !viewer.readOnlyReason) {
      const path = viewer.path;
      let ref = workspaceFileTabRef(tab);
      for (const root of workspace.rootFolders) {
        const relative = relativePathWithinRoot(root.path, path);
        if (relative) {
          ref = { kind: "root", rootId: root.id, path: relative };
          break;
        }
      }
      ref ??= { kind: "loose", id: looseIdForPath(path), path };
      item = {
        ...tab, id: workspaceFileTabId(workspace.id, ref), kind: "file", editorFile: ref,
        rootFolderId: ref.kind === "root" ? ref.rootId : undefined,
        filePath: ref.path, fileViewer: undefined,
        preferredEditor: viewer.mode === "notepad" || viewer.mode === "source" ? "notepad" : undefined,
      };
      if (tab.id === workspace.activeTabId) activeTabId = item.id;
    }
    if (item.kind === "file") {
      if (seen.has(item.id)) {
        if (item.preferredEditor) {
          const existing = openTabs.findIndex((candidate) => candidate.id === item.id);
          openTabs[existing] = { ...openTabs[existing], preferredEditor: item.preferredEditor };
        }
        continue;
      }
      seen.add(item.id);
    }
    openTabs.push(item);
  }
  if (!commitWorkspacePendingLocalHtml()) {
    // Pending references could not be stored; keep the old workspace record so
    // the conversion is retried on the next launch instead of losing the paths.
    rollbackWorkspacePendingLocalHtml();
    return workspace;
  }
  if (removedActive && !openTabs.some((tab) => tab.id === activeTabId)) {
    activeTabId = openTabs[0]?.id ?? null;
  }
  return { ...workspace, openTabs, activeTabId };
}
