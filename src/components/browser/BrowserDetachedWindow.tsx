import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useT } from "../../lib/i18n";
import { getAppPlatform, isTauriRuntime } from "../../lib/runtime";
import { closeCurrentBrowserWindow, detectBrowserRoute } from "../../lib/browser/browserWindow";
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

  useEffect(() => {
    const previous = document.title;
    document.title = t("browser.detachedWindowTitle");
    return () => {
      document.title = previous;
    };
  }, [t]);

  const closeWindow = () => {
    if (isTauriRuntime()) {
      // Core intercepts close-requested and merges the tabs back to main.
      void getCurrentWindow().close().catch(() => void closeCurrentBrowserWindow().catch(() => undefined));
    } else {
      void closeCurrentBrowserWindow().catch(() => undefined);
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
