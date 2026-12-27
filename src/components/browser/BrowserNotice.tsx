import { useEffect } from "react";
import { AlertCircle, Download, ExternalLink, Settings, X } from "lucide-react";
import { useBrowserStore, runBrowserAction, type BrowserNoticeItem } from "../../stores/browserStore";
import { useT } from "../../lib/i18n";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { executeBrowserCommand } from "./browserCommands";
import { PopupConsent } from "./PopupConsent";
import { noticeText } from "./browserUi";
import { activeTabOf } from "../../lib/browser/browserChangeReducer";

const AUTO_DISMISS_MS = 8000;

function noticeAction(code: string, action: string | undefined): "open-system" | "show-downloads" | "open-settings" | null {
  if (action === "open-system" || code === "new-window-post" || code === "new-window-unknown") return "open-system";
  if (action === "show-downloads") return "show-downloads";
  if (action === "open-settings" || code === "proxy-failed" || code === "site-data-partial") return "open-settings";
  return null;
}

function NoticeRow({ notice }: { notice: BrowserNoticeItem }) {
  const t = useT();
  const dismissNotice = useBrowserStore((s) => s.dismissNotice);
  const missingSource = useBrowserStore((s) => notice.code.startsWith("new-window-")
    && !s.snapshot?.group.tabs.some((tab) => tab.id === notice.tabId));
  const action = noticeAction(notice.code, notice.action);
  useEffect(() => {
    if (action) return undefined;
    const timer = window.setTimeout(() => dismissNotice(notice.id), AUTO_DISMISS_MS);
    return () => window.clearTimeout(timer);
  }, [action, dismissNotice, notice.id, notice.createdAt]);

  const runAction = () => {
    if (action === "open-system") {
      // Target the tab that owns the notice so a rejected download returns to
      // its origin site even if another tab became active meanwhile.
      void executeBrowserCommand("openInSystem", { source: "notice", tabId: notice.tabId });
    } else if (action === "show-downloads") {
      void executeBrowserCommand("downloads", { source: "notice" });
    } else if (action === "open-settings") {
      openSettingsSection("browser");
    }
    dismissNotice(notice.id);
  };

  const actionLabel = action === "open-system"
    ? t("browser.noticeOpenSystem")
    : action === "show-downloads"
      ? t("browser.noticeShowDownloads")
      : t("browser.noticeOpenSettings");
  const ActionIcon = action === "open-system" ? ExternalLink : action === "show-downloads" ? Download : Settings;
  const label = noticeText(notice.code, t);

  return (
    <div className="browser-notice" data-testid="browser-notice" data-notice-code={notice.code} role="status">
      <AlertCircle className="browser-notice-icon" size={15} aria-hidden="true" />
      <span className="browser-notice-text">{label}{notice.occurrences !== undefined && notice.occurrences > 1 &&
        <> {t(notice.occurrences === 999 ? "browser.localRequestsBlockedMany" : "browser.localRequestsBlockedCount", {count:notice.occurrences})}</>}</span>
      <div className="browser-notice-actions">
        {action && (
          <button
            type="button"
            className="taomni-btn"
            data-testid="browser-notice-action"
            disabled={missingSource}
            onClick={runAction}
          >
            <ActionIcon className="mr-1 size-3.5" aria-hidden="true" />
            {actionLabel}
          </button>
        )}
        <button
          type="button"
          className="browser-icon-btn"
          data-testid="browser-notice-dismiss"
          aria-label={t("browser.noticeDismiss")}
          onClick={() => dismissNotice(notice.id)}
        >
          <X size={14} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}

/** Window-level notice stack (popup blocks, policy denials, download errors…). */
export function BrowserNoticeStack() {
  const t = useT();
  const notices = useBrowserStore((s) => s.notices);
  if (notices.length === 0) return null;
  return (
    <div className="browser-notices" data-testid="browser-notices" aria-label={t("browser.noticeLabel")} aria-live="polite">
      {notices.map((notice) => notice.action === "popup-consent" || notice.action?.startsWith("protocol:") || notice.action?.startsWith("site-permission:")
        ? <PopupConsent key={notice.id} notice={notice} />
        : <NoticeRow key={notice.id} notice={notice} />)}
    </div>
  );
}

/** Focus the page after closing a panel/find bar and notify native focus owner. */
export function focusActivePage(): void {
  const state = useBrowserStore.getState();
  const tab = activeTabOf(state.snapshot);
  state.requestPageFocus();
  if (tab) void runBrowserAction({ type: "focus", target: "page", tabId: tab.id });
}
