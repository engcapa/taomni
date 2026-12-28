import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { html } from "@codemirror/lang-html";
import { Save } from "lucide-react";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { openFile } from "../../../lib/openFile";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { basename, parentPath, sftpOpenPath } from "../../../lib/sftp";
import { isTauriRuntime } from "../../../lib/runtime";
import {
  browserErrorMessage, browserPreferencesRead, toBrowserError, type BrowserTab,
} from "../../../lib/ipc/browser";
import { applyBrowserAction, useBrowserStore } from "../../../stores/browserStore";
import { useDocumentStore } from "../../../stores/documentStore";
import { useT } from "../../../lib/i18n";
import { openWebLink, getDefaultLinkTarget, refreshDefaultLinkTarget } from "../../../lib/browser/openWebLink";
import { localHtmlErrorDetail } from "../../../lib/browser/openLocalHtml";
import { consumeLocalHtmlTransferRetention } from "../../../lib/openFile/localHtmlTransferState";
import { EditorSurface } from "../../viewer/EditorSurface";
import { onBrowserUiEvent } from "../browserCommands";
import {
  browserPreviewSession, entryPreviewRoute, externalPreviewHref, htmlFileAddress, localPreviewHref,
  previewRoute, previewRouteUrl, pruneHtmlHistory, pushHtmlHistory, readHtmlBridgeMessage, validatePreviewSession,
  type LocalHtmlHistory, type LocalHtmlSession,
} from "../../../lib/openFile/localHtmlBridge";
import { LocalHtmlConsole } from "./LocalHtmlConsole";
import { LocalHtmlExternalLinkDialog } from "./LocalHtmlExternalLinkDialog";
import { LocalHtmlNeedsOpen } from "./LocalHtmlNeedsOpen";
import {LocalNetworkAccess} from "./LocalNetworkAccess";
import {LocalProjectAccess} from "./LocalProjectAccess";
import { LocalHtmlStage } from "./LocalHtmlStage";
import { LocalHtmlToolbar } from "./LocalHtmlToolbar";
import {
  clearLocalHtmlConsole, HTML_CONSOLE_LIMIT, HTML_ZOOM_VALUES, loadLocalHtmlUiState, resetLocalHtmlTabUiState,
  saveLocalHtmlUiState,
  type LocalHtmlConsoleEntry,
} from "./localHtmlTabState";
import "./localHtml.css";

const HTML_EXTENSIONS = [html()];
const FRAME_TIMEOUT_MS = 15000;
const EXTERNAL_COOLDOWN_MS = 1000;

export interface LocalHtmlPaneProps {
  tab: BrowserTab;
  active: boolean;
}

/**
 * Browser local HTML tab. Restored/transferred tabs without an active preview
 * show an explicit reopen card; opening, saving, networking and external links
 * are all parent-window decisions and never inherited from the page.
 */
export function LocalHtmlPane({ tab, active }: LocalHtmlPaneProps) {
  const local = tab.local;
  if (!local || local.needsOpen) return <LocalHtmlNeedsOpen tab={tab} active={active} />;
  return <LocalHtmlContent key={tab.id} tab={tab} active={active} />;
}

type ActionKind = "reload" | "network" | "save" | "workspace" | "system";

function LocalHtmlContent({ tab, active }: LocalHtmlPaneProps) {
  const t = useT();
  const local = tab.local!;
  const path = local.path;
  const docKey = documentPathKey(path);
  const source = local.source ?? "local";
  const readOnlyReason = local.readOnlyReason;
  const temporary = source === "remote-temp" || source === "mail-attachment";
  const preview = local.preview;
  const [sessionError, setSessionError] = useState("");
  const session = useMemo<LocalHtmlSession | undefined>(() => {
    if (!preview?.url || !preview?.token) return undefined;
    const candidate = { url: preview.url, token: preview.token };
    try { validatePreviewSession(candidate); return candidate; }
    catch { return undefined; }
  }, [preview?.url, preview?.token]);
  useEffect(() => {
    if (preview && !session) setSessionError(localHtmlErrorDetail("INVALID_URL").detail);
    else setSessionError("");
  }, [preview, session]);
  const tokenKey = session ? `${session.url}|${session.token}` : "";
  const allowNetwork = preview?.allowNetwork ?? local.allowNetwork;
  const proxyMode = preview?.proxyMode ?? local.proxyMode ?? "app";
  const allowScripts = local.allowScripts;
  const readOnly = Boolean(readOnlyReason);

  const [ui, setUi] = useState(() => loadLocalHtmlUiState(tab.id));
  const { device, zoom, split, showConsole, consoleEntries, history } = ui;
  useEffect(() => { saveLocalHtmlUiState(tab.id, ui); }, [tab.id, ui]);
  const patchUi = useCallback((updater: (current: typeof ui) => typeof ui) => setUi(updater), [ui]); // eslint-disable-line react-hooks/exhaustive-deps
  const uiRef = useRef(ui);
  uiRef.current = ui;

  const document = useDocumentStore((state) => state.documents[docKey]);
  const [action, setAction] = useState<ActionKind | "idle">("idle");
  const [actionError, setActionError] = useState<{ message: string; retry?: () => void } | null>(null);
  const [frameLoading, setFrameLoading] = useState(true);
  const [frameError, setFrameError] = useState("");
  const [pageVisible, setPageVisible] = useState(true);
  const [networkPolicy, setNetworkPolicy] = useState<"block" | "ask" | null>(null);
  const [stageWidth, setStageWidth] = useState(0);
  const [externalLink, setExternalLink] = useState<{ href: string; token: string; id: number }>();
  const [externalBusy, setExternalBusy] = useState(false);
  const [externalError, setExternalError] = useState<string>();
  const [externalRetryable, setExternalRetryable] = useState(true);
  const [transferLocked, setTransferLocked] = useState(false);
  const stageRef = useRef<HTMLDivElement>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const consoleId = useRef(0);
  const externalId = useRef(0);
  const pendingExternal = useRef<{ href: string; token: string; id: number } | undefined>(undefined);
  const externalCooldownUntil = useRef(0);
  const lastExternalTarget = useRef<"internal" | "system">("internal");
  const visible = active && pageVisible;
  const visibleRef = useRef(visible);
  visibleRef.current = visible;
  const [dialogDefault, setDialogDefault] = useState<"internal" | "system">("internal");
  const initialRoute = session ? entryPreviewRoute(session) : "";
  const currentRoute = history.entries[history.index] ?? initialRoute;
  const src = useMemo(() => {
    if (!session) return undefined;
    return previewRouteUrl(currentRoute, session) ?? session.url;
  }, [session, currentRoute]);
  const address = htmlFileAddress(path, currentRoute, initialRoute);
  const isEntryRoute = currentRoute === initialRoute || (initialRoute === "" && currentRoute === "");
  const loading = !session || action === "reload" || action === "network";
  const localError = sessionError || (tab.phase === "failed" && tab.error && !preview ? localHtmlErrorDetail(tab.error).detail : "");
  const stageError = localError || (actionError && !session ? actionError.message : "");

  // R05: block source edits while a transfer containing this tab is in flight.
  useEffect(() => {
    const sync = () => setTransferLocked(Boolean(useBrowserStore.getState().transfer?.tabIds.includes(tab.id)));
    sync();
    return useBrowserStore.subscribe(sync);
  }, [tab.id]);
  useEffect(() => {
    if (!transferLocked || readOnly) return undefined;
    useDocumentStore.getState().setEditorReadOnly?.(path, true);
    return () => {
      useDocumentStore.getState().setEditorReadOnly?.(path, false);
    };
  }, [path, readOnly, transferLocked]);

  // Per-tab source document: restores drafts and preserves the dirty marker.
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

  // Release the in-memory draft (and a temporary copy) only once the live
  // snapshot proves this tab is really gone. Unmounting because the surface
  // left browser mode, a window merge or a transfer keeps tabs alive in Core,
  // so drafts, view state and temporary copies must survive for the next owner.
  const hosts = useRef(new Map<string, number>());
  useEffect(() => {
    const counts = hosts.current;
    counts.set(docKey, (counts.get(docKey) ?? 0) + 1);
    return () => {
      counts.set(docKey, (counts.get(docKey) ?? 1) - 1);
      queueMicrotask(() => {
        if (counts.get(docKey) !== 0) return;
        counts.delete(docKey);
        const state = useBrowserStore.getState() as {
          status?: string;
          snapshot?: { group: { tabs: { id: string; kind?: string; local?: { path?: string } }[] } } | null;
        };
        if (!state.snapshot || (typeof state.status === "string" && state.status !== "ready")) return;
        const tabs = state.snapshot.group.tabs;
        if (tabs.some((item) => item.id === tab.id)) return;
        const stillReferenced = tabs.some((item) =>
          item.kind === "local" && !!item.local?.path && documentPathKey(item.local.path) === docKey);
        if (stillReferenced) return;
        // Closing the tab drops its transient console/history/device state.
        resetLocalHtmlTabUiState(tab.id);
        const transferred = consumeLocalHtmlTransferRetention(tab.id, path);
        // A transferred read-only/temporary tab keeps its source copy for the
        // target window; only the last owner releases it.
        if (transferred && (temporary || readOnly)) return;
        const store = useDocumentStore.getState();
        if (store.documents[docKey]) store.release(path);
        else if (temporary) void import("../../../lib/viewer").then((mod) => mod.viewerReleaseTemp(path)).catch(() => undefined);
      });
    };
  }, [docKey, path, readOnly, tab.id, temporary]);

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

  useEffect(() => { void refreshDefaultLinkTarget().catch(() => undefined); }, []);
  useEffect(() => {
    const onPolicy = () => { setNetworkPolicy(null); };
    window.addEventListener("taomni:browser-preferences-changed", onPolicy);
    return () => window.removeEventListener("taomni:browser-preferences-changed", onPolicy);
  }, []);

  const lastProject=useRef(preview?.project?.id);
  // New token/url: rebuild the iframe, clear transient console/network error
  // state and keep only approved routes that remain valid in the new session.
  useEffect(() => {
    const projectChanged=lastProject.current!==preview?.project?.id;
    lastProject.current=preview?.project?.id;
    setFrameLoading(true);
    setFrameError("");
    setSessionError("");
    setActionError(null);
    setExternalLink(undefined);
    pendingExternal.current = undefined;
    patchUi((current) => {
      const tokenChanged = current.lastToken !== tokenKey;
      const next = {
        ...current,
        lastToken: tokenKey,
        consoleEntries: tokenChanged && !projectChanged ? [] as LocalHtmlConsoleEntry[] : current.consoleEntries,
      };
      if (!session) return next;
      if(projectChanged)return {...next,history:{entries:[entryPreviewRoute(session)],index:0}};
      let nextHistory: LocalHtmlHistory = pruneHtmlHistory(current.history, session);
      const activeRoute = current.history.entries[current.history.index] ?? "";
      // A stale route (file removed from the grant root, token rotated) falls
      // back to the entry file instead of rendering an arbitrary earlier page.
      if (!nextHistory.entries.length || (activeRoute !== "" && !nextHistory.entries.includes(activeRoute))) {
        nextHistory = { entries: [entryPreviewRoute(session)], index: 0 };
      }
      return { ...next, history: nextHistory };
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tokenKey]);

  useEffect(() => {
    if (!src) return;
    setFrameLoading(true);
    setFrameError("");
  }, [src]);

  // Visible external prompts gate on the current tab/window; hiding cancels.
  useEffect(() => {
    if (visible && pendingExternal.current?.token === session?.token) return;
    if (pendingExternal.current) externalCooldownUntil.current = Date.now() + EXTERNAL_COOLDOWN_MS;
    pendingExternal.current = undefined;
    setExternalLink(undefined);
    setExternalBusy(false);
    setExternalError(undefined);
  }, [visible, session?.token]);

  useEffect(() => {
    if (!src || !visible || !frameLoading) return;
    const timer = window.setTimeout(() => {
      setFrameLoading(false);
      setFrameError(t("html.loadingTimeout"));
    }, FRAME_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [src, visible, frameLoading, t]);

  const appendConsole = useCallback((level: LocalHtmlConsoleEntry["level"], message: string) => {
    patchUi((current) => ({
      ...current,
      consoleEntries: [...current.consoleEntries, { id: ++consoleId.current, level, message }].slice(-HTML_CONSOLE_LIMIT),
    }));
  }, [patchUi]);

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
          patchUi((current) => ({ ...current, history: pushHtmlHistory(current.history, route) }));
          appendConsole("log", t("html.navigated", { route }));
        } else if (browserPreviewSession(session)) {
          appendConsole("warn", t("html.localNavigationUnsupported"));
        } else {
          appendConsole("blocked", `${t("html.blockedLink")} — ${message.href}`);
        }
      } else if (message.kind === "external" && message.href) {
        const href = externalPreviewHref(message.href);
        // Source + token identify the frame, not a genuine click: author scripts
        // know both. Hold one request synchronously and require parent consent.
        if (href && visibleRef.current && !pendingExternal.current && Date.now() >= externalCooldownUntil.current) {
          const request = { href, token: session.token, id: ++externalId.current };
          pendingExternal.current = request;
          setDialogDefault(getDefaultLinkTarget());
          setExternalError(undefined);
          setExternalBusy(false);
          setExternalLink(request);
        } else if (!href) {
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
  }, [session, src, patchUi, appendConsole, t]);

  const closeExternal = useCallback(() => {
    pendingExternal.current = undefined;
    externalCooldownUntil.current = Date.now() + EXTERNAL_COOLDOWN_MS;
    setExternalLink(undefined);
    setExternalBusy(false);
    setExternalError(undefined);
  }, []);

  const confirmExternal = useCallback(async (target: "internal" | "system") => {
    const request = pendingExternal.current;
    if (!request || externalBusy) return;
    if (!visibleRef.current || request.token !== session?.token) { closeExternal(); return; }
    lastExternalTarget.current = target;
    setExternalBusy(true);
    setExternalError(undefined);
    try {
      const result = await openWebLink({ href: request.href, source: "browser-local", target, requestId: `local-html-${tab.id}-${request.id}` });
      if (result.ok) { closeExternal(); return; }
      if (!result.deduplicated) {
        setExternalError(result.error);
        setExternalRetryable(result.retryable);
      }
    } catch (cause) {
      setExternalError(cause instanceof Error ? cause.message : String(cause));
      setExternalRetryable(true);
    } finally {
      setExternalBusy(false);
    }
  }, [closeExternal, externalBusy, session?.token, tab.id]);

  const runAction = useCallback(async (kind: ActionKind, action: () => Promise<unknown>, failure: (cause: unknown) => { message: string; retryable: boolean }) => {
    if (action !== undefined && kind !== "reload") { /* no-op guard */ }
    setAction(kind);
    setActionError(null);
    try {
      await action();
    } catch (cause) {
      const info = failure(cause);
      setActionError({ message: info.message, retry: () => void runAction(kind, action, failure) });
    } finally {
      setAction("idle");
    }
  }, []);

  const reloadPreview = useCallback(() => {
    if (action !== "idle") return;
    clearLocalHtmlConsole(tab.id);
    patchUi((current) => ({ ...current, consoleEntries: [] }));
    void runAction("reload", async () => {
      await applyBrowserAction({ type: "local.reload", tabId: tab.id });
    }, (cause) => {
      const error = toBrowserError(cause);
      return { message: `${t("html.reloadFailed")} ${browserErrorMessage(error)}`, retryable: error.retryable };
    });
  }, [action, patchUi, runAction, t, tab.id]);

  const networkErrorMessage = useCallback((cause: unknown): string => {
    const error = toBrowserError(cause);
    const detail = browserErrorMessage(error);
    if (error.code === "PROXY_FAILED") return `${t("html.proxyFailed")}${detail && detail !== error.code ? ` (${detail})` : ""}`;
    if (error.code === "POLICY_DENIED") return `${t("html.networkDenied")}${detail && detail !== error.code ? ` (${detail})` : ""}`;
    return detail && detail !== error.code ? detail : t("html.errorGeneric");
  }, [t]);

  const ensurePolicy = useCallback(async (): Promise<"block" | "ask"> => {
    if (networkPolicy) return networkPolicy;
    try {
      const preferences = await browserPreferencesRead();
      const policy = preferences.localHtml.networkPolicy === "ask" ? "ask" : "block";
      setNetworkPolicy(policy);
      return policy;
    } catch {
      // Never silently allow when the policy cannot be read: require confirmation.
      return "ask";
    }
  }, [networkPolicy]);

  const changeNetwork = useCallback(async (allow: boolean) => {
    if (action !== "idle") return;
    if (allow) {
      const policy = await ensurePolicy();
      if (policy === "ask" && !await confirmAppDialog({ danger: true, message: t("html.networkAllowConfirm") })) return;
    }
    clearLocalHtmlConsole(tab.id);
    patchUi((current) => ({ ...current, consoleEntries: [] }));
    await runAction("network", async () => {
      await applyBrowserAction({ type: "local.network", tabId: tab.id, allow });
    }, (cause) => ({ message: networkErrorMessage(cause), retryable: toBrowserError(cause).retryable }));
  }, [action, ensurePolicy, networkErrorMessage, patchUi, runAction, t, tab.id]);

  const saveAndReload = useCallback(async () => {
    if (action !== "idle" || readOnly) return;
    setAction("save");
    setActionError(null);
    try {
      const store = useDocumentStore.getState();
      if (!store.documents[docKey]) await store.open(path, readOnlyReason);
      await useDocumentStore.getState().save(path);
      clearLocalHtmlConsole(tab.id);
      patchUi((current) => ({ ...current, consoleEntries: [] }));
      // The source pane always belongs to the entry document: after a
      // successful save the preview returns to the entry file.
      patchUi((current) => ({ ...current, history: { entries: [initialRoute], index: 0 } }));
      await applyBrowserAction({ type: "local.reload", tabId: tab.id });
    } catch (cause) {
      const detail = cause instanceof Error ? cause.message : String(cause);
      setActionError({ message: `${t("html.sourceSaveFailed")} ${detail}`, retry: () => void saveAndReload() });
    } finally {
      setAction("idle");
    }
  }, [action, docKey, initialRoute, patchUi, path, readOnly, readOnlyReason, t, tab.id]);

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

  useEffect(() => onBrowserUiEvent((event) => {
    if (event.type !== "localSave") return;
    if (event.tabId && event.tabId !== tab.id) return;
    if (!active || readOnly || !split) return;
    void saveAndReload();
  }), [active, readOnly, saveAndReload, split, tab.id]);

  const moveHistory = (delta: number) => {
    patchUi((current) => ({ ...current, history: { ...current.history, index: Math.max(0, Math.min(current.history.entries.length - 1, current.history.index + delta)) } }));
  };
  const returnToEntry = () => {
    patchUi((current) => ({ ...current, history: { entries: [initialRoute], index: 0 } }));
  };
  const changeZoom = (direction: number) => {
    patchUi((current) => {
      const index = HTML_ZOOM_VALUES.indexOf(current.zoom as (typeof HTML_ZOOM_VALUES)[number]);
      const next = HTML_ZOOM_VALUES[Math.max(0, Math.min(HTML_ZOOM_VALUES.length - 1, (index < 0 ? HTML_ZOOM_VALUES.indexOf(100) : index) + direction))];
      return { ...current, zoom: next };
    });
  };
  const keyboard = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.ctrlKey || event.metaKey || event.altKey ||
      (event.target as HTMLElement).closest("input,textarea,select,[contenteditable=true],.cm-editor")) return;
    if (["+", "="].includes(event.key)) { event.preventDefault(); changeZoom(1); }
    else if (event.key === "-") { event.preventDefault(); changeZoom(-1); }
    else if (event.key === "0") { event.preventDefault(); patchUi((current) => ({ ...current, zoom: 100 })); }
  };
  const onRootKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const mod = event.ctrlKey || event.metaKey;
    if (mod && !event.altKey && event.key.toLowerCase() === "s") {
      if (!readOnly && split && active) { event.preventDefault(); event.stopPropagation(); void saveAndReload(); }
      return;
    }
    keyboard(event);
  };

  const proxyLabel = proxyMode === "custom" ? t("html.networkProxyCustom")
    : proxyMode === "none" ? t("html.networkProxyNone") : t("html.networkProxyApp");
  const documentDirty = Boolean(document?.dirty);
  const documentConflict = Boolean(document?.external);

  return (
    <div
      className="html-preview"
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
        onDevice={(next) => patchUi((current) => ({ ...current, device: next }))}
        onZoom={(next) => patchUi((current) => ({ ...current, zoom: next }))}
        onSplit={(next) => patchUi((current) => ({ ...current, split: next }))}
        onToggleConsole={() => patchUi((current) => ({ ...current, showConsole: !current.showConsole }))}
        onSystemOpen={openSystem}
        onWorkspaceOpen={openWorkspace}
      />
      <div className={`fv-banner html-network-banner${allowNetwork ? " network-allowed" : ""}`} data-testid="html-network-banner" role="status">
        <span>
          {allowNetwork ? t("html.networkAllowed") : t("html.networkBlocked")}
          {allowNetwork && (
            <span data-testid="html-network-proxy" data-proxy-mode={proxyMode}> · {proxyLabel}</span>
          )}
          <span className="html-script-policy"> · {allowScripts ? t("html.scriptsOn") : t("html.scriptsOff")}</span>
        </span>
        <span className="fv-spacer" />
        {!allowNetwork && <button type="button" className="fv-button" data-testid="html-network-allow" disabled={action !== "idle" || loading} onClick={() => void changeNetwork(true)}>{t("html.networkAllow")}</button>}
        {allowNetwork && <button type="button" className="fv-button" data-testid="html-network-block" disabled={action !== "idle"} onClick={() => void changeNetwork(false)}>{t("html.networkBlock")}</button>}
      </div>
      {allowNetwork&&<LocalNetworkAccess key={preview?.token} tabId={tab.id} token={preview?.token} temporary={temporary} origin={preview?.developmentOrigin}/>}
      <LocalProjectAccess tabId={tab.id} token={preview?.token} temporary={temporary} project={preview?.project} />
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
            ? <EditorSurface document={document} extensions={HTML_EXTENSIONS} />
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
          onClear={() => { clearLocalHtmlConsole(tab.id); patchUi((current) => ({ ...current, consoleEntries: [] })); }}
          onClose={() => patchUi((current) => ({ ...current, showConsole: false }))}
        />
      )}
      {externalLink && visible && externalLink.token === session?.token && (
        <LocalHtmlExternalLinkDialog
          href={externalLink.href}
          defaultTarget={dialogDefault}
          busy={externalBusy}
          error={externalError}
          retryable={externalRetryable}
          onCancel={closeExternal}
          onConfirm={(target) => void confirmExternal(target)}
          onRetry={() => void confirmExternal(lastExternalTarget.current)}
        />
      )}
    </div>
  );
}
