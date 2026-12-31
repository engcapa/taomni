import { workspaceDurableCodeDefinition } from "../lib/workspaceFileTarget";
import type { WorkspacePlatformState } from "./workspacePlatformStore";
import { enqueuePendingLocalHtml, type PendingLocalHtmlRef } from "../lib/openFile/localHtmlRecovery";
import { hasLegacyWorkspaceViewer, hideDeferredWorkspacePreviews, migrateLocalViewerTabs } from "./legacyWorkspaceViewers";

export const PLATFORM_WORKSPACES_STORAGE_KEY = "taomni.platformWorkspaces.v1";
type Metadata = Pick<WorkspacePlatformState, "workspaces" | "activeWorkspaceId" | "createdNodes">;

let pending: Metadata | null = null;
let timer: number | null = null;
let observedStorage: string | null = null;
let deferredPreviews: PendingLocalHtmlRef[] = [];

export function observeWorkspacePlatformStorage(raw: string | null): void {
  observedStorage = raw;
  deferredPreviews = [];
}

function backupWorkspaceViewers(raw: string): boolean {
  const key = PLATFORM_WORKSPACES_STORAGE_KEY + ".beforeMixedEditors";
  try {
    if (!localStorage.getItem(key)) localStorage.setItem(key, raw);
    return !!localStorage.getItem(key);
  } catch { return false; }
}

export function recoverWorkspaceViewers(workspaces: Metadata["workspaces"], raw: string): Metadata["workspaces"] {
  if (!workspaces.some(hasLegacyWorkspaceViewer)) return workspaces;
  const deferred = deferredPreviews;
  const restored = backupWorkspaceViewers(raw) ? workspaces.map(migrateLocalViewerTabs) : workspaces;
  // The normal conversion kept its input intact wherever storage failed.
  // Only remove retired previews in memory, keeping all other hosts usable.
  return restored.map((workspace) => hideDeferredWorkspacePreviews(workspace, deferred));
}

/** Explicit reloads replace local state, including any queued older snapshot. */
export function cancelWorkspacePlatformPersistence(): void {
  if (typeof window === "undefined") return;
  if (timer !== null) window.clearTimeout(timer);
  timer = null;
  pending = null;
  window.removeEventListener("beforeunload", flushWorkspacePlatformPersistence);
  window.removeEventListener("pagehide", flushWorkspacePlatformPersistence);
}

function flushWorkspacePlatformPersistence(): void {
  const snapshot = pending;
  cancelWorkspacePlatformPersistence();
  if (!snapshot) return;
  try {
    // Another window/import may have replaced storage since our last read.
    // Never overwrite it with an older queued snapshot during page teardown.
    const original = observedStorage;
    if (window.localStorage.getItem(PLATFORM_WORKSPACES_STORAGE_KEY) !== original) return;
    const deferred = deferredPreviews;
    if (deferred.length) {
      if (!original || !backupWorkspaceViewers(original) || !enqueuePendingLocalHtml(deferred)) return;
      // A pending-list notification can synchronously load another profile
      // or queue a newer set of tabs. Respect both before touching metadata.
      if (deferredPreviews !== deferred || localStorage.getItem(PLATFORM_WORKSPACES_STORAGE_KEY) !== original) return;
      deferredPreviews = [];
      if (pending) return;
    }
    const serialized = JSON.stringify({
      version: 1,
      workspaces: snapshot.workspaces.map((workspace) => {
        const openTabs = workspace.openTabs.filter((tab) => !tab.transient);
        // A close may remove the transient tab before context catches up.
        const codeWorkspace = workspaceDurableCodeDefinition(workspace.codeWorkspace);
        return { ...workspace, codeWorkspace, openTabs, activeTabId: openTabs.some((tab) => tab.id === workspace.activeTabId)
          ? workspace.activeTabId : openTabs[0]?.id ?? "" };
      }),
      activeWorkspaceId: snapshot.activeWorkspaceId,
      createdNodes: snapshot.createdNodes,
    });
    window.localStorage.setItem(PLATFORM_WORKSPACES_STORAGE_KEY, serialized);
    observedStorage = serialized;
  } catch {
    // Match the existing metadata contract: retain memory state; a later
    // mutation retries storage. Dirty text has its own synchronous journal.
  }
}

/**
 * Tabs/roots are immutable metadata; keep serialization and WebView storage
 * off the activation stack. Coalesce bursts without postponing indefinitely
 * during continuous input. Window teardown flushes even the last action.
 */
export function persistWorkspacePlatformMetadata(state: Metadata): void {
  if (typeof window === "undefined") return;
  pending = { workspaces: state.workspaces, activeWorkspaceId: state.activeWorkspaceId, createdNodes: state.createdNodes };
  if (timer !== null) return;
  window.addEventListener("beforeunload", flushWorkspacePlatformPersistence);
  window.addEventListener("pagehide", flushWorkspacePlatformPersistence);
  timer = window.setTimeout(flushWorkspacePlatformPersistence, 300);
}
