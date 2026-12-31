import { relativePathWithinRoot, looseIdForPath } from "../components/editor/workspace/model/paths";
import { workspaceFileTabId, workspaceFileTabRef } from "../lib/workspaceFileTarget";
import { isUntitledKey } from "../lib/openFile/pathIdentity";
import {
  enqueuePendingLocalHtml, isRetiredPreviewViewer, type PendingLocalHtmlRef, workspacePendingRef,
} from "../lib/openFile/localHtmlRecovery";
import type { PlatformWorkspace, WorkspaceIsolatedTab } from "./workspacePlatformStore";

// Older migrations could turn an untitled Notepad viewer into a loose file.
// Recognize only the complete generated shape. Other provider references can
// use untitled: URIs without representing a local draft.
function migratedDraft(tab: WorkspaceIsolatedTab): string | undefined {
  const ref = tab.editorFile;
  if (tab.kind !== "file" || tab.transient || tab.fileViewer || tab.preferredEditor !== "notepad"
    || ref?.kind !== "loose" || typeof ref.path !== "string" || !isUntitledKey(ref.path)
    || tab.filePath !== ref.path || tab.rootFolderId || ref.id !== looseIdForPath(ref.path)
    || tab.id !== workspaceFileTabId(tab.workspaceId, ref)) return;
  return ref.path;
}

export function hasLegacyWorkspaceViewer(workspace: PlatformWorkspace): boolean {
  return workspace.openTabs.some((tab) => (tab.kind === "viewer" && tab.fileViewer) || migratedDraft(tab));
}

function retirePreview(tab: WorkspaceIsolatedTab, references: PendingLocalHtmlRef[]): boolean {
  const viewer = tab.kind === "viewer" ? tab.fileViewer : undefined;
  if (!viewer || !isRetiredPreviewViewer(viewer)) return false;
  if (typeof viewer.path === "string") {
    const item = workspacePendingRef(viewer.path, "workspace-tabs", {
      source: viewer.source ?? "local", readOnlyReason: viewer.readOnlyReason,
    });
    if (item) references.push(item);
  }
  return true;
}

/** A failed backup or pending-list write leaves the original on disk. Never
 * mount its retired previews in the ordinary source reader while waiting. */
export function hideDeferredWorkspacePreviews(
  workspace: PlatformWorkspace,
  references: PendingLocalHtmlRef[],
): PlatformWorkspace {
  const openTabs = workspace.openTabs.filter((tab) => !retirePreview(tab, references));
  if (openTabs.length === workspace.openTabs.length) return workspace;
  const activeTabId = openTabs.some((tab) => tab.id === workspace.activeTabId)
    ? workspace.activeTabId : openTabs[0]?.id ?? null;
  return { ...workspace, openTabs, activeTabId };
}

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
  if (!hasLegacyWorkspaceViewer(workspace)) return workspace;
  const openTabs: WorkspaceIsolatedTab[] = [];
  const references: PendingLocalHtmlRef[] = [];
  const seen = new Set<string>();
  let activeTabId = workspace.activeTabId;
  let removedActive = false;
  for (const tab of workspace.openTabs) {
    const draft = migratedDraft(tab);
    if (draft) {
      openTabs.push({
        ...tab, kind: "viewer", editorFile: undefined, preferredEditor: undefined,
        fileViewer: { path: draft, mode: "notepad", kind: "text", source: "local", untitled: true, title: tab.title },
      });
      continue;
    }
    const viewer = tab.kind === "viewer" ? tab.fileViewer : undefined;
    let item = tab;
    if (retirePreview(tab, references)) {
      if (tab.id === workspace.activeTabId) removedActive = true;
      continue;
    }
    if (typeof viewer?.path === "string" && viewer.path && !isUntitledKey(viewer.path)
      && (!viewer.source || viewer.source === "local") && !viewer.readOnlyReason) {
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
  if (!enqueuePendingLocalHtml(references)) {
    // Pending references could not be stored; keep the old workspace record so
    // the conversion is retried on the next launch instead of losing the paths.
    return workspace;
  }
  if (removedActive && !openTabs.some((tab) => tab.id === activeTabId)) {
    activeTabId = openTabs[0]?.id ?? null;
  }
  return { ...workspace, openTabs, activeTabId };
}
