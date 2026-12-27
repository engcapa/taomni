import {confirmAppDialog} from "../../lib/appDialogs";
import {openFailedSystem,reviewLinuxSandbox} from "../../lib/ipc/browserSecurity";
import {externalRecovery,failedOrigin} from "./errorRecovery";
import { useCallback, useEffect, useMemo, useRef } from "react";
import { Loader2 } from "lucide-react";
import { getLocale, useT } from "../../lib/i18n";
import { isTauriRuntime } from "../../lib/runtime";
import {
  reportBrowserLayout,
  runBrowserAction,
  selectActiveTab,
  tabShowsNativeView,
  useBrowserStore,
} from "../../stores/browserStore";
import { executeBrowserCommand } from "./browserCommands";
import { BrowserErrorView } from "./BrowserErrorView";
import { BrowserHome } from "./BrowserHome";
import { BrowserStubPage } from "./BrowserStubPage";
import { tabDisplayTitle } from "./browserUi";
import { LocalHtmlPane } from "./local/LocalHtmlPane";

export interface BrowserSurfaceProps {
  narrow: boolean;
  panelOpen: boolean;
}

function measure(el: HTMLElement) {
  const rect = el.getBoundingClientRect();
  return {
    x: Math.round(rect.left),
    y: Math.round(rect.top),
    width: Math.max(0, Math.round(rect.width)),
    height: Math.max(0, Math.round(rect.height)),
  };
}

/**
 * Browser content area. Web tabs reserve a rectangle for Core's native view
 * (measured and reported as layout), show the local new-tab page when blank,
 * simulate the page in browser preview, and overlay trusted errors without the
 * native view. Local tabs render html-dev's self-contained `LocalHtmlPane`.
 */
export function BrowserSurface({ narrow, panelOpen }: BrowserSurfaceProps) {
  const t = useT();
  const tab = useBrowserStore(selectActiveTab);
  const tabCount = useBrowserStore((s) => s.snapshot?.group.tabs.length ?? 0);
  const status = useBrowserStore((s) => s.status);
  const containerRef = useRef<HTMLDivElement>(null);
  const browserRuntime = useMemo(() => !isTauriRuntime(), []);
  const surfaceVisible = tabShowsNativeView(tab) && !(narrow && panelOpen);
  const visibleRef = useRef(surfaceVisible);
  visibleRef.current = surfaceVisible;

  const measureOwned = useCallback(() => {
    const el = containerRef.current;
    return el?.isConnected ? { rect: measure(el), surfaceVisible: visibleRef.current } : null;
  }, []);
  const reportNow = useCallback(() => {
    const frame = measureOwned();
    if (frame) reportBrowserLayout(frame.rect, frame.surfaceVisible, measureOwned);
  }, [measureOwned]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return undefined;
    reportNow();
    let frame = 0;
    const schedule = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(reportNow);
    };
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(schedule);
      observer.observe(el);
    }
    window.addEventListener("resize", schedule);
    let resolution: MediaQueryList | null = null;
    const onResolution = () => {
      schedule();
      attachResolution();
    };
    const attachResolution = () => {
      if (typeof window.matchMedia !== "function") return;
      resolution = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      resolution.addEventListener?.("change", onResolution, { once: true });
    };
    attachResolution();
    return () => {
      cancelAnimationFrame(frame);
      observer?.disconnect();
      window.removeEventListener("resize", schedule);
      resolution?.removeEventListener?.("change", onResolution);
      reportBrowserLayout(null, false);
    };
  }, [reportNow]);

  // Phase/visibility changes re-report the same rectangle with the new visibility.
  useEffect(() => {
    reportNow();
  }, [reportNow, surfaceVisible, tab?.id, tab?.phase, tab?.kind, status]);

  const retry = () => {
    if (!tab) return;
    // Only replay a target whose original method is known GET (S04): a fresh
    // GET for POST/unknown requests would silently change request semantics.
    if (!tab.retry?.replayable) return;
    // Retry the navigation that failed, even when an earlier page is still
    // committed (a failed navigation keeps the previous committed URL). Reload
    // would otherwise silently reopen the old page instead of retrying.
    if (tab.phase === "failed") {
      void runBrowserAction({ type: "navigate", tabId: tab.id, url: tab.retry.url });
      return;
    }
    void runBrowserAction({ type: "reload", tabId: tab.id });
  };

  const openHome = () => {
    void executeBrowserCommand("newTab", { source: "error-view" });
  };

  if (tab?.kind === "local") {
    return (
      <div className="browser-content-area" data-testid="browser-content" data-tab-kind="local" ref={containerRef}>
        <LocalHtmlPane tab={tab} active />
      </div>
    );
  }

  const showHome = !tab || tab.phase === "blank" || tabCount === 0;
  const showError = !!tab && !showHome && (tab.phase === "failed" || tab.phase === "crashed");
  const showDeferred = !!tab && !showHome && !showError && tab.phase === "deferred";
  const showLoading = !!tab && !showHome && !showError && !showDeferred && tab.phase === "loading";
  const showPage = !!tab && !showHome && !showError && !showDeferred && !showLoading;
  const errorTab = tab;

  return (
    <div
      className="browser-content-area"
      data-testid="browser-content"
      data-tab-kind={tab?.kind ?? "web"}
      data-phase={tab?.phase ?? "blank"}
      ref={containerRef}
    >
      {showHome && <BrowserHome tab={tab} />}
      {showDeferred && tab && (
        <div className="browser-page-placeholder" data-testid="browser-page-deferred" role="status">
          <Loader2 className="size-5 animate-spin" aria-hidden="true" />
          <strong data-testid="browser-page-deferred-title">{tabDisplayTitle(tab, t)}</strong>
          <span>{t("browser.pageDeferred")}</span>
        </div>
      )}
      {showLoading && (
        <>
          <div className="browser-page-progress" data-testid="browser-page-progress" role="progressbar" aria-label={t("browser.pageLoading")} />
          <div className="browser-page-placeholder" data-testid="browser-page-loading" role="status">
            <Loader2 className="size-5 animate-spin" aria-hidden="true" />
            <span>{t("browser.pageLoading")}</span>
          </div>
        </>
      )}
      {showPage && tab && (
        <>
          <div className="browser-native-slot" data-testid="browser-native-view-slot" aria-hidden="true" />
          {browserRuntime && <BrowserStubPage tab={tab} />}
        </>
      )}
      {showError && errorTab && (
        <>
          <div className="browser-native-slot" data-testid="browser-native-view-slot" aria-hidden="true" />
          <BrowserErrorView
            key={errorTab.id+":"+errorTab.navId}
            tab={errorTab}
            retryAllowed={Boolean(errorTab.retry?.replayable)}
            onRetry={retry}
            onBack={() => void executeBrowserCommand("back", { source: "error-view" })}
            onHome={openHome}
            onSandbox={errorTab.error?.detailId==="sandbox-consent-required"&&useBrowserStore.getState().identityBinding?.windowLabel==="main"&&useBrowserStore.getState().identityBinding?.context.kind==="regular"?async()=>{
              const {leaseId,epoch}=useBrowserStore.getState();if(!leaseId)throw Error();
              return reviewLinuxSandbox({leaseId,epoch,tabId:errorTab.id,navId:errorTab.navId},getLocale());
            }:undefined}
            onOpenSystem={externalRecovery(errorTab)?async()=>{
              const {leaseId,epoch}=useBrowserStore.getState();
              if(!leaseId)throw Error();
              const subject={leaseId,epoch,tabId:errorTab.id,navId:errorTab.navId};
              if(await confirmAppDialog({title:t("browser.errorOpenSystem"),message:t("browserSettings.security.systemExplain",{origin:failedOrigin(errorTab)??""}),confirmLabel:t("browser.errorOpenSystem"),cancelLabel:t("browser.cancel"),danger:true}))await openFailedSystem(subject);
            }:undefined}
          />
        </>
      )}
    </div>
  );
}
