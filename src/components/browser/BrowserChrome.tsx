import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AlertTriangle, RotateCcw } from "lucide-react";
import { useT } from "../../lib/i18n";
import { isTauriRuntime } from "../../lib/runtime";
import { useAppStore } from "../../stores/appStore";
import { activeTabOf } from "../../lib/browser/browserChangeReducer";
import {
  installBrowserWindowOcclusionObserver,
  mountBrowser,
  releaseBrowser,
  runBrowserAction,
  selectActiveTab,
  useBrowserStore,
} from "../../stores/browserStore";
import { installBrowserShortcuts } from "../../lib/browser/browserShortcuts";
import { Button } from "../ui/Button";
import { BrowserIdentityRouting } from "./BrowserIdentityRouting";
import { BrowserToolbar } from "./BrowserToolbar";
import { BrowserSurface } from "./BrowserSurface";
import { BrowserStartup } from "./BrowserStartup";
import { BrowserPanels } from "./BrowserPanels";
import { BrowserFindBar } from "./BrowserFindBar";
import { BrowserCloseDialog } from "./BrowserCloseDialog";
import { BrowserLeaveConfirmDialog } from "./BrowserLeaveConfirmDialog";
import { BrowserNoticeStack, focusActivePage } from "./BrowserNotice";
import { BrowserDialogs } from "./BrowserDialogs";
import { BrowserTabStrip } from "./BrowserTabStrip";
import { onBrowserUiEvent } from "./browserCommands";
import { openBookmarkEditorForTab } from "./bookmarks";
import "./browser.css";

export interface BrowserChromeProps {
  windowKind: "main" | "detached";
  tabStripHost: HTMLElement | null;
}

const NARROW_CONTENT_PX = 900;

function focusDom(selector: string): HTMLElement | null {
  const el = document.querySelector<HTMLElement>(selector);
  el?.focus({ preventScroll: true });
  return el;
}

/**
 * Shared browser chrome: toolbar, content/panels, find bar, notices and
 * dialogs. Owns the mount lease, occlusion registration, shortcuts and the
 * layered Escape/focus-region controller for both main and detached windows.
 */
export function BrowserChrome({ windowKind, tabStripHost }: BrowserChromeProps) {
  const t = useT();
  const status = useBrowserStore((s) => s.status);
  const contextKey = useBrowserStore(s=>s.identityBinding?.context.contextId);
  const loadError = useBrowserStore((s) => s.loadError);
  const tab = useBrowserStore(selectActiveTab);
  const panel = useBrowserStore((s) => s.panel);
  const find = useBrowserStore((s) => s.find);
  const snapshot = useBrowserStore((s) => s.snapshot);
  const transfer = useBrowserStore((s) => s.transfer);
  const rowRef = useRef<HTMLDivElement>(null);
  const [narrow, setNarrow] = useState(false);
  const browserRuntime = !isTauriRuntime();

  // Lease lifecycle: subscribe first, open, then release before unmount.
  useEffect(() => {
    void mountBrowser();
    return () => {
      void releaseBrowser();
    };
  }, []);

  // Shell/in-window overlay occlusion + visibility hidden handling.
  useEffect(() => installBrowserWindowOcclusionObserver(document), []);

  // Keyboard composer + native browser://command listener once the lease is live.
  useEffect(() => {
    if (status !== "ready") return undefined;
    return installBrowserShortcuts(window);
  }, [status]);

  const openFind = useCallback(() => {
    const state = useBrowserStore.getState();
    const active = activeTabOf(state.snapshot);
    if (!active || active.kind !== "web") return;
    if (state.find && state.find.tabId === active.id) {
      const input = focusDom('[data-testid="browser-find-input"]') as HTMLInputElement | null;
      input?.select();
      return;
    }
    state.setFind({ tabId: active.id, navId: active.navId, query: "", matches: 0, current: 0, failed: false });
    requestAnimationFrame(() => focusDom('[data-testid="browser-find-input"]'));
  }, []);

  const closeFind = useCallback(() => {
    const state = useBrowserStore.getState();
    const active = activeTabOf(state.snapshot);
    state.setFind(null);
    if (active && active.kind === "web") {
      void runBrowserAction({ type: "find", tabId: active.id, clear: true });
    }
    focusActivePage();
  }, []);

  const handleEscape = useCallback((): boolean => {
    const state = useBrowserStore.getState();
    if (state.bookmarkDialog || state.clearDialogOpen) return false;
    if (document.querySelector("[data-taomni-context-menu]")) return false;
    if (state.panel) {
      state.setPanel(null);
      focusActivePage();
      return true;
    }
    if (state.find) {
      closeFind();
      return true;
    }
    const active = activeTabOf(state.snapshot);
    if (active && active.kind === "web" && active.phase === "loading") {
      void runBrowserAction({ type: "stop", tabId: active.id });
      return true;
    }
    return false;
  }, [closeFind]);

  const cycleFocus = useCallback((direction: "next" | "previous") => {
    const state = useBrowserStore.getState();
    const active = activeTabOf(state.snapshot);
    const regions: string[] = [];
    if ((state.snapshot?.group.tabs.length ?? 0) > 0) regions.push("tabs");
    if (active?.kind === "web") regions.push("address");
    regions.push("page");
    if (state.panel) regions.push("panel");
    if (regions.length === 0) return;
    const activeEl = document.activeElement;
    let current = "page";
    if (activeEl instanceof Element) {
      if (activeEl.closest('[data-testid="browser-tab-strip"]')) current = "tabs";
      else if (activeEl.closest('[data-testid="browser-address"]')) current = "address";
      else if (activeEl.closest("[data-browser-panel]")) current = "panel";
      else if (activeEl.closest('[data-testid="browser-find"]')) current = "page";
    }
    const index = regions.indexOf(current);
    const next = regions[(index + (direction === "next" ? 1 : -1) + regions.length) % regions.length];
    if (next === "tabs") {
      focusDom('[data-testid="browser-tab"][data-active="true"]') ?? focusDom('[data-testid="browser-tab"]');
    } else if (next === "address") {
      focusDom('[data-testid="browser-address"]');
    } else if (next === "panel") {
      focusDom("[data-browser-panel]");
    } else {
      if (activeEl instanceof HTMLElement) activeEl.blur();
      focusActivePage();
    }
  }, []);

  // UI events from commands (address focus, find, escape, focus regions, bookmark).
  useEffect(() => onBrowserUiEvent((event) => {
    const state = useBrowserStore.getState();
    switch (event.type) {
      case "find":
        openFind();
        break;
      case "escape":
        handleEscape();
        break;
      case "focusRegion":
        cycleFocus(event.direction);
        break;
      case "bookmark":
        void openBookmarkEditorForTab(activeTabOf(state.snapshot));
        break;
      default:
        break;
    }
  }), [cycleFocus, handleEscape, openFind]);

  // Layered Escape for DOM-focused chrome (page-focused keys arrive natively).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      const target = event.target;
      if (target instanceof Element) {
        if (target.closest(".cm-editor, .cm-content, [contenteditable]:not([contenteditable='false'])")) return;
        if (target.closest("[data-taomni-context-menu]")) return;
        if (target.closest('[role="dialog"], [role="alertdialog"], [aria-modal="true"], dialog[open]')) return;
      }
      if (handleEscape()) {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleEscape]);

  // Narrow layout: a panel replaces the page list when content is under 900px.
  useEffect(() => {
    const el = rowRef.current;
    if (!el) return undefined;
    const measure = () => setNarrow((el.getBoundingClientRect().width || el.clientWidth) < NARROW_CONTENT_PX);
    measure();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [status]);

  const hadMainTabs = useRef(false);
  // Main window: moving the last tab out returns to the previous navigation mode.
  useEffect(() => {
    if (windowKind !== "main" || status !== "ready" || !snapshot) return undefined;
    if (snapshot.group.tabs.length > 0) {
      hadMainTabs.current = true;
      return undefined;
    }
    // An incoming reattach mounts an empty group before first measurement.
    // Only leave the surface after this mount actually lost its last tab.
    if (!hadMainTabs.current || transfer) return undefined;
    const timer = window.setTimeout(() => {
      if (useBrowserStore.getState().snapshot?.group.tabs.length !== 0) return;
      const app = useAppStore.getState();
      if (app.activeSideTab === "browser") app.setActiveSideTab("sessions");
    }, 60);
    return () => window.clearTimeout(timer);
  }, [snapshot, status, transfer, windowKind]);

  // Detached preview windows close themselves once their last tab moved out.
  useEffect(() => {
    if (windowKind !== "detached" || !browserRuntime || status !== "ready" || !snapshot || transfer) return undefined;
    if (snapshot.group.tabs.length > 0) return undefined;
    const timer = window.setTimeout(() => {
      try {
        window.close();
      } catch {
        /* preview close is best-effort */
      }
    }, 250);
    return () => window.clearTimeout(timer);
  }, [browserRuntime, snapshot, status, transfer, windowKind]);

  const retryMount = () => {
    void mountBrowser();
  };

  if (status === "idle" || status === "mounting") {
    return (
      <div className="browser-workspace" data-testid="browser-workspace" data-status={status}>
        <div className="browser-state" data-testid="browser-surface-loading" role="status">
          <RotateCcw className="size-5 animate-spin" aria-hidden="true" />
          <span>{t("browser.loading")}</span>
        </div>
      </div>
    );
  }

  if (status === "error") {
    return (
      <div className="browser-workspace" data-testid="browser-workspace" data-status="error">
        <div className="browser-state" data-testid="browser-workspace-error" role="alert">
          <AlertTriangle className="size-6" aria-hidden="true" />
          <div className="browser-state-title">{t("browser.errorTitle")}</div>
          <div>{loadError ? t(`browser.errorCode.${loadError.code}`) : t("browser.errorCode.UNKNOWN")}</div>
          <div className="browser-state-actions">
            <Button variant="primary" data-testid="browser-workspace-retry" onClick={retryMount}>
              {t("browser.errorRetry")}
            </Button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="browser-workspace" data-testid="browser-workspace" data-status={status} data-window-kind={windowKind} data-narrow={narrow || undefined}>
      {windowKind === "main" && tabStripHost && tabStripHost.isConnected && createPortal(<BrowserTabStrip windowKind="main" />, tabStripHost)}
      {windowKind === "detached" && (
        <div className="browser-tab-row">
          <BrowserTabStrip windowKind="detached" />
        </div>
      )}
      <BrowserToolbar tab={tab} />
      {windowKind!=="detached"&&<BrowserStartup />}
      <div className="browser-content-row" ref={rowRef}>
        <BrowserSurface key={contextKey} narrow={narrow} panelOpen={panel !== null} />
        {panel && <BrowserPanels key={contextKey} panel={panel} narrow={narrow} onClose={() => { useBrowserStore.getState().setPanel(null); focusActivePage(); }} />}
        {find && tab?.kind === "web" && (
          <BrowserFindBar key={`${tab.id}:${tab.navId}`} tab={tab} onClose={closeFind} />
        )}
      </div>
      <BrowserNoticeStack />
      <BrowserIdentityRouting />
      <BrowserDialogs key={contextKey} />
      {windowKind === "detached" && (
        <>
          <BrowserCloseDialog />
          <BrowserLeaveConfirmDialog />
        </>
      )}
    </div>
  );
}
