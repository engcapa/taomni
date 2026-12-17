import { useEffect, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useT } from "../../lib/i18n";
import { getAppPlatform, isTauriRuntime } from "../../lib/runtime";
import { closeCurrentBrowserWindow, detectBrowserRoute } from "../../lib/browser/browserWindow";
import { listenBrowserExitRequests } from "../../lib/ipc/browser";
import {
  handleBrowserExitRequest,
  isBrowserWindowCloseApproved,
  requestBrowserWindowClose,
  resetBrowserWindowCloseApproval,
} from "../../lib/browser/closeCoordinator";
import { useBrowserStore } from "../../stores/browserStore";
import { startWindowDrag } from "../../lib/windowDrag";
import { Button } from "../ui/Button";
import { WindowControls } from "../window/WindowControls";
import { WindowResizeHandles } from "../window/WindowResizeHandles";
import { BrowserChrome } from "./BrowserChrome";

export interface BrowserDetachedWindowProps {
  /** Route id from `#browser=<uuid>` / `?browser=<uuid>`. */
  id: string;
}

/**
 * Detached browser window (`#browser=<uuid>`). Renders its own title bar with
 * drag region on Windows/Linux (macOS keeps native traffic lights and hides the
 * custom controls), the tab strip inline, and the shared browser chrome. No
 * main navigation rail is duplicated here.
 */
export function BrowserDetachedWindow({ id }: BrowserDetachedWindowProps) {
  const t = useT();
  const platform = getAppPlatform();
  const isMac = platform === "macos";
  const route = detectBrowserRoute();
  const validRoute = !!route && route.id === id;
  const status = useBrowserStore((state) => state.status);
  const closingRef = useRef(false);

  useEffect(() => {
    const previous = document.title;
    document.title = t("browser.detachedWindowTitle");
    return () => {
      document.title = previous;
    };
  }, [t]);

  // R02/R05: Core holds a system close request for a mounted browser window
  // until the shell freezes the batch and resolves dirty local documents plus
  // platform leave protection. Only listen once a lease is ready; an unmounted
  // window keeps Core's immediate merge fallback.
  useEffect(() => {
    if (!isTauriRuntime() || status !== "ready") return undefined;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const stopNoticeWatch = useBrowserStore.subscribe((state, previous) => {
      if (!isBrowserWindowCloseApproved()) return;
      const latest = state.notices.at(-1);
      const prior = previous.notices.at(-1);
      if (!latest || latest === prior) return;
      if (latest.detailId?.startsWith("transfer-")) resetBrowserWindowCloseApproval();
    });
    void getCurrentWindow().onCloseRequested(async (event) => {
      if (isBrowserWindowCloseApproved()) {
        // Core already committed the merge/close and asked the window to
        // close; let Tauri destroy it. Fall back to the native destroy command
        // if the wrapper's destroy IPC is unavailable.
        window.setTimeout(() => {
          void closeCurrentBrowserWindow().catch(() => undefined);
        }, 150);
        return;
      }
      event.preventDefault();
      if (closingRef.current) return;
      closingRef.current = true;
      try {
        await requestBrowserWindowClose();
      } catch {
        /* commit can tear down the renderer during the IPC flush */
      } finally {
        closingRef.current = false;
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      stopNoticeWatch();
      unlisten?.();
    };
  }, [status]);

  // S03: app exit asks every detached window to resolve its local documents
  // and leave confirmations before the main window commits the exit. The
  // window stays open until the process exits or the batch is cancelled.
  useEffect(() => {
    if (!isTauriRuntime() || typeof listenBrowserExitRequests !== "function") return undefined;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listenBrowserExitRequests((request) => {
      void handleBrowserExitRequest(request);
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    }).catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const closeWindow = () => {
    if (isTauriRuntime()) {
      // Core intercepts close-requested and merges the tabs back to main.
      void getCurrentWindow().close().catch(() => void closeCurrentBrowserWindow().catch(() => undefined));
    } else {
      if (closingRef.current) return;
      closingRef.current = true;
      void requestBrowserWindowClose()
        .then((result) => {
          if (result.approved) return closeCurrentBrowserWindow().catch(() => undefined);
          return undefined;
        })
        .catch(() => undefined)
        .finally(() => {
          closingRef.current = false;
        });
    }
  };

  if (!validRoute) {
    return (
      <main className="browser-window" data-testid="browser-window-invalid">
        <div className="browser-state" role="alert">
          <div className="browser-state-title">{t("browser.detached.missingId")}</div>
          <div className="browser-state-actions">
            <Button data-testid="browser-window-close" onClick={closeWindow}>{t("browser.closeWindow")}</Button>
          </div>
        </div>
      </main>
    );
  }

  return (
    <main className="browser-window" data-testid="browser-window" data-window-id={id}>
      {!isMac && (
        <header
          className="browser-detached-titlebar"
          data-window-drag
          onMouseDown={startWindowDrag}
        >
          <span className="browser-detached-title" data-testid="browser-detached-title">
            {t("browser.detachedWindowTitle")}
          </span>
          <span className="browser-detached-titlebar-spacer" />
          <WindowControls onClose={closeWindow} />
        </header>
      )}
      <BrowserChrome windowKind="detached" tabStripHost={null} />
      <WindowResizeHandles />
    </main>
  );
}
