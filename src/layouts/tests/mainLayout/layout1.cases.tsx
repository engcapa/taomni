import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { commitWelcomeRunSnapshot, getWelcomeRunSnapshot, listSessions, type SessionConfig } from "../../../lib/ipc";
import { savedSessionEntry } from "../../../lib/welcomeSessionResume";
import { useAppStore } from "../../../stores/appStore";
import { useMainRailHostStore } from "../../../stores/mainRailHostStore";
import { useSessionStore } from "../../../stores/sessionStore";
import { MainLayout } from "../../MainLayout";
import {
  abortHtmlPrompt, nextOperationId, useHtmlClosePromptStore, waitForDecision,
} from "../../../lib/openFile/localHtmlClosePrompt";
import { panelResizeMock, sidebarMock, terminalPanelMock } from "./harness";

export function registerMainLayoutLayout1Cases() {

  describe("MainLayout ED-PARITY-027 single tool window bar", () => {
    let host: HTMLDivElement;
    beforeEach(() => {
      window.localStorage.clear();
      terminalPanelMock.props = [];
      sidebarMock.props = [];
      vi.mocked(listSessions).mockResolvedValue([]);
      host = document.createElement("div");
      host.setAttribute("data-testid", "rail-host-under-test");
      document.body.appendChild(host);
      useMainRailHostStore.setState({ host });
      useAppStore.setState({
        tabs: [
          { id: "welcome", type: "welcome", title: "Welcome", closable: false },
          {
            id: "ssh-tab",
            type: "terminal",
            title: "root@example.test",
            closable: true,
            ssh: { host: "example.test", port: 22, username: "root", authMethod: "Password", authData: "secret", optionsJson: undefined },
          },
        ],
        activeTabId: "welcome",
        activeSideTab: "sessions",
        sidebarCollapsed: false,
        mergeToolWindowRail: true,
        sidebarCollapsedByGroup: { "code-workspace": true, terminal: true, other: false },
        terminalSplitActive: false,
        multiExecActive: false,
        multiExecSelectedTabIds: new Set(),
      });
    });

    afterEach(() => {
      cleanup();
      host.remove();
      useMainRailHostStore.setState({ host: null });
    });

    it("keeps a single main-window HTML decision available while the preview is in the background", async () => {
      render(<MainLayout />);
      const decision = waitForDecision();
      try {
        act(() => useHtmlClosePromptStore.setState({
          active: true, intent: "exit", operationId: nextOperationId(), index: 0,
          entries: [{
            tabId: "report", tabIds: ["report"], path: "/docs/report.html", key: "/docs/report.html",
            name: "report.html", editVersion: 3, readOnly: false, canSave: true, conflict: false, source: "local",
          }],
        }));
        const prompt = screen.getByTestId("browser-close-dialog");
        expect(prompt).toHaveAccessibleName("Save changes before exiting?");
        expect(screen.getByTestId("browser-close-path")).toHaveTextContent("/docs/report.html");
        await waitFor(() => expect(screen.getByTestId("browser-close-cancel")).toHaveFocus());
        act(() => useAppStore.getState().setActiveSideTab("explorer"));
        expect(screen.getByTestId("browser-close-dialog")).toBe(prompt);
        fireEvent.click(screen.getByTestId("browser-close-cancel"));
        await expect(decision).resolves.toBe("cancel");
      } finally {
        act(() => abortHtmlPrompt());
      }
      expect(screen.queryByTestId("browser-close-dialog")).toBeNull();
    });

    it("restores terminal collapse preferences while Home remains full width", async () => {
      render(<MainLayout />);
      expect(useAppStore.getState().sidebarCollapsed).toBe(false);
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      await waitFor(() => expect(useAppStore.getState().sidebarCollapsed).toBe(true));
      act(() => useAppStore.getState().setActiveTab("welcome"));
      await waitFor(() => expect(useAppStore.getState().sidebarCollapsed).toBe(true));
      expect(useAppStore.getState().sidebarCollapsedByGroup.other).toBe(false);
    });

    it("keeps the rail-only Explorer surface collapsed and its sidebar toggles inert (U6/U7)", async () => {
      render(<MainLayout />);
      act(() => useAppStore.getState().setActiveSideTab("explorer"));
      await waitFor(() => expect(useAppStore.getState().sidebarCollapsed).toBe(true));
      // U6 follow-up: Explorer has no sidebar Panel at all, so neither the
      // empty panel surface nor the draggable divider exists in the DOM.
      expect(screen.queryByTestId("expanded-sidebar-panel")).toBeNull();
      expect(screen.queryByTestId("main-sidebar-resize-handle")).toBeNull();
      // The title-bar/View-menu toggle (the mocked ControlBar button) and Ctrl+B
      // must not expand an empty explorer panel.
      fireEvent.click(screen.getByTestId("mock-sidebar-toggle"));
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);
      fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);
      expect(screen.queryByTestId("main-sidebar-resize-handle")).toBeNull();
      // Returning to a mode with real sidebar content restores the toggle: the
      // terminal group's own ED-PARITY-027 preference applies again and the
      // title-bar/View-menu toggle expands the panel.
      act(() => useAppStore.getState().setActiveSideTab("sessions"));
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);
      await waitFor(() => expect(screen.queryByTestId("main-sidebar-resize-handle")).not.toBeNull());
      expect(screen.getByTestId("expanded-sidebar-panel")).toBeInTheDocument();
      fireEvent.click(screen.getByTestId("mock-sidebar-toggle"));
      expect(useAppStore.getState().sidebarCollapsed).toBe(false);
    });

    it("keeps local HTML recovery independent of the online group and the background session", async () => {
      localStorage.setItem("taomni.browser.localHtmlPending.v1", JSON.stringify([{
        docKey: "/docs/sample.html", path: "/docs/sample.html", origin: "viewer-tabs", source: "local", addedAt: 1,
      }]));
      useAppStore.setState({
        activeTabId: "ssh-tab", sidebarCollapsed: false,
        sidebarCollapsedByGroup: { "code-workspace": true, terminal: false, other: false },
      });
      render(<MainLayout />);
      expect(useAppStore.getState().sidebarCollapsed).toBe(false);
      act(() => useAppStore.getState().setActiveSideTab("html-preview"));
      expect(await screen.findByTestId("html-pending-card")).toHaveTextContent("/docs/sample.html");
      expect(screen.getByTestId("html-preview-home")).toBeVisible();
      expect(screen.queryByTestId("html-frame")).toBeNull();
      expect(screen.queryByTestId("browser-workspace")).toBeNull();
      expect(screen.queryByTestId("browser-surface-slot")).toBeNull();
      expect(screen.queryByTestId("main-sidebar-resize-handle")).toBeNull();
      expect(screen.getByTestId("global-session-surface")).toHaveStyle({ display: "none" });
      fireEvent.click(screen.getByTestId("mock-sidebar-toggle"));
      expect(useAppStore.getState()).toMatchObject({ activeTabId: "ssh-tab", sidebarCollapsed: true });
      act(() => useAppStore.getState().setActiveSideTab("sessions"));
      expect(screen.queryByTestId("html-preview-home")).toBeNull();
      expect(useAppStore.getState()).toMatchObject({ activeTabId: "ssh-tab", sidebarCollapsed: false });
      expect(useAppStore.getState().tabs.map(tab => tab.id)).toEqual(["welcome", "ssh-tab"]);
    });

    it("enters offline HTML as a rail-only surface and restores the original Sessions layout", async () => {
      useAppStore.setState({
        activeTabId: "ssh-tab",
        sidebarCollapsed: false,
        sidebarCollapsedByGroup: { "code-workspace": true, terminal: false, other: false },
      });
      render(<MainLayout />);
      expect(screen.getByTestId("expanded-sidebar-panel")).toBeInTheDocument();
      act(() => useAppStore.getState().setActiveSideTab("html-preview"));
      await waitFor(() => expect(screen.getByTestId("html-preview-surface")).toBeInTheDocument());
      expect(useAppStore.getState()).toMatchObject({
        activeSideTab: "html-preview",
        activeTabId: "ssh-tab",
        sidebarCollapsed: true,
      });
      // Rail-only: no expanded navigator panel and no draggable divider.
      expect(screen.queryByTestId("expanded-sidebar-panel")).toBeNull();
      expect(screen.queryByTestId("main-sidebar-resize-handle")).toBeNull();
      expect(screen.getByTestId("collapsed-sidebar-rail")).toBeInTheDocument();
      expect(screen.getByTestId("global-session-surface")).toHaveStyle({ display: "none" });

      // The lazy workspace receives the unique ControlBar tab-strip host.
      expect(screen.queryByTestId("browser-tab-strip-host")).toBeNull();
      const host = screen.getByTestId("html-document-strip-host");
      expect(screen.getByTestId("html-preview-home")).toBeVisible();

      // Ctrl+B and the View-menu toggle never expand a hidden panel.
      fireEvent.keyDown(document.body, { ctrlKey: true, key: "b", code: "KeyB" });
      fireEvent.click(screen.getByTestId("mock-sidebar-toggle"));
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);

      // HTML → Tools → HTML preserves the host while the workspace is hidden.
      expect(screen.queryByTestId("browser-surface-slot")).toBeNull();
      act(() => useAppStore.getState().setActiveSideTab("tools"));
      await waitFor(() => expect(screen.queryByTestId("html-preview-surface")).toBeNull());
      expect(screen.getByTestId("html-document-strip-host")).toBe(host);
      act(() => useAppStore.getState().setActiveSideTab("html-preview"));
      await waitFor(() => expect(screen.getByTestId("html-preview-surface")).toBeInTheDocument());
      expect(screen.getByTestId("html-preview-home")).toBeVisible();
      expect(screen.getByTestId("html-document-strip-host")).toBe(host);

      // The background Sessions tab is kept; returning restores the navigator.
      expect(useAppStore.getState().tabs.map((tab) => tab.id)).toEqual(["welcome", "ssh-tab"]);
      act(() => useAppStore.getState().setActiveSideTab("sessions"));
      await waitFor(() => expect(screen.queryByTestId("html-preview-surface")).toBeNull());
      expect(useAppStore.getState()).toMatchObject({ activeTabId: "ssh-tab", sidebarCollapsed: false });
      await waitFor(() => expect(screen.queryByTestId("main-sidebar-resize-handle")).not.toBeNull());
      expect(screen.getByTestId("expanded-sidebar-panel")).toBeInTheDocument();
    });

    it("keeps the store's state over a restored collapsed layout and syncs later drags", async () => {
      render(<MainLayout />);
      const onResize = panelResizeMock.handlers.get("sidebar");
      expect(onResize).toBeDefined();
      // First report = the restored layout of a session that quit in a terminal.
      act(() => onResize?.({ asPercentage: 0, inPixels: 0 }, "sidebar", undefined));
      expect(useAppStore.getState().sidebarCollapsed).toBe(false);
      expect(useAppStore.getState().sidebarCollapsedByGroup.other).toBe(false);
      expect(window.localStorage.getItem("taomni.sidebarCollapsed")).toBeNull();
      // A later report is a drag on the divider: a manual change for the empty Sessions canvas.
      act(() => onResize?.({ asPercentage: 0, inPixels: 0 }, "sidebar", { asPercentage: 22, inPixels: 220 }));
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);
      expect(useAppStore.getState().sidebarCollapsedByGroup.other).toBe(true);
      expect(window.localStorage.getItem("taomni.sidebarCollapsed")).toBe("true");
    });

    it("keeps the terminal preference when a stale resize follows a Home round trip", () => {
      render(<MainLayout />);
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      act(() => useAppStore.getState().setActiveSideTab("home"));
      act(() => useAppStore.getState().setActiveSideTab("sessions"));
      const onResize = panelResizeMock.handlers.get("sidebar");
      act(() => onResize?.({ asPercentage: 22, inPixels: 220 }, "sidebar", { asPercentage: 0, inPixels: 0 }));
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);
      expect(useAppStore.getState().sidebarCollapsedByGroup.terminal).toBe(true);
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      expect(useAppStore.getState().sidebarCollapsed).toBe(true);
    });

    it("applies navigator geometry before the next frame can receive a tab click", () => {
      // Returning from Home must not expose the old canvas position while a
      // later RAF moves the title bar underneath an in-progress native click.
      const frame = vi.spyOn(window, "requestAnimationFrame").mockReturnValue(1);
      panelResizeMock.commands = [];
      try {
        useAppStore.setState({ activeTabId: "ssh-tab", mergeToolWindowRail: false });
        render(<MainLayout />);
        expect(panelResizeMock.commands.at(-1)).toEqual({ id: "sidebar", size: "260px" });
        const onResize = panelResizeMock.handlers.get("sidebar");
        act(() => onResize?.({ asPercentage: 27, inPixels: 270 }, "sidebar", undefined));
        act(() => useAppStore.getState().setActiveSideTab("home"));
        expect(panelResizeMock.commands.at(-1)).toEqual({ id: "sidebar", size: null });
        act(() => useAppStore.getState().setActiveSideTab("sessions"));
        expect(panelResizeMock.commands.at(-1)).toEqual({ id: "sidebar", size: "27%" });
        expect(useAppStore.getState().sidebarCollapsedByGroup.terminal).toBe(true);
      } finally {
        frame.mockRestore();
      }
    });

    it("remembers a manual expand for terminal tabs only", async () => {
      render(<MainLayout />);
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      await waitFor(() => expect(useAppStore.getState().sidebarCollapsed).toBe(true));
      act(() => useAppStore.getState().toggleSidebar());
      expect(useAppStore.getState().sidebarCollapsedByGroup.terminal).toBe(false);
      act(() => useAppStore.getState().setActiveTab("welcome"));
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      await waitFor(() => expect(useAppStore.getState().sidebarCollapsed).toBe(false));
      expect(useAppStore.getState().sidebarCollapsedByGroup["code-workspace"]).toBe(true);
    });

    it("keeps SFTP in terminal actions when Sessions collapses and leaves Chat to the shared bottom button", async () => {
      render(<MainLayout />);
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      await waitFor(() => expect(useAppStore.getState().sidebarCollapsed).toBe(true));
      expect(host.querySelector('[data-testid="attached-sftp-toggle"]')).toBeNull();
      expect(host.querySelector('[data-testid="tab-chat-toggle"]')).toBeNull();
      const active = terminalPanelMock.props.filter((props) => props.tabId === "ssh-tab").at(-1);
      expect(active?.sftpToggle).toBeDefined();
      expect(active?.chatToggle).toBeUndefined();
      fireEvent.click(screen.getByTestId("attached-sftp-toggle"));
      expect(screen.getByTestId("sftp-sidebar")).toBeInTheDocument();
      act(() => useAppStore.getState().toggleSidebar());
      expect(host.querySelector('[data-testid="attached-sftp-toggle"]')).toBeNull();
      fireEvent.click(screen.getByTestId("attached-sftp-toggle"));
      expect(screen.queryByTestId("sftp-sidebar")).not.toBeInTheDocument();
    });

    it("keeps the floating toggles when the bar merge is turned off", async () => {
      useAppStore.setState({ mergeToolWindowRail: false });
      render(<MainLayout />);
      act(() => useAppStore.getState().setActiveTab("ssh-tab"));
      expect(useAppStore.getState().sidebarCollapsed).toBe(false);
      expect(host.querySelector('[data-testid="attached-sftp-toggle"]')).toBeNull();
      const active = terminalPanelMock.props.filter((props) => props.tabId === "ssh-tab").at(-1);
      expect(active?.sftpToggle).toBeDefined();
    });
  });

  describe("MainLayout run-snapshot collector (V-06)", () => {
    let originalPlatform: string;
    let originalUserAgent: string;

    beforeEach(() => {
      originalPlatform = window.navigator.platform;
      originalUserAgent = window.navigator.userAgent;
      Object.defineProperty(window.navigator, "platform", {
        configurable: true,
        value: "Linux x86_64",
      });
      Object.defineProperty(window.navigator, "userAgent", {
        configurable: true,
        value: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36",
      });
      window.localStorage.clear();
      useSessionStore.setState({
        sessions: [],
        groups: [],
        loading: false,
        selectedSessionId: null,
        selectedSessionIds: [],
        searchQuery: "",
      });
      useAppStore.setState({
        tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }],
        activeTabId: "welcome",
      });
      (commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mockClear();
      vi.mocked(getWelcomeRunSnapshot).mockResolvedValue({ record: null, legacyCandidate: null, issue: null });
      (commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mockResolvedValue({
        record: { schemaVersion: 1, revision: 1, runSequence: 1, batchId: "b", committedAtMs: 1, entries: [], activeIdentity: null },
        applied: true,
      });
      render(<MainLayout />);
    });

    afterEach(() => {
      cleanup();
      Object.defineProperty(window.navigator, "platform", {
        configurable: true,
        value: originalPlatform,
      });
      Object.defineProperty(window.navigator, "userAgent", {
        configurable: true,
        value: originalUserAgent,
      });
      vi.clearAllMocks();
    });

    const sshSession: SessionConfig = {
      id: "sess-1",
      name: "prod",
      session_type: "SSH",
      group_path: null,
      host: "example.test",
      port: 22,
      username: "root",
      auth_method: "Password",
      options_json: "{}",
      created_at: 0,
      updated_at: 0,
      last_connected_at: null,
      sort_order: 0,
    };

    it("commits an ordered snapshot for eligible saved-session tabs", async () => {
      useSessionStore.setState({ sessions: [sshSession] });
      await act(async () => {
        useAppStore.setState({
          tabs: [
            { id: "welcome", type: "welcome", title: "Welcome", closable: false },
            {
              id: "ssh-tab-1",
              type: "terminal",
              title: "prod",
              sessionId: "sess-1",
              closable: true,
            },
          ],
          activeTabId: "ssh-tab-1",
        });
      });

      await waitFor(
        () => expect(commitWelcomeRunSnapshot).toHaveBeenCalled(),
        { timeout: 4000 },
      );
      const payload = (commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mock.calls.at(-1)?.[0];
      expect(payload.entries).toHaveLength(1);
      expect(payload.entries[0]).toMatchObject({
        kind: "saved-session",
        savedSessionId: "sess-1",
        savedSessionType: "SSH",
      });
      expect(payload.activeIdentity).toBe("saved:sess-1");
    });

    it("never writes an empty snapshot when only Welcome is open", async () => {
      await new Promise((resolve) => setTimeout(resolve, 700));
      expect(commitWelcomeRunSnapshot).not.toHaveBeenCalled();
    });

    it("refreshes the saved run when Home opens while retaining the active session", async () => {
      await act(async () => {
        useAppStore.setState({
          tabs: [
            { id: "welcome", type: "welcome", title: "Welcome", closable: false },
            { id: "saved-local", type: "terminal", title: "prod", sessionId: sshSession.id, closable: true },
          ],
          activeTabId: "saved-local",
          activeSideTab: "sessions",
        });
      });
      vi.mocked(getWelcomeRunSnapshot).mockResolvedValue({
        record: { schemaVersion: 1, revision: 2, runSequence: 1, batchId: "home-refresh", committedAtMs: 1, entries: [savedSessionEntry(sshSession)], activeIdentity: "saved:sess-1" },
        legacyCandidate: null,
        issue: null,
      });
      act(() => useAppStore.getState().setActiveSideTab("home"));
      await waitFor(() => expect(screen.getByTestId("tao-home-history")).toBeInTheDocument());
      fireEvent.click(screen.getByTestId("tao-home-history"));
      expect(screen.getByTestId("welcome-restore-last-session")).toBeVisible();
      const historyRestore = screen.getByTestId("tao-home-history-restore");
      expect(historyRestore).toBeEnabled();
      expect(historyRestore).toHaveAccessibleName(/恢复上次会话|Restore last session/);
      expect(useAppStore.getState().activeTabId).toBe("saved-local");
      vi.mocked(getWelcomeRunSnapshot).mockResolvedValue({ record: null, legacyCandidate: null, issue: null });
    });

    it("keeps whitelist local terminals with a confirmed cwd in the snapshot", async () => {
      await act(async () => {
        useAppStore.setState({
          tabs: [
            { id: "welcome", type: "welcome", title: "Welcome", closable: false },
            {
              id: "local-1",
              type: "terminal",
              title: "bash",
              closable: true,
              localShell: { id: "/bin/bash", name: "bash" },
            },
          ],
          activeTabId: "local-1",
        });
      });
      // The confirmed cwd arrives through the terminal's OSC reporting.
      await waitFor(() => {
        const props = terminalPanelMock.props.find((candidate) => candidate.tabId === "local-1");
        expect(props?.onCwdChange).toBeTruthy();
      });
      await act(async () => {
        terminalPanelMock.props
          .filter((candidate) => candidate.tabId === "local-1")
          .at(-1)
          ?.onCwdChange?.("/work/repo");
      });
      await waitFor(
        () => expect(commitWelcomeRunSnapshot).toHaveBeenCalled(),
        { timeout: 4000 },
      );
      const payload = (commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mock.calls.at(-1)?.[0];
      const local = payload.entries.find(
        (entry: { kind: string; }) => entry.kind === "local-terminal",
      );
      expect(local).toMatchObject({
        shellId: "/bin/bash",
        confirmedCwd: "/work/repo",
      });
    });

    it("refreshes the Home restore row when a commit lands while Home is active", async () => {
      act(() => useAppStore.getState().setActiveSideTab("home"));
      await waitFor(
        () => expect(screen.getByTestId("welcome-restore-status")).toHaveAttribute("data-state", "empty"),
      );
      const commitsBefore = (commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mock.calls.length;

      // Opening a whitelist local terminal keeps Home visible while the
      // collector persists the run in the background.
      await act(async () => {
        useAppStore.setState({
          tabs: [
            { id: "welcome", type: "welcome", title: "Welcome", closable: false },
            {
              id: "local-home",
              type: "terminal",
              title: "bash",
              closable: true,
              localShell: { id: "/bin/bash", name: "bash" },
            },
          ],
          activeTabId: "local-home",
        });
      });
      await waitFor(() => {
        const props = terminalPanelMock.props.find((candidate) => candidate.tabId === "local-home");
        expect(props?.onCwdChange).toBeTruthy();
      });
      // The snapshot exists once the commit is applied; the one-shot
      // activation read already resolved to "empty".
      vi.mocked(getWelcomeRunSnapshot).mockResolvedValue({
        record: {
          schemaVersion: 1,
          revision: 9,
          runSequence: 1,
          batchId: "home-live",
          committedAtMs: 1,
          entries: [{
            kind: "local-terminal",
            identity: "local:local-home",
            displayName: "bash",
            shellId: "/bin/bash",
            shellArgs: [],
            confirmedCwd: "/work/repo",
          }],
          activeIdentity: "local:local-home",
        },
        legacyCandidate: null,
        issue: null,
      });
      await act(async () => {
        terminalPanelMock.props
          .filter((candidate) => candidate.tabId === "local-home")
          .at(-1)
          ?.onCwdChange?.("/work/repo");
      });

      await waitFor(
        () => expect((commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mock.calls.length).toBeGreaterThan(commitsBefore),
        { timeout: 4000 },
      );
      await waitFor(
        () => expect(screen.getByTestId("welcome-restore-status")).toHaveAttribute("data-state", "available"),
        { timeout: 4000 },
      );
    });

    it("keeps the Home restore row empty when nothing is restorable", async () => {
      act(() => useAppStore.getState().setActiveSideTab("home"));
      await waitFor(
        () => expect(screen.getByTestId("welcome-restore-status")).toHaveAttribute("data-state", "empty"),
      );
      const readsBefore = vi.mocked(getWelcomeRunSnapshot).mock.calls.length;
      const commitsBefore = (commitWelcomeRunSnapshot as ReturnType<typeof vi.fn>).mock.calls.length;
      // Welcome alone produces no run snapshot, so no refresh may turn the
      // row into a stale "available".
      await new Promise((resolve) => setTimeout(resolve, 700));
      expect(commitWelcomeRunSnapshot).toHaveBeenCalledTimes(commitsBefore);
      expect(vi.mocked(getWelcomeRunSnapshot).mock.calls.length).toBe(readsBefore);
      expect(screen.getByTestId("welcome-restore-status")).toHaveAttribute("data-state", "empty");
    });
  });
}
