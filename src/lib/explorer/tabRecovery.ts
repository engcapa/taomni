import { workspaceForViewer } from "../openFile/openDocumentWorkspace";
import { isDocumentWorkspace, type DocumentWorkspace } from "../documentWorkspaces";
import type { Tab } from "../../types";
import { supportsFileViewer } from "../openFile/classifyFile";
import { convertLegacyExplorerTabs, enqueuePendingLocalHtml, isDurableFileViewer } from "../openFile/localHtmlRecovery";

export const EXPLORER_TABS_KEY = "taomni.explorer.tabs.v1";
export const EXPLORER_RESTORE_KEY = "taomni.explorer.restoreTabs.v1";
export const EXPLORER_RESTORE_EVENT = "taomni:explorer-restore-preference";

export type ExplorerRecoveryForeground = { kind: "main"; tabId: string }
  | { kind: "workspace"; workspaceId: string; tabId: string } | null;

export interface ExplorerTabSnapshot {
  tabs: Tab[];
  activeTabId: string | null;
  foreground?: ExplorerRecoveryForeground;
  activeDocumentTabs?: Partial<Record<DocumentWorkspace, string>>;
}

export function readExplorerRestoreEnabled(): boolean {
  try { return localStorage.getItem(EXPLORER_RESTORE_KEY) !== "false"; } catch { return true; }
}

export function setExplorerRestoreEnabled(enabled: boolean): void {
  try {
    localStorage.setItem(EXPLORER_RESTORE_KEY, String(enabled));
    if (!enabled) localStorage.removeItem(EXPLORER_TABS_KEY);
  } catch { /* Storage can be unavailable in a restricted WebView; keep the UI usable. */ }
  window.dispatchEvent(new Event(EXPLORER_RESTORE_EVENT));
}

function durableTab(tab: Tab): boolean {
  if (tab.type === "file-browser") return !!tab.fileBrowser;
  return tab.type === "file-viewer" && !!tab.fileViewer && (!tab.fileViewer.source || tab.fileViewer.source === "local")
    && isDurableFileViewer(tab.fileViewer);
}

/** Recovery metadata contains no credentials, copied files, selection or tasks. */
export function explorerTabSnapshot(tabs: readonly Tab[], activeTabId: string | null, foreground?: ExplorerRecoveryForeground, activeDocumentTabs?: ExplorerTabSnapshot["activeDocumentTabs"]): ExplorerTabSnapshot {
  return {
    ...(activeDocumentTabs ? { activeDocumentTabs } : {}),
    ...(foreground === undefined ? {} : { foreground }),
    tabs: tabs.filter(durableTab).map((tab) => tab.type === "file-browser" ? {
      id: tab.id, type: "file-browser", title: tab.title, closable: true,
      ...(tab.sessionId ? { sessionId: tab.sessionId } : {}),
      fileBrowser: { initialPath: tab.fileBrowser!.initialPath, explorer: true },
    } : {
      id: tab.id, type: "file-viewer", title: tab.title, closable: true,
      fileViewer: { ...tab.fileViewer! },
      ...(tab.fileWorkspace ? { fileWorkspace: tab.fileWorkspace } : {}),
    }),
    activeTabId,
  };
}

export function readExplorerTabSnapshot(): ExplorerTabSnapshot {
  try {
    const value = JSON.parse(localStorage.getItem(EXPLORER_TABS_KEY) ?? "null") as ExplorerTabSnapshot | null;
    const ids = new Set<string>();
    const tabs = (Array.isArray(value?.tabs) ? value.tabs : []).filter((tab) => {
      if (!tab || typeof tab.id !== "string" || !tab.id || ids.has(tab.id) || typeof tab.title !== "string") return false;
      const validBrowser = tab.type === "file-browser" && typeof tab.fileBrowser?.initialPath === "string" && !!tab.fileBrowser.initialPath;
      const validViewer = tab.type === "file-viewer" && !!tab.fileViewer && typeof tab.fileViewer.path === "string"
        && supportsFileViewer(tab.fileViewer.kind) && (!tab.fileViewer.source || tab.fileViewer.source === "local");
      if (!validBrowser && !validViewer) return false;
      ids.add(tab.id);
      return true;
    });
    const raw = value?.foreground;
    const foreground: ExplorerRecoveryForeground | undefined = raw === undefined ? undefined
      : raw?.kind === "main" && typeof raw.tabId === "string" ? { kind: "main", tabId: raw.tabId }
      : raw?.kind === "workspace" && typeof raw.workspaceId === "string" && typeof raw.tabId === "string"
        ? { kind: "workspace", workspaceId: raw.workspaceId, tabId: raw.tabId } : null;
    const migrated = tabs.map((tab) => {
      // Explicit Explorer viewers stay on the surface where they were opened.
      // Legacy viewer IDs still need the original document workspace migration.
      if (!tab.fileViewer || (!tab.fileWorkspace && tab.id.startsWith("explorer-viewer-"))) return tab;
      const workspace = workspaceForViewer(tab.fileViewer);
      return { ...tab, fileWorkspace: workspace, fileViewer: {
        ...tab.fileViewer, ...(workspace === "notepad" ? { kind: "text" as const, mode: tab.fileViewer.mode === "source" ? "source" as const : "notepad" as const } : {}),
      } };
    });
    const activeDocumentTabs: ExplorerTabSnapshot["activeDocumentTabs"] = {};
    for (const [workspace, id] of Object.entries(value?.activeDocumentTabs ?? {})) {
      if (isDocumentWorkspace(workspace) && migrated.some((tab) => tab.fileWorkspace === workspace && tab.id === id)) {
        activeDocumentTabs[workspace] = id;
      }
    }
    const rawSnapshot: ExplorerTabSnapshot = {
      tabs: migrated,
      activeTabId: typeof value?.activeTabId === "string" ? value.activeTabId : null,
      ...(foreground === undefined ? {} : { foreground }),
      ...(activeDocumentTabs === undefined ? {} : { activeDocumentTabs }),
    };
    // Retired HTML preview tabs become explicit pending local references. The
    // cleaned Explorer snapshot is written back only after that pending list
    // committed; the old record stays intact for retry on storage failure.
    const converted = convertLegacyExplorerTabs(rawSnapshot);
    const snapshot = explorerTabSnapshot(
      converted.snapshot.tabs,
      converted.snapshot.activeTabId,
      converted.snapshot.foreground,
      converted.snapshot.activeDocumentTabs,
    );
    if (converted.pending.length || converted.changed) {
      if (enqueuePendingLocalHtml(converted.pending)) {
        try { localStorage.setItem(EXPLORER_TABS_KEY, JSON.stringify(snapshot)); } catch { /* Retry next launch. */ }
      }
    }
    return snapshot;
  } catch { return { tabs: [], activeTabId: null }; }
}

export function writeExplorerTabSnapshot(tabs: readonly Tab[], activeTabId: string | null, foreground?: ExplorerRecoveryForeground, activeDocumentTabs?: ExplorerTabSnapshot["activeDocumentTabs"]): void {
  if (!readExplorerRestoreEnabled()) return;
  localStorage.setItem(EXPLORER_TABS_KEY, JSON.stringify(explorerTabSnapshot(tabs, activeTabId, foreground, activeDocumentTabs)));
}
