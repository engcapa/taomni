import { useCallback, useEffect, useMemo } from "react";
import { useSessionStore } from "../../stores/sessionStore";
import type { MailTabInfo } from "../../types";
import { passwordRefFromOptions } from "./authentication";
import { mailSmtpPasswordRefFromOptions, sessionToMailTabInfo } from "./mailSession";
import { useControlTools } from "./useControlTools";
import { useMainConnectionActions } from "./useMainConnectionActions";
import { useMainLayoutState } from "./useMainLayoutState";
import { useMainSessionActions } from "./useMainSessionActions";
import { useMainTerminalIntegration } from "./useMainTerminalIntegration";
import { useMainWorkspaceOpening } from "./useMainWorkspaceOpening";
import { useAppStore } from "../../stores/appStore";
import { listen } from "@tauri-apps/api/event";
import { attachBrowserHandoff } from "../../lib/webLinks/browserHandoff";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { useDocumentPreferenceStartup } from "./useDocumentPreferenceStartup";


export interface UseMainUtilityTabsContext {
  layout: ReturnType<typeof useMainLayoutState>;
  workspaceOpening: ReturnType<typeof useMainWorkspaceOpening>;
  connections: ReturnType<typeof useMainConnectionActions>;
  terminals: ReturnType<typeof useMainTerminalIntegration>;
  sessionActions: ReturnType<typeof useMainSessionActions>;
}

export function useMainUtilityTabs(context: UseMainUtilityTabsContext) {
  const { layout, workspaceOpening, connections, terminals, sessionActions } = context;
  useDocumentPreferenceStartup();

  const openPlaceholderTab = useCallback((title: string, message: string) => {
    const id = "network-tools";
    const app = useAppStore.getState();
    if (app.tabs.some((tab) => tab.id === id)) return app.setActiveTab(id);
    layout.addTab({
      id,
      type: "placeholder",
      title,
      closable: true,
      message,
    });
  }, [layout.addTab]);

  const openSettingsTab = useCallback(() => {
    // `openSettingsSection` dispatches synchronously before callers invoke
    // this callback. The layout ref is refreshed in an effect, so consult the
    // store as well to avoid creating two Settings tabs during that same tick.
    const existing = useAppStore.getState().tabs.find((tab) => tab.type === "settings")
      ?? layout.tabsRef.current.find((tab) => tab.type === "settings");
    if (existing) {
      layout.setActiveTab(existing.id);
      return;
    }

    layout.addTab({
      id: "settings",
      type: "settings",
      title: layout.t("tabs.settings"),
      closable: true,
    });
  }, [layout.addTab, layout.setActiveTab]);

  useEffect(() => {
    const onOpenSettingsSection = () => {
      openSettingsTab();
    };
    window.addEventListener("taomni:open-settings-section", onOpenSettingsSection);
    let live = true;
    const detachBrowser = attachBrowserHandoff();
    const subscription = listen("core://web-link-modules", () => {
      if (live) openSettingsSection("module-store");
    }).catch(() => undefined);
    return () => {
      live = false;
      detachBrowser();
      window.removeEventListener("taomni:open-settings-section", onOpenSettingsSection);
      void subscription.then(stop => stop?.()).catch(() => undefined);
    };
  }, [openSettingsTab]);
  useControlTools({
    tabsRef: layout.tabsRef,
    loadSessions: layout.loadSessions,
    openQueuedSession: workspaceOpening.openQueuedSession,
    setEditingSession: layout.setEditingSession,
    setNewSessionGroupPath: layout.setNewSessionGroupPath,
    setNewSessionInitialProto: layout.setNewSessionInitialProto,
    setShowSessionEditor: layout.setShowSessionEditor,
    handleQuickConnect: connections.handleQuickConnect,
    setActiveTab: layout.setActiveTab,
    handleDuplicateTab: terminals.handleDuplicateTab,
    updateTabTitle: layout.updateTabTitle,
    removeTab: layout.removeTab,
    moveTabToIndex: layout.moveTabToIndex,
    openSettingsTab,
    openLocalTab: sessionActions.openLocalTab,
    openFileBrowserTab: sessionActions.openFileBrowserTab,
    executeControlToolRef: layout.executeControlToolRef,
    seenControlToolCallsRef: layout.seenControlToolCallsRef,
  });

  /** MFA authenticator: one tab per window (docs-feature/mfa-authenticator-design.md). */
  const openMfaTab = useCallback(() => {
    const existing = layout.tabsRef.current.find((tab) => tab.type === "mfa");
    if (existing) {
      layout.setActiveTab(existing.id);
      return;
    }
    layout.addTab({
      id: "mfa",
      type: "mfa",
      title: layout.t("tabs.mfa"),
      closable: true,
    });
  }, [layout.addTab, layout.setActiveTab]);

  /** Unified mail across every saved mail account (TASK-16, DEC-12). */
  const openUnifiedMailTab = useCallback(() => {
    const existing = layout.tabsRef.current.find((tab) => tab.type === "mail-unified");
    if (existing) {
      layout.setActiveTab(existing.id);
      return;
    }
    layout.addTab({
      id: "mail-unified",
      type: "mail-unified",
      title: layout.t("tabs.mailUnified"),
      closable: true,
    });
  }, [layout.addTab, layout.setActiveTab]);

  // Saved mail sessions plus every open mail tab (quick-connect accounts are
  // not saved); an open tab's info wins because it carries its credentials.
  const unifiedMailAccounts = useMemo(() => {
    const byId = new Map<string, MailTabInfo>();
    for (const session of layout.sessions) {
      if (session.session_type !== "Mail") continue;
      byId.set(session.id, sessionToMailTabInfo(
        session,
        passwordRefFromOptions(session) ?? undefined,
        mailSmtpPasswordRefFromOptions(session) ?? undefined,
      ));
    }
    for (const tab of layout.tabs) {
      if (tab.type === "mail" && tab.mail) byId.set(tab.mail.sessionId, tab.mail);
    }
    return [...byId.values()];
  }, [layout.sessions, layout.tabs]);

  const openMailAccountById = useCallback((sessionId: string) => {
    const session = useSessionStore.getState().sessions.find((item) => item.id === sessionId);
    if (session) workspaceOpening.openQueuedSession(session);
  }, [workspaceOpening.openQueuedSession]);

  return {
    openPlaceholderTab,
    openSettingsTab,
    openUnifiedMailTab,
    openMfaTab,
    unifiedMailAccounts,
    openMailAccountById,
  };
}
