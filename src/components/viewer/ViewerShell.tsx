import { LiveWindow } from "../detached/LiveWindow";
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { getAppPlatform, isTauriRuntime } from "../../lib/runtime";
import { useT } from "../../lib/i18n";
import { AlertCircle, FolderOpen, RefreshCw, Save, Shield } from "lucide-react";
import { useDocumentStore } from "../../stores/documentStore";
import { documentPathKey, isUntitledKey } from "../../lib/openFile/pathIdentity";
import { sftpOpenPath, parentPath } from "../../lib/sftp";
import { openExplorer } from "../../lib/explorer/openExplorer";
import { useViewerLabels } from "./viewerLabels";
import { ViewerDiff } from "./ViewerDialogs";
import { ToastStack } from "../ui/Toast";
import { NotepadEditor } from "../notepad/NotepadEditor";
import { DelimitedDocumentPane } from "./DelimitedDocumentPane";
import { isDelimitedFile } from "../../lib/openFile/classifyFile";
import { readViewerDrafts } from "../../stores/viewerDrafts";
import { CraftSandboxHost } from "./craftSandboxEviction";
import { ModuleDocumentPane } from "./ModuleDocumentPane";
import { viewerReleaseTemp, viewerRetainTempHtml } from "../../lib/viewer";
import { attachViewerHost } from "../../lib/openFile/viewerHosts";
import { offlineHtml } from "../../lib/openFile/offlineHtml";
import { orderedHtmlReferences } from "../../lib/openFile/localHtmlOwner";
import type { DocumentWorkspace } from "../../lib/documentWorkspaces";
import type { Location, WorkspaceSplitDirection } from "../../lib/openFile/editorRouting";
import type { FileViewerTabInfo } from "../../types";
import "./viewer.css";

const ImageViewer = lazy(() => import("./ImageViewer").then((module) => ({ default: module.ImageViewer })));
const MarkdownEditor = lazy(() => import("./markdown/MarkdownEditor").then((module) => ({ default: module.MarkdownEditor })));
const ArchiveViewer = lazy(() => import("./ArchiveViewer").then((module) => ({ default: module.ArchiveViewer })));

export interface ViewerShellProps {
  onChildClose?: () => void;
  detachHost?: HTMLElement | null;
  pdfSurface?: HTMLDivElement | null;
  workspaceTab?: { id: string; workspace: DocumentWorkspace };
  viewer: FileViewerTabInfo;
  active?: boolean;
  visible?: boolean;
  workspaceId?: string;
  host?: "explorer" | "notepad";
  /** When embedded inside a host that already owns detachment (e.g. WorkspaceMainPanel), skip inner LiveWindow. */
  embedded?: boolean;
  /** True when rendered inside a Code Workspace mixed editor group (Scheme B). */
  embeddedInWorkspace?: boolean;
  /** Hosting workspace group/view for embedded editors (routes host commands and status). */
  workspaceView?: { workspaceInstanceId: string; groupId: string; viewId: string };
  revealLocation?: Location & { seq?: number };
  onRevealApplied?: (seq: number | undefined, clamped: boolean) => void;
  onSwitchToCode?: () => void;
  switchToCodeDisabledReason?: string;
  onDelegateSplit?: (direction: WorkspaceSplitDirection) => void;
  onLocateOriginalView?: () => void;
}

/**
 * Embeddable shared document content host (Scheme B / DEC-01).
 * Renders Notepad, Markdown, TaOffice, Table, Image, or Archive content
 * (local HTML previews have a separate document surface).
 * without an outer LiveWindow wrapper.
 */
export function ViewerContent(props: ViewerShellProps) {
  return <ViewerContents {...props} active={props.active ?? true} />;
}

export function ViewerShell(props: ViewerShellProps) {
  if (props.embedded) {
    return <ViewerContents {...props} active={props.active ?? true} />;
  }
  return <LiveWindow onChildClose={props.onChildClose} title={props.viewer.path} detachHost={props.detachHost}>{(detached) =>
    <ViewerContents {...props} active={detached || (props.active ?? true)}
      visible={detached ? true : props.visible} pdfSurface={detached ? undefined : props.pdfSurface} />
  }</LiveWindow>;
}

function ViewerContents(props: ViewerShellProps) {
  const { viewer, active = true } = props;
  const key = documentPathKey(viewer.path);
  const temporary = viewer.source === "remote-temp" || viewer.source === "mail-attachment";
  useEffect(() => attachViewerHost(key, () => {
    // The offline owner survives surface changes and pending reopens. Its
    // close will release the copy if this is the last regular viewer.
    if (temporary && orderedHtmlReferences(offlineHtml.getSnapshot()).some(doc => documentPathKey(doc.path) === key)) return;
    const store = useDocumentStore.getState();
    if (store.documents[key]) store.release(viewer.path);
    else if (temporary) void viewerReleaseTemp(viewer.path).catch(() => {});
  }), [key, viewer.path, temporary]);
  const explorerHost = props.host === "explorer" ? props.host : undefined;
  if (viewer.kind === "archive" && viewer.mode !== "notepad" && viewer.mode !== "source") {
    return <Suspense fallback={<span role="status">…</span>}><ArchiveViewer key={key} {...props} host={explorerHost} /></Suspense>;
  }
  if ((viewer.kind === "document" || viewer.kind === "pdf") && viewer.mode !== "source" && viewer.mode !== "notepad") {
    return <CraftSandboxHost key={viewer.path} viewer={viewer} active={props.visible ?? active}>
      <ModuleDocumentPane host={explorerHost} pdfSurface={props.pdfSurface} workspaceTab={props.workspaceTab} workspaceId={props.workspaceId} viewer={viewer} active={active} visible={props.visible} onLocateOriginalView={props.onLocateOriginalView} />
    </CraftSandboxHost>;
  }
  if (viewer.mode !== "source" && viewer.mode !== "notepad" && isDelimitedFile(viewer.path)
    && !useDocumentStore.getState().documents[key]?.dirty && !readViewerDrafts()[key]) {
    return <DelimitedDocumentPane key={key} {...props} host={explorerHost} />;
  }
  if (viewer.source === "remote-temp" && isTauriRuntime() && /\.html?$/i.test(viewer.path)) {
    return <TemporaryHtmlSource key={viewer.path} {...props} />;
  }
  return <BuiltinViewer {...props} />;
}

/** A regular source view and the offline preview can belong to two different
 * windows. Do not start reading until this WebView has its own registration. */
function TemporaryHtmlSource(props: ViewerShellProps) {
  const t = useT();
  const path = props.viewer.path;
  const [status, setStatus] = useState<"loading" | "ready" | "failed">("loading");
  useEffect(() => {
    let current = true;
    const hold = viewerRetainTempHtml(path).then(resource => {
      if (current) setStatus("ready");
      return resource;
    }, () => {
      if (current) setStatus("failed");
    });
    return () => {
      current = false;
      void hold.then(resource => resource?.close()).catch(() => undefined);
    };
  }, [path]);
  if (status === "failed") return <p role="alert" className="fv-banner warn">{t("html.openFailed")}</p>;
  if (status === "loading") return <p role="status">{t("html.loading")}</p>;
  return <BuiltinViewer {...props} />;
}

function BuiltinViewer({
  viewer,
  active = true,
  workspaceId,
  host,
  embeddedInWorkspace,
  workspaceView,
  revealLocation,
  onRevealApplied,
  onSwitchToCode,
  switchToCodeDisabledReason,
  onDelegateSplit,
}: ViewerShellProps) {
  const label = useViewerLabels();
  const key = documentPathKey(viewer.path);
  const document = useDocumentStore((state) => state.documents[key]);
  const draftError = useDocumentStore((state) => state.draftError);
  const [error, setError] = useState<string | null>(null);
  const [compare, setCompare] = useState(false);
  const [cursor, setCursor] = useState({ line: 1, column: 1 });
  const root = useRef<HTMLElement>(null);
  const dismissRecovery = useCallback(() => useDocumentStore.getState().dismissRecoveryNotice(key), [key]);
  useEffect(() => {
    void useDocumentStore.getState().open(viewer.path, viewer.readOnlyReason);
  }, [key, viewer.path, viewer.readOnlyReason]);
  useEffect(() => {
    if (!active) return;
    const refresh = () => { void useDocumentStore.getState().checkExternal(viewer.path); };
    refresh();
    // Native host writes do not necessarily move focus or change WebView
    // visibility. Poll the active document so a dirty buffer surfaces the
    // conflict banner before the next save, including after a cold restart.
    const poll = isTauriRuntime() ? window.setInterval(refresh, 500) : undefined;
    window.addEventListener("focus", refresh);
    const visible = () => { if (globalThis.document.visibilityState === "visible") refresh(); };
    globalThis.document.addEventListener("visibilitychange", visible);
    return () => {
      if (poll !== undefined) window.clearInterval(poll);
      window.removeEventListener("focus", refresh);
      globalThis.document.removeEventListener("visibilitychange", visible);
    };
  }, [active, viewer.path]);
  const run = (action: () => Promise<unknown>) => { setError(null); void action().catch((failure) => setError(String(failure))); };
  const toLocal = async () => {
    const { selectSaveFilePath, writeStreamAbort, writeStreamAppend, writeStreamClose, writeStreamOpen } = await import("../../lib/ipc/files");
    const { viewerReadBytes } = await import("../../lib/viewer");
    const { openFile } = await import("../../lib/openFile");
    const path = await selectSaveFilePath(viewer.path.split(/[\\/]/).pop());
    if (!path) return;
    const { explorerCanonicalPath } = await import("../../lib/explorer");
    let targetKey = documentPathKey(path);
    try { targetKey = documentPathKey(await explorerCanonicalPath(path)); } catch { /* A new destination has no canonical path yet. */ }
    if (targetKey === key) throw new Error(label("另存位置必须不同于只读副本", "Save to a different path from the read-only copy"));
    const bytes = await viewerReadBytes(viewer.path);
    const handle = await writeStreamOpen(path);
    try { await writeStreamAppend(handle, new Uint8Array(bytes.bytes)); await writeStreamClose(handle); }
    catch (failure) { await writeStreamAbort(handle).catch(() => {}); throw failure; }
    await openFile({ path }, { context: "viewer-save-as", workspaceId, mode: host === "notepad" ? "notepad" : undefined, host: host === "explorer" ? host : undefined });
  };
  const showError = !document || !!document.error && !document.savedHash && !document.content;
  // AC-48: text documents, source mode and chunked large files are edited by
  // Notepad; Notepad supplies its own toolbar and status bar. Image, SVG render
  // and the Markdown live editor keep their existing viewers. Local HTML
  // previews are never instantiated here: they open in browser local tabs.
  const notepadMode = viewer.mode === "source" || viewer.mode === "notepad" || viewer.kind === "text" || !!document?.large;
  const notepad = () => document && <NotepadEditor
    document={document}
    active={active}
    host={host}
    workspaceId={workspaceId}
    embeddedInWorkspace={embeddedInWorkspace}
    workspaceView={workspaceView}
    revealLocation={revealLocation?.kind === "text" ? revealLocation : undefined}
    onRevealApplied={onRevealApplied}
    onSwitchToCode={onSwitchToCode}
    switchToCodeDisabledReason={switchToCodeDisabledReason}
    onDelegateSplit={onDelegateSplit}
    onError={setError}
    onCursorChange={setCursor}
  />;
  return <section ref={root} tabIndex={-1} className={`fv${active ? " fv-active" : ""}`} data-testid="file-viewer" data-path={viewer.path} data-kind={viewer.kind} data-active={active} data-dirty={document?.dirty ?? false} data-readonly={document?.readOnly || undefined} onKeyDown={(event) => {
      if (event.defaultPrevented || event.nativeEvent.isComposing || !active || event.altKey || event.shiftKey) return;
      const mod = getAppPlatform() === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (mod && event.key.toLowerCase() === "s") {
        event.preventDefault(); event.stopPropagation();
        if (document && !document.readOnly) run(() => useDocumentStore.getState().save(viewer.path));
      }
    }}>
    {document?.readOnlyReason && <div className="fv-banner info" data-testid="viewer-readonly"><Shield /><span>{label("只读副本", "Read-only copy")} — {document.readOnlyReason}</span><span className="fv-spacer" /><button type="button" className="fv-button outline" data-testid="viewer-save-as" onClick={() => run(toLocal)}>{label("另存为本地后编辑", "Save locally to edit")}</button></div>}
    {active && document?.restored && !isUntitledKey(key) &&
      <ToastStack key={key} testId="viewer-draft-restored" paused={false} dismiss={dismissRecovery}
        closeLabel={label("关闭提示", "Dismiss notification")}
        returnFocus={() => (root.current?.querySelector<HTMLElement>(".cm-content") ?? root.current)?.focus()}
        entries={[{ id: 1, count: 1, message: label("已恢复未保存的修改。", "Unsaved changes restored.") }]} />}
    {document?.external && <div className="fv-banner warn" data-testid="viewer-conflict"><AlertCircle /><span>{label("文件已被其他程序修改。", "This file was modified by another program.")}</span><button type="button" className="fv-button outline" data-testid="viewer-reload" onClick={() => run(() => useDocumentStore.getState().reload(viewer.path))}>{label("重新加载", "Reload")}</button><button type="button" className="fv-button outline" data-testid="viewer-compare" onClick={() => setCompare(true)}>{label("比较差异", "Compare changes")}</button><button type="button" className="fv-button" data-testid="viewer-keep" onClick={() => useDocumentStore.getState().keepMine(viewer.path)}>{label("保留我的版本", "Keep my version")}</button></div>}
    {(error || draftError || document?.error && !showError) && <div className="fv-banner warn" role="alert" data-testid="viewer-operation-error">{error || draftError || document?.error}<button type="button" className="fv-button" onClick={() => setError(null)}>×</button></div>}
    {!document || document.loading && !document.content ? <div className="fv-loading" role="status">{label("正在打开文件…", "Opening file…")}</div>
      : showError ? <div className="fv-error" data-testid="viewer-error"><AlertCircle /><h3>{label("无法打开文件", "Unable to open file")}</h3><p>{document.error}</p><div><button type="button" className="fv-button outline" data-testid="viewer-retry" onClick={() => run(() => useDocumentStore.getState().open(viewer.path, viewer.readOnlyReason))}><RefreshCw />{label("重试", "Retry")}</button><button type="button" className="fv-button" data-testid="viewer-system" onClick={() => run(() => sftpOpenPath(viewer.path))}>{label("系统应用", "System app")}</button><button type="button" className="fv-button" onClick={() => run(() => openExplorer(parentPath(viewer.path), { workspaceId }))}><FolderOpen />{label("在 Explorer 中显示", "Show in Explorer")}</button></div></div>
      : <Suspense fallback={<div className="fv-loading">{label("正在加载查看器…", "Loading viewer…")}</div>}>
        {notepadMode ? notepad()
          : viewer.kind === "image" || viewer.kind === "svg" ? <ImageViewer document={document} onError={setError} workspaceId={workspaceId} />
            : viewer.kind === "markdown" ? <MarkdownEditor workspaceId={workspaceId} document={document} active={active} revealLocation={revealLocation} onRevealApplied={onRevealApplied} onError={setError} /> : notepad()}
      </Suspense>}
    {document && !document.loading && !showError && !notepadMode && <div className="fv-status" data-testid="viewer-status"><span className={document.dirty ? "dirty" : ""}>{document.dirty ? label("● 未保存", "● Unsaved") : label("已保存", "Saved")}</span>{document.dirty && viewer.kind !== "text" && viewer.mode !== "source" && !document.large && <button type="button" className="fv-button" data-testid="viewer-save" disabled={document.readOnly || document.saving} onClick={() => run(() => useDocumentStore.getState().save(viewer.path))}><Save />{label("保存", "Save")}</button>}{(viewer.kind === "text" || viewer.mode === "source" || document.large) && <span data-testid="viewer-cursor">{label(`行 ${cursor.line}，列 ${cursor.column}`, `Ln ${cursor.line}, Col ${cursor.column}`)}</span>}<span>{document.content.length.toLocaleString()} {label("字符", "characters")}</span><span className="fv-spacer" /><span>{document.encoding} · {document.eol}</span><span>{viewer.kind}</span></div>}
    {compare && document?.external && <ViewerDiff disk={document.external.content} mine={document.content} onClose={() => setCompare(false)} />}
  </section>;
}
