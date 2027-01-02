import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PrimaryNavigationRail } from "../PrimaryNavigationRail";
import { browserWorkbenchRequests } from "../../../lib/browserWorkbenchActivation";
import { useAppStore } from "../../../stores/appStore";
import { useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { useToolWindowStripeStore } from "../../editor/workspace/toolWindowStripeStore";
import { defaultStripeSettings } from "../../editor/workspace/toolWindowLayout";
import { useChatStore } from "../../../stores/chatStore";
import { useAiStore } from "../../../stores/aiStore";
import { DEFAULT_CONFIG } from "../../../stores/ai/defaults";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { usePluginFrontendStore } from "../../../stores/pluginFrontendStore";
import { moduleRecord } from "../../../lib/tests/pluginFrontendHarness";
import { useExplorerStore } from "../../../stores/explorerStore";
vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: vi.fn(async () => "explorer-home") }));

const MODE_ORDER = [
  "nav-mode-home",
  "nav-mode-workspaces",
  "side-tab-sessions",
  "side-tab-explorer",
  "side-tab-notepad",
  "side-tab-taoffice",
  "side-tab-tools",
];

const BOTTOM_ORDER = [
  "rail-mfa-button",
  "system-screenshot",
  "rail-chat-button",
  "theme-cycle",
  "language-switcher",
  "ribbon-settings",
];

beforeEach(() => {
  window.localStorage.clear();
  useAiStore.setState({ config: null });
  useExplorerStore.setState({ tabs: [], activeTabId: null });
  useAppStore.setState({
    activeSideTab: "sessions",
    sidebarCollapsed: false,
    floatingMfa: { open: false, pinned: false, position: { left: 50, bottom: 30 }, searchQuery: "" },
  });
  useToolWindowStripeStore.setState({ settings: { ...defaultStripeSettings(), showNames: true } });
  useWorkspacePlatformStore.getState().reloadFromStorage();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("PrimaryNavigationRail (TASK-02)", () => {
  it("returns to Project when entering an empty workspace from Tools", () => {
    const store = useWorkspacePlatformStore.getState();
    const workspace = store.getWorkspace()!;
    store.openCodeWorkspaceTab(workspace.id);
    store.setActiveLeftToolWindow(workspace.id, "sessions");
    useAppStore.getState().setActiveSideTab("tools");
    render(<PrimaryNavigationRail />);
    fireEvent.click(screen.getByTestId("nav-mode-workspaces"));
    expect(useWorkspacePlatformStore.getState().getWorkspace()?.activeLeftToolWindow).toBe("project");
  });

  it("removes the shared Chat entry when AI is disabled and restores it when enabled", () => {
    render(<PrimaryNavigationRail />);
    expect(screen.getByTestId("rail-chat-button")).toBeVisible();
    act(() => useAiStore.setState({ config: { ...DEFAULT_CONFIG, fully_disabled: true } }));
    expect(screen.queryByTestId("rail-chat-button")).not.toBeInTheDocument();
    act(() => useAiStore.setState({ config: { ...DEFAULT_CONFIG, fully_disabled: false } }));
    expect(screen.getByTestId("rail-chat-button")).toBeVisible();
  });
  it("reuses the bottom Chat button for the active session's remembered chat identity", async () => {
    const toggle = vi.spyOn(useChatStore.getState(), "toggleTabChat").mockResolvedValue();
    useAppStore.setState({ activeTabId: "session-a", tabs: [
      { id: "session-a", type: "terminal", title: "A", closable: true, chatTabId: "remembered-a" },
      { id: "session-b", type: "database", title: "B", closable: true },
    ] });
    render(<PrimaryNavigationRail />);
    fireEvent.click(screen.getByTestId("rail-chat-button"));
    expect(toggle).toHaveBeenLastCalledWith("remembered-a");
    act(() => useAppStore.getState().setActiveTab("session-b"));
    fireEvent.click(screen.getByTestId("rail-chat-button"));
    expect(toggle).toHaveBeenLastCalledWith("session-b");
  });
  it("UT-WS-02-01 preserves rail order without an online entry or unused offline entry", () => {
    render(<PrimaryNavigationRail />);
    const rail = screen.getByTestId("sidebar-rail");
    const modeGroup = within(rail).getByTestId("rail-mode-group");
    const order = Array.from(modeGroup.querySelectorAll<HTMLElement>("button")).map((button) => button.dataset.testid);
    expect(order).toEqual(MODE_ORDER);
    expect(within(rail).getByTestId("nav-mode-home").getAttribute("aria-label")).toBe("Home");
    expect(within(rail).queryByTestId("side-tab-browser")).toBeNull();
    expect(within(rail).queryByTestId("side-tab-html-preview")).toBeNull();
  });

  it("opens the signed browser between Sessions and Explorer and reuses it on every activation", async () => {
    const user = userEvent.setup();
    const previous = usePluginFrontendStore.getState();
    const record = moduleRecord();
    const slug = "tao-browser";
    record.slug = slug;
    record.manifest = { ...record.manifest!, id: "taomni-plugin-tao-browser", slug,
      tabs: [{ kind: slug, title: "Tao Browser" }] };
    usePluginFrontendStore.setState({ records: { [slug]: record }, listedSlugs: null,
      status: "ready", pending: new Set(), attach: () => () => {} });
    try {
      render(<PrimaryNavigationRail />);
      const bar = screen.getByTestId("rail-mode-group");
      const order = Array.from(bar.querySelectorAll("button")).map((button) => button.dataset.testid);
      expect(order).toEqual([...MODE_ORDER.slice(0, 3), "side-tab-browser", ...MODE_ORDER.slice(3)]);
      const entry = within(bar).getByTestId("side-tab-browser");
      expect(entry).toHaveAccessibleName("Tao Browser");
      entry.focus();
      await user.keyboard("{Enter}");
      const id = useAppStore.getState().activeTabId;
      expect(entry).toHaveAttribute("aria-pressed", "true");
      expect(screen.getByTestId("side-tab-sessions")).toHaveAttribute("aria-pressed", "false");
      const showPages = vi.fn();
      const stop = browserWorkbenchRequests(id!, () => true, new AbortController().signal)(showPages);
      act(() => useAppStore.getState().setActiveSideTab("home"));
      await user.dblClick(entry);
      expect(showPages).toHaveBeenCalledOnce();
      await user.click(entry);
      expect(showPages).toHaveBeenCalledTimes(2);
      stop();
      expect(useAppStore.getState().activeTabId).toBe(id);
      expect(useAppStore.getState().tabs.filter((tab) => tab.plugin?.slug === slug)).toHaveLength(1);
      act(() => usePluginFrontendStore.setState({ pending: new Set([slug]) }));
      expect(screen.queryByTestId("side-tab-browser")).toBeNull();
      act(() => usePluginFrontendStore.setState({ pending: new Set(), records: { [slug]: { ...record, lifecycle: "disabled" } } }));
      expect(screen.queryByTestId("side-tab-browser")).toBeNull();
    } finally {
      cleanup();
      usePluginFrontendStore.setState(previous);
    }
  });

  it("inserts the recovery entry only for a document and keeps it keyboard reachable", async () => {
    const user = userEvent.setup();
    localStorage.setItem("taomni.browser.localHtmlPending.v1", JSON.stringify([{
      docKey: "/tmp/test.htm", origin: "viewer-tabs", path: "/tmp/test.htm", source: "local", addedAt: 1,
    }]));
    render(<PrimaryNavigationRail />);
    const bar = screen.getByTestId("rail-mode-group");
    const order = Array.from(bar.querySelectorAll<HTMLElement>("button")).map(node => node.dataset.testid);
    expect(order).toEqual([...MODE_ORDER.slice(0, 3), "side-tab-html-preview", ...MODE_ORDER.slice(3)]);
    const button = within(bar).getByTestId("side-tab-html-preview");
    button.focus();
    await user.keyboard("{Enter}");
    expect(useAppStore.getState().activeSideTab).toBe("html-preview");
    expect(useAppStore.getState().sidebarCollapsed).toBe(true);
    act(() => useAppStore.getState().setActiveSideTab("sessions"));
    button.focus();
    await user.keyboard(" ");
    expect(useAppStore.getState().activeSideTab).toBe("html-preview");
    expect(screen.queryByTestId("side-tab-browser")).toBeNull();
    expect(openExplorer).not.toHaveBeenCalled();
  });

  it("opens the default home directory from the dedicated Explorer rail entry", () => {
    render(<PrimaryNavigationRail />);
    fireEvent.click(screen.getByTestId("side-tab-explorer"));
    expect(openExplorer).toHaveBeenCalledWith();
  });

  it("restores the current Explorer workspace without resetting its directory", () => {
    useExplorerStore.setState({
      tabs: [{ id: "explorer-current", type: "file-browser", title: "project", closable: true, fileBrowser: { initialPath: "/project", explorer: true } }],
      activeTabId: "explorer-current",
    });
    render(<PrimaryNavigationRail />);
    vi.mocked(openExplorer).mockClear();
    fireEvent.click(screen.getByTestId("side-tab-explorer"));
    expect(openExplorer).not.toHaveBeenCalled();
    // U6: the rail only switches modes; MainLayoutView keeps the rail-only
    // Explorer surface collapsed (asserted in the MainLayout integration case).
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
    expect(useExplorerStore.getState().activeTabId).toBe("explorer-current");
  });

  it("provides one shared tool host even before an empty workspace has files", () => {
    useAppStore.setState({ activeSideTab: "workspaces" });
    const attach = vi.fn();
    render(<PrimaryNavigationRail railHostRef={attach} />);
    expect(attach).toHaveBeenCalledWith(screen.getByTestId("sidebar-tool-window-rail"));
    expect(screen.queryByTestId("workspace-merged-tool-rail")).not.toBeInTheDocument();
    // Real workspace tools and actions are exercised with their runtime in
    // WorkspaceGitIntegration, rather than a second mock tool implementation.
    expect(screen.queryByTestId("code-workspace-tool-rail-project")).not.toBeInTheDocument();
  });

  it("opens Sessions from Home without replacing the active editor group's preference", () => {
    useAppStore.setState({
      activeSideTab: "home",
      sidebarCollapsed: true,
      tabs: [{ id: "code", type: "code-workspace", title: "Code", closable: true }],
      activeTabId: "code",
      mergeToolWindowRail: true,
      sidebarCollapsedByGroup: { "code-workspace": true, terminal: true, other: false },
    });
    render(<PrimaryNavigationRail compact />);
    fireEvent.click(screen.getByTestId("side-tab-sessions"));
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);
    expect(useAppStore.getState().sidebarCollapsedByGroup["code-workspace"]).toBe(true);
    act(() => useAppStore.getState().setActiveTab("code"));
    expect(useAppStore.getState().sidebarCollapsed).toBe(true);
    // Explicitly expanding the rail in Sessions still saves the user's choice.
    fireEvent.click(screen.getByTestId("side-tab-sessions"));
    expect(useAppStore.getState().sidebarCollapsedByGroup["code-workspace"]).toBe(false);
  });

  it("UT-WS-02-03 hides the workspace tool windows outside Workspaces mode", () => {
    for (const mode of ["home", "sessions", "html-preview", "agents", "tools"] as const) {
      useAppStore.setState({ activeSideTab: mode });
      const { unmount } = render(<PrimaryNavigationRail />);
      expect(screen.queryByTestId("code-workspace-tool-rail-project")).not.toBeInTheDocument();
      expect(screen.queryByTestId("workspace-merged-tool-rail")).not.toBeInTheDocument();
      unmount();
    }
  });

  it("UT-WS-02-05 orders the six bottom global tools exactly as specified", () => {
    render(<PrimaryNavigationRail />);
    const bottom = screen.getByTestId("rail-bottom-tools");
    const order = Array.from(bottom.querySelectorAll<HTMLElement>("[data-testid]"))
      .map((element) => element.dataset.testid)
      .filter((value): value is string => BOTTOM_ORDER.includes(value ?? ""));
    expect(order.slice(0, 6)).toEqual(BOTTOM_ORDER);
    // MFA sits above the screenshot entry, language directly below theme.
    const mfa = screen.getByTestId("rail-mfa-button").getBoundingClientRect();
    const screenshot = screen.getByTestId("system-screenshot").getBoundingClientRect();
    expect(mfa.top).toBeLessThanOrEqual(screenshot.top);
  });

  it("UT-WS-02-06 toggles Show Tool Window Names from the rail context menu", () => {
    render(<PrimaryNavigationRail />);
    expect(screen.getByTestId("side-tab-sessions").textContent).toBe("Sessions");
    fireEvent.contextMenu(screen.getByTestId("side-tab-tools"));
    fireEvent.click(screen.getByTestId("sidebar-rail-menu-show-names"));
    expect(useToolWindowStripeStore.getState().settings.showNames).toBe(false);
    expect(screen.getByTestId("side-tab-sessions").textContent).toBe("");
    expect(JSON.parse(window.localStorage.getItem("taomni.codeWorkspace.toolWindowStripes.v1")!).showNames).toBe(false);

    fireEvent.contextMenu(screen.getByTestId("nav-mode-home"));
    fireEvent.click(screen.getByTestId("sidebar-rail-menu-show-names"));
    expect(screen.getByTestId("side-tab-sessions").textContent).toBe("Sessions");
  });

  it("UT-WS-02-07 cycles the theme and switches the language from the rail bottom group", () => {
    render(<PrimaryNavigationRail />);
    const theme = screen.getByTestId("theme-cycle");
    expect(theme).toHaveAttribute("aria-label", "Cycle application theme");
    const initial = window.localStorage.getItem("taomni.appTheme.v1");
    fireEvent.click(theme);
    expect(window.localStorage.getItem("taomni.appTheme.v1")).not.toBe(initial);

    fireEvent.click(screen.getByTestId("language-switcher"));
    expect(screen.getByTestId("language-option-en")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("language-option-zh-CN"));
    expect(window.localStorage.getItem("taomni.locale.v1")).toBe("zh-CN");
    fireEvent.click(screen.getByTestId("language-switcher"));
    fireEvent.click(screen.getByTestId("language-option-en"));
    expect(window.localStorage.getItem("taomni.locale.v1")).toBe("en");
  });
});
