import { isDocumentWorkspace } from "../../lib/documentWorkspaces";
import { type StateCreator } from "zustand";
import { t as tr } from "../../lib/i18n";
import { readMergeToolWindowRail, readSidebarCollapsedByGroup, sidebarRailGroup, writeMergeToolWindowRail } from "../sidebarRailPolicy";
import { type AppState, type FloatingMfaWindowState } from "./types";
import { readSidebarCollapsed, readWorkspaceSidebarCollapsed, writeWorkspaceSidebarCollapsed } from "./preferences";
import { rememberSidebarForActiveGroup } from "./policies";

/** Default bottom-left placement of the floating MFA window (design DEC-03). */
export const FLOATING_MFA_DEFAULT_POSITION = { left: 50, bottom: 30 } as const;
/** Width reserved on the right for the right context sidebar toggle target. */
export const FLOATING_MFA_WIDTH = 280;

export function clampFloatingMfaPosition(
  left: number,
  bottom: number,
  viewport: { width: number; height: number } = viewportSize(),
): { left: number; bottom: number } {
  const maxLeft = Math.max(8, viewport.width - FLOATING_MFA_WIDTH - 8);
  const maxBottom = Math.max(8, viewport.height - 200);
  return {
    left: Math.min(Math.max(8, left), maxLeft),
    bottom: Math.min(Math.max(8, bottom), maxBottom),
  };
}

function viewportSize(): { width: number; height: number } {
  if (typeof window === "undefined") return { width: 1280, height: 800 };
  return { width: window.innerWidth || 1280, height: window.innerHeight || 800 };
}

export function createInitialFloatingMfaState(): FloatingMfaWindowState {
  return {
    open: false,
    pinned: false,
    position: { ...FLOATING_MFA_DEFAULT_POSITION },
    searchQuery: "",
  };
}

function rememberSidebarChange(s: AppState, collapsed: boolean): Partial<AppState> {
  // Home and Explorer are rail-only surfaces: their collapsed state is implied
  // by the mode and must never overwrite the remembered state of a real
  // sidebar group.
  if (s.activeSideTab === "home" || s.activeSideTab === "explorer" || isDocumentWorkspace(s.activeSideTab)) return {};
  if (s.activeSideTab === "workspaces") {
    writeWorkspaceSidebarCollapsed(collapsed);
    return { workspaceSidebarCollapsed: collapsed };
  }
  return rememberSidebarForActiveGroup(s, collapsed);
}

export const createLayoutSlice: StateCreator<AppState, [], [], Pick<AppState, "sidebarCollapsed" | "workspaceSidebarCollapsed" | "mergeToolWindowRail" | "sidebarCollapsedByGroup" | "activeSideTab" | "floatingMfa" | "statusMessage" | "toggleSidebar" | "setSidebarCollapsed" | "setActiveSideTab" | "toggleFloatingMfa" | "openFloatingMfa" | "closeFloatingMfa" | "setFloatingMfaPosition" | "setFloatingMfaPinned" | "setFloatingMfaSearch" | "setMergeToolWindowRail" | "applySidebarForActiveTab" | "setStatusMessage">> = (set, get) => ({
  sidebarCollapsed: readSidebarCollapsed(),
  workspaceSidebarCollapsed: readWorkspaceSidebarCollapsed(),
  mergeToolWindowRail: readMergeToolWindowRail(),
  sidebarCollapsedByGroup: readSidebarCollapsedByGroup(readSidebarCollapsed()),
  activeSideTab: "home",
  floatingMfa: createInitialFloatingMfaState(),
  statusMessage: tr("status.ready"),

  toggleSidebar: () =>
    set((s) => {
      const sidebarCollapsed = !s.sidebarCollapsed;
      return { sidebarCollapsed, sidebarCollapsedForNewTabId: undefined, ...rememberSidebarChange(s, sidebarCollapsed) };
    }),
  setSidebarCollapsed: (collapsed) => {
    set((s) => ({ sidebarCollapsed: collapsed, sidebarCollapsedForNewTabId: undefined, ...rememberSidebarChange(s, collapsed) }));
  },
  setActiveSideTab: (tab) => {
    set((s) => ({
      activeSideTab: tab,
      sidebarCollapsedForNewTabId: undefined,
      ...(tab === "sessions" && s.tabs.find((candidate) => candidate.id === s.activeTabId)?.type === "welcome"
        ? { activeTabId: [...s.tabs].reverse().find((candidate) => candidate.type !== "welcome")?.id ?? s.activeTabId }
        : {}),
      // Explorer is a rail-only surface (no sidebar panel at all), so entering
      // it must also mean "collapsed" at the store level; otherwise a later
      // group-state application or resize callback can expand an empty panel.
      sidebarCollapsed: tab === "home" || tab === "explorer" || isDocumentWorkspace(tab) || (tab === "workspaces" && s.workspaceSidebarCollapsed),
      ...(tab === "home" || tab === "explorer" || isDocumentWorkspace(tab) || tab === "workspaces" || s.activeSideTab === "home" || s.activeSideTab === "workspaces" || isDocumentWorkspace(s.activeSideTab)
        ? {} : rememberSidebarForActiveGroup(s, false)),
    }));
  },
  toggleFloatingMfa: () => set((s) => ({ floatingMfa: { ...s.floatingMfa, open: !s.floatingMfa.open } })),
  openFloatingMfa: () => set((s) => ({ floatingMfa: { ...s.floatingMfa, open: true } })),
  closeFloatingMfa: () => set((s) => ({ floatingMfa: { ...s.floatingMfa, open: false } })),
  setFloatingMfaPosition: (left, bottom) =>
    set((s) => ({ floatingMfa: { ...s.floatingMfa, position: clampFloatingMfaPosition(left, bottom) } })),
  setFloatingMfaPinned: (pinned) => set((s) => ({ floatingMfa: { ...s.floatingMfa, pinned } })),
  setFloatingMfaSearch: (searchQuery) => set((s) => ({ floatingMfa: { ...s.floatingMfa, searchQuery } })),
  setMergeToolWindowRail: (value) => {
    writeMergeToolWindowRail(value);
    set({ mergeToolWindowRail: value });
  },
  applySidebarForActiveTab: () => {
    const s = get();
    // Rail-only surfaces never consume a remembered group sidebar state: doing
    // so used to re-expand an empty Explorer panel after navigation/resize.
    if (!s.mergeToolWindowRail || s.sidebarCollapsedForNewTabId === s.activeTabId
      || s.activeSideTab === "home" || s.activeSideTab === "workspaces" || s.activeSideTab === "explorer" || isDocumentWorkspace(s.activeSideTab)) return;
    const active = s.tabs.find((tab) => tab.id === s.activeTabId);
    const collapsed = s.sidebarCollapsedByGroup[sidebarRailGroup(active?.type)];
    if (collapsed === s.sidebarCollapsed) return;
    // Applying a group's state is not a manual change: the legacy key keeps
    // the "other" group's state for the next launch.
    set({ sidebarCollapsed: collapsed });
  },

  setStatusMessage: (message) =>
    set((s) => (s.statusMessage === message ? s : { statusMessage: message }))
});
