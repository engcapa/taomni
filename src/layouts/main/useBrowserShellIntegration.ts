import { useEffect } from "react";
import { noteMainBrowserOpen } from "../../lib/browser/emptyMain";
import { listenBrowserOpenRequests, listenBrowserPreferences } from "../../lib/ipc/browser";
import { BROWSER_PREFERENCES_CHANGED_EVENT } from "../../lib/settingsNavigation";
import { useAppStore } from "../../stores/appStore";

/**
 * Main-window browser integration (design §4.2, shell-report B1/B5).
 *
 * Core delivers `browser://open-request` only to the trusted window that owns
 * the target page group. Receiving it in the main window therefore means the
 * main window should reveal its browser surface (a focused detached window is
 * handled by that window's own listener and never reaches here). The main
 * window also keeps the single Tauri `browser://preferences` subscription and
 * rebroadcasts it to settings/link consumers in this WebView.
 */
export function useBrowserShellIntegration(): void {
  useEffect(() => {
    let disposed = false;
    let unlistenOpen: (() => void) | undefined;
    let unlistenPreferences: (() => void) | undefined;

    void listenBrowserOpenRequests((request) => {
      if (disposed) return;
      if (request.mode !== "open" && request.mode !== "focus") return;
      noteMainBrowserOpen();
      const app = useAppStore.getState();
      // Never replace the active background session tab; Browser mode only
      // changes the foreground surface.
      if (app.activeSideTab !== "browser") app.setActiveSideTab("browser");
    }).then((unlisten) => {
      if (disposed) unlisten();
      else unlistenOpen = unlisten;
    }).catch((error: unknown) => {
      if (!disposed) console.warn("[browser] open-request listener unavailable", error);
    });

    void listenBrowserPreferences((payload) => {
      if (disposed) return;
      window.dispatchEvent(new CustomEvent(BROWSER_PREFERENCES_CHANGED_EVENT, { detail: payload }));
    }).then((unlisten) => {
      if (disposed) unlisten();
      else unlistenPreferences = unlisten;
    }).catch((error: unknown) => {
      if (!disposed) console.warn("[browser] preferences listener unavailable", error);
    });

    return () => {
      disposed = true;
      unlistenOpen?.();
      unlistenPreferences?.();
    };
  }, []);
}
