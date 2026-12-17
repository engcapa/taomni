import { ArrowLeft, X } from "lucide-react";
import { useT } from "../../lib/i18n";
import { activeBrowserTab, runBrowserAction, type BrowserPanel } from "../../stores/browserStore";
import { BrowserBookmarksPanel } from "./BrowserBookmarksPanel";
import { BrowserDownloadsPanel } from "./BrowserDownloadsPanel";
import { BrowserHistoryPanel } from "./BrowserHistoryPanel";
import { focusActivePage } from "./BrowserNotice";

export interface BrowserPanelsProps {
  panel: Exclude<BrowserPanel, null>;
  narrow: boolean;
  onClose: () => void;
}

/**
 * Downloads / bookmarks / history side panel. Only one panel is open at a
 * time; on narrow windows it replaces the page list and the native view is
 * hidden through the surface's visibility report.
 */
export function BrowserPanels({ panel, narrow, onClose }: BrowserPanelsProps) {
  const t = useT();
  const title = panel === "downloads"
    ? t("browser.panelDownloads")
    : panel === "bookmarks"
      ? t("browser.panelBookmarks")
      : t("browser.panelHistory");

  const openUrl = (url: string, target: "new" | "current") => {
    if (target === "new") {
      void runBrowserAction({ type: "create", url, active: true });
    } else {
      const active = activeBrowserTab();
      if (active && active.kind === "web") {
        void runBrowserAction({ type: "navigate", tabId: active.id, url });
      } else {
        void runBrowserAction({ type: "create", url, active: true });
      }
    }
    onClose();
    focusActivePage();
  };

  return (
    <aside
      className="browser-panel"
      data-testid={`browser-panel-${panel}`}
      data-browser-panel=""
      data-panel={panel}
      data-narrow={narrow || undefined}
      tabIndex={-1}
      role="region"
      aria-label={title}
    >
      <div className="browser-panel-header">
        {narrow && (
          <button
            type="button"
            className="browser-icon-btn"
            data-testid="browser-panel-back"
            aria-label={t("browser.panelBack")}
            title={t("browser.panelBack")}
            onClick={onClose}
          >
            <ArrowLeft size={15} aria-hidden="true" />
          </button>
        )}
        <h2 className="browser-panel-title">{title}</h2>
        <button
          type="button"
          className="browser-icon-btn"
          data-testid="browser-panel-close"
          aria-label={t("browser.panelClose")}
          title={t("browser.panelClose")}
          onClick={onClose}
        >
          <X size={15} aria-hidden="true" />
        </button>
      </div>
      <div className="browser-panel-body">
        {panel === "downloads" && <BrowserDownloadsPanel />}
        {panel === "bookmarks" && <BrowserBookmarksPanel onOpenUrl={openUrl} />}
        {panel === "history" && <BrowserHistoryPanel onOpenUrl={openUrl} />}
      </div>
    </aside>
  );
}
