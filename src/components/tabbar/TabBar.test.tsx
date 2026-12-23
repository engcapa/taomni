import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TabBar } from "./TabBar";
import { OpenTabsMenu } from "./OpenTabsMenu";
import { useAppStore } from "../../stores/appStore";
import { useSessionStore } from "../../stores/sessionStore";
import type { Tab } from "../../types";
import type { SessionConfig } from "../../lib/ipc";
import { writeText } from "../../lib/clipboard";

const ipcMocks = vi.hoisted(() => ({
  listLocalShells: vi.fn(async () => []),
  listWslDistros: vi.fn(async () => []),
}));

vi.mock("../../lib/ipc", () => ipcMocks);

vi.mock("../../lib/clipboard", () => ({
  writeText: vi.fn(async () => undefined),
}));

const makeTab = (index: number): Tab => ({
  id: `tab-${index}`,
  type: "terminal",
  title: `Terminal ${index}`,
  closable: true,
});

function renderTabBar() {
  return render(
    <TabBar
      onStartLocalTerminal={vi.fn()}
      onConnectSession={vi.fn()}
      onOpenSessionEditor={vi.fn()}
    />,
  );
}

// Mirrors the ControlBar's `TabMore`: the tab strip plus the `⋯` overflow
// trigger and its OpenTabsMenu (which moved out of TabBar into the ControlBar).
function TabBarWithMore({ onDetachActiveTab }: { onDetachActiveTab?: () => void }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  return (
    <>
      <TabBar
        onStartLocalTerminal={vi.fn()}
        onConnectSession={vi.fn()}
        onOpenSessionEditor={vi.fn()}
      />
      <div ref={ref}>
        <button type="button" data-testid="tab-more" onClick={() => setOpen((v) => !v)}>
          more
        </button>
        <OpenTabsMenu
          open={open}
          onClose={() => setOpen(false)}
          anchorRef={ref}
          onDetachActiveTab={onDetachActiveTab}
        />
      </div>
    </>
  );
}

function renderTabBarWithMore() {
  return render(<TabBarWithMore />);
}

function mockHorizontalOverflow(
  el: HTMLElement,
  sizes: { clientWidth: number; scrollWidth: number; scrollLeft?: number },
) {
  let scrollLeft = sizes.scrollLeft ?? 0;
  Object.defineProperty(el, "clientWidth", {
    configurable: true,
    get: () => sizes.clientWidth,
  });
  Object.defineProperty(el, "scrollWidth", {
    configurable: true,
    get: () => sizes.scrollWidth,
  });
  Object.defineProperty(el, "scrollLeft", {
    configurable: true,
    get: () => scrollLeft,
    set: (value: number) => {
      scrollLeft = value;
    },
  });
  Object.defineProperty(el, "scrollTo", {
    configurable: true,
    value: vi.fn((options?: ScrollToOptions) => {
      scrollLeft = Number(options?.left ?? 0);
    }),
  });
  return {
    get scrollLeft() {
      return scrollLeft;
    },
  };
}

describe("TabBar overflow navigation", () => {
  it("keeps focus in the tab strip during keyboard navigation and clears that intent on pointer input", () => {
    renderTabBar();
    const first = screen.getAllByTestId("tab-item")[0];
    fireEvent.keyDown(first, { key: "Home" });
    expect(useAppStore.getState().activeTabId).toBe("tab-0");
    expect(first).toHaveFocus();
    expect(screen.getByTestId("tab-scroll-area")).toHaveAttribute("data-keyboard-navigation", "true");
    fireEvent.keyDown(first, { key: "End" });
    expect(useAppStore.getState().activeTabId).toBe("tab-11");
    expect(screen.getAllByTestId("tab-item")[11]).toHaveFocus();
    fireEvent.pointerDown(first);
    expect(screen.getByTestId("tab-scroll-area")).not.toHaveAttribute("data-keyboard-navigation");
  });

  it("clears keyboard tab navigation when creating a new terminal tab or switching active tab externally", () => {
    renderTabBar();
    const first = screen.getAllByTestId("tab-item")[0];
    fireEvent.keyDown(first, { key: "End" });
    expect(screen.getByTestId("tab-scroll-area")).toHaveAttribute("data-keyboard-navigation", "true");
    fireEvent.click(screen.getByTestId("new-local-terminal"));
    expect(screen.getByTestId("tab-scroll-area")).not.toHaveAttribute("data-keyboard-navigation");

    fireEvent.keyDown(screen.getAllByTestId("tab-item")[0], { key: "Home" });
    expect(screen.getByTestId("tab-scroll-area")).toHaveAttribute("data-keyboard-navigation", "true");
    act(() => { useAppStore.getState().setActiveTab("tab-5"); });
    expect(screen.getByTestId("tab-scroll-area")).not.toHaveAttribute("data-keyboard-navigation");
  });

  it("selects individual broadcast targets inside the tab without activating or dragging it", () => {
    useAppStore.setState({ multiExecActive: true });
    renderTabBar();
    const checkbox = screen.getAllByTestId("tab-multiexec-checkbox")[1];
    fireEvent.pointerDown(checkbox, { button: 0 });
    fireEvent.click(checkbox);
    expect(useAppStore.getState().multiExecSelectedTabIds.has("tab-1")).toBe(true);
    expect(useAppStore.getState().activeTabId).toBe("tab-0");
    expect(checkbox).toBeChecked();
  });

  it("keeps the native click activation after starting the reorder gesture", () => {
    renderTabBar();
    const target = screen.getAllByTestId("tab-item")[1];

    fireEvent.pointerDown(target, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerUp(target, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.click(target);

    expect(useAppStore.getState().activeTabId).toBe("tab-1");
  });
  it("activates a tab on the pointer press before compatibility click delivery", () => {
    renderTabBar();
    const target = screen.getAllByTestId("tab-item")[1];

    fireEvent.pointerDown(target, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });

    expect(useAppStore.getState().activeTabId).toBe("tab-1");
  });
  beforeEach(() => {
    useSessionStore.setState({ sessions: [] });
    useAppStore.setState({
      activeSideTab: "sessions",
      tabs: Array.from({ length: 12 }, (_, index) => makeTab(index)),
      activeTabId: "tab-0",
      multiExecActive: false,
      multiExecSelectedTabIds: new Set(),
      tabFilter: null,
    });
  });

  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
    useSessionStore.setState({ sessions: [] });
    useAppStore.setState({
      tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }],
      activeTabId: "welcome",
      multiExecActive: false,
      multiExecSelectedTabIds: new Set(),
      tabFilter: null,
    });
  });

  it("shows scroll buttons when the tab list overflows and scrolls by page steps", async () => {
    renderTabBar();
    const scrollArea = screen.getByTestId("tab-scroll-area");
    const scroll = mockHorizontalOverflow(scrollArea, { clientWidth: 300, scrollWidth: 1200 });

    fireEvent.scroll(scrollArea);

    const right = await screen.findByTestId("tab-scroll-right");
    const left = screen.getByTestId("tab-scroll-left");
    expect(left).toBeDisabled();
    expect(right).not.toBeDisabled();

    fireEvent.click(right);

    await waitFor(() => {
      expect(scroll.scrollLeft).toBeGreaterThan(0);
      expect(screen.getByTestId("tab-scroll-left")).not.toBeDisabled();
    });
  });

  it("keeps scroll buttons hidden when all tabs fit", () => {
    renderTabBar();
    const scrollArea = screen.getByTestId("tab-scroll-area");
    mockHorizontalOverflow(scrollArea, { clientWidth: 1200, scrollWidth: 900 });

    fireEvent.scroll(scrollArea);

    expect(screen.queryByTestId("tab-scroll-left")).not.toBeInTheDocument();
    expect(screen.queryByTestId("tab-scroll-right")).not.toBeInTheDocument();
  });

  it("lists all open tabs in the more menu and switches to the selected tab", () => {
    renderTabBarWithMore();

    fireEvent.click(screen.getByTestId("tab-more"));

    const menu = screen.getByTestId("open-tabs-menu");
    // Portaled to body so the strip's `overflow-hidden` can't clip it.
    expect(menu.closest('[data-testid="tab-bar"]')).toBeNull();
    expect(menu.parentElement).toBe(document.body);
    // All sections render: actions, search box, and the tab list.
    expect(within(menu).getByText("Close all terminals")).toBeInTheDocument();
    expect(within(menu).getByTestId("open-tabs-filter")).toBeInTheDocument();
    expect(within(menu).getByTestId("open-tabs-tab-tab-0")).toBeInTheDocument();
    expect(within(menu).getByTestId("open-tabs-tab-tab-11")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("open-tabs-tab-tab-5"));

    expect(useAppStore.getState().activeTabId).toBe("tab-5");
    // Picking a tab closes the menu.
    expect(screen.queryByTestId("open-tabs-menu")).not.toBeInTheDocument();
  });

  it("runs the active detach action from the More menu", () => {
    const onDetach = vi.fn();
    render(<TabBarWithMore onDetachActiveTab={onDetach} />);
    fireEvent.click(screen.getByTestId("tab-more"));
    fireEvent.click(screen.getByTestId("open-tabs-detach-active"));
    expect(onDetach).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("open-tabs-menu")).not.toBeInTheDocument();
  });

  it("filters the strip by a fuzzy query and restores it via the chip", async () => {
    renderTabBarWithMore();
    const scrollArea = screen.getByTestId("tab-scroll-area");
    expect(within(scrollArea).getAllByTestId("tab-item")).toHaveLength(12);

    fireEvent.click(screen.getByTestId("tab-more"));
    fireEvent.change(screen.getByTestId("open-tabs-filter"), {
      target: { value: "Terminal 5" },
    });

    await waitFor(() => {
      expect(within(scrollArea).getAllByTestId("tab-item")).toHaveLength(1);
    });
    expect(within(scrollArea).getByTestId("tab-title")).toHaveTextContent("Terminal 5");
    // The hidden active tab was swapped for the first match.
    expect(useAppStore.getState().activeTabId).toBe("tab-5");

    const chip = screen.getByTestId("tab-filter-chip");
    expect(chip).toBeInTheDocument();
    fireEvent.click(chip);

    await waitFor(() => {
      expect(within(scrollArea).getAllByTestId("tab-item")).toHaveLength(12);
    });
    expect(useAppStore.getState().tabFilter).toBeNull();
  });

  it("focuses the strip on a directory via the group header", async () => {
    const session: SessionConfig = {
      id: "s1",
      name: "cap-mitm",
      session_type: "SSH",
      group_path: "User sessions / proj / cap",
      host: "10.0.0.1",
      port: 22,
      username: "root",
      auth_method: "Password",
      options_json: "{}",
      created_at: 0,
      updated_at: 0,
      last_connected_at: null,
      sort_order: 0,
    };
    useSessionStore.setState({ sessions: [session] });
    useAppStore.setState({
      tabs: [
        { id: "t-cap", type: "terminal", title: "cap-mitm", closable: true, sessionId: "s1" },
        { id: "t-local", type: "terminal", title: "PowerShell", closable: true },
      ],
      activeTabId: "t-local",
      tabFilter: null,
    });
    renderTabBarWithMore();

    fireEvent.click(screen.getByTestId("tab-more"));
    fireEvent.click(screen.getByTestId("open-tabs-group-proj-cap"));

    const scrollArea = screen.getByTestId("tab-scroll-area");
    await waitFor(() => {
      expect(within(scrollArea).getAllByTestId("tab-item")).toHaveLength(1);
    });
    expect(within(scrollArea).getByTestId("tab-title")).toHaveTextContent("cap-mitm");
    // Active tab was outside the directory, so it jumps to the matching one.
    expect(useAppStore.getState().activeTabId).toBe("t-cap");
  });

  it("shows the rich detail card instead of a native title tooltip when a tab title is hovered", async () => {
    useAppStore.setState({
      tabs: [makeTab(0), makeTab(1)],
      activeTabId: "tab-0",
      cwdByTab: { "tab-0": "/work/taomni" },
    });
    renderTabBar();
    const scrollArea = screen.getByTestId("tab-scroll-area");
    vi.spyOn(scrollArea, "getBoundingClientRect").mockReturnValue({
      x: 0, y: 0, left: 0, top: 0, right: 360, bottom: 32,
      width: 360, height: 32, toJSON: () => ({}),
    });
    const tabItems = screen.getAllByTestId("tab-item");
    vi.spyOn(tabItems[0], "getBoundingClientRect").mockReturnValue({
      x: 0, y: 0, left: 0, top: 0, right: 110, bottom: 32,
      width: 110, height: 32, toJSON: () => ({}),
    });

    expect(tabItems[0]).not.toHaveAttribute("title");
    fireEvent.mouseEnter(within(tabItems[0]).getByTestId("tab-title"));

    const card = await screen.findByTestId("tab-details-card-tab-0");
    expect(card).toHaveTextContent("/work/taomni");
    expect(within(card).getByText("/work/taomni")).toHaveClass("font-semibold");
    expect(screen.queryByTestId("tab-details-card-tab-1")).not.toBeInTheDocument();

    fireEvent.mouseLeave(within(tabItems[0]).getByTestId("tab-title"));
    await waitFor(() => expect(screen.queryByTestId("tab-details-overlay")).not.toBeInTheDocument());
  });

  it("toggles details for every viewport-visible tab with the Linux Ctrl+Shift+H shortcut", async () => {
    useAppStore.setState({
      tabs: [makeTab(0), makeTab(1), makeTab(2)],
      activeTabId: "tab-0",
      terminalRuntimeByTab: {
        "tab-0": { state: "running", program: "vite", updatedAt: 1 },
      },
      cwdByTab: { "tab-0": "/work/taomni" },
    });
    renderTabBar();

    const scrollArea = screen.getByTestId("tab-scroll-area");
    vi.spyOn(scrollArea, "getBoundingClientRect").mockReturnValue({
      x: 0, y: 0, left: 0, top: 0, right: 360, bottom: 32,
      width: 360, height: 32, toJSON: () => ({}),
    });
    const tabElements = screen.getAllByTestId("tab-item");
    tabElements.forEach((element, index) => {
      vi.spyOn(element, "getBoundingClientRect").mockReturnValue({
        x: index * 120, y: 0, left: index * 120, top: 0, right: index * 120 + 110, bottom: 32,
        width: 110, height: 32, toJSON: () => ({}),
      });
    });

    fireEvent.keyDown(window, {
      key: "Unidentified",
      code: "KeyH",
      ctrlKey: true,
      shiftKey: true,
    });

    expect(await screen.findByTestId("tab-details-overlay")).toBeInTheDocument();
    const runningCard = screen.getByTestId("tab-details-card-tab-0");
    expect(runningCard).toHaveTextContent("Running");
    expect(screen.getByTestId("tab-details-program-tab-0")).toHaveTextContent("vite");
    expect(screen.getByTestId("tab-details-program-tab-0")).toHaveClass("font-semibold");
    expect(screen.getByTestId("tab-details-program-tab-0")).toHaveStyle({
      color: "var(--taomni-accent-soft)",
    });
    expect(screen.getByTestId("tab-details-card-tab-0")).toHaveTextContent("/work/taomni");
    expect(screen.getByTestId("tab-details-card-tab-1")).toBeInTheDocument();
    expect(screen.getByTestId("tab-details-card-tab-2")).toBeInTheDocument();

    fireEvent.keyUp(window, { key: "H", code: "KeyH", ctrlKey: true, shiftKey: true });
    expect(screen.getByTestId("tab-details-overlay")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "H", code: "KeyH", ctrlKey: true, shiftKey: true });
    await waitFor(() => expect(screen.queryByTestId("tab-details-overlay")).not.toBeInTheDocument());
  });

  it("copies hover summary fields and extra session info from the tab context menu", async () => {
    const session: SessionConfig = {
      id: "prod",
      name: "Production",
      session_type: "SSH",
      group_path: "Work / prod",
      host: "10.0.0.8",
      port: 22,
      username: "root",
      auth_method: "None",
      options_json: "{}",
      created_at: 0,
      updated_at: 0,
      last_connected_at: null,
      sort_order: 0,
    };
    useSessionStore.setState({ sessions: [session] });
    useAppStore.setState({
      tabs: [{
        id: "term",
        type: "terminal",
        title: "taomni",
        sessionId: "prod",
        connectionId: "conn-1",
        closable: true,
        ssh: {
          sessionId: "prod",
          host: "10.0.0.8",
          port: 22,
          username: "root",
          authMethod: "None",
          authData: null,
        },
      }],
      activeTabId: "term",
      cwdByTab: { term: "/srv/taomni" },
      terminalRuntimeByTab: {
        term: {
          state: "running",
          program: "vite",
          backendSessionId: "runtime-1",
          activitySource: "shell-integration",
          updatedAt: 1,
        },
      },
      statusMessage: "",
    });
    renderTabBar();

    fireEvent.contextMenu(screen.getByTestId("tab-item"));
    fireEvent.click(screen.getByTestId("tab-context-copy-session-info"));

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledTimes(1);
    });
    const payload = vi.mocked(writeText).mock.calls[0][0];
    expect(payload).toContain("Title: taomni");
    expect(payload).toContain("Session: Production");
    expect(payload).toContain("Endpoint: root@10.0.0.8:22");
    expect(payload).toContain("CWD: /srv/taomni");
    expect(payload).toContain("Program: vite");
    expect(payload).toContain("Tab ID: term");
    expect(payload).toContain("Session ID: prod");
    expect(payload).toContain("Backend session: runtime-1");
    expect(useAppStore.getState().statusMessage).toBe("Tab session info copied");
  });

  it("disables Duplicate in the tab context menu for the singleton Local servers tab", () => {
    useAppStore.setState({
      tabs: [
        { id: "welcome", type: "welcome", title: "Welcome", closable: false },
        { id: "servers", type: "servers", title: "Local servers", closable: true },
      ],
      activeSideTab: "tools",
      activeTabId: "servers",
    });
    renderTabBar();

    const serversTab = screen
      .getAllByTestId("tab-item")
      .find((el) => el.getAttribute("data-tab-type") === "servers");
    expect(serversTab).toBeTruthy();
    fireEvent.contextMenu(serversTab!);

    expect(screen.getByTestId("tab-context-duplicate")).toBeDisabled();
  });

  it("keeps the Sessions tab context menu order, labels and QA anchors after the shared builder refactor", () => {
    useAppStore.setState({ tabs: [makeTab(0), makeTab(1)], activeTabId: "tab-0" });
    renderTabBar();

    fireEvent.contextMenu(screen.getAllByTestId("tab-item")[0]);
    const menu = screen.getByTestId("context-menu");
    const testIds = Array.from(menu.querySelectorAll<HTMLElement>("button"))
      .map((button) => button.getAttribute("data-testid"));
    expect(testIds).toEqual([
      "context-menu-item-close",
      "context-menu-item-close-others",
      "context-menu-item-close-all",
      "context-menu-item-rename-tab",
      "tab-context-duplicate",
      "tab-context-copy-session-info",
      "context-menu-item-move-to-first",
      "context-menu-item-move-left",
      "context-menu-item-move-right",
      "context-menu-item-move-to-last",
    ]);
    expect(screen.queryByText("Pin tab")).not.toBeInTheDocument();
    expect(screen.queryByText("Close unpinned tabs")).not.toBeInTheDocument();
    for (const icon of menu.querySelectorAll("button svg")) {
      expect(icon).toHaveClass("w-3", "h-3");
    }
  });
});
