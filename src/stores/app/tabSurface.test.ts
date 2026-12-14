import { beforeEach, describe, expect, it, vi } from "vitest";
import { activeDocumentWorkspace, isSingletonPlaceholderTab } from "./tabSurface";
import { useAppStore } from "../appStore";
import { useExplorerStore } from "../explorerStore";
import { activeViewerCommands } from "../../lib/openFile/viewerCommands";
import { createHandleCommand } from "../../layouts/main/commandActions";
import type { Tab } from "../../types";

describe("TASK-21 tab surface ownership, media workspaces, and singleton placeholders", () => {
  beforeEach(() => {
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
});
