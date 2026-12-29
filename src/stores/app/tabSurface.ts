import type { Tab } from "../../types";
import { isDocumentWorkspace, officeToolWorkspaces, type DocumentWorkspace } from "../../lib/documentWorkspaces";
import { sidebarRailGroup } from "../sidebarRailPolicy";
import type { AppState, SideTab } from "./types";

export function toolWorkspace(tab?: Tab): DocumentWorkspace | undefined {
  return tab?.type === "placeholder" && officeToolWorkspaces.find(([id]) => id === tab.id)?.[0] || undefined;
}

export function isToolDocumentWorkspace(workspace?: string): workspace is DocumentWorkspace {
  return !!workspace && officeToolWorkspaces.some(([id]) => id === workspace);
}

export function isSingletonPlaceholderTab(tab: Tab): boolean {
  if (tab.type === "welcome" || tab.type === "servers") return true;
  if (tab.type === "placeholder") {
    return tab.id === "network-tools" || Boolean(toolWorkspace(tab));
  }
  return false;
}

export function tabSurface(tab: Tab): SideTab {
  switch (tab.type) {
    case "welcome": return "home";
    case "mail":
    case "mail-unified": return "taoffice-mail";
    case "servers":
    case "nettools":
    case "sockscap":
    case "mfa":
    case "git": return "tools";
    case "plugin": return tab.plugin?.slug === "calculator" ? "tools" : "sessions";
    case "placeholder": return tab.id === "network-tools" || toolWorkspace(tab) ? "tools" : "sessions";
    default: return "sessions";
  }
}

export function activeDocumentWorkspace(
  app: Pick<AppState, "activeSideTab" | "tabs" | "activeTabId">,
): DocumentWorkspace | undefined {
  if (isDocumentWorkspace(app.activeSideTab)) {
    return app.activeSideTab;
  }
  if (app.activeSideTab === "tools") {
    const active = app.tabs.find((tab) => tab.id === app.activeTabId);
    return toolWorkspace(active);
  }
  return undefined;
}

export function surfaceTabs(tabs: Tab[], mode: SideTab) {
  const surface = mode === "tools" || mode === "taoffice-mail" ? mode : "sessions";
  return tabs.filter((tab) => tabSurface(tab) === surface);
}

// Keep the shared component tree mounted. Only the selection and sidebar
// belong to a surface. Never write a transient layout into group preferences.
export function selectSurface(s: AppState, mode: SideTab, target?: Tab): Partial<AppState> {
  const active = s.tabs.find((tab) => tab.id === s.activeTabId);
  const lastSurfaceTabs = { ...s.lastSurfaceTabs };
  if (active && active.type !== "welcome") lastSurfaceTabs[tabSurface(active)] = active.id;
  // Record sidebar preference whenever leaving Sessions, including when Sessions is empty.
  const sessionsSidebarCollapsed = s.activeSideTab === "sessions"
    ? s.sidebarCollapsed : s.sessionsSidebarCollapsed;
  const common = { activeSideTab: mode, lastSurfaceTabs, sessionsSidebarCollapsed,
    ...(mode === "html-preview" && s.activeSideTab !== "html-preview" ? { htmlReturnTab: s.activeSideTab } : {}),
    ...(mode !== s.activeSideTab ? { tabFilter: null } : {}) };
  if (mode === "home" || mode === "explorer" || mode === "browser" || mode === "html-preview" || isDocumentWorkspace(mode) || mode === "workspaces" || mode === "agents") {
    // Browser and HTML previews are rail-only surfaces. The left navigator has
    // no expandable panel, and the background Sessions tab stays selected so
    // returning restores the same work item and sidebar width.
    return { ...common, ...(target && { activeTabId: target.id }),
      sidebarCollapsed: mode === "workspaces" ? s.workspaceSidebarCollapsed : mode !== "agents" };
  }
  const candidates = surfaceTabs(s.tabs, mode);
  // Neither viewer changes activeTabId, so returning to Sessions keeps the
  // background session that was active before entering Browser instead of
  // falling back to a stale surface map.
  const returningFromViewer = s.activeSideTab === "browser" || s.activeSideTab === "html-preview";
  const next = target
    ?? (returningFromViewer ? candidates.find((tab) => tab.id === s.activeTabId) : undefined)
    ?? candidates.find((tab) => tab.id === lastSurfaceTabs[mode])
    ?? candidates.at(-1);
  const activeTabId = next?.id ?? (mode === "sessions" ? s.tabs.find((tab) => tab.type === "welcome")?.id : null) ?? null;
  if (mode !== "sessions") {
    return { ...common, activeTabId, sidebarCollapsed: mode === s.activeSideTab && !!target && s.sidebarCollapsed };
  }
  const fresh = next && next.id === s.sidebarCollapsedForNewTabId;
  const same = next && next.id === lastSurfaceTabs.sessions;
  const collapsed = (returningFromViewer ? sessionsSidebarCollapsed ?? false
    : same && sessionsSidebarCollapsed !== undefined && !target ? sessionsSidebarCollapsed
    : s.mergeToolWindowRail && next ? s.sidebarCollapsedByGroup[sidebarRailGroup(next.type)]
    : sessionsSidebarCollapsed ?? false);
  return { ...common, activeTabId, sidebarCollapsed: !!fresh || collapsed,
    sidebarCollapsedForNewTabId: fresh ? next.id : undefined };
}

export function afterClose(s: AppState, remaining: Tab[], closing: Tab) {
  const owner = tabSurface(closing);
  const local = remaining.filter((tab) => tabSurface(tab) === owner);
  const index = s.tabs.indexOf(closing);
  const right = local.findIndex((tab) => s.tabs.indexOf(tab) > index);
  const left = right < 0 ? local.at(-1) : local[right - 1];
  return (closing.type === "file-viewer" ? left : undefined)?.id ?? local[right]?.id ?? left?.id
    ?? (owner === "sessions" ? remaining.find((tab) => tab.type === "welcome")?.id : null) ?? null;
}
