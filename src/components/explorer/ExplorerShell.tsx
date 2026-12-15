import { GitSidebar } from "../git/GitSidebar";
import { IconButton } from "../ui/IconButton";
import { Group, Panel, Separator } from "react-resizable-panels";
import { loadResizableLayout, saveResizableLayout } from "../../lib/resizableLayout";
import { AlertCircle, ChevronDown } from "lucide-react";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { sftpLocalHome, formatBytes } from "../../lib/sftp";
import { openExplorer } from "../../lib/explorer/openExplorer";
import { getAppPlatform } from "../../lib/runtime";
import { useSftpStore } from "../../stores/sftpStore";
import { TerminalDockPanel, type TerminalDockHandle } from "../editor/workspace/panels/TerminalDockPanel";
import { LocalFileBrowserPanel } from "../filebrowser/LocalFileBrowserPanel";
import { ExplorerAddressBar } from "./ExplorerAddressBar";
import { ExplorerCommandBar } from "./ExplorerCommandBar";
import { ExplorerNavTree } from "./ExplorerNavTree";
import { ExplorerFileList } from "./ExplorerFileList";
import { ExplorerStatusBar } from "./ExplorerStatusBar";
import { ExplorerDialogs } from "./ExplorerDialogs";
import { ExplorerContext } from "./ExplorerContext";
import { ExplorerPreviewPane } from "./preview/ExplorerPreviewPane";
import { explorerEmptyMenu, explorerItemMenu } from "./explorerContextMenus";
import { setExplorerPreferences, useExplorerPreferences } from "./explorerPreferences";
import { useExplorerOperations } from "./useExplorerOperations";
import { useExplorerDirectory } from "./useExplorerDirectory";
import { useExplorerDrop } from "./useExplorerDrop";
import { useExplorerLabels } from "./explorerLabels";
import { useElementResizeFrame } from "../../hooks/useElementResizeFrame";
import { useExplorerSearch } from "./useExplorerSearch";
import { CopyErrorDetails, ToastStack } from "../ui/Toast";
import { useT } from "../../lib/i18n";
import "./explorer.css";

export interface ExplorerShellProps {
  tabId: string;
  initialPath: string;
  workspaceId?: string;
  active?: boolean;
  onOpenTerminal?: (path: string) => void;
}

/** Composition only: directory, filesystem work, preview and navigation have independent owners. */
export function ExplorerShell({ tabId, initialPath, workspaceId, active = true, onOpenTerminal }: ExplorerShellProps) {
  const label = useExplorerLabels();
  const t = useT();
  const preferences = useExplorerPreferences();
  const operations = useExplorerOperations(tabId, workspaceId);
  const pane = useExplorerDirectory(tabId, initialPath, operations.notify);
  const search = useExplorerSearch(pane?.path ?? initialPath, preferences.showHidden, pane?.entries);
  const [home, setHome] = useState("");
  const [width, setWidth] = useState(1200);
  const [previewOverlay, setPreviewOverlay] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const address = useRef<HTMLInputElement>(null);
  const navigationId = useId();
  const resizeCleanup = useRef<(() => void) | null>(null);
  const dropPath = useExplorerDrop(root, operations);
  useEffect(() => {
    let disposed = false;
    void sftpLocalHome().then((value) => { if (!disposed) setHome(value); }).catch((error) => operations.notify(String(error), true));
    return () => { disposed = true; resizeCleanup.current?.(); };
  }, [operations.notify]);
  useElementResizeFrame(root, () => {
    const element = root.current;
    if (!element) return;
    const next = element.clientWidth;
    setWidth((current) => current === next ? current : next);
  });
  useEffect(() => { search.setQuery(""); setPreviewOverlay(false); }, [pane?.path]);
  useEffect(() => {
    if (!pane) return;
    if (pane.showHidden !== preferences.showHidden) useSftpStore.getState().toggleHidden(tabId, "local");
  }, [tabId, pane?.showHidden, preferences.showHidden]);
  const visible = useMemo(() => search.active ? search.results : pane?.entries.filter((entry) => (preferences.showHidden || !entry.isHidden) && entry.name.toLowerCase().includes(search.query.trim().toLowerCase())) ?? [], [pane?.entries, preferences.showHidden, search.active, search.results, search.query]);
  const selected = useMemo(() => {
    const paths = new Set(pane?.selection ?? []);
    return visible.filter((entry) => paths.has(entry.path));
  }, [pane?.selection, visible]);
  const navigationWidth = preferences.navVisible ? preferences.navWidth : 0;
  const narrow = width < navigationWidth + preferences.previewWidth + 380;
  useEffect(() => {
    if (!preferences.navVisible) resizeCleanup.current?.();
  }, [preferences.navVisible]);
  const previewVisible = preferences.preview && (!narrow || previewOverlay);
  const togglePreview = useCallback(() => {
    if (narrow && preferences.preview) { setPreviewOverlay((old) => !old); return; }
    setExplorerPreferences({ preview: !preferences.preview });
    if (narrow) setPreviewOverlay(true);
  }, [narrow, preferences.preview]);
  const closePreview = () => { setExplorerPreferences({ preview: false }); setPreviewOverlay(false); };
  const openExplorerAt = useCallback((path: string, forceNew = false) => {
    void openExplorer(path, { workspaceId, forceNew }).catch((error) => operations.notify(String(error), true));
  }, [workspaceId, operations.notify]);
  const dock = useRef<TerminalDockHandle>(null);
  const [terminalPath, setTerminalPath] = useState("");
  const [gitToolbar, setGitToolbar] = useState<HTMLSpanElement | null>(null);
  const [terminalVisible, setTerminalVisible] = useState(false);
  const [dockLayout] = useState(() => loadResizableLayout("explorer-terminal", ["directory", "localTerminal"]));
  const openDock = useCallback((target: string) => {
    if (!target) return;
    if (dock.current && (terminalVisible || terminalPath !== target)) dock.current.openAt(target);
    setTerminalPath(target);
    setTerminalVisible(true);
  }, [terminalVisible, terminalPath]);
  const terminal = useCallback((path: string) => {
    const target = path || pane?.path || initialPath;
    if (onOpenTerminal) {
      try {
        onOpenTerminal(target);
      } catch (error) {
        operations.notify(String(error), true);
      }
      return;
    }
    openDock(target);
  }, [onOpenTerminal, pane?.path, initialPath, operations.notify, openDock]);
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.defaultPrevented || event.nativeEvent.isComposing || operations.deletePrompt || operations.properties || operations.newFile) return;
    const target = event.target as HTMLElement;
    const editable = !!target.closest("input,textarea,select,[contenteditable=true]");
    const mac = getAppPlatform() === "macos";
    const mod = mac ? event.metaKey : event.ctrlKey;
    const key = event.key.toLowerCase();
    const editChord = mod && !event.shiftKey && !event.altKey && !(mac ? event.ctrlKey : event.metaKey);
    if (editChord && key === "l") {
      event.preventDefault(); event.stopPropagation(); address.current?.focus(); address.current?.select(); return;
    }
    if (editable) return;
    const store = useSftpStore.getState();
    let handled = true;
    if (editChord && key === "c") void operations.copy(selected, false);
    else if (editChord && key === "x") void operations.copy(selected, true);
    else if (editChord && key === "v") void operations.paste();
    else if (editChord && key === "a") store.setSelection(tabId, "local", visible.map((entry) => entry.path));
    else if (mod && event.shiftKey && key === "n") void operations.create(true);
    else if (event.key === "F2" && selected.length === 1) operations.setRenamePath(selected[0].path);
    else if ((event.key === "Delete" || (mac && event.metaKey && event.key === "Backspace")) && !operations.busy) operations.remove(selected, event.shiftKey);
    else if (event.key === "F5") void store.refreshPane(tabId, "local");
    else if (event.altKey && !mod && !event.shiftKey && (key === "p" || (mac && event.code === "KeyP"))) togglePreview();
    else if (event.altKey && event.key === "ArrowLeft") void store.navigateBack(tabId, "local");
    else if (event.altKey && event.key === "ArrowRight") void store.navigateForward(tabId, "local");
    else if ((event.altKey && event.key === "ArrowUp") || event.key === "Backspace") void store.navigateUp(tabId, "local");
    else if (event.altKey && event.key === "Enter" && selected.length) operations.setProperties(selected);
    else if (event.key === "Enter" && selected.length === 1 && !target.closest("button")) void operations.open(selected[0], mod);
    else if (event.key === "Escape") { operations.setRenamePath(null); setPreviewOverlay(false); }
    else handled = false;
    if (handled) { event.preventDefault(); event.stopPropagation(); }
  };
  const resize = (event: React.PointerEvent, kind: "nav" | "preview") => {
    if (event.button !== 0) return;
    event.preventDefault();
    resizeCleanup.current?.();
    const origin = event.clientX;
    const start = kind === "nav" ? preferences.navWidth : preferences.previewWidth;
    const move = (next: PointerEvent) => {
      const delta = next.clientX - origin;
      setExplorerPreferences(kind === "nav" ? { navWidth: Math.max(140, Math.min(380, start + delta)) } : { previewWidth: Math.max(220, Math.min(600, start - delta)) });
    };
    const cleanup = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", cleanup); window.removeEventListener("pointercancel", cleanup); resizeCleanup.current = null; };
    resizeCleanup.current = cleanup;
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", cleanup); window.addEventListener("pointercancel", cleanup);
  };
  const preview = previewVisible ? <ExplorerPreviewPane entries={selected} currentPath={pane?.path ?? initialPath} tabId={tabId} workspaceId={workspaceId} onOpen={(entry) => void operations.open(entry)} onClose={closePreview} /> : null;
  const viewContext = { operations, dropPath, onOpenExplorer: openExplorerAt, onOpenTerminal: terminal, onProperties: () => operations.setProperties(selected), searchActive: search.active, searchPaths: search.relativePaths };
  return <ExplorerContext.Provider value={viewContext}>
    <div ref={root} className="ex-shell" data-testid="explorer-tab" data-tab-id={tabId} data-path={pane?.path ?? initialPath} data-active={active}
      data-preview-collapsed={preferences.preview && narrow && !previewOverlay ? "true" : "false"} tabIndex={0} onKeyDown={onKeyDown}>
      <ExplorerAddressBar tabId={tabId} pane={pane} home={home} search={search} addressRef={address} onFile={(entry) => void operations.open(entry)} />
      <ExplorerCommandBar gitToolbar={setGitToolbar} dockVisible={terminalVisible}
        onToggleDock={() => terminalVisible ? setTerminalVisible(false) : openDock(pane?.path ?? initialPath)}
        path={pane?.path ?? ""} workspaceId={workspaceId} selected={selected} operations={operations} onOpenTerminal={terminal} onOpenExplorer={openExplorerAt} previewVisible={previewVisible} onTogglePreview={togglePreview}
        navigationId={navigationId} onToggleNavigation={() => setExplorerPreferences({ navVisible: !preferences.navVisible })} />
      <Group orientation="vertical" className="min-h-0 flex-1" defaultLayout={dockLayout}
        onLayoutChanged={(layout) => {
          if (terminalVisible && layout.localTerminal != null) saveResizableLayout("explorer-terminal")(layout);
        }}>
        <Panel id="directory" minSize="20%" className="flex min-h-0 flex-col" style={{ overflow: "hidden" }}>
          <div className="ex-body relative">
            <GitSidebar surface="explorer" toolbar={gitToolbar} path={pane?.path} active={active}
              previewActive={previewVisible} onPreview={togglePreview} onShow={previewVisible ? closePreview : undefined}>
            <ExplorerNavTree id={navigationId} hidden={!preferences.navVisible} home={home} path={pane?.path ?? initialPath} dropPath={dropPath} onNavigate={(path) => void useSftpStore.getState().navigate(tabId, "local", path)} onOpenExplorer={openExplorerAt} onOpenTerminal={terminal} />
            {preferences.navVisible && <div className="ex-split" data-testid="explorer-nav-resize" role="separator"
              aria-orientation="vertical" aria-label={label("调整导航宽度", "Resize navigation")} onPointerDown={(event) => resize(event, "nav")} />}
            <div className={`ex-main ${preferences.previewPosition === "bottom" && !narrow ? "bottom" : ""}`}>
              <LocalFileBrowserPanel tabId={tabId} initialPath={initialPath} explorer={{
                renderView: ExplorerFileList,
                sortState: { key: preferences.sortKey, dir: preferences.sortDir, onChange: (sortKey, sortDir) => setExplorerPreferences({ sortKey, sortDir }) },
                entriesOverride: search.active ? search.results : undefined,
                filterText: search.active ? "" : search.query, onFilterTextChange: search.setQuery,
                onItemDoubleClick: (entry) => void operations.open(entry),
                onItemContext: (entry, _anchor, selection) => explorerItemMenu(selection.length ? selection : [entry], pane?.path ?? initialPath, operations, label, openExplorerAt, terminal, workspaceId),
                onEmptyContext: () => explorerEmptyMenu(pane?.path ?? initialPath, operations, label, () => void useSftpStore.getState().refreshPane(tabId, "local")),
              }} />
              {previewVisible && !narrow && preferences.previewPosition === "right" && <div className="ex-split" role="separator" aria-orientation="vertical" aria-label={label("调整预览宽度", "Resize preview")} onPointerDown={(event) => resize(event, "preview")} />}
              {narrow && previewOverlay ? <div className="ex-preview-overlay" data-position={preferences.previewPosition}>{preview}</div> : preview}
            </div>
            </GitSidebar>
          </div>
          {operations.renamePath && operations.renameError && <div id={operations.renameErrorId}
            data-testid="explorer-rename-error" role="alert" className="flex items-center gap-2 bg-ui-danger-surface px-3 py-1 text-ui-danger select-text">
            <AlertCircle aria-hidden="true" className="size-3.5 shrink-0" />
            {t("feedback.renameFailed", { detail: operations.renameError })}
          </div>}
        </Panel>
        {terminalPath && <>
          <Separator data-explorer-terminal-resize="true" className="ex-terminal-resize"
            aria-label={label("调整本地终端高度", "Resize local terminal")}
            disabled={!terminalVisible} hidden={!terminalVisible} />
          <Panel id="localTerminal" defaultSize="36%" minSize="20%" hidden={!terminalVisible}>
            <div data-testid="explorer-terminal-dock" className="h-full min-h-0"
              onKeyDown={(event) => event.stopPropagation()}>
              <TerminalDockPanel ref={dock} workspaceInstanceId={tabId} roots={[]} defaultCwd={terminalPath}
                active={active && terminalVisible} hideGitSidebar actions={
                  <IconButton type="button" data-testid="explorer-terminal-hide"
                    label={label("收起本地终端", "Hide local terminal")}
                    className="taomni-platform-toolbar-button shrink-0"
                    onClick={() => {
                      setTerminalVisible(false);
                      root.current?.querySelector<HTMLElement>('[data-testid="explorer-cmd-local-terminal"]')?.focus();
                    }}>
                    <ChevronDown className="size-3.5" />
                  </IconButton>
                } />
            </div>
          </Panel>
        </>}
      </Group>
      <ExplorerStatusBar entries={visible} selected={selected} />
      {operations.busy && <div className="ex-progress" role="status" data-testid="explorer-progress"><span>{operations.progress ? `${operations.progress.items} ${label("项", "items")} · ${formatBytes(operations.progress.bytes)}` : label("正在处理…", "Working…")}</span><button type="button" onClick={operations.cancel}>{label("取消", "Cancel")}</button></div>}
      <ToastStack entries={operations.toasts} dismiss={operations.dismiss} closeLabel={t("feedback.dismiss")}
        paused={!active || Boolean(operations.deletePrompt || operations.newFile || operations.properties)}
        returnFocus={() => root.current?.querySelector<HTMLElement>('[data-testid="explorer-file-list"]')?.focus()}
        errorAction={(message) => <CopyErrorDetails message={message} />} testId="explorer-toast" />
      <ExplorerDialogs operations={operations} />
    </div>
  </ExplorerContext.Provider>;
}
