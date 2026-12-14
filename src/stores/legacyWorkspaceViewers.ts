import { relativePathWithinRoot, looseIdForPath } from "../components/editor/workspace/model/paths";
import { workspaceFileTabId, workspaceFileTabRef } from "../lib/workspaceFileTarget";
import type { PlatformWorkspace, WorkspaceIsolatedTab } from "./workspacePlatformStore";

/** Convert durable local viewer records only. Never turn a temporary attachment
 * or a protected viewer into a writable project path during upgrade. */
export function migrateLocalViewerTabs(workspace: PlatformWorkspace): PlatformWorkspace {
  if (!workspace.openTabs.some((tab) => tab.kind === "viewer" && tab.fileViewer)) return workspace;
  const openTabs: WorkspaceIsolatedTab[] = [];
  const seen = new Set<string>();
  let activeTabId = workspace.activeTabId;
  for (const tab of workspace.openTabs) {
    const viewer = tab.kind === "viewer" ? tab.fileViewer : undefined;
    let item = tab;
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
  return { ...workspace, openTabs, activeTabId };
}
