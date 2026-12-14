import { workspaceFileTabId, workspaceFileTabRef } from "../../lib/workspaceFileTarget";
import { useCallback, useDeferredValue, useEffect, useMemo, useRef } from "react";
import { fileKey } from "../editor/workspace/codeWorkspaceModel";
import type { WorkspaceFileMenu, WorkspaceHostIntegration, WorkspaceHostSnapshot } from "../editor/workspace/workspaceHostIntegration";
import { useWorkspaceEditorHostStore } from "../../stores/workspaceEditorHostStore";
import { languageFromPath, useWorkspaceEditorStore } from "../../stores/workspaceEditorStore";
import { useWorkspacePlatformStore, type PlatformWorkspace } from "../../stores/workspacePlatformStore";
import type { CodeWorkspaceFileRef } from "../../types";
import { useAppStore } from "../../stores/appStore";
import { useT } from "../../lib/i18n";
import { FolderOpen, GitBranch, MonitorSmartphone } from "lucide-react";
import { openExplorer } from "../../lib/explorer/openExplorer";
import { getAppPlatform } from "../../lib/runtime";
import { createElement } from "react";
import { useWorkspaceUiStore } from "../../stores/workspaceUiStore";
import { revealWorkspaceFolder } from "./workspaceFolderReveal";

export { workspaceEditorRuntimeId } from "../../lib/workspaceRuntimeIdentity";

/** Adapt the platform's file tabs to the editor's existing buffer owner. */
export function useWorkspaceCodeHost(workspace: PlatformWorkspace, visible: boolean, enabled: boolean): WorkspaceHostIntegration | undefined {
  const t = useT();
  const tabHost = useWorkspaceEditorHostStore((state) => state.tabHosts[workspace.id]);
  const leftToolAreaHost = useWorkspaceEditorHostStore((state) => state.hosts[workspace.id] ?? null);
  const terminalHost = useWorkspaceEditorHostStore((state) => state.terminalHosts[workspace.id] ?? null);
  const workspaceMode = useAppStore((state) => state.activeSideTab === "workspaces");
  const selectedWorkspace = useWorkspacePlatformStore((state) => state.activeWorkspaceId === workspace.id);
  const active = workspaceMode && selectedWorkspace;
  const sidebarExpanded = useAppStore((state) => !state.sidebarCollapsed);
  const leftToolAreaVisible = active && sidebarExpanded && workspace.activeLeftToolWindow !== "sessions";
  // Navigation can synchronously commit an external store. Defer the retained
  // workbench's visibility/portal projection, keeping file targets and buffers
  // current so input can never land in the previous file during a transition.
  const toggleHostTerminal = useCallback(() => {
    const app = useAppStore.getState();
    const store = useWorkspacePlatformStore.getState();
    const current = store.getWorkspace(workspace.id);
    if (!current || app.activeSideTab !== "workspaces" || store.activeWorkspaceId !== current.id) return true;
    const selected = current.openTabs.find((tab) => tab.id === current.activeTabId);
    const dock = current.bottomDock;
    if (!selected || selected.kind === "file" || selected.kind === "code") {
      // Returning to an editor keeps its original toggle semantics; hand the
      // same terminal node back instead of requiring an extra click to hide it.
      if (dock.open) store.setBottomDockOpen(current.id, false);
      return false;
    }
    if (dock.open && dock.activeTool === "terminal") store.setBottomDockOpen(current.id, false);
    else store.setBottomDockTool(current.id, "terminal");
    return true;
  }, [workspace.id]);
  const hideHostTerminal = useCallback(() => {
    useWorkspacePlatformStore.getState().setBottomDockOpen(workspace.id, false);
  }, [workspace.id]);
  const terminalExternal = workspace.bottomDock.open || workspace.openTabs.some((tab) => tab.id === workspace.activeTabId && tab.kind !== "file" && tab.kind !== "code");
  const terminalTool = useMemo(() => ({
    host: terminalHost,
    external: terminalExternal,
    visible: active && workspace.bottomDock.open && workspace.bottomDock.activeTool === "terminal",
    onToggle: toggleHostTerminal,
    onHide: hideHostTerminal,
  }), [terminalHost, terminalExternal, active, workspace.bottomDock.open,
    workspace.bottomDock.activeTool, toggleHostTerminal, hideHostTerminal]);
  const presentation = useDeferredValue(useMemo(() => ({
    active, editorVisible: visible, leftToolAreaVisible, leftToolAreaHost, terminalTool,
  }), [active, visible, leftToolAreaVisible, leftToolAreaHost, terminalTool]));
  const canvasLayout = useWorkspaceUiStore((state) => state.canvasLayouts[workspace.id] ?? "single");
  const latest = useRef({ workspace, visible });
  latest.current = { workspace, visible };
  const files = useMemo(() => workspace.openTabs.flatMap((tab) => {
    const ref = workspaceFileTabRef(tab);
    return ref ? [ref] : [];
  }), [workspace.openTabs]);
  const activeTab = workspace.openTabs.find((tab) => tab.id === workspace.activeTabId);
  const activeFile = useMemo(() => workspaceFileTabRef(activeTab), [activeTab]);
  const showEditorTabs = workspace.openTabs.some((tab) => tab.kind === "code");
  const paneFiles = useMemo<CodeWorkspaceFileRef[]>(() => {
    const ordered = activeTab ? [activeTab, ...workspace.openTabs.filter((tab) => tab.id !== activeTab.id)] : workspace.openTabs;
    return ordered.slice(0, canvasLayout === "single" ? 1 : canvasLayout === "split" ? 2 : 4)
      .flatMap((tab) => { const ref = workspaceFileTabRef(tab); return ref ? [ref] : []; });
  }, [activeTab, workspace.openTabs, canvasLayout]);
  const previousActive = useRef(activeFile ? fileKey(activeFile) : null);
  const registerFileMenu = useCallback((groupId: string, menu: WorkspaceFileMenu | null) => {
    useWorkspaceEditorHostStore.getState().setFileMenu(workspace.id, groupId, menu);
  }, [workspace.id]);
  const mirrored = useRef(new Set<string>());
  const onActivateFile = useCallback((ref: CodeWorkspaceFileRef) => {
    const current = latest.current.workspace;
    if (ref.kind === "root") {
      useWorkspacePlatformStore.getState().openFileInWorkspace(current.id, { rootId: ref.rootId, path: ref.path });
    } else {
      // New loose/provider buffers are published with their title in the next
      // snapshot. Reusing a live outer tab needs no generic CODE-tab fallback.
      const id = workspaceFileTabId(current.id, ref);
      useWorkspacePlatformStore.getState().setActiveWorkspaceTab(current.id, id);
    }
  }, []);
  const onOpenGitDiff = useCallback((path: string) => {
    useWorkspacePlatformStore.getState().openGitTab(latest.current.workspace.id, path || undefined);
  }, []);
  const onFolderOpened = useCallback((rootId: string) => {
    revealWorkspaceFolder(latest.current.workspace.id, rootId);
  }, []);
  const onActivateToolWindow = useCallback((_toolId: string, side: "left" | "right" | "bottom") => {
    const current = latest.current.workspace;
    const store = useWorkspacePlatformStore.getState();
    if (side === "left") {
      store.setActiveLeftToolWindow(current.id, "project");
      useAppStore.getState().setSidebarCollapsed(false);
    } else if (!latest.current.visible) {
      const file = current.openTabs.find((tab) => tab.kind === "file");
      if (file) store.setActiveWorkspaceTab(current.id, file.id);
      else store.openCodeWorkspaceTab(current.id);
    }
  }, []);
  const onLeftToolAreaChange = useCallback((open: boolean) => {
    const state = useAppStore.getState();
    const store = useWorkspacePlatformStore.getState();
    if (state.activeSideTab !== "workspaces" || store.activeWorkspaceId !== latest.current.workspace.id) return;
    const current = store.getWorkspace();
    if (current?.activeLeftToolWindow === "sessions") return;
    state.setSidebarCollapsed(!open);
  }, []);
  const navigationItems = useMemo(() => [{
    id: "sessions", label: t("platform.sessions"), icon: createElement(MonitorSmartphone),
    testId: "code-workspace-tool-rail-sessions", shortcut: "Alt+2",
    active: sidebarExpanded && workspace.activeLeftToolWindow === "sessions",
    onSelect: () => {
      const app = useAppStore.getState();
      const store = useWorkspacePlatformStore.getState();
      const current = store.getWorkspace(workspace.id);
      app.setSidebarCollapsed(!app.sidebarCollapsed && current?.activeLeftToolWindow === "sessions");
      store.setActiveLeftToolWindow(workspace.id, "sessions");
    },
  }, {
    id: "workspace-explorer", label: t("menu.fileExplorer"), icon: createElement(FolderOpen),
    testId: "code-workspace-tool-rail-explorer", shortcut: getAppPlatform() === "macos" ? "Option+3" : "Alt+3",
    active: activeTab?.kind === "explorer",
    onSelect: () => {
      const root = useWorkspacePlatformStore.getState().getWorkspace(workspace.id)?.rootFolders[0]?.path;
      void openExplorer(root, { workspaceId: workspace.id }).then(() => {
        if (!root) useAppStore.getState().setStatusMessage(t("explorerEntry.noRoot"));
      }).catch((error) => useAppStore.getState().setStatusMessage(String(error)));
    },
  }, {
    id: "workspace-git", label: t("platform.gitRepo"), icon: createElement(GitBranch),
    testId: "code-workspace-tool-rail-git", shortcut: "Alt+9",
    active: activeTab?.kind === "git",
    onSelect: () => { useWorkspacePlatformStore.getState().openGitTab(workspace.id); },
  }], [t, sidebarExpanded, workspace.id, workspace.activeLeftToolWindow, activeTab?.kind]);
  useEffect(() => {
    if (!enabled || !active) return;
    const handleExplorerShortcut = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || (event.key !== "3" && event.code !== "Digit3") || !event.altKey
        || event.ctrlKey || event.metaKey || event.shiftKey) return;
      const element = event.target instanceof Element ? event.target : null;
      if (element?.closest("input, textarea, select, [contenteditable='true'], [role='dialog']")) return;
      event.preventDefault();
      navigationItems.find((item) => item.id === "workspace-explorer")?.onSelect();
    };
    window.addEventListener("keydown", handleExplorerShortcut);
    return () => window.removeEventListener("keydown", handleExplorerShortcut);
  }, [enabled, active, navigationItems]);
  const recoverDraft = useCallback((ref: CodeWorkspaceFileRef) => {
    const id = workspaceFileTabId(latest.current.workspace.id, ref);
    const draft = useWorkspaceEditorStore.getState().documents[id];
    return draft?.dirty ? { text: draft.text, savedText: draft.savedText, hash: draft.savedHash } : null;
  }, []);
  const onSnapshot = useCallback(({ files: buffers, activeFile: active }: WorkspaceHostSnapshot) => {
    const { workspace: current, visible: currentVisible } = latest.current;
    const nextMirrored = new Set<string>();
    const entries = buffers.map((buffer) => {
      const ref = buffer.ref;
      const tabId = workspaceFileTabId(current.id, ref);
      if (buffer.sharedViewer) {
        // A compatibility tab carries no buffer. Mirroring the placeholder
        // as an empty dirty file could overwrite a real recovery candidate.
        return { ref, title: buffer.title, transient: false };
      }
      if (!buffer.library) nextMirrored.add(tabId);
      const state = useWorkspaceEditorStore.getState();
      const patch = { path: ref.path, language: languageFromPath(buffer.languagePath), text: buffer.text,
        savedText: buffer.savedText, savedHash: buffer.hash, dirty: buffer.dirty, loading: buffer.loading, error: buffer.error };
      const previous = state.documents[tabId];
      if (!buffer.library && (!previous || Object.entries(patch).some(([key, value]) => previous[key as keyof typeof patch] !== value))) {
        state.setDocument(tabId, patch);
      }
      return { ref, title: buffer.title, transient: !!buffer.library };
    });
    for (const id of mirrored.current) {
      if (!nextMirrored.has(id)) useWorkspaceEditorStore.getState().removeDocument(id);
    }
    mirrored.current = nextMirrored;
    const key = active ? fileKey(active) : null;
    const reveal = currentVisible && active && key !== previousActive.current ? active : null;
    previousActive.current = key;
    useWorkspacePlatformStore.getState().syncWorkspaceFiles(current.id, entries, reveal);
  }, []);
  return useMemo(() => enabled ? { ...presentation, tabHost, showEditorTabs, navigationItems, files, activeFile, canvasLayout, paneFiles, recoverDraft, onSnapshot,
    onActivateFile, onOpenGitDiff, onFolderOpened, onActivateToolWindow, onLeftToolAreaChange, registerFileMenu } : undefined,
    [enabled, presentation, tabHost, showEditorTabs, navigationItems, files, activeFile, canvasLayout, paneFiles, recoverDraft, onSnapshot,
      onActivateFile, onOpenGitDiff, onFolderOpened, onActivateToolWindow, onLeftToolAreaChange, registerFileMenu]);
}
