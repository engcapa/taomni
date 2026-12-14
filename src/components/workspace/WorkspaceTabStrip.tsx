import { workspaceEditorInstanceId } from "../../lib/workspaceRuntimeIdentity";
import { useCodeWorkspaceStore } from "../../stores/codeWorkspaceStore";
import { ChevronLeft, ChevronRight, FilePlus2, FolderPlus, GitBranch, MonitorSmartphone, Plus, Search } from "lucide-react";
import { useWorkspaceEditorHostStore } from "../../stores/workspaceEditorHostStore";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { WorkspaceTabContextMenu } from "./WorkspaceTabContextMenu";
import { ContextMenu, type MenuItem } from "../ContextMenu";
import { useT } from "../../lib/i18n";
import { useSessionStore } from "../../stores/sessionStore";
import { useAppStore } from "../../stores/appStore";
import { useWorkspaceUiStore } from "../../stores/workspaceUiStore";
import {
  useWorkspacePlatformStore,
  type WorkspaceIsolatedTab,
  type WorkspaceTabKind,
} from "../../stores/workspacePlatformStore";
import { maxScrollLeft } from "../tabbar/tabs/scroll";
import { IconBtn } from "../tabbar/tabs/TabItem";
import { useWorkspaceTabScroll } from "./useWorkspaceTabScroll";
import { NOTES_WORKSPACE_ID } from "../../stores/workspaceNotes";
import { createAndOpenWorkspaceNote } from "../../lib/notes/notesWorkspaceNavigation";
import { EMPTY_WORKSPACE_TAB_FILTER, filterWorkspaceTabs, hasWorkspaceTabFilter } from "../../lib/workspaceTabFilter";
import { ExplorerTabIcon } from "../explorer/ExplorerTabIcon";
import { ViewerDirtyIndicator } from "../viewer/ViewerDirtyIndicator";
import { useGitCloneStore } from "../../stores/gitCloneStore";

const KIND_LABEL: Record<WorkspaceTabKind, string> = {
  file: "FILE",
  viewer: "VIEW",
  note: "NOTE",
  git: "GIT",
  explorer: "EXPL",
  code: "CODE",
  terminal: "TERM",
  sftp: "SFTP",
  database: "DB",
  rdp: "RDP",
  vnc: "VNC",
  session: "SESS",
};

const KIND_COLOR: Record<WorkspaceTabKind, string> = {
  file: "var(--taomni-text-muted)",
  viewer: "var(--taomni-accent)",
  note: "var(--taomni-accent)",
  git: "var(--taomni-accent)",
  explorer: "var(--taomni-warning-text, #d97706)",
  code: "var(--taomni-purple, #8b5cf6)",
  terminal: "var(--taomni-success-icon, #10b981)",
  sftp: "var(--taomni-warning-text, #d97706)",
  database: "var(--taomni-accent)",
  rdp: "#3b82f6",
  vnc: "#ec4899",
  session: "var(--taomni-accent)",
};

/**
 * Workspace tab strip rendered in the shared ControlBar (AC-01/AC-07).
 *
 * Shows the active workspace's own isolated tabs plus the `+` entry that opens
 * files or any global session. Sessions are opened here, never in the Sessions
 * mode tab strip.
 */
export function WorkspaceTabStrip() {
  const t = useT();
  const workspace = useWorkspacePlatformStore((s) => s.workspaces.find((candidate) => candidate.id === s.activeWorkspaceId));
  const setActiveTab = useWorkspacePlatformStore((s) => s.setActiveWorkspaceTab);
  const closeTab = useWorkspacePlatformStore((s) => s.closeWorkspaceTab);
  const openSessionInWorkspace = useWorkspacePlatformStore((s) => s.openSessionInWorkspace);
  const openLocalTerminal = useWorkspacePlatformStore((s) => s.openLocalTerminalInWorkspace);
  const sessions = useSessionStore((s) => s.sessions);
  const setActiveSideTab = useAppStore((s) => s.setActiveSideTab);
  const setSidebarCollapsed = useAppStore((s) => s.setSidebarCollapsed);
  const openFsModal = useWorkspaceUiStore((s) => s.openFsModal);
  const openSessionPicker = useWorkspaceUiStore((s) => s.openSessionPicker);
  const filters = useWorkspaceUiStore((s) => s.tabFilters);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [tabMenu, setTabMenu] = useState<{ tabId: string; x: number; y: number } | null>(null);
  const [keyboardNavigation, setKeyboardNavigation] = useState(false);
  const filter = filters[workspace?.id ?? ""] ?? EMPTY_WORKSPACE_TAB_FILTER;
  const hasEditorTabs = useCodeWorkspaceStore((state) => {
    const ui = workspace && state.byInstanceId[workspaceEditorInstanceId(workspace)];
    return !!ui && Object.values(ui.editorGroups).some((group) => group.openOrder.length > 0);
  });
  const workspaceId = workspace?.id;
  const setTabHost = useCallback((host: HTMLDivElement | null) => {
    if (workspaceId) useWorkspaceEditorHostStore.getState().setTabHost(workspaceId, host);
  }, [workspaceId]);
  const current = workspace?.openTabs.find((tab) => tab.id === workspace.activeTabId);
  const showEditorTabs = hasEditorTabs && !hasWorkspaceTabFilter(filter)
    && (current?.kind === "file" || current?.kind === "code");
  const visibleTabs = useMemo(() => {
    const tabs = filterWorkspaceTabs(workspace?.openTabs ?? [], filter);
    // The live editor owns pinning, preview, drag/drop and unsaved buffers.
    // Sessions and filtered lists use the platform's individual file targets.
    if (showEditorTabs) return tabs.filter((tab) => tab.kind !== "code" && tab.kind !== "file");
    return tabs.some((tab) => tab.kind === "file") ? tabs.filter((tab) => tab.kind !== "code") : tabs;
  }, [workspace, filter, showEditorTabs]);
  const tabScroll = useWorkspaceTabScroll(workspace?.id, visibleTabs, workspace?.activeTabId);
  const previousActive = useRef({ workspaceId: workspace?.id, tabId: workspace?.activeTabId });

  useEffect(() => { setMenu(null); setTabMenu(null); }, [workspace?.id]);
  useEffect(() => {
    const previous = previousActive.current;
    previousActive.current = { workspaceId: workspace?.id, tabId: workspace?.activeTabId };
    // Opening a new tab or choosing one from the large overview must reveal it.
    // An empty search result keeps its filter while the current runtime lives on.
    if (workspace && previous.workspaceId === workspace.id && previous.tabId !== workspace.activeTabId
      && hasWorkspaceTabFilter(filter) && !visibleTabs.some((tab) => tab.id === workspace.activeTabId)) {
      useWorkspaceUiStore.getState().setTabFilter(workspace.id, EMPTY_WORKSPACE_TAB_FILTER);
    }
  }, [workspace, filter, visibleTabs]);

  if (!workspace) return null;

  const menuItems: MenuItem[] = workspace.id === NOTES_WORKSPACE_ID ? [{
    label: t("notes.newNote"), testId: "workspace-plus-new-note", icon: <FilePlus2 className="h-3 w-3" />,
    onClick: () => { void createAndOpenWorkspaceNote(); },
  }] : [
    {
      label: t("platform.newFile"),
      testId: "workspace-plus-new-file",
      icon: <FilePlus2 className="h-3 w-3" />,
      onClick: () => openFsModal({ kind: "file", directory: "" }),
    },
    {
      label: t("platform.newFolder"),
      testId: "workspace-plus-new-folder",
      icon: <FolderPlus className="h-3 w-3" />,
      onClick: () => openFsModal({ kind: "folder", directory: "" }),
    },
    {
      label: t("platform.addRootFolder"),
      testId: "workspace-plus-add-folder",
      icon: <FolderPlus className="h-3 w-3" />,
      onClick: () => openFsModal({ kind: "root", directory: "" }),
    },
    {
      label: t("gitClone.openAction"),
      testId: "workspace-plus-clone-git",
      icon: <GitBranch className="h-3 w-3" />,
      onClick: () => useGitCloneStore.getState().openDialog(),
    },
    { label: "", separator: true, onClick: () => undefined },
    {
      label: t("platform.newLocalTerminal"),
      testId: "workspace-plus-local-terminal",
      icon: <MonitorSmartphone className="h-3 w-3" />,
      onClick: () => openLocalTerminal(workspace.id),
    },
    {
      label: t("platform.openAnySession"),
      testId: "workspace-plus-open-session",
      shortcut: "Ctrl+Alt+O",
      icon: <Search className="h-3 w-3" />,
      onClick: () => openSessionPicker(workspace.id),
    },
    { label: "", separator: true, onClick: () => undefined },
    ...workspace.pinnedSessionIds
      .map((sessionId) => sessions.find((session) => session.id === sessionId))
      .filter((session): session is NonNullable<typeof session> => Boolean(session))
      .map((session) => ({
        label: `★ ${session.name || session.host} (${session.session_type})`,
        testId: `workspace-plus-pinned-${session.id}`,
        onClick: () => openSessionInWorkspace(workspace.id, session),
      })),
    {
      label: t("platform.workspaceSessions"),
      testId: "workspace-plus-sessions-lens",
      onClick: () => {
        useWorkspacePlatformStore.getState().setActiveLeftToolWindow(workspace.id, "sessions");
        setActiveSideTab("workspaces");
        setSidebarCollapsed(false);
      },
    },
  ];

  const tabButton = (tab: WorkspaceIsolatedTab) => (
    <div
      key={tab.id}
      ref={(element) => tabScroll.setTabElement(tab.id, element)}
      role="tab"
      tabIndex={tab.id === workspace.activeTabId ? 0 : -1}
      aria-selected={tab.id === workspace.activeTabId}
      data-testid="workspace-tab"
      data-tab-title={tab.title}
      data-session-id={tab.sessionId}
      data-tab-id={tab.id}
      data-tab-kind={tab.kind}
      data-active={tab.id === workspace.activeTabId || undefined}
      title={tab.title}
      className="taomni-workspace-tab group flex max-w-[185px] shrink-0 items-center gap-1 px-2 text-ui-body"
      onClick={() => setActiveTab(workspace.id, tab.id)}
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu(null);
        setTabMenu({ tabId: tab.id, x: event.clientX, y: event.clientY });
      }}
      onKeyDown={(event) => {
        if (event.target !== event.currentTarget || event.altKey || event.ctrlKey || event.metaKey) return;
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          setKeyboardNavigation(true);
          setActiveTab(workspace.id, tab.id);
        } else if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) {
          event.preventDefault();
          const tabs = visibleTabs;
          const index = tabs.findIndex((entry) => entry.id === tab.id);
          const target = event.key === "Home" ? tabs[0] : event.key === "End" ? tabs.at(-1) : tabs[(index + (event.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length];
          if (target) {
            setKeyboardNavigation(true);
            setActiveTab(workspace.id, target.id);
            tabScroll.tabElements.current.get(target.id)?.focus({ preventScroll: true });
          }
        }
      }}
      onAuxClick={(event) => {
        if (event.button === 1 && tab.closable) closeTab(workspace.id, tab.id);
      }}
    >
      {tab.kind === "explorer" ? <ExplorerTabIcon /> : <span className="shrink-0 rounded px-0.5 text-ui-caption font-bold" style={{ color: KIND_COLOR[tab.kind], border: `1px solid ${KIND_COLOR[tab.kind]}` }}>
        {KIND_LABEL[tab.kind]}
      </span>}
      <span className="truncate">{tab.title}</span>
      {tab.fileViewer && <ViewerDirtyIndicator viewer={tab.fileViewer} />}
      {tab.closable && (
        <button
          type="button"
          data-testid="workspace-tab-close"
          aria-label={t("platform.closeTab")}
          className="ml-0.5 shrink-0 rounded px-0.5 text-ui-small opacity-50 hover:opacity-100"
          onClick={(event) => {
            event.stopPropagation();
            closeTab(workspace.id, tab.id);
          }}
        >
          ✕
        </button>
      )}
    </div>
  );

  return (
    <div data-testid="workspace-tab-strip" className="taomni-workspace-tab-strip relative flex h-full min-w-0 flex-1 items-end gap-0.5 overflow-hidden">
      {showEditorTabs && <div ref={setTabHost} className="taomni-workspace-editor-tabs flex h-full min-w-0 flex-auto" />}
      {tabScroll.scrollState.overflow && (
        <IconBtn
          testId="workspace-tab-scroll-left"
          title={t("tabs.scrollLeft")}
          icon={<ChevronLeft className="h-3.5 w-3.5" />}
          onClick={() => tabScroll.scrollBy("left")}
          disabled={tabScroll.scrollState.atStart}
        />
      )}
      <div
        ref={tabScroll.scrollRef}
        data-testid="workspace-tab-scroll-area"
        role="tablist"
        data-keyboard-navigation={keyboardNavigation ? "true" : undefined}
        aria-label={t("tabs.openTabs")}
        className="taomni-workspace-tab-scroll flex min-w-0 shrink items-end gap-0.5 overflow-x-auto overflow-y-hidden"
        onPointerDownCapture={() => { setKeyboardNavigation(false); tabScroll.markUserScroll(); }}
        onWheel={(event) => {
          const element = event.currentTarget;
          if (event.deltaX || event.deltaY) tabScroll.markUserScroll();
          if (maxScrollLeft(element) > 0 && Math.abs(event.deltaY) > Math.abs(event.deltaX)) {
            element.scrollLeft += event.deltaY;
          }
        }}
        onScroll={tabScroll.updateScrollState}
      >
        {visibleTabs.map(tabButton)}
      </div>
      {hasWorkspaceTabFilter(filter) && <button type="button" data-testid="workspace-tab-filter-chip"
        className="taomni-toolbar-pill shrink-0 max-w-32" title={t("tabs.filterClear")}
        onClick={() => useWorkspaceUiStore.getState().setTabFilter(workspace.id, EMPTY_WORKSPACE_TAB_FILTER)}>
        <span className="truncate">{filter.query.trim() || t(`tabs.category.${filter.category}`)}</span><span aria-hidden="true"> ×</span>
      </button>}
      {!showEditorTabs && !visibleTabs.length && workspace.openTabs.length > 0 && <span data-testid="workspace-tab-filter-empty"
        className="truncate px-2 text-ui-small text-[var(--taomni-text-muted)]">{t("tabs.filterNoMatch")}</span>}
      {tabScroll.scrollState.overflow && (
        <IconBtn
          testId="workspace-tab-scroll-right"
          title={t("tabs.scrollRight")}
          icon={<ChevronRight className="h-3.5 w-3.5" />}
          onClick={() => tabScroll.scrollBy("right")}
          disabled={tabScroll.scrollState.atEnd}
        />
      )}
      {tabMenu && workspace.openTabs.find((tab) => tab.id === tabMenu.tabId) && <WorkspaceTabContextMenu
        key={`${workspace.id}:${tabMenu.tabId}`}
        workspace={workspace}
        tab={workspace.openTabs.find((tab) => tab.id === tabMenu.tabId)!}
        x={tabMenu.x}
        y={tabMenu.y}
        onClose={() => setTabMenu(null)}
      />}
      <button
        type="button"
        data-testid="workspace-open-session-plus"
        aria-label={t("platform.openSessionPlus")}
        aria-haspopup="menu"
        title={t("platform.openSessionPlus")}
        className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded hover:bg-[var(--taomni-hover)]"
        onClick={(event) => {
          setTabMenu(null);
          const rect = event.currentTarget.getBoundingClientRect();
          setMenu({ x: rect.left, y: rect.bottom + 2 });
        }}
      >
        <Plus className="h-3.5 w-3.5" />
      </button>
      <div
        data-testid="workspace-tab-drag-region"
        data-window-drag
        title={t("window.drag")}
        aria-label={t("window.drag")}
        className="taomni-workspace-tab-drag-region h-full min-w-[40px] flex-1"
      />
      {menu && (
        <ContextMenu
          testId="workspace-open-session-menu"
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          items={menuItems}
        />
      )}
    </div>
  );
}
