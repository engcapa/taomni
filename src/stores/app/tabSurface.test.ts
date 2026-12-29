import { beforeEach, describe, expect, it, vi } from "vitest";
import { activeDocumentWorkspace, isSingletonPlaceholderTab } from "./tabSurface";
import { useAppStore } from "../appStore";
import { useExplorerStore } from "../explorerStore";
import { activeViewerCommands } from "../../lib/openFile/viewerCommands";
import { createHandleCommand } from "../../layouts/main/commandActions";
import { bindHtmlPreviewCommands } from "../../lib/openFile/htmlPreviewCommands";
import type { Tab } from "../../types";

const menuMocks = vi.hoisted(() => ({
  zoomFromMenu: vi.fn(),
}));
vi.mock("../../lib/pageZoom", () => ({ zoomFromMenu: menuMocks.zoomFromMenu }));

describe("TASK-21 tab surface ownership, media workspaces, and singleton placeholders", () => {
  beforeEach(() => {
    menuMocks.zoomFromMenu.mockClear();
    useExplorerStore.setState({ tabs: [], activeTabId: null, activeDocumentTabs: {} });
    useAppStore.setState({
      activeSideTab: "sessions",
      activeTabId: "welcome",
      sidebarCollapsed: false,
      sessionsSidebarCollapsed: false,
      tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }],
    });
  });

  it("recognizes standalone document workspaces and Tools media workspaces via activeDocumentWorkspace", () => {
    useAppStore.setState({
      activeSideTab: "tools",
      activeTabId: "taoffice-image",
      tabs: [
        { id: "welcome", type: "welcome", title: "Welcome", closable: false },
        { id: "taoffice-image", type: "placeholder", title: "TaOffice Image", closable: true },
        { id: "taoffice-video", type: "placeholder", title: "TaOffice Video", closable: true },
      ],
    });
    expect(activeDocumentWorkspace(useAppStore.getState())).toBe("taoffice-image");

    useExplorerStore.setState({
      tabs: [{
        id: "img-1",
        type: "file-viewer",
        title: "banner.png",
        closable: true,
        fileWorkspace: "taoffice-image",
        fileViewer: { path: "/tmp/banner.png", kind: "image", source: "local" },
      }],
      activeDocumentTabs: { "taoffice-image": "img-1" },
    });
    expect(activeViewerCommands()).not.toBeNull();

    useAppStore.setState({ activeSideTab: "taoffice-pdf" });
    expect(activeDocumentWorkspace(useAppStore.getState())).toBe("taoffice-pdf");
  });

  it("blocks duplicating singleton placeholders without creating dup-* tabs", () => {
    const placeholders: Tab[] = [
      { id: "welcome", type: "welcome", title: "Welcome", closable: false },
      { id: "servers-1", type: "servers", title: "Servers", closable: true },
      { id: "network-tools", type: "placeholder", title: "Network Tools", closable: true },
      { id: "taoffice-image", type: "placeholder", title: "TaOffice Image", closable: true },
      { id: "taoffice-video", type: "placeholder", title: "TaOffice Video", closable: true },
    ];
    useAppStore.setState({ tabs: placeholders });
    for (const tab of placeholders) {
      expect(isSingletonPlaceholderTab(tab)).toBe(true);
      useAppStore.getState().duplicateTab(tab.id);
    }
    expect(useAppStore.getState().tabs).toHaveLength(placeholders.length);
    expect(useAppStore.getState().tabs.some((tab) => tab.id.startsWith("dup-"))).toBe(false);
  });

  it("remembers sidebarCollapsed when leaving and returning to an empty Sessions surface", () => {
    useAppStore.setState({ activeSideTab: "sessions", sidebarCollapsed: true, sessionsSidebarCollapsed: false });
    useAppStore.getState().setActiveSideTab("tools");
    expect(useAppStore.getState().sessionsSidebarCollapsed).toBe(true);
    useAppStore.getState().setActiveSideTab("sessions");
    expect(useAppStore.getState().sidebarCollapsed).toBe(true);

    useAppStore.getState().setSidebarCollapsed(false);
    useAppStore.getState().setActiveSideTab("home");
    useAppStore.getState().setActiveSideTab("sessions");
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);
  });

  it("never closes hidden background Sessions tabs when close-active runs on Home or Agents", () => {
    const removeTab = vi.fn();
    useAppStore.setState({
      activeSideTab: "home",
      activeTabId: "term-1",
      tabs: [
        { id: "welcome", type: "welcome", title: "Welcome", closable: false },
        { id: "term-1", type: "terminal", title: "Local", closable: true },
      ],
    });
    const handle = createHandleCommand({
      activeTab: useAppStore.getState().tabs[1],
      removeTab,
      tabsRef: { current: useAppStore.getState().tabs },
    } as unknown as Parameters<typeof createHandleCommand>[0]);

    handle("close-active");
    expect(removeTab).not.toHaveBeenCalled();

    useAppStore.setState({ activeSideTab: "agents" });
    handle("close-active");
    expect(removeTab).not.toHaveBeenCalled();

    useAppStore.setState({ activeSideTab: "sessions" });
    handle("close-active");
    expect(removeTab).toHaveBeenCalledWith("term-1");
  });

  it("enters offline HTML rail-only while keeping the background Sessions tab and sidebar preference", () => {
    useAppStore.setState({
      activeSideTab: "sessions",
      sidebarCollapsed: false,
      sessionsSidebarCollapsed: false,
      tabs: [
        { id: "welcome", type: "welcome", title: "Welcome", closable: false },
        { id: "term-1", type: "terminal", title: "Local", closable: true },
      ],
      activeTabId: "term-1",
      sidebarCollapsedByGroup: { "code-workspace": true, terminal: true, other: false },
    });
    useAppStore.getState().setActiveSideTab("html-preview");
    expect(useAppStore.getState()).toMatchObject({
      activeSideTab: "html-preview",
      activeTabId: "term-1",
      sidebarCollapsed: true,
      sessionsSidebarCollapsed: false,
      lastSurfaceTabs: { sessions: "term-1" },
    });
    // Nothing in offline HTML mode may overwrite the remembered Sessions preference.
    useAppStore.getState().toggleSidebar();
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);
    expect(useAppStore.getState().sessionsSidebarCollapsed).toBe(false);
    expect(useAppStore.getState().sidebarCollapsedByGroup).toEqual({ "code-workspace": true, terminal: true, other: false });
    // Returning restores the same active background session and its width state.
    useAppStore.getState().setActiveSideTab("sessions");
    expect(useAppStore.getState()).toMatchObject({
      activeSideTab: "sessions",
      activeTabId: "term-1",
      sidebarCollapsed: false,
      sessionsSidebarCollapsed: false,
    });
  });

  it("keeps the expanded Sessions sidebar width preference across a offline HTML round trip", () => {
    useAppStore.setState({
      activeSideTab: "sessions",
      sidebarCollapsed: false,
      tabs: [
        { id: "welcome", type: "welcome", title: "Welcome", closable: false },
        { id: "term-1", type: "terminal", title: "Local", closable: true },
      ],
      activeTabId: "term-1",
      mergeToolWindowRail: false,
    });
    useAppStore.getState().setActiveSideTab("html-preview");
    useAppStore.getState().setActiveSideTab("sessions");
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);
    expect(useAppStore.getState().activeTabId).toBe("term-1");
  });

  it("records the last real surface and preserves the original session across HTML selections", () => {
    useAppStore.setState({
      activeTabId: "shell", tabs: [{ id: "shell", type: "terminal", title: "Shell", closable: true }],
      activeSideTab: "sessions", sidebarCollapsed: false,
    });
    const select = useAppStore.getState().setActiveSideTab;
    select("html-preview");
    select("html-preview");
    expect(useAppStore.getState()).toMatchObject({
      htmlReturnTab: "sessions", activeTabId: "shell", sidebarCollapsed: true, sessionsSidebarCollapsed: false,
    });
    select("explorer");
    select("html-preview");
    expect(useAppStore.getState()).toMatchObject({ htmlReturnTab: "explorer", activeTabId: "shell" });
    select("sessions");
    expect(useAppStore.getState()).toMatchObject({ activeTabId: "shell", sidebarCollapsed: false });
  });

  it("never forwards offline menu close to a hidden session", () => {
    const removeTab = vi.fn();
    const previous = vi.fn();
    const close = vi.fn();
    const first = bindHtmlPreviewCommands({ close: previous, select: vi.fn() });
    const second = bindHtmlPreviewCommands({ close, select: vi.fn() });
    first();
    useAppStore.getState().setActiveSideTab("html-preview");
    const handle = createHandleCommand({
      removeTab, tabsRef: { current: useAppStore.getState().tabs },
    } as unknown as Parameters<typeof createHandleCommand>[0]);
    handle("close-active");
    second();
    handle("close-active");
    expect(previous).not.toHaveBeenCalled();
    expect(close).toHaveBeenCalledTimes(1);
    expect(removeTab).not.toHaveBeenCalled();
  });

  it("routes zoom via the focused viewer without closing a hidden background session", () => {
    const removeTab = vi.fn();
    useAppStore.setState({
      activeSideTab: "html-preview",
      activeTabId: "term-1",
      tabs: [
        { id: "welcome", type: "welcome", title: "Welcome", closable: false },
        { id: "term-1", type: "terminal", title: "Local", closable: true },
      ],
    });
    const handle = createHandleCommand({
      activeTab: useAppStore.getState().tabs[1],
      removeTab,
      tabsRef: { current: useAppStore.getState().tabs },
    } as unknown as Parameters<typeof createHandleCommand>[0]);

    handle("close-active");
    expect(removeTab).not.toHaveBeenCalled();

    handle("zoom-in");
    handle("zoom-out");
    handle("zoom-reset");

    expect(menuMocks.zoomFromMenu.mock.calls).toEqual([["in"], ["out"], ["reset"]]);
    useAppStore.setState({ activeSideTab: "sessions" });
    handle("zoom-in");
    expect(menuMocks.zoomFromMenu).toHaveBeenCalledWith("in");
  });
});
