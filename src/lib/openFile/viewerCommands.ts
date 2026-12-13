import { useCodeWorkspaceStore } from "../../stores/codeWorkspaceStore";
import { workspaceEditorInstanceId } from "../workspaceRuntimeIdentity";
import type { WorkspaceCommandRegistration } from "../../components/editor/workspace/workspaceCommands";
import { activeDocumentWorkspace } from "../../stores/app/tabSurface";
import { useDocumentStore } from "../../stores/documentStore";
import { useAppStore } from "../../stores/appStore";
import { activeExplorerTab } from "../../stores/explorerStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { documentPathKey } from "./pathIdentity";
import { getAppPlatform } from "../runtime";
import { saveViewerChanges } from "./closeGuard";

function activeViewer() {
  const app = useAppStore.getState();
  if (app.activeSideTab === "workspaces") {
    const workspace = useWorkspacePlatformStore.getState().getWorkspace();
    const tab = workspace?.openTabs.find((item) => item.id === workspace.activeTabId);
    if (workspace && (tab?.kind === "file" || tab?.kind === "code")) {
      const ui = useCodeWorkspaceStore.getState().byInstanceId[workspaceEditorInstanceId(workspace)];
      const entry = ui?.workspaceEntries[ui.activeKey ?? ""];
      if (entry && entry.editor !== "code") return entry;
    }
    return tab?.fileViewer;
  }
  if (app.activeSideTab === "explorer") return activeExplorerTab()?.fileViewer;
  const docWs = activeDocumentWorkspace(app);
  if (docWs) return activeExplorerTab(docWs)?.fileViewer;
  if (app.activeSideTab !== "sessions" && app.activeSideTab !== "tools") return undefined;
  return app.tabs.find((tab) => tab.id === app.activeTabId)?.fileViewer;
}

/** Reuse the shell's native-menu command channel without claiming the IDE
 * action host. Save dispatch consults the live active document each time. */
export function activeViewerCommands(): WorkspaceCommandRegistration | null {
  const viewer = activeViewer();
  if (!viewer) return null;
  const state = useDocumentStore.getState();
  const keyPath = documentPathKey(viewer.path);
  const document = state.documents[keyPath];
  const enabled = !!state.moduleDrafts?.[keyPath] || (!!document && !document.readOnly && document.dirty && !document.saving && !document.loading);
  const key = `${viewer.path}:${enabled}`;
  if (cached?.key === key) return cached.registration;
  const registration: WorkspaceCommandRegistration = {
    items: [{ id: "viewer.save", title: "保存 / Save", category: "File", keybinding: getAppPlatform() === "macos" ? "Meta+S" : "Ctrl+S", enabled }],
    snapshot: [],
    executeAction: async (id) => {
      const current = activeViewer();
      if (id !== "viewer.save" || !current || current.path !== viewer.path || !enabled) return { kind: "no-op", reason: "unknown-action" };
      try { return await saveViewerChanges(current.path) ? { kind: "applied" } : { kind: "cancelled" }; }
      catch (error) { return { kind: "failed", reason: "exception", message: String(error), retryable: true }; }
    },
    execute: (id) => { if (id !== "viewer.save") return false; void registration.executeAction(id); return true; },
  };
  cached = { key, registration };
  return registration;
}
let cached: { key: string; registration: WorkspaceCommandRegistration } | undefined;
