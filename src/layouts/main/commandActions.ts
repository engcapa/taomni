import { isDocumentWorkspace } from "../../lib/documentWorkspaces";
import { activeDocumentWorkspace, tabSurface } from "../../stores/app/tabSurface";
import { zoomFromMenu } from "../../lib/pageZoom";
import type { AppCommand } from "../../components/menubar/commands";
import type { Tab } from "../../types";
import { openServersTab } from "../../lib/serversTab";
import { openCalculatorTab } from "../../lib/calculatorTab";
import { useAppStore } from "../../stores/appStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { activeExplorerTab, useExplorerStore } from "../../stores/explorerStore";
import { openExplorer } from "../../lib/explorer/openExplorer";
import { executeBrowserCommand } from "../../components/browser/browserCommands";
import { htmlPreviewCommands } from "../../lib/openFile/htmlPreviewCommands";
import { openBrowserHome } from "../../lib/browser/openBrowser";
import { parseQuickConnectInput } from "../../lib/quickConnect";
import { type SessionConfig } from "../../lib/ipc";
import { type TerminalProfile } from "../../lib/terminalProfile";
import type { LocalLaunchOutcome, LocalShellSelection } from "../../types";
import { t as tr } from "../../lib/i18n";
import { type PendingAuth } from "./types";
import { COMMAND_TERMINAL_SESSION_TYPES } from "./sessionPolicy";



export interface HandleQuickConnectContext {
  openLocalTab: (title?: string, sessionId?: string, terminalProfile?: TerminalProfile, localShell?: LocalShellSelection, initialCwd?: string, chatTabId?: string) => Promise<LocalLaunchOutcome>;
  openBrowserSession: (session: SessionConfig, transient?: boolean) => void;
  openMailTab: (session: SessionConfig, password?: string, smtpPassword?: string) => void;
  openCommandTerminalTab: (session: SessionConfig) => void;
  openVncTab: (session: SessionConfig, password?: string) => void;
  awaitingManualAuthRef: import("react").RefObject<boolean>;
  setPendingAuth: import("react").Dispatch<import("react").SetStateAction<PendingAuth | null>>;
  openSftpTab: (session: SessionConfig, authMethod: string, authData: string | null) => void;
  openRdpTab: (session: SessionConfig, password?: string) => void;
  openSshTab: (session: SessionConfig, authMethod: string, authData: string | null) => void;
  openUnsupportedTab: (session: SessionConfig) => void;
  setStatusMessage: (message: string) => void;
}


export function createHandleQuickConnect(controllerContext: HandleQuickConnectContext): (value: string) => void {
  return (value: string) => {
    try {
      const parsed = parseQuickConnectInput(value);
      const session = parsed.config;
      if (session.session_type === "LocalShell") {
        controllerContext.openLocalTab(session.name);
      } else if (session.session_type === "Browser") {
        controllerContext.openBrowserSession(session, parsed.transient);
      } else if (session.session_type === "Mail") {
        controllerContext.openMailTab(session, parsed.authData ?? undefined);
      } else if (COMMAND_TERMINAL_SESSION_TYPES.has(session.session_type)) {
        controllerContext.openCommandTerminalTab(session);
      } else if (
        session.session_type === "SSH"
        || session.session_type === "SFTP"
        || session.session_type === "RDP"
        || session.session_type === "VNC"
      ) {
        if (session.session_type === "VNC" && session.auth_method === "Password") {
          // DEC-VNC-21: like saved sessions, ask in the session only when the
          // server requires a password.
          controllerContext.openVncTab(session);
        } else if (session.auth_method === "Password") {
          controllerContext.awaitingManualAuthRef.current = true;
          controllerContext.setPendingAuth({ kind: "session", session });
        } else {
          const authMethod = typeof session.auth_method === "string" ? session.auth_method : "PrivateKey";
          if (session.session_type === "SFTP") {
            controllerContext.openSftpTab(session, authMethod, parsed.authData);
          } else if (session.session_type === "RDP") {
            controllerContext.openRdpTab(session, parsed.authData ?? undefined);
          } else if (session.session_type === "VNC") {
            controllerContext.openVncTab(session, parsed.authData ?? undefined);
          } else {
            controllerContext.openSshTab(session, authMethod, parsed.authData);
          }
        }
      } else {
        controllerContext.openUnsupportedTab(session);
      }
    } catch (err) {
      controllerContext.setStatusMessage(err instanceof Error ? err.message : String(err));
    }
  };
}



export interface HandleCommandContext {
  handleNewSession: (groupPath?: string | null) => void;
  handleNewSftpSession: () => void;
  openLocalTab: (title?: string, sessionId?: string, terminalProfile?: TerminalProfile, localShell?: LocalShellSelection, initialCwd?: string, chatTabId?: string) => Promise<LocalLaunchOutcome>;
  activeTab: Tab | undefined;
  removeTab: (id: string) => void;
  loadSessions: () => Promise<void>;
  setStatusMessage: (message: string) => void;
  toggleXServer: () => void;
  toggleSidebar: () => void;
  toggleQuickConnectVisible: () => void;
  setSidebarCollapsed: (collapsed: boolean) => void;
  toggleTerminalSplit: () => void;
  toggleMultiExec: () => void;
  requestAppExit: () => void;
  tabsRef: import("react").RefObject<Tab[]>;
  setActiveTab: (id: string) => void;
  addTab: (tab: Tab) => void;
  t: import("../../lib/i18n").TranslateFn;
  openPlaceholderTab: (title: string, message: string) => void;
  openGitRepository: (path?: string | null) => Promise<void>;
  openEmptyCodeWorkspaceTab: () => void;
  openSettingsTab: () => void;
  openUnifiedMailTab: () => void;
  openMfaTab: () => void;
  setShowAbout: import("react").Dispatch<import("react").SetStateAction<boolean>>;
}


export function createHandleCommand(controllerContext: HandleCommandContext): (command: AppCommand) => void {
  return (command: AppCommand) => {
    const runBrowserCommand = (browserCommand: string, source: string) => {
      void executeBrowserCommand(browserCommand, { source }).catch((error) => {
        controllerContext.setStatusMessage(error instanceof Error ? error.message : String(error));
      });
    };
    const openBrowser = (source: string) => {
      void openBrowserHome(source).catch((error) => {
        controllerContext.setStatusMessage(error instanceof Error ? error.message : String(error));
      });
    };
    switch (command) {
      case "new-session":
        controllerContext.handleNewSession();
        break;
      case "new-sftp":
        controllerContext.handleNewSftpSession();
        break;
      case "new-terminal":
        controllerContext.openLocalTab();
        break;
      case "close-active": {
        const app = useAppStore.getState();
        const mode = app.activeSideTab;
        if (mode === "html-preview") {
          htmlPreviewCommands()?.close();
          break;
        }
        if (mode === "browser") {
          // Browser tabs belong to the browser group, never to background
          // Sessions tabs; closing the last page shows the local new tab.
          runBrowserCommand("closeTab", "close-active");
          break;
        }
        if (mode === "workspaces") {
          const platform = useWorkspacePlatformStore.getState();
          const workspace = platform.getWorkspace();
          const tab = workspace?.openTabs.find((item) => item.id === workspace.activeTabId);
          if (workspace && tab?.closable) platform.closeWorkspaceTab(workspace.id, tab.id);
          break;
        }
        const docWs = activeDocumentWorkspace(app);
        if (mode === "explorer" || isDocumentWorkspace(mode)) {
          const tab = activeExplorerTab(mode === "explorer" ? undefined : mode);
          if (tab?.closable) useExplorerStore.getState().closeTab(tab.id);
          break;
        }
        if (mode === "tools" && docWs) {
          const mediaTab = activeExplorerTab(docWs);
          if (mediaTab?.closable) {
            useExplorerStore.getState().closeTab(mediaTab.id);
            break;
          }
        }
        if (mode !== "sessions" && mode !== "tools" && mode !== "taoffice-mail") {
          // Home / Agents have no foreground closeable tab; never close hidden background tabs.
          break;
        }
        const active = app.tabs.find((item) => item.id === app.activeTabId) ?? controllerContext.activeTab;
        if (active && tabSurface(active) === mode && active.closable) {
          controllerContext.removeTab(active.id);
        }
        break;
      }
      case "reload-sessions":
        void controllerContext.loadSessions();
        controllerContext.setStatusMessage(tr("status.sessionsReloaded"));
        break;
      case "toggle-xserver":
        controllerContext.toggleXServer();
        break;
      case "zoom-in":
        if (useAppStore.getState().activeSideTab === "browser") runBrowserCommand("zoomIn", "menu");
        else zoomFromMenu("in");
        break;
      case "zoom-out":
        if (useAppStore.getState().activeSideTab === "browser") runBrowserCommand("zoomOut", "menu");
        else zoomFromMenu("out");
        break;
      case "zoom-reset":
        if (useAppStore.getState().activeSideTab === "browser") runBrowserCommand("zoomReset", "menu");
        else zoomFromMenu("reset");
        break;
      case "view":
        controllerContext.toggleSidebar();
        break;
      case "toggle-quick-connect":
        controllerContext.toggleQuickConnectVisible();
        break;
      case "servers":
        void openServersTab({ title: tr("servers.dialogTitle") });
        break;
      case "sessions":
        controllerContext.setSidebarCollapsed(false);
        break;
      case "split":
        controllerContext.toggleTerminalSplit();
        break;
      case "multiexec":
        controllerContext.toggleMultiExec();
        break;
      case "exit":
        controllerContext.requestAppExit();
        break;
      case "tunneling": {
        const existing = controllerContext.tabsRef.current.find((tab) => tab.type === "nettools");
        if (existing) {
          controllerContext.setActiveTab(existing.id);
        } else {
          controllerContext.addTab({
            id: "nettools-tunnels",
            type: "nettools",
            title: controllerContext.t("tunnels.title"),
            closable: true,
          });
        }
        break;
      }
      case "sockscap": {
        const existing = controllerContext.tabsRef.current.find((tab) => tab.type === "sockscap");
        if (existing) {
          controllerContext.setActiveTab(existing.id);
        } else {
          controllerContext.addTab({
            id: "sockscap-main",
            type: "sockscap",
            title: controllerContext.t("sockscap.title"),
            closable: true,
          });
        }
        break;
      }
      case "tools":
        controllerContext.openPlaceholderTab(controllerContext.t("tabs.networkTools"), controllerContext.t("status.commandUnavailable"));
        break;
      case "git":
        void controllerContext.openGitRepository();
        break;
      case "code-workspace":
        controllerContext.openEmptyCodeWorkspaceTab();
        break;
      case "file-explorer":
        void openExplorer().catch((error) => controllerContext.setStatusMessage(String(error)));
        break;
      case "settings":
        controllerContext.openSettingsTab();
        break;
      case "mail-unified":
        controllerContext.openUnifiedMailTab();
        break;
      case "mfa":
        controllerContext.openMfaTab();
        break;
      case "calculator":
        void openCalculatorTab(controllerContext.t("menu.calculator"))
          .catch((error) => controllerContext.setStatusMessage(String(error)));
        break;
      case "browser":
        openBrowser("menu");
        break;
      case "help":
        controllerContext.setShowAbout(true);
        break;
      default:
        controllerContext.setStatusMessage(tr("status.commandUnavailable"));
    }
  };
}
