import { useEffect, useRef, useState } from "react";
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
import { Modal } from "../ui/Modal";
import { browserPrivateReview,type PrivateCloseReview } from "../../lib/ipc/browserIdentity";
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
  const isPrivate=useBrowserStore(s=>s.identityBinding?.context.kind==="private");
  const identityName=useBrowserStore(s=>s.identityDirectory?.identities.find(x=>s.identityBinding?.context.kind==="regular"&&x.id===s.identityBinding.context.identityId)?.name);
  const title=isPrivate?t("browser.privateLabel"):identityName?t("browser.detachedWindowTitle")+" · "+identityName:t("browser.detachedWindowTitle");
  const [review,setReview]=useState<PrivateCloseReview|null>(null);
  const [privateError,setPrivateError]=useState(false);
  const requestClose=async()=>{
    if(useBrowserStore.getState().identityBinding?.context.kind==="private"){
      const r=await browserPrivateReview();
      if(!r.approved){setReview(r);return {approved:false};}
    }
    return requestBrowserWindowClose();
  };
  const confirmPrivate=async()=>{
    if(!review?.token)return;
    const token=review.token;setReview(null);setPrivateError(false);
    try { const r=await browserPrivateReview(token); if(r.approved)await requestBrowserWindowClose(); }
    catch {setPrivateError(true);}
  };
  const validRoute = !!route && route.id === id;
  const status = useBrowserStore((state) => state.status);
  const closingRef = useRef(false);

  useEffect(() => {
    const previous = document.title;
    document.title = title;
    if(isTauriRuntime()) void getCurrentWindow().setTitle(title).catch(()=>undefined);
    return () => {
      document.title = previous;
    };
  }, [title]);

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
      event.preventDefault();
      // Core destroys the empty source after the handoff ACK. A second
      // system close while the transfer is pending cannot bypass that gate.
      if (isBrowserWindowCloseApproved()) return;
      if (closingRef.current) return;
      closingRef.current = true;
      try {
        await requestClose();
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
      void requestClose()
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
            {title}
          </span>
          <span className="browser-detached-titlebar-spacer" />
          <WindowControls onClose={closeWindow} />
        </header>
      )}
      <BrowserChrome windowKind="detached" tabStripHost={null} />
      {review && <Modal testId="browser-private-close-dialog" title={t("browser.privateCloseTitle")} initialFocus='[data-testid="browser-private-stay"]' onCancel={()=>setReview(null)}
        footer={<><Button data-testid="browser-private-stay" onClick={()=>setReview(null)}>{t("browser.cancel")}</Button><Button variant="danger" data-testid="browser-private-end" onClick={()=>void confirmPrivate()}>{t("browser.privateEnd")}</Button></>}>
        <p data-testid="browser-private-close-impact">{t("browser.privateCloseHint")} ({review.pending})</p>
      </Modal>}
      {privateError && <p role="alert">{t("browser.privateChanged")}</p>}
      <WindowResizeHandles />
    </main>
  );
}
