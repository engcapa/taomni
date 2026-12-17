import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { createPortal } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { openExplorer } from "../../lib/explorer/openExplorer";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useTabOverviewStore } from "../../stores/tabOverviewStore";
import type { Tab } from "../../types";
import { ControlBar } from "./ControlBar";
import type { AppCommand } from "../menubar/commands";
import type { WorkspaceCommandRegistration } from "../editor/workspace/workspaceCommands";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";

const windowMocks = vi.hoisted(() => ({
  startDragging: vi.fn(async () => undefined),
  toggleMaximize: vi.fn(async () => undefined),
}));
const captureMocks = vi.hoisted(() => ({ open: vi.fn(async () => undefined) }));
vi.mock("../../lib/screenshot", async (original) => ({
  ...await original<typeof import("../../lib/screenshot")>(), openScreenshotOverlay: captureMocks.open,
}));
const tabBarMocks = vi.hoisted(() => ({ props: [] as Array<{ detailsRevealExternal?: boolean }> }));
const openTabsMocks = vi.hoisted(() => ({ props: [] as Array<{ onDetachActiveTab?: () => void }> }));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => windowMocks,
}));

vi.mock("../../lib/runtime", () => ({
  getAppPlatform: () => "windows",
}));

vi.mock("./TabBar", () => ({
  TabBar: (props: { detailsRevealExternal?: boolean }) => {
    tabBarMocks.props.push(props);
    return <div data-testid="tab-bar"><div data-window-drag data-testid="tabbar-drag-region" /></div>;
  },
}));

vi.mock("./OpenTabsMenu", () => ({
  OpenTabsMenu: (props: { onDetachActiveTab?: () => void }) => {
    openTabsMocks.props.push(props);
    return null;
  },
}));

vi.mock("../window/WindowControls", () => ({
  WindowControls: () => <div data-testid="window-controls" />,
}));

vi.mock("../menubar/useSessionImportExport", () => ({
  useSessionImportExport: () => ({
    hasSessions: false,
    importJson: vi.fn(),
    importMoba: vi.fn(),
    importCsv: vi.fn(),
    importOpenSsh: vi.fn(),
    exportJson: vi.fn(),
    exportMoba: vi.fn(),
    exportCsv: vi.fn(),
    exportHtml: vi.fn(),
    previewNode: null,
  }),
}));

vi.mock("../../stores/updateStore", () => ({
  useUpdateStore: (selector: (state: { status: string; availableVersion: string | null; openDialog: () => void }) => unknown) =>
    selector({
      status: "idle",
      availableVersion: null,
      openDialog: vi.fn(),
    }),
}));

function renderControlBar(
  onCommand: (command: AppCommand) => void,
  workspace: {
    commands?: Parameters<typeof ControlBar>[0]["workspaceCommands"];
    onCommand?: (commandId: string) => void;
    onToggleSidebar?: () => void;
    getCommands?: () => WorkspaceCommandRegistration | null;
  } = {},
  onDetachActiveTab?: () => void,
  options: {
    closable?: boolean;
    onBrowserTabStripHost?: (el: HTMLDivElement | null) => void;
  } = {},
) {
  return render(
    <ControlBar
      activeTabClosable={options.closable ?? true}
      nativeMenu={false}
      xServerEnabled={false}
      quickConnectVisible={false}
      workspaceCommands={workspace.commands}
      getWorkspaceCommands={workspace.getCommands}
      onCommand={onCommand}
      onWorkspaceCommand={workspace.onCommand}
      onToggleSidebar={workspace.onToggleSidebar ?? vi.fn()}
      onStartLocalTerminal={vi.fn()}
      onConnectSession={vi.fn()}
      onOpenSessionEditor={vi.fn()}
      onDetachActiveTab={onDetachActiveTab}
      onCloseWindow={vi.fn()}
      slotRef={vi.fn()}
      onBrowserTabStripHost={options.onBrowserTabStripHost}
    />,
  );
}

describe("ControlBar settings button", () => {
  beforeEach(() => {
    useAppStore.setState({ activeSideTab: "sessions", tabs: [], activeTabId: null });
    useExplorerStore.setState({ tabs: [], activeTabId: null });
    useTabOverviewStore.getState().close();
  });
  it("moves the screenshot entry out of the shared toolbar (rail owns it now)", () => {
    renderControlBar(vi.fn());
    // v6.1 AC-04: the ScreenshotMenuButton lives in the primary rail's bottom
    // tools group; the 33px toolbar must not grow a second entry.
    expect(screen.queryByTestId("system-screenshot")).not.toBeInTheDocument();
    expect(screen.getByTestId("global-search-trigger")).toBeInTheDocument();
    // The right context sidebar and its collapse trigger were retired; the
    // large overview trigger remains the mode-independent top-right action.
    expect(screen.getByTestId("tab-overview-trigger")).toBeInTheDocument();
    expect(screen.queryByTestId("toggle-right-sidebar")).not.toBeInTheDocument();
    expect(screen.queryByTestId("right-sidebar")).not.toBeInTheDocument();
  });
  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
    tabBarMocks.props.length = 0;
    openTabsMocks.props.length = 0;
  });

  it("keeps the left collapse toggle and the app menu in the left button group", () => {
    const onCommand = vi.fn();
    const onToggleSidebar = vi.fn();
    renderControlBar(onCommand, { onToggleSidebar });

    const mainMenu = screen.getByTestId("app-main-menu");
    const leftGroup = mainMenu.parentElement;
    expect(leftGroup).toBeTruthy();
    expect(within(leftGroup!).getAllByRole("button").map((button) => button.getAttribute("data-testid"))).toEqual([
      "toggle-left-sidebar",
      "app-main-menu",
    ]);
    fireEvent.click(screen.getByTestId("toggle-left-sidebar"));
    expect(onToggleSidebar).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("ribbon-settings")).not.toBeInTheDocument();
    expect(onCommand).not.toHaveBeenCalled();
  });

  it("exposes commands contributed by the active Code Workspace", () => {
    const onWorkspaceCommand = vi.fn();
    renderControlBar(vi.fn(), {
      commands: [
        { id: "workspace.findInFiles", title: "Find in Files", category: "Search", keybinding: "Ctrl+Shift+F", enabled: true },
      ],
      onCommand: onWorkspaceCommand,
    });

    fireEvent.click(screen.getByTestId("app-main-menu"));
    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-tools"));
    fireEvent.mouseEnter(screen.getByTestId("context-menu-workspace-actions"));
    fireEvent.click(screen.getByTestId("context-menu-workspace-command-workspace.findInFiles"));
    expect(onWorkspaceCommand).toHaveBeenCalledWith("workspace.findInFiles");
  });

  it("switches from Tools to the dedicated Explorer tab strip and back", async () => {
    useAppStore.setState({
      activeSideTab: "tools",
      tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }],
      activeTabId: "welcome",
    });
    renderControlBar(vi.fn());
    expect(screen.getByTestId("platform-mode-title")).toHaveTextContent("Tools");
    await act(async () => { await openExplorer("/docs", { title: "Documents" }); });
    const explorer = screen.getByTestId("explorer-tab-strip");
    expect(within(explorer).getByRole("tab", { name: /Documents/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.queryByTestId("tab-bar")).not.toBeInTheDocument();
    expect(screen.queryByTestId("platform-mode-title")).not.toBeInTheDocument();
    act(() => useAppStore.getState().setActiveSideTab("tools"));
    expect(screen.getByTestId("platform-mode-title")).toHaveTextContent("Tools");
    expect(screen.queryByTestId("explorer-tab-strip")).not.toBeInTheDocument();
  });

  it("shows the dedicated Explorer strip and its tab filter when the Explorer rail is active", () => {
    useAppStore.setState({ activeSideTab: "explorer", tabs: [], activeTabId: null });
    useExplorerStore.setState({
      tabs: [{ id: "e1", type: "file-browser", title: "Documents", closable: true, fileBrowser: { initialPath: "/docs", explorer: true } } as Tab],
      activeTabId: "e1",
    });
    renderControlBar(vi.fn());
    expect(screen.getByTestId("explorer-workspace-tab")).toBeInTheDocument();
    expect(screen.getByTestId("explorer-tabs-filter-trigger")).toBeInTheDocument();
    // U7: Explorer has no expandable left sidebar content, so its collapse
    // toggle is removed from the title bar in that mode.
    expect(screen.queryByTestId("toggle-left-sidebar")).not.toBeInTheDocument();
    expect(screen.queryByTestId("tab-more")).not.toBeInTheDocument();
    expect(screen.queryByTestId("workspace-tabs-filter-trigger")).not.toBeInTheDocument();
    expect(screen.queryByTestId("tab-bar")).not.toBeInTheDocument();
    expect(screen.queryByTestId("platform-mode-title")).not.toBeInTheDocument();
    fireEvent.click(screen.getByTestId("explorer-tabs-filter-trigger"));
    expect(screen.getByTestId("explorer-tabs-filter-menu")).toBeInTheDocument();
    act(() => {
      useExplorerStore.setState({ tabs: [], activeTabId: null });
      useAppStore.setState({ activeSideTab: "tools", tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }], activeTabId: "welcome" });
    });
    expect(screen.queryByTestId("explorer-tabs-filter-trigger")).not.toBeInTheDocument();
    expect(screen.getByTestId("platform-mode-title")).toHaveTextContent("Tools");
    expect(screen.queryByTestId("explorer-tab-strip")).not.toBeInTheDocument();
    // Leaving Explorer restores the sidebar collapse affordance.
    expect(screen.getByTestId("toggle-left-sidebar")).toBeInTheDocument();
  });

  it("keeps the tab strip visible in Tools mode while the Local servers tab is open", () => {
    useAppStore.setState({
      activeSideTab: "tools",
      tabs: [{ id: "servers", type: "servers", title: "Local servers", closable: true }],
      activeTabId: "servers",
    });
    renderControlBar(vi.fn());
    expect(screen.getByTestId("tab-bar")).toBeInTheDocument();
    expect(screen.queryByTestId("platform-mode-title")).not.toBeInTheDocument();
    act(() => useAppStore.setState({ tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }], activeTabId: "welcome" }));
    expect(screen.getByTestId("platform-mode-title")).toHaveTextContent("Tools");
  });

  it("opens the large overview and removes the small hover-preview button", () => {
    renderControlBar(vi.fn());
    expect(screen.queryByTestId("tab-details-hover")).not.toBeInTheDocument();
    fireEvent.click(screen.getByTestId("tab-overview-trigger"));
    expect(useTabOverviewStore.getState().open).toBe(true);
    fireEvent.click(screen.getByTestId("tab-overview-trigger"));
    expect(useTabOverviewStore.getState().open).toBe(false);
  });

  it("reads the current workspace menu on opening and releases closed command owners", () => {
    let current: WorkspaceCommandRegistration | null = null;
    renderControlBar(vi.fn(), { getCommands: () => current });
    const executeAction = vi.fn(async () => ({ kind: "applied" as const }));
    current = {
      items: [{ id: "workspace.save", title: "Save", category: "File", enabled: true }],
      snapshot: [], execute: vi.fn(() => true), executeAction,
    };
    // No parent rerender between registration and opening the menu.
    fireEvent.click(screen.getByTestId("app-main-menu"));
    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-tools"));
    fireEvent.mouseEnter(screen.getByTestId("context-menu-workspace-actions"));
    const save = screen.getByTestId("context-menu-workspace-command-workspace.save");
    current = null;
    fireEvent.click(save);
    expect(executeAction).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("app-main-menu"));
    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-tools"));
    expect(screen.queryByTestId("context-menu-workspace-actions")).not.toBeInTheDocument();
  });

  it("reads platform close availability when the menu opens without a parent update", () => {
    localStorage.clear();
    useWorkspacePlatformStore.getState().reloadFromStorage();
    const platform = useWorkspacePlatformStore.getState();
    const workspace = platform.createWorkspace({ name: "Files", rootPath: "/public" });
    useAppStore.setState({ activeSideTab: "workspaces" });
    renderControlBar(vi.fn());
    const openMenu = () => fireEvent.click(screen.getByTestId("app-main-menu"));
    const closeItem = () => screen.getByTestId("context-menu-item-close-active-tab");
    openMenu();
    expect(closeItem()).toBeDisabled();
    fireEvent.keyDown(document, { key: "Escape" });
    let fileId = "";
    act(() => { fileId = platform.openFileInWorkspace(workspace.id, { rootId: workspace.rootFolders[0]!.id, path: "notes.txt" }).id; });
    openMenu();
    expect(closeItem()).not.toBeDisabled();
    fireEvent.keyDown(document, { key: "Escape" });
    act(() => platform.closeWorkspaceTab(workspace.id, fileId));
    openMenu();
    expect(closeItem()).toBeDisabled();
  });

  it("preserves dragging and maximize gestures in the tab strip filler", () => {
    renderControlBar(vi.fn());
    const handle = screen.getByTestId("tabbar-drag-region");

    fireEvent.mouseDown(handle, { button: 0, detail: 1 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(1);

    fireEvent.mouseDown(handle, { button: 0, detail: 2 });
    expect(windowMocks.toggleMaximize).toHaveBeenCalledTimes(1);

    fireEvent.mouseDown(screen.getByTestId("app-main-menu"), { button: 0, detail: 1 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(1);
  });

  it.each(["home", "tools", "agents"] as const)("moves from the %s title and empty title-bar space", (mode) => {
    useAppStore.setState({ activeSideTab: mode });
    renderControlBar(vi.fn());
    const title = screen.getByTestId("platform-mode-title");
    fireEvent.mouseDown(title, { button: 0, detail: 1 });
    fireEvent.mouseDown(screen.getByTestId("control-bar"), { button: 0, detail: 1 });
    fireEvent.mouseDown(title, { button: 0, detail: 2 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(2);
    expect(windowMocks.toggleMaximize).toHaveBeenCalledTimes(1);
  });

  it("moves from workspace strip padding but leaves nested buttons alone", () => {
    useAppStore.setState({ activeSideTab: "workspaces" });
    renderControlBar(vi.fn());
    fireEvent.mouseDown(screen.getByTestId("workspace-tab-strip"), { button: 0, detail: 1 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(1);
    fireEvent.mouseDown(screen.getByTestId("workspace-open-session-plus").querySelector("svg")!, { button: 0, detail: 1 });
    fireEvent.mouseDown(screen.getByTestId("global-search-trigger"), { button: 0, detail: 2 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(1);
    expect(windowMocks.toggleMaximize).not.toHaveBeenCalled();
  });

  it("moves and maximizes from workspace title-bar regions without consuming tab actions", () => {
    useAppStore.setState({ activeSideTab: "workspaces" });
    renderControlBar(vi.fn());
    fireEvent.mouseDown(screen.getByTestId("workspace-tab-drag-region"), { button: 0, detail: 1 });
    fireEvent.mouseDown(screen.getByTestId("control-bar"), { button: 0, detail: 2 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(1);
    expect(windowMocks.toggleMaximize).toHaveBeenCalledTimes(1);
    fireEvent.mouseDown(screen.getByTestId("workspace-open-session-plus"), { button: 0, detail: 1 });
    expect(windowMocks.startDragging).toHaveBeenCalledTimes(1);
  });

  it("forwards the active detach action into the More menu", () => {
    const onDetach = vi.fn();
    renderControlBar(vi.fn(), {}, onDetach);
    expect(openTabsMocks.props.at(-1)?.onDetachActiveTab).toBe(onDetach);
  });

  it("reserves a single browser tab-strip host and hides shell tab controls in Browser mode", () => {
    useAppStore.setState({ activeSideTab: "browser", tabs: [] });
    const host = vi.fn();
    renderControlBar(vi.fn(), {}, undefined, { closable: false, onBrowserTabStripHost: host });
    const hostNode = screen.getByTestId("browser-tab-strip-host");
    expect(hostNode).toBeInTheDocument();
    expect(host).toHaveBeenCalledWith(hostNode);
    // The tab strip, filter, More menu, sidebar toggle and session toolbar
    // belong to other surfaces; Browser renders only its own portal host.
    expect(screen.queryByTestId("tab-bar")).not.toBeInTheDocument();
    expect(screen.queryByTestId("tab-more")).not.toBeInTheDocument();
    expect(screen.queryByTestId("toggle-left-sidebar")).not.toBeInTheDocument();
    expect(screen.queryByTestId("platform-toolbar-actions")).not.toBeInTheDocument();
    expect(screen.queryByTestId("platform-mode-title")).not.toBeInTheDocument();
    expect(screen.getByTestId("window-controls")).toBeInTheDocument();
  });

  it("adds Browser below Calculator in the Tools menu and keeps close-active enabled in Browser mode", () => {
    useAppStore.setState({ activeSideTab: "browser", tabs: [] });
    const onCommand = vi.fn();
    renderControlBar(onCommand, {}, undefined, { closable: false });
    fireEvent.click(screen.getByTestId("app-main-menu"));
    // Browser mode closes the active browser tab regardless of shell tab state.
    expect(screen.getByTestId("context-menu-item-close-active-tab")).not.toBeDisabled();
    fireEvent.mouseEnter(screen.getByTestId("context-menu-item-tools"));
    const calculator = screen.getByTestId("context-menu-item-calculator");
    const browser = screen.getByTestId("context-menu-item-browser");
    const networkTools = screen.getByTestId("context-menu-item-network-tools");
    expect(calculator.compareDocumentPosition(browser) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(browser.compareDocumentPosition(networkTools) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    fireEvent.click(browser);
    expect(onCommand).toHaveBeenCalledWith("browser");
  });

  it("keeps the browser tab-strip host node stable across mode switches so portal cleanup never removes a missing child", async () => {
    function PortalHarness() {
      const [host, setHost] = useState<HTMLDivElement | null>(null);
      const mode = useAppStore((state) => state.activeSideTab);
      return (
        <>
          <ControlBar
            activeTabClosable
            nativeMenu={false}
            xServerEnabled={false}
            quickConnectVisible={false}
            onCommand={vi.fn()}
            onToggleSidebar={vi.fn()}
            onStartLocalTerminal={vi.fn()}
            onConnectSession={vi.fn()}
            onOpenSessionEditor={vi.fn()}
            onCloseWindow={vi.fn()}
            slotRef={vi.fn()}
            onBrowserTabStripHost={setHost}
          />
          {mode === "browser" && host
            ? createPortal(<div data-testid="browser-tab-strip-portal">Browser tabs</div>, host)
            : null}
        </>
      );
    }
    useAppStore.setState({ activeSideTab: "browser", tabs: [], activeTabId: null });
    render(<PortalHarness />);
    const host = screen.getByTestId("browser-tab-strip-host");
    expect(host).not.toHaveAttribute("hidden");
    expect(await screen.findByTestId("browser-tab-strip-portal")).toBeInTheDocument();

    // Browser → tools: the portal unmounts while the host node stays mounted.
    act(() => useAppStore.getState().setActiveSideTab("tools"));
    expect(screen.queryByTestId("browser-tab-strip-portal")).toBeNull();
    expect(screen.getByTestId("browser-tab-strip-host")).toBe(host);
    expect(host).toHaveAttribute("hidden");

    // Browser → sessions: shell tabs render normally while the host stays hidden.
    act(() => useAppStore.getState().setActiveSideTab("sessions"));
    expect(screen.getByTestId("browser-tab-strip-host")).toBe(host);
    expect(host).toHaveAttribute("hidden");
    expect(screen.getByTestId("tab-bar")).toBeInTheDocument();

    // tools/sessions → browser: the same host receives the portal again.
    act(() => useAppStore.getState().setActiveSideTab("browser"));
    expect(await screen.findByTestId("browser-tab-strip-portal")).toBeInTheDocument();
    expect(screen.getByTestId("browser-tab-strip-host")).toBe(host);
    expect(host).not.toHaveAttribute("hidden");
  });
});
