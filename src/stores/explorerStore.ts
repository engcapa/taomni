import { create } from "zustand";
import type { Tab } from "../types";
import { guardViewerClose } from "../lib/openFile/closeGuard";

export interface ExplorerStoreState {
  tabs: Tab[];
  activeTabId: string | null;
  openTab: (tab: Tab, afterActive?: boolean) => void;
  setActiveTab: (id: string) => void;
  togglePinTab: (id: string) => void;
  closeTab: (id: string) => void;
  closeTabs: (ids: string[]) => void;
  closeTabsLeft: (id: string) => void;
  closeTabsRight: (id: string) => void;
  closeUnmodifiedTabs: (isDirty: (tab: Tab) => boolean) => void;
  closeUnpinnedTabs: () => void;
  updateExplorerPath: (id: string, path: string, title: string) => void;
  updateViewerMode: (id: string, mode: NonNullable<Tab["fileViewer"]>["mode"]) => void;
  renameTab: (id: string, title: string) => void;
  moveTab: (id: string, toIndex: number) => void;
}

export const useExplorerStore = create<ExplorerStoreState>((set, get) => ({
  tabs: [],
  activeTabId: null,

  openTab: (tab, afterActive = false) => set((state) => {
    if (state.tabs.some((item) => item.id === tab.id)) return { activeTabId: tab.id };
    const tabs = [...state.tabs];
    const activeIndex = tabs.findIndex((item) => item.id === state.activeTabId);
    const index = afterActive && activeIndex >= 0 ? activeIndex + 1 : tabs.length;
    tabs.splice(index, 0, tab);
    return { tabs, activeTabId: tab.id };
  }),

  setActiveTab: (id) => {
    if (get().tabs.some((tab) => tab.id === id)) set({ activeTabId: id });
  },

  togglePinTab: (id) => set((state) => {
    const toggled = state.tabs.map((tab) => (tab.id === id ? { ...tab, pinned: !tab.pinned } : tab));
    const pinned = toggled.filter((tab) => tab.pinned);
    const unpinned = toggled.filter((tab) => !tab.pinned);
    return { tabs: [...pinned, ...unpinned] };
  }),

  closeTabsLeft: (id) => {
    const tabs = get().tabs;
    const idx = tabs.findIndex((t) => t.id === id);
    if (idx <= 0) return;
    get().closeTabs(tabs.slice(0, idx).filter((t) => !t.pinned).map((t) => t.id));
  },

  closeTabsRight: (id) => {
    const tabs = get().tabs;
    const idx = tabs.findIndex((t) => t.id === id);
    if (idx < 0 || idx >= tabs.length - 1) return;
    get().closeTabs(tabs.slice(idx + 1).filter((t) => !t.pinned).map((t) => t.id));
  },

  closeUnmodifiedTabs: (isDirty) => {
    const ids = get().tabs.filter((t) => !t.pinned && !isDirty(t)).map((t) => t.id);
    if (ids.length > 0) get().closeTabs(ids);
  },

  closeUnpinnedTabs: () => {
    const ids = get().tabs.filter((t) => !t.pinned).map((t) => t.id);
    if (ids.length > 0) get().closeTabs(ids);
  },

  closeTab: (id) => get().closeTabs([id]),

  closeTabs: (ids) => {
    const requested = new Set(ids);
    const targets = () => get().tabs.filter((tab) => requested.has(tab.id));
    const viewerPaths = () => targets().flatMap((tab) => tab.fileViewer ? [tab.fileViewer.path] : []);
    if (!targets().length) return;
    const proceed = () => set((state) => {
      const activeIndex = state.tabs.findIndex((tab) => tab.id === state.activeTabId);
      const tabs = state.tabs.filter((tab) => !requested.has(tab.id));
      const activeTabId = state.activeTabId && requested.has(state.activeTabId)
        ? tabs[Math.min(Math.max(activeIndex, 0), Math.max(tabs.length - 1, 0))]?.id ?? null
        : state.activeTabId;
      return { tabs, activeTabId: tabs.some((tab) => tab.id === activeTabId) ? activeTabId : null };
    });
    // Save As can change a pending tab's path while the draft snapshot is written.
    guardViewerClose(viewerPaths(), () => guardViewerClose(viewerPaths(), proceed));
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
    const to = Math.max(0, Math.min(toIndex, state.tabs.length - 1));
    if (from === to) return state;
    const tabs = [...state.tabs];
    const [tab] = tabs.splice(from, 1);
    tabs.splice(to, 0, tab);
    return { tabs };
  }),
}));

export function activeExplorerTab(): Tab | undefined {
  const state = useExplorerStore.getState();
  return state.tabs.find((tab) => tab.id === state.activeTabId);
}
