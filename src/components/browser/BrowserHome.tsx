import { useCallback, useEffect, useMemo, useState } from "react";
import { Bookmark as BookmarkIcon, Clock, History as HistoryIcon, Globe, RotateCcw } from "lucide-react";
import { Button } from "../ui/Button";
import { useT } from "../../lib/i18n";
import type { BrowserBookmark, BrowserHistoryEntry, BrowserTab } from "../../lib/ipc/browser";
import { hostLabel } from "../../lib/browser/url";
import {
  activeBrowserTab,
  readBrowserBookmarks,
  readBrowserHistory,
  runBrowserAction,
  useBrowserStore,
} from "../../stores/browserStore";
import { onBrowserLibraryChange } from "./bookmarks";
import { LocalHtmlPendingPanel } from "./local/LocalHtmlPendingPanel";

export interface BrowserHomeProps {
  tab: BrowserTab | null;
}

/**
 * Local new-tab page: optional session restore card, bookmarks and recently
 * visited pages. Only local IPC reads are issued; nothing here touches the
 * network or prefetches previously open sites before the user restores them.
 */
export function BrowserHome({ tab }: BrowserHomeProps) {
  const t = useT();
  const pendingRestore = useBrowserStore((s) => s.snapshot?.pendingRestore ?? null);
  const dismissed = useBrowserStore((s) => s.pendingRestoreDismissed);
  const revision = useBrowserStore((s) => s.revision);
  const [bookmarks, setBookmarks] = useState<BrowserBookmark[]>([]);
  const [recent, setRecent] = useState<BrowserHistoryEntry[]>([]);
  const [busy, setBusy] = useState<"restore" | "defer" | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const [library, history] = await Promise.all([
        readBrowserBookmarks().catch(() => []),
        readBrowserHistory({ limit: 8 }).catch(() => ({ entries: [] })),
      ]);
      setBookmarks(Array.isArray(library) ? library.slice(0, 8) : []);
      setRecent(history.entries.slice(0, 8));
      setLoadFailed(false);
    } catch {
      setLoadFailed(true);
    }
  }, []);

  useEffect(() => {
    void refresh();
    return onBrowserLibraryChange(() => void refresh());
  }, [refresh, revision]);

  const showPrompt = !!pendingRestore && pendingRestore.totalRestorable > 0 && !pendingRestore.promptDismissed && !dismissed;
  const showDismissedHint = !!pendingRestore && pendingRestore.totalRestorable > 0 && !showPrompt;
  const unrestorable = useMemo(
    () => (pendingRestore?.entries ?? []).filter((entry) => entry.status === "unrestorable"),
    [pendingRestore],
  );
  const restorableCount = pendingRestore?.totalRestorable ?? 0;

  const restore = async () => {
    if (!pendingRestore || busy) return;
    setBusy("restore");
    try {
      await runBrowserAction({ type: "session.restore", generation: pendingRestore.generation });
    } finally {
      setBusy(null);
    }
  };

  const defer = async () => {
    if (busy) return;
    setBusy("defer");
    try {
      await runBrowserAction({ type: "session.defer" });
    } finally {
      setBusy(null);
    }
  };

  const openUrl = (url: string) => {
    const active = tab ?? activeBrowserTab();
    if (!active) return;
    void runBrowserAction({ type: "navigate", tabId: active.id, url });
    useBrowserStore.getState().requestPageFocus();
  };

  return (
    <div className="browser-home" data-testid="browser-home">
      <div className="browser-home-inner">
        <div>
          <h1 className="browser-home-heading">{t("browser.homeTitle")}</h1>
          <p className="browser-home-subtitle">{t("browser.homeSubtitle")}</p>
        </div>

        {showPrompt && pendingRestore && (
          <section className="browser-restore-card" data-testid="browser-restore-card" aria-labelledby="browser-restore-title">
            <h2 id="browser-restore-title">
              <RotateCcw size={16} aria-hidden="true" />
              {t("browser.restorePrompt", { count: restorableCount })}
            </h2>
            <p>{t("browser.restorePromptBody")}</p>
            {unrestorable.length > 0 && (
              <ul className="browser-restore-unrestorable" data-testid="browser-restore-unrestorable">
                {unrestorable.map((entry) => (
                  <li key={entry.id}>
                    {entry.title || entry.url || entry.path || entry.id}
                    {entry.reason ? ` — ${entry.reason}` : ""}
                  </li>
                ))}
              </ul>
            )}
            <div className="browser-restore-actions">
              <Button data-testid="browser-restore-dismiss" busy={busy === "defer"} disabled={busy !== null} onClick={() => void defer()}>
                {t("browser.restoreDismiss")}
              </Button>
              <Button variant="primary" data-testid="browser-restore-session" busy={busy === "restore"} disabled={busy !== null} onClick={() => void restore()}>
                {t("browser.restoreCount", { count: restorableCount })}
              </Button>
            </div>
            <p className="browser-home-empty">{t("browser.restoreDeferredNote")}</p>
          </section>
        )}

        {showDismissedHint && (
          <div className="browser-home-dismissed" data-testid="browser-restore-dismissed-note">
            <span>{t("browser.restorePromptDismissedNote")}</span>
            <Button data-testid="browser-restore-session-inline" busy={busy === "restore"} onClick={() => void restore()}>
              {t("browser.restoreSession")}
            </Button>
          </div>
        )}

        <LocalHtmlPendingPanel />

        {loadFailed && (
          <div className="browser-panel-error" role="alert">
            <span>{t("browser.panelLoadFailed")}</span>
            <Button data-testid="browser-home-retry" onClick={() => void refresh()}>{t("browser.retry")}</Button>
          </div>
        )}

        <div className="browser-home-columns">
          <section className="browser-home-section" aria-labelledby="browser-home-bookmarks-title">
            <h3 id="browser-home-bookmarks-title">
              <BookmarkIcon className="mr-1 inline size-3.5" aria-hidden="true" />
              {t("browser.homeBookmarksTitle")}
            </h3>
            {bookmarks.length > 0 ? (
              <div className="browser-home-list" data-testid="browser-home-bookmarks">
                {bookmarks.map((bookmark) => (
                  <button
                    key={bookmark.id}
                    type="button"
                    className="browser-home-item"
                    data-testid="browser-home-bookmark"
                    data-url={bookmark.url}
                    onClick={() => openUrl(bookmark.url)}
                  >
                    <Globe size={14} aria-hidden="true" />
                    <span className="browser-home-item-title">{bookmark.title}</span>
                    <span className="browser-home-item-host">{hostLabel(bookmark.url)}</span>
                  </button>
                ))}
              </div>
            ) : (
              <p className="browser-home-empty" data-testid="browser-home-bookmarks-empty">{t("browser.homeBookmarksEmpty")}</p>
            )}
          </section>

          <section className="browser-home-section" aria-labelledby="browser-home-recent-title">
            <h3 id="browser-home-recent-title">
              <Clock className="mr-1 inline size-3.5" aria-hidden="true" />
              {t("browser.homeRecentTitle")}
            </h3>
            {recent.length > 0 ? (
              <div className="browser-home-list" data-testid="browser-home-recent">
                {recent.map((entry) => (
                  <button
                    key={entry.id}
                    type="button"
                    className="browser-home-item"
                    data-testid="browser-home-recent-item"
                    data-url={entry.url}
                    onClick={() => openUrl(entry.url)}
                  >
                    <HistoryIcon size={14} aria-hidden="true" />
                    <span className="browser-home-item-title">{entry.title || hostLabel(entry.url)}</span>
                    <span className="browser-home-item-host">{hostLabel(entry.url)}</span>
                  </button>
                ))}
              </div>
            ) : (
              <p className="browser-home-empty" data-testid="browser-home-recent-empty">{t("browser.homeRecentEmpty")}</p>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
