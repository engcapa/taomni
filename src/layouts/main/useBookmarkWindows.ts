import type { Tab } from "../../types";
import { tabLaunch, tabPlacement } from "./sessionCreateIntent";
import { useCallback, useEffect, useRef, useState } from "react";
import { getLocale } from "../../lib/i18n";
import { confirmAppDialog } from "../../lib/appDialogs";
import { readSessionBookmark } from "../../lib/sessionBookmark";
import { useAppStore } from "../../stores/appStore";
import { useSessionStore } from "../../stores/sessionStore";
import type { HandleDetachActiveTabContext } from "./detachedWindows";

interface Retry {
  id: string;
  backendSessionId?: string;
}

export function useDetachFailure() {
  const [retry, setRetry] = useState<Retry>();
  const onFailure = useCallback(async (id: string) => {
    const state = useAppStore.getState();
    const tab = state.tabs.find((item) => item.id === id);
    if (!tab || tabPlacement(tab) !== "detached") return;
    const backendSessionId = state.terminalRuntimeByTab[id]?.backendSessionId;
    const zh = getLocale() === "zh-CN";
    const confirmed = await confirmAppDialog({
      title: tab.title,
      message: zh ? "独立窗口打开失败。会话已保留在主窗口。" : "Could not open a new window. The session remains in this window.",
      confirmLabel: zh ? "重试在独立窗口打开" : "Retry opening in new window",
    });
    if (confirmed) setRetry({ id, backendSessionId });
  }, []);
  return { onFailure, retry };
}

/** Observe newly opened tabs rather than the selected tab: asynchronous auth
 * and multi-connect queues must hand off the intended session only once. */
export function useBookmarkWindows(actions: HandleDetachActiveTabContext, retry?: Retry) {
  const tabs = useAppStore((state) => state.tabs);
  const runtime = useAppStore((state) => state.terminalRuntimeByTab);
  const handled = useRef(new Set<string>());
  const consumed = useRef<Retry | undefined>(undefined);
  useEffect(() => {
    if (retry && retry !== consumed.current) {
      consumed.current = retry;
      const tab = tabs.find((item) => item.id === retry.id);
      if (tab && tabPlacement(tab) === "detached"
        && runtime[tab.id]?.backendSessionId === retry.backendSessionId) handled.current.delete(tab.id);
    }
    // Keep handled identities for this window lifetime: reattaching the same
    // tab must not immediately detach it again. New connections use new IDs.
    for (const tab of tabs) {
      if (!tab.sessionId || handled.current.has(tab.id)) continue;
      const placement = tabPlacement(tab);
      if (placement === "main") {
        handled.current.add(tab.id);
        continue;
      }
      if (!placement) {
        const session = useSessionStore.getState().sessions.find((session) => session.id === tab.sessionId);
        if (!session || !readSessionBookmark(session.options_json).openNewWindow) continue;
      }
      // Wait for PTY creation before adopting its ownership into another window.
      if (tab.type === "terminal" && !runtime[tab.id]?.backendSessionId) continue;
      handled.current.add(tab.id);
      openWindow(tab, actions);
    }
  }, [tabs, runtime, actions, retry]);

  // A direct connection starts in the destination window. No main-window
  // panel, PTY or SFTP channel exists for this launch.
  return useCallback((tab: Tab) => {
    if (tabPlacement(tab) !== "direct") return false;
    handled.current.add(tab.id);
    openWindow(tab, actions);
    return true;
  }, [actions]);
}

function openWindow(tab: Tab, actions: HandleDetachActiveTabContext) {
  if (tab.type === "terminal") actions.openDetachedTerminal(tab.id, tab, tab.title);
  else if (tab.type === "rdp" && tab.rdp) actions.openDetachedRdp(tab.id, tab.rdp, tab.title);
  else if (tab.type === "vnc" && tab.vnc) actions.openDetachedVnc(tab.id, tab.vnc, tab.title);
  else if (tab.type === "database" && tab.db) actions.openDetachedDatabase(tab.id, tab.db, tab.title);
  else if (tab.type === "sftp" && tab.sftp) {
    const paths = tabLaunch(tab)?.sftpUploadPaths;
    if (paths) actions.openDetachedSftp(tab.sftp, tab.title, paths);
    else actions.openDetachedSftp(tab.sftp, tab.title);
  }
}
