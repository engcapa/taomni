import { ExplorerSftpContext, type SendFolders } from "../components/explorer/explorerSftp";
import { MainLayoutView } from "./main/MainLayoutView";
import { useMainConnectionActions } from "./main/useMainConnectionActions";
import { useMainLayoutChrome } from "./main/useMainLayoutChrome";
import { useMainLayoutState } from "./main/useMainLayoutState";
import { useMainMenuActions } from "./main/useMainMenuActions";
import { useMainSessionActions } from "./main/useMainSessionActions";
import { useMainTerminalIntegration } from "./main/useMainTerminalIntegration";
import { useMainUtilityTabs } from "./main/useMainUtilityTabs";
import { useMainWindowLifecycle } from "./main/useMainWindowLifecycle";
import { useMainWorkspaceOpening } from "./main/useMainWorkspaceOpening";
import { useBrowserShellIntegration } from "./main/useBrowserShellIntegration";

export function MainLayout() {
  useBrowserShellIntegration();
  const layout = useMainLayoutState({

  });
  const terminals = useMainTerminalIntegration({
    layout,
  });
  const windowLifecycle = useMainWindowLifecycle({
    layout,
  });
  const sessionActions = useMainSessionActions({
    openSessionTab: windowLifecycle.openSessionTab,
    layout,
  });
  const workspaceOpening = useMainWorkspaceOpening({
    layout,
    sessionActions,
  });
  const connections = useMainConnectionActions({
    layout,
    workspaceOpening,
    sessionActions,
  });
  const utilityTabs = useMainUtilityTabs({
    layout,
    workspaceOpening,
    connections,
    terminals,
    sessionActions,
  });
  const menuActions = useMainMenuActions({
    layout,
    sessionActions,
    utilityTabs,
    workspaceOpening,
  });
  const chrome = useMainLayoutChrome({
    layout,
    windowLifecycle,
    terminals,
  });

  const sendFolders: SendFolders = (target, paths) => {
    if (target.kind === "saved") {
      connections.sendToDetachedSftp(target.session, paths);
      return;
    }
    layout.setActiveTab(target.tab.id);
    terminals.queueSidebarUpload(target.tab.id, paths, target.remoteDir);
  };

  return <ExplorerSftpContext.Provider value={sendFolders}>
    <MainLayoutView
      layout={layout}
      chrome={chrome}
      menuActions={menuActions}
      sessionActions={sessionActions}
      connections={connections}
      terminals={terminals}
      windowLifecycle={windowLifecycle}
      workspaceOpening={workspaceOpening}
      utilityTabs={utilityTabs}
    />
  </ExplorerSftpContext.Provider>;
}
