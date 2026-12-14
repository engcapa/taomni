import { documentWorkspaceName, isDocumentWorkspace } from "../../lib/documentWorkspaces";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Activity, LayoutGrid, Search, X } from "lucide-react";
import { ModalSurface } from "../ui/ModalSurface";
import { buildTabDetailSummary } from "../../lib/tabDetails";
import { useT } from "../../lib/i18n";
import { isToolDocumentWorkspace, tabSurface, toolWorkspace } from "../../stores/app/tabSurface";
import { useAppStore } from "../../stores/appStore";
import { activeFileWorkspaceTab, useExplorerStore } from "../../stores/explorerStore";
import { useSessionStore } from "../../stores/sessionStore";
import { useSftpStore } from "../../stores/sftpStore";
import { useTabOverviewStore } from "../../stores/tabOverviewStore";
import { useWorkspaceEditorStore } from "../../stores/workspaceEditorStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { filterOverviewItems, type OverviewSurface, type PreviewItem } from "./overview/overviewModel";
import { useTerminalPreviews } from "./overview/useTerminalPreviews";
import { OverviewSummary } from "./overview/OverviewSummary";
import { OverviewTitle } from "./overview/OverviewTitle";
import { focusOverviewCard, moveOverviewFocus } from "./overview/overviewNavigation";
import { OVERVIEW_PREVIEW_DELAY_MS, useOverviewPreview } from "./overview/useOverviewPreview";

function hasScopedOverview(mode: string): boolean {
  return (
    mode === "sessions"
    || mode === "tools"
    || mode === "taoffice-mail"
    || mode === "workspaces"
    || mode === "explorer"
    || isDocumentWorkspace(mode)
  );
}

/** Mode-scoped, live text overview. Reading a preview never starts a session. */
export function TabOverview() {
  const open = useTabOverviewStore((s) => s.open);
  return open ? <OpenTabOverview /> : null;
}

function OpenTabOverview() {
  const t = useT();
  const mode = useAppStore((s) => s.activeSideTab);
  const tabs = useAppStore((s) => s.tabs);
  const activeId = useAppStore((s) => s.activeTabId);
  const runtimes = useAppStore((s) => s.terminalRuntimeByTab);
  const cwds = useAppStore((s) => s.cwdByTab);
  const sessions = useSessionStore((s) => s.sessions);
  const workspaces = useWorkspacePlatformStore((s) => s.workspaces);
  const activeWorkspaceId = useWorkspacePlatformStore((s) => s.activeWorkspaceId);
  const explorerTabs = useExplorerStore((s) => s.tabs);
  const activeToolsTab = mode === "tools" ? tabs.find((tab) => tab.id === activeId) : undefined;
  const activeToolDocWs = toolWorkspace(activeToolsTab);
  const activeExplorerScope = isDocumentWorkspace(mode) ? mode : activeToolDocWs;
  const explorerActiveTabId = useExplorerStore((s) => activeFileWorkspaceTab(s, activeExplorerScope));
  const localPanes = useSftpStore((s) => s.sessions);
  const documents = useWorkspaceEditorStore((s) => s.documents);
  const [all, setAll] = useState(!hasScopedOverview(mode));
  const [query, setQuery] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const enlargedRef = useRef<HTMLDivElement>(null);
  const { preview, hover, clear: clearPreview } = useOverviewPreview();
  const close = useTabOverviewStore((s) => s.close);
  const previews = useTerminalPreviews([
    ...(all || mode === "sessions"
      ? tabs.filter((tab) => tabSurface(tab) === "sessions").map((tab) => tab.id)
      : []),
    ...(all || mode === "workspaces" ? workspaces.filter((ws) => all || ws.id === activeWorkspaceId)
      .flatMap((ws) => ws.openTabs.map((tab) => tab.id)) : []),
  ]);
  useEffect(() => { clearPreview(); }, [all, mode, query, clearPreview]);

  const populatedToolWorkspaces = new Set(
    explorerTabs
      .map((tab) => tab.fileWorkspace)
      .filter((ws): ws is NonNullable<typeof ws> => isToolDocumentWorkspace(ws)),
  );

  const surfaceGroupLabel = (surface: OverviewSurface): string => {
    if (surface === "tools") return t("platform.tools");
    if (surface === "taoffice-mail") return t("mail.title");
    return t("platform.sessions");
  };

  const items: PreviewItem[] = [];
  if (all || mode === "sessions" || mode === "tools" || mode === "taoffice-mail") {
    for (const tab of tabs.filter((candidate) => candidate.type !== "welcome")) {
      const realSurface = tabSurface(tab);
      if (realSurface !== "sessions" && realSurface !== "tools" && realSurface !== "taoffice-mail") continue;
      if (!all && realSurface !== mode) continue;
      // Avoid listing a Tools media placeholder alongside its real document tabs.
      const hostedToolWs = toolWorkspace(tab);
      if (hostedToolWs && populatedToolWorkspaces.has(hostedToolWs)) continue;
      const detail = buildTabDetailSummary(tab, sessions, runtimes[tab.id], cwds[tab.id], t);
      const previewEntry = previews.get(tab.id);
      items.push({
        id: tab.id,
        title: tab.title,
        kind: detail.connectionLabel,
        group: surfaceGroupLabel(realSurface),
        surface: realSurface,
        endpoint: detail.endpoint ?? detail.cwd ?? "",
        summary: previewEntry?.text || [detail.sessionLabel, detail.activityLabel].join("\n"),
        active: mode === realSurface && activeId === tab.id,
        outputActive: previewEntry?.outputActive ?? false,
        followLatest: !!previewEntry?.text,
      });
    }
  }
  if (all || mode === "workspaces") {
    for (const workspace of workspaces.filter((candidate) => all || candidate.id === activeWorkspaceId)) {
      for (const tab of workspace.openTabs) {
        const session = sessions.find((candidate) => candidate.id === tab.sessionId);
        const doc = documents[tab.id];
        const previewEntry = previews.get(tab.id);
        items.push({
          id: tab.id,
          title: tab.title,
          kind: tab.protocol ?? tab.kind.toUpperCase(),
          group: workspace.name,
          workspaceId: workspace.id,
          surface: "workspaces",
          endpoint: session?.host ?? tab.filePath ?? tab.focusPath ?? "",
          summary: previewEntry?.text || doc?.text.slice(0, 1800) || [workspace.name, tab.filePath ?? session?.name ?? tab.title].join("\n"),
          active: mode === "workspaces" && workspace.id === activeWorkspaceId && tab.id === workspace.activeTabId,
          outputActive: previewEntry?.outputActive ?? false,
          followLatest: !!previewEntry?.text,
        });
      }
    }
  }
  if (all || mode === "explorer" || mode === "tools" || isDocumentWorkspace(mode)) {
    for (const tab of explorerTabs) {
      const toolWs = isToolDocumentWorkspace(tab.fileWorkspace) ? tab.fileWorkspace : undefined;
      const surface: OverviewSurface = toolWs ? "tools" : (tab.fileWorkspace ?? "explorer");
      if (!all && surface !== mode) continue;
      const pane = localPanes[tab.id]?.local;
      const endpoint = pane?.path || tab.fileBrowser?.initialPath || tab.fileViewer?.path || "";
      const doc = tab.fileViewer ? documents[tab.fileViewer.path] : undefined;
      const itemCount = tab.type === "file-browser" ? pane?.entries.length : undefined;
      const isActive = toolWs
        ? mode === "tools" && activeToolDocWs === toolWs && explorerActiveTabId === tab.id
        : mode === surface && explorerActiveTabId === tab.id;
      items.push({
        id: tab.id,
        title: tab.title,
        kind: tab.type === "file-browser" ? "EXPL" : "VIEW",
        group: tab.fileWorkspace ? documentWorkspaceName(tab.fileWorkspace) : t("menu.fileExplorer"),
        surface,
        toolWorkspace: toolWs,
        endpoint,
        summary: doc?.text.slice(0, 1800) || [endpoint, itemCount != null ? t("platform.overviewExplorerItems", { count: itemCount }) : ""].filter(Boolean).join("\n"),
        active: isActive,
        outputActive: false,
      });
    }
  }

  const matching = filterOverviewItems(items, query);
  const previewItem = preview && matching.find((item) => item.id === preview.id);
  const previewWidth = preview ? Math.min(Math.max(440, preview.bounds.width * 1.45), window.innerWidth - 24) : 0;

  const activate = (item: PreviewItem) => {
    const app = useAppStore.getState();
    const surface = item.surface ?? (item.workspaceId ? "workspaces" : "sessions");
    const sameMode = app.activeSideTab === surface;
    const sidebarCollapsed = app.sidebarCollapsed;
    if (item.toolWorkspace) {
      useExplorerStore.getState().setActiveTab(item.id);
      app.setActiveSideTab(item.toolWorkspace);
    } else if (surface === "explorer" || isDocumentWorkspace(surface)) {
      useExplorerStore.getState().setActiveTab(item.id);
      if (!sameMode) app.setActiveSideTab(surface);
    } else if (item.workspaceId) {
      const store = useWorkspacePlatformStore.getState();
      store.setActiveWorkspace(item.workspaceId);
      store.setActiveWorkspaceTab(item.workspaceId, item.id);
      if (!sameMode) app.setActiveSideTab("workspaces");
    } else {
      if (surface === "sessions") app.setTabFilter(null);
      app.setActiveTab(item.id);
      // setActiveTab switches surface automatically via selectSurface when needed; enforce surface atomically.
      if (useAppStore.getState().activeSideTab !== surface) {
        useAppStore.getState().setActiveSideTab(surface);
      }
    }
    if (sameMode) useAppStore.getState().setSidebarCollapsed(sidebarCollapsed);
    close();
  };

  return createPortal(
    <ModalSurface
      initialFocus='[data-testid="tab-overview-search"]'
      onCancel={close}
      data-testid="tab-overview"
      data-scope={all ? "all" : mode}
      data-preview-delay-ms={OVERVIEW_PREVIEW_DELAY_MS}
      aria-labelledby="tab-overview-title"
      className="taomni-tab-overview"
      onScroll={clearPreview}
      onKeyDown={(event) => {
        if (event.key === "Tab") clearPreview();
      }}
    >
      <div className="taomni-overview-header">
        <div><h2 id="tab-overview-title" className="flex items-center gap-2 text-ui-heading font-bold"><LayoutGrid className="h-4 w-4" />{t("platform.tabOverview")}<kbd className="text-ui-small font-normal">Ctrl/Cmd+Shift+E</kbd></h2><p className="mt-1 text-ui-body text-[var(--taomni-text-muted)]">{t("platform.overviewHint")}</p></div>
        <button type="button" data-testid="tab-overview-close" className="taomni-btn" onClick={close}><X className="mr-1 h-3 w-3" />{t("common.close")} (Esc)</button>
      </div>
      <div className="taomni-overview-search-row">
        <div className="taomni-overview-search">
          <Search className="h-4 w-4 shrink-0" aria-hidden="true" />
          <input ref={searchRef} data-testid="tab-overview-search" type="search" maxLength={200} value={query}
            aria-label={t("platform.overviewSearch")} placeholder={t("platform.overviewSearch")}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.keyCode === 229) return;
              if ((event.key === "ArrowDown" || event.key === "ArrowUp") && focusOverviewCard(gridRef.current, event.key === "ArrowUp")) {
                event.preventDefault();
                clearPreview();
              }
              if (event.key === "Enter" && matching[0]) {
                event.preventDefault(); activate(matching[0]);
              }
            }} />
          {query && <button data-testid="tab-overview-search-clear" type="button" aria-label={t("platform.overviewClearSearch")}
            onClick={() => { setQuery(""); searchRef.current?.focus(); }}><X className="h-4 w-4" /></button>}
        </div>
        <span data-testid="tab-overview-results" className="shrink-0 text-ui-small text-[var(--taomni-text-muted)]">{t("platform.overviewResults", { visible: matching.length, total: items.length })}</span>
      </div>
      {hasScopedOverview(mode) && <div className="mb-3 flex gap-2">
        <button type="button" data-testid="tab-overview-current" className="taomni-toolbar-pill" aria-pressed={!all} onClick={() => setAll(false)}>{t("platform.overviewCurrent")}</button>
        <button type="button" data-testid="tab-overview-all" className="taomni-toolbar-pill" aria-pressed={all} onClick={() => setAll(true)}>{t("platform.overviewAll")}</button>
      </div>}
      <div ref={gridRef} className="taomni-overview-grid" onKeyDown={(event) => { moveOverviewFocus(event); if (event.defaultPrevented) clearPreview(); }}>
        {matching.map((item) => <button key={item.id} type="button" data-testid="tab-overview-card" data-tab-id={item.id} data-workspace-id={item.workspaceId} data-surface={item.surface}
          data-active={item.active || undefined} data-output-active={item.outputActive || undefined} className="taomni-overview-card"
          onMouseEnter={(event) => hover(item.id, event.currentTarget)}
          onMouseLeave={(event) => {
            if (!(event.relatedTarget instanceof Node) || !enlargedRef.current?.contains(event.relatedTarget)) clearPreview();
          }} onClick={() => activate(item)} onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.keyCode === 229) return;
            if (event.key === " " || event.key === "Enter") event.preventDefault();
            if (event.key === "Enter") activate(item);
          }}>
          <OverviewCardContents item={item} outputLabel={t("platform.overviewNewOutput")} />
        </button>)}
      </div>
      {preview && previewItem && (
        <div ref={enlargedRef} aria-hidden="true" data-testid="tab-overview-enlarged" data-tab-id={previewItem.id} className="taomni-overview-card taomni-overview-enlarged"
          onMouseLeave={clearPreview} onClick={() => activate(previewItem)}
          style={{ width: previewWidth,
            left: Math.max(12, Math.min(preview.bounds.left + (preview.bounds.width - previewWidth) / 2, window.innerWidth - previewWidth - 12)),
            top: Math.max(12, Math.min(preview.bounds.top, window.innerHeight - Math.min(460, window.innerHeight * 0.67) - 12)) }}>
          <OverviewCardContents item={previewItem} outputLabel={t("platform.overviewNewOutput")} />
        </div>
      )}
      {matching.length === 0 && <p data-testid="tab-overview-empty" className="p-12 text-center text-[var(--taomni-text-muted)]">{t(items.length ? "platform.overviewNoMatch" : "platform.overviewEmpty")}</p>}
    </ModalSurface>, document.body,
  );
}

function OverviewCardContents({ item, outputLabel }: { item: PreviewItem; outputLabel: string }) {
  return <>
    <span className="taomni-overview-card-header"><span className="taomni-overview-kind">{item.kind}</span><OverviewTitle title={item.title} />
      {item.outputActive && <span data-testid="tab-overview-output-badge" className="taomni-overview-output-badge"><Activity className="h-3 w-3" aria-hidden="true" />{outputLabel}</span>}</span>
    <OverviewSummary text={item.summary} followLatest={!!item.followLatest} />
    <span className="taomni-overview-card-footer">
      <span className={item.endpoint ? "min-w-0 max-w-[48%] shrink-0 truncate" : "min-w-0 truncate"}>{item.group}</span>
      {item.endpoint && <span className="min-w-0 flex-1 truncate text-right" title={item.endpoint}>{item.endpoint}</span>}
    </span>
  </>;
}
