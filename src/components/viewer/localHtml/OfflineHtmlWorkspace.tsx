import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { FileCode2, FolderOpen, LockKeyhole, X } from "lucide-react";
import { useT, type TranslateFn } from "../../../lib/i18n";
import { getAppPlatform, isTauriRuntime } from "../../../lib/runtime";
import { localPreviewFailure, orderedHtmlReferences, type LocalHtmlOwner } from "../../../lib/openFile/localHtmlOwner";
import { closeHtmlSelection } from "../../../lib/openFile/localHtmlClose";
import { bindHtmlPreviewCommands } from "../../../lib/openFile/htmlPreviewCommands";
import { useOfflineExit } from "../../../lib/openFile/localHtmlExit";
import { offlineHtml } from "../../../lib/openFile/offlineHtml";
import { openWebLink } from "../../../lib/webLinks/openWebLink";
import { Button } from "../../ui/Button";
import { HtmlDocumentTabs } from "./HtmlDocumentTabs";
import { LocalHtmlDocument } from "./LocalHtmlDocument";
import "./offlineHtml.css";

const links = { openWebLink };

function describe(t: TranslateFn, cause: unknown) {
  const error = localPreviewFailure(cause);
  const message = t(({
    NOT_FOUND: "html.missingBody", TOO_LARGE: "html.tooLarge", UNSUPPORTED: "html.unsupportedType",
    STALE_OWNER: "html.sessionChanged", POLICY_DENIED: "html.permissionDenied",
    SOURCE_CHANGED: "html.sourceChanged",
  } as Record<string, string>)[error.code] ?? "html.errorGeneric");
  return { message, retryable: error.retryable };
}

type Action = "close" | "transfer" | "reopen";

interface Props {
  owner?: LocalHtmlOwner;
  tabStripHost?: HTMLElement | null;
  detached?: boolean;
  onEmpty?: () => void;
}

export function OfflineHtmlWorkspace({ owner = offlineHtml, tabStripHost, detached = false, onEmpty }: Props) {
  const t = useT();
  const state = useSyncExternalStore(owner.subscribe, owner.getSnapshot);
  const active = state.documents.find(doc => doc.id === state.activeId);
  const accessRefresh = active?.source === "local" ? state.accessRefresh : undefined;
  const pending = state.pending?.find(doc => doc.id === state.activeId);
  const [action, setAction] = useState<Action>();
  const [committing, setCommitting] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const running = useRef(false);
  const restoreOnEnable = useRef<(() => void) | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useEffect(() => { setMessage(""); setError(""); }, [state.activeId]);
  const exiting = useOfflineExit(s => !!s.held);
  const busy = action !== undefined || exiting;

  useLayoutEffect(() => {
    // A decision can resolve before React enables its opener. Focus on the
    // commit that enables it, even when the WebView delays animation frames.
    if (busy) return;
    const restore = restoreOnEnable.current;
    restoreOnEnable.current = null;
    restore?.();
  }, [busy]);

  const run = useCallback(async (kind: Action, ids: readonly string[]) => {
    if (running.current || state !== owner.getSnapshot() || useOfflineExit.getState().held) return;
    running.current = true;
    restoreOnEnable.current = null;
    setAction(kind);
    setMessage("");
    setError("");
    const focused = document.activeElement;
    const restore = focused instanceof HTMLElement && Boolean(focused.closest("[data-testid=html-document-tabs], [data-testid=html-needs-open]"));
    try {
      if (kind === "reopen") {
        if (pending) await owner.reopen(pending);
      } else {
        const operation = detached && kind === "transfer" ? "return" : kind;
        const done = await closeHtmlSelection(owner, state, ids, operation, setCommitting);
        if (!done) {
          if (restore) restoreOnEnable.current = () => {
            if (mounted.current && !running.current && owner.getSnapshot() === state &&
              focused.isConnected && document.activeElement === document.body &&
              !document.querySelector('[aria-modal="true"], [role="menu"]')) {
              focused.focus({ preventScroll: true });
            }
          };
          return;
        }
        if (orderedHtmlReferences(owner.getSnapshot()).length === 0) {
          onEmpty?.();
          return;
        }
      }
      if (restore) requestAnimationFrame(() => {
        if (!mounted.current || (document.activeElement !== document.body && document.activeElement !== focused)) return;
        document.getElementById(`html-tab-${owner.getSnapshot().activeId}`)?.focus();
      });
    } catch (cause) {
      if (mounted.current) setError(kind === "transfer" ? t("html.transferFailed") : describe(t, cause).message);
    } finally {
      running.current = false;
      if (mounted.current) setAction(undefined);
    }
  }, [owner, state, pending, detached, onEmpty, t]);

  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229 || event.altKey ||
        event.repeat || useOfflineExit.getState().held || !state.activeId || state !== owner.getSnapshot() ||
        document.querySelector('[aria-modal="true"], [role="menu"]')) return;
      const mod = getAppPlatform() === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (mod && !event.shiftKey && event.key.toLowerCase() === "w") {
        event.preventDefault();
        event.stopImmediatePropagation();
        void run("close", [state.activeId]);
      } else if (event.ctrlKey && !event.metaKey && event.key === "Tab") {
        event.preventDefault();
        event.stopImmediatePropagation();
        const tabs = orderedHtmlReferences(state);
        const index = tabs.findIndex(doc => doc.id === state.activeId);
        if (!running.current && index >= 0) owner.activate(tabs[(index + (event.shiftKey ? -1 : 1) + tabs.length) % tabs.length].id);
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [owner, state, run]);

  useLayoutEffect(() => {
    const id = state.activeId;
    if (detached || !id || busy) return;
    const current = () => !running.current && !useOfflineExit.getState().held &&
      owner.getSnapshot() === state && !document.querySelector('[aria-modal="true"]');
    return bindHtmlPreviewCommands({
      close: () => { if (current()) void run("close", [id]); },
      select: index => {
        if (!current()) return;
        const doc = orderedHtmlReferences(state).at(index);
        if (doc) owner.activate(doc.id);
      },
    });
  }, [detached, state, busy, owner, run]);

  if (state.covered) return <HtmlPreviewLocked />;

  const tabs = <HtmlDocumentTabs state={state} owner={owner} detached={detached} busy={busy}
    canDetach={isTauriRuntime() && !detached && !state.pending?.length}
    close={ids => void run("close", ids)} move={ids => void run("transfer", ids)} notify={setMessage} />;
  return (
    <section className="html-doc-workspace" data-testid="html-document-workspace"
      aria-label={t("html.workspaceTitle")} aria-busy={busy}>
      {tabStripHost ? createPortal(tabs, tabStripHost) : tabs}
      {error && <div role="alert" data-testid="html-document-error" className="html-doc-error">{error}</div>}
      {message && <div role="status" className="html-doc-status">{message}</div>}
      {committing && <div role="status" className="html-doc-status">{t(action === "transfer" ? "html.moving" : "html.closing")}</div>}
      <div id="html-document-panel" role="tabpanel" className="html-doc-panel"
        aria-labelledby={state.activeId ? `html-tab-${state.activeId}` : undefined}>
        {active ? (
          <LocalHtmlDocument key={active.id} id={active.id} generation={active.generation}
            path={active.path} source={active.source}
            readOnlyReason={active.source === "mail-attachment" ? t("html.mailReadOnly") : active.readOnlyReason ?? undefined}
            active preview={accessRefresh ? undefined : active} transferLocked={committing || exiting}
            allowScripts={active.allowScripts} allowNetwork={active.allowNetwork} allowResources={active.allowResources}
            loadError={accessRefresh === "failed" ? t("html.accessFailed") : undefined}
            links={links} reload={() => accessRefresh ? owner.refreshAccess(true) : owner.reload(active)}
            describeFailure={cause => describe(t, cause)} />
        ) : pending ? (
          <div className="html-doc-pending" data-testid="html-needs-open">
            <FileCode2 aria-hidden="true" className="size-5" />
            <h2>{t("html.pendingTitle")}</h2>
            <p>{t("html.pendingBody")}</p>
            <code dir="auto" data-testid="html-needs-open-path">{pending.path}</code>
            {pending.readOnlyReason && <p>{t("html.readOnlyReason", {
              reason: pending.source === "mail-attachment" ? t("html.mailReadOnly") : pending.readOnlyReason,
            })}</p>}
            <div className="flex flex-wrap justify-center gap-2">
              <Button data-testid="html-needs-open-remove" disabled={busy} busy={action === "close"}
                onClick={() => void run("close", [pending.id])}>
                <X className="size-3.5" aria-hidden="true" />{t("html.close")}
              </Button>
              <Button variant="primary" data-testid="html-needs-open-open" disabled={busy} busy={action === "reopen"}
                onClick={() => void run("reopen", [pending.id])}>
                <FolderOpen className="size-3.5" aria-hidden="true" />{t(error ? "html.retry" : "html.restoreOpen")}
              </Button>
            </div>
          </div>
        ) : <p role="status" className="html-doc-status">{t("html.emptyWindow")}</p>}
      </div>
    </section>
  );
}

export function HtmlPreviewLocked() {
  const t = useT();
  return (
    <section role="status" className="html-doc-pending" data-testid="html-document-locked">
      <LockKeyhole aria-hidden="true" className="size-5" />
      <h2>{t("html.lockedTitle")}</h2>
      <p>{t("html.lockedBody")}</p>
    </section>
  );
}
