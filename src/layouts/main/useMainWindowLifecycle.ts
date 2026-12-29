import type { Tab } from "../../types";
import { useBookmarkWindows, useDetachFailure } from "./useBookmarkWindows";
import { useNotesWorkspaceNavigation } from "./useNotesWorkspaceNavigation";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { t as tr } from "../../lib/i18n";
import { isDocumentWorkspace } from "../../lib/documentWorkspaces";
import { setActiveQueryTab } from "../../lib/queryRegistry";
import {
  hasServersRouteParam,
  hasServersTabClaimMarker,
  openServersTab,
  releaseServersTabLockSafe,
} from "../../lib/serversTab";
import { setActiveTerminalTab } from "../../lib/terminal/terminalRegistry";
import { useAiStore } from "../../stores/aiStore";
import { useAppStore } from "../../stores/appStore";
import { useServersStore } from "../../stores/serversStore";
import {
  createHandleDetachActiveTab,
  createOpenDetachedDatabase,
  createOpenDetachedGenericWindow,
  createOpenDetachedRdp,
  createOpenDetachedSftp,
  createOpenDetachedTerminal,
  createOpenDetachedVnc,
} from "./detachedWindows";
import { chatBindingIdForTab } from "./sessionPolicy";
import { useDetachedWindowEvents } from "./useDetachedWindowEvents";
import { useMainLayoutState } from "./useMainLayoutState";


export interface UseMainWindowLifecycleContext {
  layout: ReturnType<typeof useMainLayoutState>;
}

export function useMainWindowLifecycle(context: UseMainWindowLifecycleContext) {
  useNotesWorkspaceNavigation();
  const { layout } = context;
  const activeSideTab = useAppStore((state) => state.activeSideTab);

  const { onFailure, retry } = useDetachFailure();
  const openDetachedSftp = useCallback(createOpenDetachedSftp({
    onFailure,
    setStatusMessage: layout.setStatusMessage,
  }), [layout.setStatusMessage, onFailure]);

  /**
   * Hand off the credentials of a non-SFTP tab to a new OS window and
   * remove the source tab from this window. The new window opens its own
   * backend session of the same kind. Reattach reverses the move via the
   * `BroadcastChannel('taomni.detach.sync')` subscriber wired below.
   */
  const openDetachedGenericWindow = useCallback(
    createOpenDetachedGenericWindow({
      onFailure,
      removeTab: (id) => {
      if (useAppStore.getState().tabs.some((tab) => tab.id === id)) layout.removeTab(id);
    },
      setStatusMessage: layout.setStatusMessage,
    }),
    [layout.removeTab, layout.setStatusMessage, onFailure],
  );

  const openDetachedRdp = useCallback(
    createOpenDetachedRdp({
      openDetachedGenericWindow,
    }),
    [openDetachedGenericWindow],
  );

  const openDetachedVnc = useCallback(
    createOpenDetachedVnc({
      onFailure,
      openDetachedGenericWindow,
      setStatusMessage: layout.setStatusMessage,
    }),
    [openDetachedGenericWindow, layout.setStatusMessage, onFailure],
  );

  const openDetachedTerminal = useCallback(
    createOpenDetachedTerminal({
      terminalSessionIds: layout.terminalSessionIds,
      terminalProfileOverrides: layout.terminalProfileOverrides,
      terminalProfilesBySessionId: layout.terminalProfilesBySessionId,
      openDetachedGenericWindow,
    }),
    [openDetachedGenericWindow, layout.terminalProfileOverrides, layout.terminalProfilesBySessionId],
  );

  const openDetachedDatabase = useCallback(
    createOpenDetachedDatabase({
      openDetachedGenericWindow,
    }),
    [openDetachedGenericWindow],
  );

  const actions = useMemo(() => ({
    openDetachedTerminal, openDetachedRdp, openDetachedVnc, openDetachedDatabase, openDetachedSftp,
  }), [openDetachedTerminal, openDetachedRdp, openDetachedVnc, openDetachedDatabase, openDetachedSftp]);
  const openDirect = useBookmarkWindows(actions, retry);
  const openSessionTab = useCallback((tab: Tab) => {
    if (openDirect(tab)) return "detached";
    layout.addTab(tab);
    return "main";
  }, [layout.addTab, openDirect]);

  const handleDetachActiveTab = useCallback(createHandleDetachActiveTab(actions), [actions]);
  const showAttachedSftp = useCallback((tabId: string) => {
    layout.setAttachedSidebars((prev) => ({ ...prev, [tabId]: true }));
  }, [layout.setAttachedSidebars]);
  useDetachedWindowEvents({
    tabsRef: layout.tabsRef,
    setActiveTab: layout.setActiveTab,
    setActiveSideTab: layout.setActiveSideTab,
    addTab: layout.addTab,
    setStatusMessage: layout.setStatusMessage,
    showAttachedSftp,
  });

  useEffect(() => {
    void layout.loadSessions();
  }, [layout.loadSessions]);

  // Probe the local X server once at startup so the status pill reflects
  // reality (Xorg/XQuartz/VcXsrv/WSLg reachable or not) instead of a guess.
  useEffect(() => {
    void layout.refreshXServer();
  }, [layout.refreshXServer]);

  useEffect(() => {
    if (layout.activeTabId && activeSideTab !== "browser" && activeSideTab !== "html-preview") layout.setTabHasNewOutput(layout.activeTabId, false);
  }, [activeSideTab, layout.activeTabId, layout.setTabHasNewOutput]);

  // A document workspace keeps the previous session mounted in the background.
  // Its drawer, terminal and query bindings belong to that session.
  const sessionTab = isDocumentWorkspace(activeSideTab) || activeSideTab === "browser" || activeSideTab === "html-preview" ? undefined : layout.activeTab;
  useEffect(() => {
    setActiveTerminalTab(sessionTab?.type === "terminal" ? sessionTab.id : null);
    setActiveQueryTab(sessionTab?.type === "database" ? sessionTab.id : null);
    void layout.syncTabChatWithActiveTab(chatBindingIdForTab(sessionTab));
  }, [sessionTab, layout.syncTabChatWithActiveTab]);

  useEffect(() => {
    layout.tabsRef.current = layout.tabs;
  }, [layout.tabs]);

  useLayoutEffect(() => {
    let cancelled = false;
    let frame = 0;
    let attempts = 0;
    // The sidebar Panel is unmounted entirely on rail-only surfaces (Explorer),
    // and re-mounts when another mode returns. Apply the store's collapsed
    // state once the group has actually registered the panel; the imperative
    // handle throws while the re-mounted panel is not in the group layout yet.
    const apply = (): boolean => {
      const panel = layout.sidebarPanelRef.current;
      if (!panel) return false;
      try {
        // The title bar belongs to the content panel. Apply its new position
        // before paint so an immediate tab click cannot straddle two layouts.
        if (layout.sidebarCollapsed) {
          panel.collapse();
        } else {
          panel.resize(layout.lastSidebarSizeRef.current > 0 ? `${layout.lastSidebarSizeRef.current}%` : "260px");
        }
        return true;
      } catch {
        return false;
      }
    };
    if (!apply()) {
      const retry = () => {
        if (cancelled) return;
        if (!apply() && attempts++ < 8) frame = requestAnimationFrame(retry);
      };
      frame = requestAnimationFrame(retry);
    }
    return () => {
      cancelled = true;
      if (frame) cancelAnimationFrame(frame);
    };
  }, [layout.sidebarCollapsed, layout.sidebarPanelRef, layout.lastSidebarSizeRef, activeSideTab]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void openServersTab({ title: tr("servers.dialogTitle") });
        return;
      }
      const primary = event.ctrlKey || event.metaKey;
      if (!primary || event.altKey || event.key.toLowerCase() !== "l") return;

      if (event.shiftKey) {
        const app = useAppStore.getState();
        if (isDocumentWorkspace(app.activeSideTab) || app.activeSideTab === "browser" || app.activeSideTab === "html-preview") return;
        event.preventDefault();
        const aiOff = useAiStore.getState().config?.fully_disabled === true;
        const current = app.tabs.find((tab) => tab.id === app.activeTabId);
        const chatTabId = chatBindingIdForTab(current);
        if (!aiOff && chatTabId) {
          void layout.toggleTabChat(chatTabId);
        }
      }
    };

    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [layout.toggleTabChat]);

  // Hydrate server configs + statuses once on mount so the servers panel
  // opens with persisted settings and live run state. Also honor `?servers=main`
  // or `#servers=main` launch routes inside the main window tab bar (both on
  // initial mount and on in-window `#servers=main` hash navigation).
  useEffect(() => {
    void useServersStore.getState().loadAll();
    const openServersIfRouted = () => {
      if (hasServersRouteParam()) {
        void openServersTab({ title: tr("servers.dialogTitle") });
        return true;
      }
      return false;
    };
    if (
      !openServersIfRouted() &&
      hasServersTabClaimMarker() &&
      !useAppStore.getState().tabs.some((tab) => tab.type === "servers")
    ) {
      void releaseServersTabLockSafe();
    }
    const handleHashChange = () => {
      openServersIfRouted();
    };
    window.addEventListener("hashchange", handleHashChange);
    return () => window.removeEventListener("hashchange", handleHashChange);
  }, []);

  const hasServersTab = layout.tabs.some((tab) => tab.type === "servers");
  const hadServersTabRef = useRef(hasServersTab);
  useEffect(() => {
    if (!hasServersTab) {
      if (hadServersTabRef.current) {
        hadServersTabRef.current = false;
        useServersStore.getState().clearDirty();
        void useServersStore.getState().loadAll();
        void releaseServersTabLockSafe();
      }
      return undefined;
    }
    hadServersTabRef.current = true;
    const handleUnload = () => {
      void releaseServersTabLockSafe();
    };
    window.addEventListener("pagehide", handleUnload);
    window.addEventListener("beforeunload", handleUnload);
    return () => {
      window.removeEventListener("pagehide", handleUnload);
      window.removeEventListener("beforeunload", handleUnload);
    };
  }, [hasServersTab]);
  return {
    openSessionTab,
    openDetachedSftp,
    handleDetachActiveTab,
    openDetachedTerminal,
    openDetachedVnc,
    openDetachedRdp,
  };
}
