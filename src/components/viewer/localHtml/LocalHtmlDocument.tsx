import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { html } from "@codemirror/lang-html";
import { Save } from "lucide-react";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { openFile } from "../../../lib/openFile";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { basename, parentPath, sftpOpenPath } from "../../../lib/sftp";
import { isTauriRuntime } from "../../../lib/runtime";
import { useDocumentStore } from "../../../stores/documentStore";
import { registerZoomTarget } from "../../../lib/pageZoom";
import { useT } from "../../../lib/i18n";
import { EditorSurface } from "../EditorSurface";
import {
  browserPreviewSession, entryPreviewRoute, htmlFileAddress, localPreviewHref,
  previewRoute, previewRouteUrl, pruneHtmlHistory, pushHtmlHistory, readHtmlBridgeMessage, validatePreviewSession,
  type LocalHtmlHistory, type LocalHtmlSession,
} from "../../../lib/openFile/localHtmlBridge";
import { LocalHtmlConsole } from "./LocalHtmlConsole";
import { LocalHtmlExternalLinkDialog } from "./LocalHtmlExternalLinkDialog";
import { LocalHtmlStage } from "./LocalHtmlStage";
import { LocalHtmlToolbar } from "./LocalHtmlToolbar";
import {
  clearLocalHtmlConsole, HTML_CONSOLE_LIMIT, HTML_ZOOM_VALUES, loadLocalHtmlUiState,
  saveLocalHtmlUiState,
  type LocalHtmlConsoleEntry,
} from "../../../lib/openFile/localHtmlTransferState";
import { useLocalHtmlActions } from "./useLocalHtmlActions";
import { useLocalHtmlConsent, type LocalHtmlLinkProvider } from "./useLocalHtmlConsent";
import "./localHtml.css";

const HTML_EXTENSIONS = [html()];
const FRAME_TIMEOUT_MS = 15000;

export interface LocalHtmlControlState {
  busy: boolean;
  loading: boolean;
  clearConsole(): void;
  runAction: ReturnType<typeof useLocalHtmlActions>["runAction"];
}

interface LocalHtmlDocumentProps {
  id: string;
  generation: number;
  path: string;
  source: string;
  active: boolean;
  readOnlyReason?: string;
  allowScripts: boolean;
  preview?: LocalHtmlSession;
  transferLocked?: boolean;
  loadError?: string;
  invalidSession?: string;
  rootIdentity?: string;
  links: LocalHtmlLinkProvider;
  reload(): Promise<unknown>;
  describeFailure(error: unknown): { message: string; retryable: boolean };
  listenSave?: (listener: () => void) => () => void;
  renderAccess?: (state: LocalHtmlControlState) => ReactNode;
}

/** The parent owns the native lease and lifetime. A document can display
 * only its validated frame and local editor. Additional legacy controls
 * stay in their caller and are absent from standalone offline previews.
 */
export function LocalHtmlDocument({
  id, generation, path, source, active, readOnlyReason, allowScripts, preview,
  transferLocked = false, loadError, invalidSession, rootIdentity, links,
  reload, describeFailure, listenSave, renderAccess,
}: LocalHtmlDocumentProps) {
  const t = useT();
  const docKey = documentPathKey(path);
  const session = useMemo<LocalHtmlSession | undefined>(() => {
    if (!preview?.url || !preview?.token) return undefined;
    const candidate = { url: preview.url, token: preview.token };
    try { validatePreviewSession(candidate); return candidate; }
    catch { return undefined; }
  }, [preview?.url, preview?.token]);
  const sessionError = preview && !session ? (invalidSession ?? t("html.loadFailed")) : "";
  const tokenKey = session ? `${session.url}|${session.token}` : "";
  const readOnly = Boolean(readOnlyReason);
  const associated = source === "local" || source === "workspace";

  const [ui, setUi] = useState(() => loadLocalHtmlUiState(id));
  const { device, zoom, split, showConsole, consoleEntries, history } = ui;
  useEffect(() => { saveLocalHtmlUiState(id, ui); }, [id, ui]);

  const document = useDocumentStore((state) => state.documents[docKey]);
  const [frameLoading, setFrameLoading] = useState(true);
  const [frameError, setFrameError] = useState("");
  const [pageVisible, setPageVisible] = useState(true);
  const [stageWidth, setStageWidth] = useState(0);
  const previewRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const consoleId = useRef(0);
  const visible = active && pageVisible;
  const actionOwner = useMemo(() => ({
    documentKey: docKey, session: tokenKey, generation,
    readOnlyReason, available: visible && !transferLocked,
  }), [docKey, tokenKey, generation, readOnlyReason, visible, transferLocked]);
  const { action, actionError, runAction } = useLocalHtmlActions(actionOwner);
  const initialRoute = session ? entryPreviewRoute(session) : "";
  const currentRoute = history.entries[history.index] ?? initialRoute;
  const src = useMemo(() => {
    if (!session) return undefined;
    return previewRouteUrl(currentRoute, session) ?? session.url;
  }, [session, currentRoute]);
  const { dialog, propose, close, confirm } = useLocalHtmlConsent(id, session?.token, src, visible && !transferLocked, links);
  const address = htmlFileAddress(path, currentRoute, initialRoute);
  const isEntryRoute = currentRoute === initialRoute;
  const loading = !session || action === "reload" || action === "network";
  const stageError = sessionError || loadError || (actionError && !session ? actionError.message : "");

  useEffect(() => {
    if (!transferLocked || readOnly) return undefined;
    return useDocumentStore.getState().holdEditor(path);
  }, [path, readOnly, transferLocked]);

  // Source document: restores drafts and preserves the dirty marker.
  useEffect(() => {
    if (!active) return;
    void useDocumentStore.getState().open(path, readOnlyReason);
    const refresh = () => { if (useDocumentStore.getState().documents[docKey]?.dirty) void useDocumentStore.getState().checkExternal(path); };
    refresh();
    const poll = isTauriRuntime() ? window.setInterval(refresh, 500) : undefined;
    window.addEventListener("focus", refresh);
    const onVisibility = () => { if (globalThis.document.visibilityState === "visible") refresh(); };
    globalThis.document.addEventListener("visibilitychange", onVisibility);
    return () => {
      if (poll !== undefined) window.clearInterval(poll);
      window.removeEventListener("focus", refresh);
      globalThis.document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [active, path, readOnlyReason, docKey]);

  useEffect(() => {
    const onVisibility = () => setPageVisible(globalThis.document.visibilityState !== "hidden");
    onVisibility();
    globalThis.document.addEventListener("visibilitychange", onVisibility);
    return () => globalThis.document.removeEventListener("visibilitychange", onVisibility);
  }, []);

  useEffect(() => {
    const element = stageRef.current;
    if (!element) return;
    const measure = () => setStageWidth(element.clientWidth);
    measure();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    observer?.observe(element);
    window.addEventListener("resize", measure);
    return () => { observer?.disconnect(); window.removeEventListener("resize", measure); };
  }, [split, active]);

  const lastRoot = useRef(rootIdentity);
  // New token/url: rebuild the iframe, clear transient console and error
  // state and keep only approved routes that remain valid in the new session.
  useEffect(() => {
    const rootChanged = lastRoot.current !== rootIdentity;
    lastRoot.current = rootIdentity;
    setFrameLoading(true);
    setFrameError("");
    setUi((current) => {
      const tokenChanged = current.lastToken !== tokenKey;
      const next = {
        ...current,
        lastToken: tokenKey,
        consoleEntries: tokenChanged && !rootChanged ? [] as LocalHtmlConsoleEntry[] : current.consoleEntries,
      };
      if (!session) return next;
      if (rootChanged) return { ...next, history: { entries: [entryPreviewRoute(session)], index: 0 } };
      let nextHistory: LocalHtmlHistory = pruneHtmlHistory(current.history, session);
      const activeRoute = current.history.entries[current.history.index] ?? "";
      // A stale route (file removed from the grant root, token rotated) falls
      // back to the entry file instead of rendering an arbitrary earlier page.
      if (!nextHistory.entries.length || (activeRoute !== "" && !nextHistory.entries.includes(activeRoute))) {
        nextHistory = { entries: [entryPreviewRoute(session)], index: 0 };
      }
      return { ...next, history: nextHistory };
    });
  }, [tokenKey, session, rootIdentity, setUi]);

  useEffect(() => {
    if (!src) return;
    setFrameLoading(true);
    setFrameError("");
  }, [src]);

  useEffect(() => {
    if (!src || !visible || !frameLoading) return;
    const timer = window.setTimeout(() => {
      setFrameLoading(false);
      setFrameError(t("html.loadingTimeout"));
    }, FRAME_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [src, visible, frameLoading, t]);

  const appendConsole = useCallback((level: LocalHtmlConsoleEntry["level"], message: string) => {
    setUi((current) => ({
      ...current,
      consoleEntries: [...current.consoleEntries, { id: ++consoleId.current, level, message }].slice(-HTML_CONSOLE_LIMIT),
    }));
  }, [setUi]);

  useLayoutEffect(() => {
    if (!session) return;
    // Subscribe in the iframe mount commit, before its first bridge message
    // can arrive: passive effects may run after a fast local page loads.
    setUi((current) => (current.history.entries.length ? current : { ...current, history: { entries: [entryPreviewRoute(session)], index: 0 } }));
    const receive = (event: MessageEvent) => {
      const message = readHtmlBridgeMessage(event, iframeRef.current?.contentWindow ?? null, session);
      if (!message) return;
      // A token-authenticated bridge message proves the document committed,
      // covering custom URL schemes where WKWebView skips the load event.
      setFrameLoading(false);
      setFrameError("");
      if (message.kind === "navigate" && message.href) {
        const href = localPreviewHref(message.href, session, src);
        const route = href ? previewRoute(href, session) : null;
        if (typeof route === "string") {
          setUi((current) => ({ ...current, history: pushHtmlHistory(current.history, route) }));
          appendConsole("log", t("html.navigated", { route }));
        } else if (browserPreviewSession(session)) {
          appendConsole("warn", t("html.localNavigationUnsupported"));
        } else {
          appendConsole("blocked", `${t("html.blockedLink")} — ${message.href}`);
        }
      } else if (message.kind === "external" && message.href) {
        if (!propose(message.href)) {
          appendConsole("blocked", `${t("html.blockedLink")} — ${message.href}`);
        }
      } else if (message.kind === "console" || message.kind === "blocked") {
        const text = message.message || message.href;
        if (!text) return;
        appendConsole(
          message.kind === "blocked" ? "blocked" : message.level ?? "log",
          message.kind === "blocked" && message.message && message.href ? `${message.message} — ${message.href}` : text,
        );
      }
    };
    window.addEventListener("message", receive);
    return () => window.removeEventListener("message", receive);
  }, [session, src, setUi, appendConsole, propose, t]);

  const clearConsole = useCallback(() => {
    clearLocalHtmlConsole(id);
    setUi(current => ({ ...current, consoleEntries: [] }));
  }, [id]);

  const reloadPreview = useCallback(() => {
    if (action !== "idle") return;
    void runAction("reload", async () => {
      clearConsole();
      await reload();
    }, cause => {
      const error = describeFailure(cause);
      return { message: [t("html.reloadFailed"), error.message].join(" "), retryable: error.retryable };
    });
  }, [action, clearConsole, describeFailure, reload, runAction, t]);

  const saveAndReload = useCallback(() => {
    if (readOnly || !active || transferLocked) return;
    void runAction("save", async (current) => {
      const store = useDocumentStore.getState();
      if (!store.documents[docKey]) await store.open(path, readOnlyReason);
      if (!current()) return;
      await useDocumentStore.getState().save(path);
      if (!current()) return;
      clearLocalHtmlConsole(id);
      // The editor saves the entry document, even from a linked subpage.
      setUi((state) => ({ ...state, consoleEntries: [], history: { entries: [initialRoute], index: 0 } }));
      await reload();
    }, (cause) => ({
      message: `${t("html.sourceSaveFailed")} ${cause instanceof Error ? cause.message : String(cause)}`,
      retryable: true,
    }));
  }, [active, docKey, initialRoute, setUi, path, readOnly, readOnlyReason, reload, runAction, t, id, transferLocked]);

  const openWorkspace = useCallback(() => {
    if (readOnly || action !== "idle") return;
    void runAction("workspace", () => openFile({ path }, { context: "viewer", mode: "workspace" }), (cause) => ({
      message: cause instanceof Error ? cause.message : String(cause), retryable: true,
    }));
  }, [action, path, readOnly, runAction]);

  const openSystem = useCallback(() => {
    if (action !== "idle") return;
    void runAction("system", () => sftpOpenPath(path), (cause) => ({
      message: cause instanceof Error ? cause.message : String(cause), retryable: true,
    }));
  }, [action, path, runAction]);

  useEffect(() => {
    if (!active || readOnly || !split || transferLocked) return;
    return listenSave?.(saveAndReload);
  }, [active, listenSave, readOnly, saveAndReload, split, transferLocked]);

  const moveHistory = (delta: number) => {
    setUi((current) => ({ ...current, history: { ...current.history, index: Math.max(0, Math.min(current.history.entries.length - 1, current.history.index + delta)) } }));
  };
  const returnToEntry = () => {
    setUi((current) => ({ ...current, history: { entries: [initialRoute], index: 0 } }));
  };
  const changeZoom = useCallback((direction: number) => {
    setUi((current) => {
      const index = HTML_ZOOM_VALUES.indexOf(current.zoom as (typeof HTML_ZOOM_VALUES)[number]);
      const next = HTML_ZOOM_VALUES[Math.max(0, Math.min(HTML_ZOOM_VALUES.length - 1, (index < 0 ? HTML_ZOOM_VALUES.indexOf(100) : index) + direction))];
      return { ...current, zoom: next };
    });
  }, []);
  useEffect(() => {
    if (!visible || transferLocked || renderAccess) return;
    return registerZoomTarget({
      element: () => previewRef.current,
      pageKeyboard: true,
      change(action) {
        if (action === "reset") setUi(current => ({ ...current, zoom: 100 }));
        else changeZoom(action === "in" ? 1 : -1);
      },
    });
  }, [visible, transferLocked, renderAccess, changeZoom]);

  const keyboard = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.ctrlKey || event.metaKey || event.altKey ||
      (event.target as HTMLElement).closest("input,textarea,select,[contenteditable=true],.cm-editor")) return;
    if (["+", "="].includes(event.key)) { event.preventDefault(); changeZoom(1); }
    else if (event.key === "-") { event.preventDefault(); changeZoom(-1); }
    else if (event.key === "0") { event.preventDefault(); setUi((current) => ({ ...current, zoom: 100 })); }
  };
  const onRootKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    const mod = event.ctrlKey || event.metaKey;
    if (mod && !event.altKey && event.key.toLowerCase() === "s") {
      if (!readOnly && split && active) { event.preventDefault(); event.stopPropagation(); void saveAndReload(); }
      return;
    }
    keyboard(event);
  };

  const documentDirty = Boolean(document?.dirty);
  const documentConflict = Boolean(document?.external);

  return (
    <div
      ref={previewRef}
      className="fv html-preview"
      data-testid="html-preview"
      data-loaded={!!src && !loading && !frameLoading && !stageError && !frameError}
      data-active={active}
      data-local-path={path}
      data-local-source={source}
      onKeyDown={onRootKeyDown}
    >
      <LocalHtmlToolbar
        path={path}
        address={address}
        source={source}
        readOnlyReason={readOnlyReason}
        canBack={history.index > 0}
        canForward={history.index < history.entries.length - 1}
        loading={loading}
        busy={action !== "idle"}
        device={device}
        zoom={zoom}
        split={split}
        showConsole={showConsole}
        entryRoute={initialRoute}
        isEntryRoute={isEntryRoute}
        onBack={() => moveHistory(-1)}
        onForward={() => moveHistory(1)}
        onReload={reloadPreview}
        onReturnEntry={returnToEntry}
        onDevice={(next) => setUi((current) => ({ ...current, device: next }))}
        onZoom={(next) => setUi((current) => ({ ...current, zoom: next }))}
        onSplit={(next) => setUi((current) => ({ ...current, split: next }))}
        onToggleConsole={() => setUi((current) => ({ ...current, showConsole: !current.showConsole }))}
        onSystemOpen={openSystem}
        onWorkspaceOpen={openWorkspace}
      />
      {renderAccess ? renderAccess({ busy: action !== "idle", loading, clearConsole, runAction }) : (
        <div className="fv-banner html-network-banner" data-testid="html-network-banner" role="status">
          <span data-testid="html-read-access" data-scope={associated ? "associated" : "single"}>
            {t(associated ? "html.readAssociated" : "html.readSingle")}
          </span>
          <span>{t("html.networkBlocked")}</span>
          <span className="html-script-policy">{allowScripts ? t("html.scriptsOn") : t("html.scriptsOff")}</span>
        </div>
      )}
      {actionError && (
        <div className="html-network-error" role="alert" data-testid="html-action-error">
          <span>{actionError.message}</span>
          <span className="fv-spacer" />
          {actionError.retry && <button type="button" className="fv-button" data-testid="html-action-retry" disabled={action !== "idle"} onClick={actionError.retry}>{t("html.retry")}</button>}
        </div>
      )}
      {(documentDirty || readOnly) && (
        <div className={`fv-banner html-dirty-banner${documentConflict ? " warn" : ""}`} data-testid="html-dirty-banner">
          {readOnly && <span data-testid="html-readonly-reason">{t("html.readOnlyReason", { reason: readOnlyReason ?? "" })}</span>}
          {documentDirty && <span>{documentConflict ? t("html.sourceConflictBody") : t("html.dirtyBanner")}</span>}
          <span className="fv-spacer" />
          {documentConflict && <>
            <button type="button" className="fv-button" data-testid="html-conflict-reload" onClick={() => void useDocumentStore.getState().reload(path)}>{t("html.sourceConflictReload")}</button>
            <button type="button" className="fv-button" data-testid="html-conflict-keep" onClick={() => useDocumentStore.getState().keepMine(path)}>{t("html.sourceConflictKeep")}</button>
          </>}
          {(documentDirty || readOnly) && <button type="button" className="fv-button" data-testid="html-save-refresh" disabled={action !== "idle" || readOnly || Boolean(document?.readOnly)} onClick={() => void saveAndReload()}><Save />{t("html.saveAndRefresh")}</button>}
        </div>
      )}
      <div className="html-body">
        <div className="html-source" data-testid="html-source" hidden={!split}>
          <div className="html-source-label" title={path}>{basename(path)}</div>
          {readOnly && <div className="html-source-readonly" data-testid="html-source-readonly">{t("html.readOnlyReason", { reason: readOnlyReason ?? "" })}</div>}
          {document
            ? (
              <EditorSurface
                document={(readOnly || transferLocked) && !document.readOnly ? { ...document, readOnly: true } : document}
                extensions={HTML_EXTENSIONS}
                onSave={saveAndReload}
              />
            )
            : <div className="html-source-readonly" role="status">{t("html.loading")}</div>}
        </div>
        <LocalHtmlStage
          sessionToken={session?.token}
          src={src}
          device={device}
          zoom={zoom}
          stageWidth={stageWidth}
          stageRef={stageRef}
          iframeRef={iframeRef}
          loading={loading}
          frameLoading={frameLoading}
          error={stageError}
          frameError={frameError}
          onLoad={() => { setFrameLoading(false); setFrameError(""); }}
          onFrameError={() => { setFrameLoading(false); setFrameError(t("html.loadFailed")); }}
          onRetry={reloadPreview}
          onSystemOpen={openSystem}
          onShowInExplorer={() => { void openExplorer(parentPath(path)).catch(() => undefined); }}
        />
      </div>
      {showConsole && (
        <LocalHtmlConsole
          entries={consoleEntries}
          onClear={clearConsole}
          onClose={() => setUi((current) => ({ ...current, showConsole: false }))}
        />
      )}
      {dialog && visible && (
        <LocalHtmlExternalLinkDialog
          href={dialog.href}
          defaultTarget={dialog.defaultTarget}
          allowInternal={links.allowInternal}
          busy={dialog.busy}
          error={dialog.error}
          retryable={dialog.retryable}
          onCancel={close}
          onConfirm={(target) => void confirm(target)}
          onRetry={() => void confirm(dialog.target ?? dialog.defaultTarget)}
        />
      )}
    </div>
  );
}
