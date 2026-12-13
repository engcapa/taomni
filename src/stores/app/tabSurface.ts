import type { Tab } from "../../types";
import { isDocumentWorkspace, officeToolWorkspaces } from "../../lib/documentWorkspaces";
import { sidebarRailGroup } from "../sidebarRailPolicy";
import type { AppState, SideTab } from "./types";

export function toolWorkspace(tab?: Tab) {
  return tab?.type === "placeholder" && officeToolWorkspaces.find(([id]) => id === tab.id)?.[0] || undefined;
}

export function tabSurface(tab: Tab) {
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
  const sessionsSidebarCollapsed = s.activeSideTab === "sessions" && active && tabSurface(active) === "sessions"
    ? s.sidebarCollapsed : s.sessionsSidebarCollapsed;
  const common = { activeSideTab: mode, lastSurfaceTabs, sessionsSidebarCollapsed,
    ...(mode !== s.activeSideTab ? { tabFilter: null } : {}) };
  if (mode === "home" || mode === "explorer" || isDocumentWorkspace(mode) || mode === "workspaces" || mode === "agents") {
    return { ...common, ...(target && { activeTabId: target.id }),
      sidebarCollapsed: mode === "workspaces" ? s.workspaceSidebarCollapsed : mode !== "agents" };
  }
  const candidates = surfaceTabs(s.tabs, mode);
  const next = target ?? candidates.find((tab) => tab.id === lastSurfaceTabs[mode]) ?? candidates.at(-1);
  const activeTabId = next?.id ?? (mode === "sessions" ? s.tabs.find((tab) => tab.type === "welcome")?.id : null) ?? null;
  if (mode !== "sessions") {
    return { ...common, activeTabId, sidebarCollapsed: mode === s.activeSideTab && !!target && s.sidebarCollapsed };
  }
  const fresh = next && next.id === s.sidebarCollapsedForNewTabId;
  const same = next && next.id === lastSurfaceTabs.sessions;
  const collapsed = same && sessionsSidebarCollapsed !== undefined && !target ? sessionsSidebarCollapsed
    : s.mergeToolWindowRail && next ? s.sidebarCollapsedByGroup[sidebarRailGroup(next.type)]
    : sessionsSidebarCollapsed ?? false;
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
