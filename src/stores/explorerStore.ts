import { create } from "zustand";
import type { Tab } from "../types";
import type { DocumentWorkspace } from "../lib/documentWorkspaces";
import { guardViewerClose } from "../lib/openFile/closeGuard";

export interface ExplorerStoreState {
  tabs: Tab[];
  activeTabId: string | null;
  activeDocumentTabs: Partial<Record<DocumentWorkspace, string>>;
  openTab: (tab: Tab, afterActive?: boolean) => void;
  setActiveTab: (id: string) => void;
  togglePinTab: (id: string) => void;
  closeTab: (id: string, returnFocus?: HTMLElement | null) => void;
  closeTabs: (ids: string[], returnFocus?: HTMLElement | null) => void;
  closeTabsLeft: (id: string) => void;
  closeTabsRight: (id: string) => void;
  closeUnmodifiedTabs: (isDirty: (tab: Tab) => boolean, workspace?: DocumentWorkspace) => void;
  closeUnpinnedTabs: (workspace?: DocumentWorkspace) => void;
  updateExplorerPath: (id: string, path: string, title: string) => void;
  updateViewerMode: (id: string, mode: NonNullable<Tab["fileViewer"]>["mode"]) => void;
  renameTab: (id: string, title: string) => void;
  moveTab: (id: string, toIndex: number) => void;
}

function activateTab(state: ExplorerStoreState, tab: Tab) {
  return tab.fileWorkspace
    ? { activeDocumentTabs: { ...state.activeDocumentTabs, [tab.fileWorkspace]: tab.id } }
    : { activeTabId: tab.id };
}

export function activeFileWorkspaceTab(state: ExplorerStoreState, workspace?: DocumentWorkspace): string | null {
  return workspace ? state.activeDocumentTabs[workspace] ?? null : state.activeTabId;
}

export const useExplorerStore = create<ExplorerStoreState>((set, get) => ({
  tabs: [],
  activeTabId: null,
  activeDocumentTabs: {},

  openTab: (tab, afterActive = false) => set((state) => {
    const existing = state.tabs.find((item) => item.id === tab.id);
    if (existing) return activateTab(state, existing);
    const tabs = [...state.tabs];
    const activeId = activeFileWorkspaceTab(state, tab.fileWorkspace);
    const activeIndex = tabs.findIndex((item) => item.id === activeId);
    const index = afterActive && activeIndex >= 0 ? activeIndex + 1 : tabs.length;
    tabs.splice(index, 0, tab);
    return { tabs, ...activateTab(state, tab) };
  }),

  setActiveTab: (id) => set((state) => {
    const tab = state.tabs.find((item) => item.id === id);
    return tab ? activateTab(state, tab) : state;
  }),

  togglePinTab: (id) => set((state) => {
    const toggled = state.tabs.map((tab) => (tab.id === id ? { ...tab, pinned: !tab.pinned } : tab));
    const pinned = toggled.filter((tab) => tab.pinned);
    const unpinned = toggled.filter((tab) => !tab.pinned);
    return { tabs: [...pinned, ...unpinned] };
  }),

  closeTabsLeft: (id) => {
    const all = get().tabs;
    const tabs = all.filter((tab) => tab.fileWorkspace === all.find((item) => item.id === id)?.fileWorkspace);
    const idx = tabs.findIndex((t) => t.id === id);
    if (idx <= 0) return;
    get().closeTabs(tabs.slice(0, idx).filter((t) => !t.pinned).map((t) => t.id));
  },

  closeTabsRight: (id) => {
    const all = get().tabs;
    const tabs = all.filter((tab) => tab.fileWorkspace === all.find((item) => item.id === id)?.fileWorkspace);
    const idx = tabs.findIndex((t) => t.id === id);
    if (idx < 0 || idx >= tabs.length - 1) return;
    get().closeTabs(tabs.slice(idx + 1).filter((t) => !t.pinned).map((t) => t.id));
  },

  closeUnmodifiedTabs: (isDirty, workspace) => {
    const ids = get().tabs.filter((t) => t.fileWorkspace === workspace && !t.pinned && !isDirty(t)).map((t) => t.id);
    if (ids.length > 0) get().closeTabs(ids);
  },

  closeUnpinnedTabs: (workspace) => {
    const ids = get().tabs.filter((t) => t.fileWorkspace === workspace && !t.pinned).map((t) => t.id);
    if (ids.length > 0) get().closeTabs(ids);
  },

  closeTab: (id, returnFocus) => get().closeTabs([id], returnFocus),

  closeTabs: (ids, returnFocus) => {
    const requested = new Set(ids);
    const targets = () => get().tabs.filter((tab) => requested.has(tab.id));
    // File Explorer and Tao Notepad workspace tabs prompt before closing unsaved
    // drafts; application exit and Code Workspace tabs retain EXC-NOTEPAD-DRAFT.
    const closeTargets = () => targets().flatMap((tab) => tab.fileViewer
      ? [{ viewer: tab.fileViewer, promptDraft: !tab.fileWorkspace || tab.fileWorkspace === "notepad" }]
      : []);
    if (!targets().length) return;
    const proceed = () => set((state) => {
      const tabs = state.tabs.filter((tab) => !requested.has(tab.id));
      function replacement(active: string | null, workspace?: DocumentWorkspace) {
        const before = state.tabs.filter((tab) => tab.fileWorkspace === workspace);
        const remaining = tabs.filter((tab) => tab.fileWorkspace === workspace);
        if (active && remaining.some((tab) => tab.id === active)) return active;
        const index = before.findIndex((tab) => tab.id === active);
        return remaining[Math.min(Math.max(index, 0), remaining.length - 1)]?.id ?? null;
      }
      const activeDocumentTabs = { ...state.activeDocumentTabs };
      for (const tab of state.tabs) {
        const workspace = tab.fileWorkspace;
        if (!workspace || !requested.has(tab.id)) continue;
        const active = replacement(activeDocumentTabs[workspace] ?? null, workspace);
        if (active) activeDocumentTabs[workspace] = active;
        else delete activeDocumentTabs[workspace];
      }
      return { tabs, activeTabId: replacement(state.activeTabId), activeDocumentTabs };
    });
    // Save As can change a pending tab's path while the draft snapshot is written.
    guardViewerClose(closeTargets(), () => guardViewerClose(closeTargets(), proceed, undefined, returnFocus), undefined, returnFocus);
  },

  updateExplorerPath: (id, path, title) => set((state) => ({
    tabs: state.tabs.map((tab) => tab.id === id && tab.fileBrowser
      ? { ...tab, title, fileBrowser: { ...tab.fileBrowser, initialPath: path, explorer: true } }
      : tab),
  })),

  updateViewerMode: (id, mode) => set((state) => ({
    tabs: state.tabs.map((tab) => tab.id === id && tab.fileViewer
      ? { ...tab, fileViewer: { ...tab.fileViewer, mode } }
      : tab),
  })),

  renameTab: (id, title) => set((state) => ({
    tabs: state.tabs.map((tab) => tab.id === id ? { ...tab, title } : tab),
  })),

  moveTab: (id, toIndex) => set((state) => {
    const from = state.tabs.findIndex((tab) => tab.id === id);
    if (from < 0) return state;
    const workspace = state.tabs[from].fileWorkspace;
    const indices = state.tabs.flatMap((tab, index) => tab.fileWorkspace === workspace ? [index] : []);
    const to = indices[Math.max(0, Math.min(toIndex, indices.length - 1))];
    if (from === to) return state;
    const tabs = [...state.tabs];
    const [tab] = tabs.splice(from, 1);
    tabs.splice(to, 0, tab);
    return { tabs };
  }),
}));

export function activeExplorerTab(workspace?: DocumentWorkspace): Tab | undefined {
  const state = useExplorerStore.getState();
  const activeId = activeFileWorkspaceTab(state, workspace);
  return state.tabs.find((tab) => tab.id === activeId && tab.fileWorkspace === workspace);
}
