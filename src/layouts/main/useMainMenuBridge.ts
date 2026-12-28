import { useEffect, useRef } from "react";
import type { AppCommand } from "../../components/menubar/commands";
import { buildAppMenuSpec, installAppMenu, type MenuActionId } from "../../lib/nativeAppMenu";
import type { WorkspaceCommandRegistration } from "../../components/editor/workspace/workspaceCommands";
import { resolveShellShortcutRoute } from "../../components/editor/workspace/shellShortcutRouter";
import { shellKeyClaimed } from "../../lib/shellKeyClaims";
import { isDocumentWorkspace } from "../../lib/documentWorkspaces";
import { filterVisibleTabs } from "../../lib/tabFilter";
import { surfaceTabs } from "../../stores/app/tabSurface";
import { useExplorerStore } from "../../stores/explorerStore";
import { useSessionStore } from "../../stores/sessionStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { useAppStore } from "../../stores/appStore";
import { useDocumentStore } from "../../stores/documentStore";
import { macCommandDigitIndex } from "./sessionPolicy";
import { activeWorkspaceRuntimeTabId, workspaceEditorRuntimeId } from "../../lib/workspaceRuntimeIdentity";
import { offlineHtml } from "../../lib/openFile/offlineHtml";
import { orderedHtmlReferences } from "../../lib/openFile/localHtmlOwner";
import { executeBrowserCommand } from "../../components/browser/browserCommands";

export interface UseMainMenuBridgeContext {
  dispatchMenuAction: (action: MenuActionId) => void;
  nativeMenu: boolean;
  activeTabClosable: boolean;
  importExport: import("../../components/menubar/useSessionImportExport").UseSessionImportExport;
  quickConnectVisible: boolean;
  getActiveWorkspaceCommands: () => WorkspaceCommandRegistration | null;
  subscribeWorkspaceCommands: (listener: () => void) => () => void;
  t: import("../../lib/i18n").TranslateFn;
  setActiveTab: (id: string) => void;
  workspaceCommandRegistrationsRef: import("react").RefObject<Record<string, WorkspaceCommandRegistration>>;
  handleCommand: (command: AppCommand) => void;
}

export function useMainMenuBridge(context: UseMainMenuBridgeContext) {
  const {
    dispatchMenuAction,
    nativeMenu,
    activeTabClosable,
    importExport,
    quickConnectVisible,
    getActiveWorkspaceCommands,
    subscribeWorkspaceCommands,
    t,
    setActiveTab,
    workspaceCommandRegistrationsRef,
    handleCommand,
  } = context;

  const dispatchMenuActionRef = useRef(dispatchMenuAction);
  useEffect(() => {
    dispatchMenuActionRef.current = dispatchMenuAction;
  }, [dispatchMenuAction]);
  // macOS AppKit menus are application-wide. While the main window is not the
  // focused window (for example a detached browser window is focused), the
  // browser accelerator submenu is withdrawn so AppKit never routes a browser
  // chord to the main window's (possibly different) browser group. The
  // focused detached window handles those chords through its own DOM keymap.
  const mainFocusedRef = useRef(true);

  // Command publications also carry caret/provider state. Only visible menu
  // changes reach AppKit; the installer patches flags on existing resources.
  useEffect(() => {
    if (!nativeMenu) return;
    let cancelled = false;
    let previous: { registration: WorkspaceCommandRegistration | null; closable: boolean; browserActive: boolean } | undefined;
    let previousSpec: string | undefined;
    const refresh = () => {
      const registration = getActiveWorkspaceCommands();
      const workspace = useWorkspacePlatformStore.getState().getWorkspace();
      const appState = useAppStore.getState();
      const browserActive = appState.activeSideTab === "browser" && mainFocusedRef.current;
      const closable = appState.activeSideTab === "html-preview"
        ? mainFocusedRef.current && !!offlineHtml.getSnapshot().activeId
        : appState.activeSideTab === "browser"
        ? true
        : appState.activeSideTab === "workspaces"
        ? !!workspace?.openTabs.find((tab) => tab.id === workspace.activeTabId)?.closable
        : activeTabClosable;
      if (registration === previous?.registration && closable === previous.closable
        && browserActive === previous.browserActive) return;
      previous = { registration, closable, browserActive };
      const spec = buildAppMenuSpec({
        activeTabClosable: closable,
        browserActive,
        hasSessions: importExport.hasSessions,
        quickConnectVisible,
        workspaceCommands: registration?.items ?? [],
        t,
      });
      const serialized = JSON.stringify(spec);
      if (serialized === previousSpec) return;
      previousSpec = serialized;
      void installAppMenu(spec, (action) => dispatchMenuActionRef.current(action)).catch((err) => {
        if (!cancelled) {
          // A failed attempt must not suppress the next publication's retry.
          // An obsolete failure cannot invalidate a newer requested spec.
          if (previousSpec === serialized) {
            previous = undefined;
            previousSpec = undefined;
          }
          console.error("Failed to install application menu", err);
        }
      });
    };
    refresh();
    const handleFocus = () => {
      mainFocusedRef.current = true;
      refresh();
    };
    const handleBlur = () => {
      mainFocusedRef.current = false;
      refresh();
    };
    window.addEventListener("focus", handleFocus);
    window.addEventListener("blur", handleBlur);
    const unsubscribe = subscribeWorkspaceCommands(refresh);
    const unsubscribePlatform = useWorkspacePlatformStore.subscribe(refresh);
    const unsubscribeApp = useAppStore.subscribe(refresh);
    const unsubscribeHtml = offlineHtml.subscribe(refresh);
    const unsubscribeViewer = useDocumentStore.subscribe(refresh);
    return () => {
      cancelled = true;
      window.removeEventListener("focus", handleFocus);
      window.removeEventListener("blur", handleBlur);
      unsubscribe();
      unsubscribePlatform();
      unsubscribeApp();
      unsubscribeHtml();
      unsubscribeViewer();
    };
  }, [
    nativeMenu,
    activeTabClosable,
    importExport.hasSessions,
    quickConnectVisible,
    getActiveWorkspaceCommands,
    subscribeWorkspaceCommands,
    t,
  ]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      const tabIndex = macCommandDigitIndex(event);
      // A focused surface that binds the same chord (Code Workspace Cmd+1
      // Project on macOS) keeps it; its own keymap dispatches the action.
      if (tabIndex !== null && !shellKeyClaimed(event)) {
        event.preventDefault();
        event.stopPropagation();

        const state = useAppStore.getState();
        if (state.activeSideTab === "html-preview") {
          const documents = orderedHtmlReferences(offlineHtml.getSnapshot());
          const selected = documents.at(tabIndex);
          if (selected && !event.isComposing && event.keyCode !== 229 && !document.querySelector('[aria-modal="true"]')) {
            offlineHtml.activate(selected.id);
          }
          return;
        }
        if (state.activeSideTab === "browser") {
          // Cmd+1..8 select the matching browser tab; Cmd+9 selects the last.
          const index = tabIndex === -1 ? 0 : tabIndex + 1;
          void executeBrowserCommand(`selectTab:${index}`, { source: "menu" });
          return;
        }
        if (state.activeSideTab === "workspaces") {
          const platform = useWorkspacePlatformStore.getState();
          const workspace = platform.getWorkspace();
          const target = tabIndex === -1 ? workspace?.openTabs.at(-1) : workspace?.openTabs[tabIndex];
          if (workspace && target) platform.setActiveWorkspaceTab(workspace.id, target.id);
          return;
        }
        if (state.activeSideTab === "explorer" || isDocumentWorkspace(state.activeSideTab)) {
          const explorer = useExplorerStore.getState();
          const candidates = state.activeSideTab === "explorer"
            ? explorer.tabs.filter((tab) => !tab.fileWorkspace)
            : explorer.tabs.filter((tab) => tab.fileWorkspace === state.activeSideTab);
          const target = tabIndex === -1 ? candidates.at(-1) : candidates[tabIndex];
          if (target) explorer.setActiveTab(target.id);
          return;
        }
        if (state.activeSideTab !== "sessions" && state.activeSideTab !== "tools" && state.activeSideTab !== "taoffice-mail") {
          // Tabless panels (Home, Agents) must never fall back to background Sessions tabs.
          return;
        }
        const candidates = state.activeSideTab === "sessions"
          ? filterVisibleTabs(surfaceTabs(state.tabs, "sessions"), useSessionStore.getState().sessions, state.tabFilter)
          : surfaceTabs(state.tabs, state.activeSideTab);
        const target = tabIndex === -1 ? candidates.at(-1) : candidates[tabIndex];
        if (target && target.id !== state.activeTabId) {
          setActiveTab(target.id);
        }
        return;
      }

      const primary = event.ctrlKey || event.metaKey;
      if (!primary || !event.shiftKey || event.altKey) return;

      const key = event.key.toLowerCase();
      if (key !== "t" && key !== "n") return;

      if (key === "t") {
        // In Browser mode Ctrl/Cmd+Shift+T reopens a closed browser tab and is
        // owned by the browser key handler; the shell must not open a terminal.
        if (useAppStore.getState().activeSideTab === "browser") return;
        // W0 §8.20.1 root routing: the active workspace's reopen claim (via
        // its command registration) outranks the shell's new-terminal owner.
        // Read the registration map synchronously because the workspace can
        // publish a newly available claim during the same interaction in
        // which the user closes the last editor tab.
        const appState = useAppStore.getState();
        const workspace = useWorkspacePlatformStore.getState().getWorkspace();
        // The shared editor stays mounted after the last document closes.
        // Consult its claim only on the empty canvas, never over a session.
        const currentActiveTabId = appState.activeSideTab === "workspaces"
          ? workspace && workspace.openTabs.length === 0
            ? workspaceEditorRuntimeId(workspace)
            : activeWorkspaceRuntimeTabId(workspace)
          : appState.activeSideTab === "sessions" ? appState.activeTabId : undefined;
        const registration = currentActiveTabId
          ? workspaceCommandRegistrationsRef.current[currentActiveTabId] ?? null
          : null;
        const route = resolveShellShortcutRoute(registration?.shellShortcutClaims ?? []);
        if (route.state === "dispatch") {
          event.preventDefault();
          event.stopPropagation();
          void registration?.executeAction(route.actionId);
          return;
        }
        if (route.state === "blocked") {
          event.preventDefault();
          event.stopPropagation();
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        handleCommand("new-terminal");
        return;
      }

      const state = useAppStore.getState();
      const platform = useWorkspacePlatformStore.getState();
      const workspace = platform.getWorkspace();
      // Browser mode shows no shell tabs; Ctrl/Cmd+Shift+N must never target a
      // hidden background session or editor from the browser surface.
      if (state.activeSideTab === "browser" || state.activeSideTab === "html-preview") return;
      // The workspace has a live file navigator even before its first file
      // opens. A shell New Session must not share that Ctrl+Shift+N stroke.
      if (state.activeSideTab === "workspaces" && workspace) {
        const registration = workspaceCommandRegistrationsRef.current[workspaceEditorRuntimeId(workspace)];
        // Yield to the workspace keymap, including its custom bindings and
        // modal/focus guards. The shell must not dispatch the action twice.
        if (registration) return;
      }
      const codeTab = workspace?.openTabs.find((tab) => tab.kind === "code");
      const editorTab = workspace?.openTabs.find((tab) => tab.id === workspace.activeTabId && (tab.kind === "file" || tab.kind === "code"));
      if (state.activeSideTab === "workspaces" && editorTab) return;
      const current = state.tabs.find((tab) => tab.id === state.activeTabId);
      if (current?.type === "welcome") {
        const fileTab = workspace?.openTabs.find((tab) => tab.kind === "file");
        if (workspace && (fileTab || codeTab)) {
          event.preventDefault();
          event.stopImmediatePropagation();
          platform.setActiveWorkspaceTab(workspace.id, (fileTab ?? codeTab)!.id);
          state.setActiveSideTab("workspaces");
          void workspaceCommandRegistrationsRef.current[workspaceEditorRuntimeId(workspace)]?.executeAction("workspace.goToFile");
          return;
        }
        // If a code-workspace tab exists, switch to it and let its Go to File
        // handler execute Ctrl+Shift+N instead of creating a new session.
        const workspaceTab = state.tabs.find((tab) => tab.type === "code-workspace");
        if (workspaceTab) {
          event.preventDefault();
          event.stopPropagation();
          setActiveTab(workspaceTab.id);
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        handleCommand("new-session");
      }
    };

    window.addEventListener("keydown", handler, true);
    return () => window.removeEventListener("keydown", handler, true);
  }, [handleCommand, setActiveTab]);
}
