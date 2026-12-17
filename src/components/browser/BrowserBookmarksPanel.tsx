import { useCallback, useEffect, useState } from "react";
import { Bookmark as BookmarkIcon, Pencil, Trash2 } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { BrowserBookmark } from "../../lib/ipc/browser";
import { hostLabel } from "../../lib/browser/url";
import {
  applyBrowserLibraryOperation,
  openBrowserBookmarkDialog,
  readBrowserBookmarks,
} from "../../stores/browserStore";
import { Button } from "../ui/Button";
import { emitBrowserLibraryChange, onBrowserLibraryChange } from "./bookmarks";

export interface BrowserBookmarksPanelProps {
  onOpenUrl: (url: string, target: "new" | "current") => void;
}

export function BrowserBookmarksPanel({ onOpenUrl }: BrowserBookmarksPanelProps) {
  const t = useT();
  const [bookmarks, setBookmarks] = useState<BrowserBookmark[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [removed, setRemoved] = useState<BrowserBookmark | null>(null);
  const [busy, setBusy] = useState(false);
  const [undoError, setUndoError] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const items = await readBrowserBookmarks();
      setBookmarks(items);
      setError(false);
    } catch {
      setError(true);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    return onBrowserLibraryChange(() => void load());
  }, [load]);

  const remove = async (bookmark: BrowserBookmark) => {
    if (busy) return;
    setBusy(true);
    setUndoError(false);
    try {
      await applyBrowserLibraryOperation({ kind: "remove", id: bookmark.id });
      setBookmarks((current) => current.filter((item) => item.id !== bookmark.id));
      setRemoved(bookmark);
      emitBrowserLibraryChange();
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  };

  const undo = async () => {
    if (!removed || busy) return;
    setBusy(true);
    setUndoError(false);
    try {
      await applyBrowserLibraryOperation({ kind: "add", title: removed.title, url: removed.url });
      setRemoved(null);
      emitBrowserLibraryChange();
      await load();
    } catch {
      setUndoError(true);
    } finally {
      setBusy(false);
    }
  };

  if (loading && bookmarks.length === 0) {
    return <div className="browser-panel-empty" role="status">{t("browser.loading")}</div>;
  }

  return (
    <>
      {error && (
        <div className="browser-panel-error" role="alert" data-testid="browser-bookmarks-error">
          <span>{t("browser.bookmarksLoadFailed")}</span>
          <Button data-testid="browser-bookmarks-retry" onClick={() => void load()}>{t("browser.bookmarksRetry")}</Button>
        </div>
      )}
      {removed && (
        <div className="browser-panel-note browser-download-actions" data-testid="browser-bookmark-removed">
          <span>{t("browser.bookmarksSavedUndo")}</span>
          <Button data-testid="browser-bookmark-undo" disabled={busy} onClick={() => void undo()}>{t("browser.undo")}</Button>
          {undoError && <span role="alert" className="browser-dialog-error">{t("browser.bookmarksUndoFailed")}</span>}
        </div>
      )}
      {bookmarks.length === 0 ? (
        <div className="browser-panel-empty" data-testid="browser-bookmarks-empty">
          <BookmarkIcon size={26} aria-hidden="true" />
          <strong>{t("browser.bookmarksPanelEmpty")}</strong>
          <span>{t("browser.bookmarksPanelEmptyHint")}</span>
        </div>
      ) : (
        <div data-testid="browser-bookmark-list">
          {bookmarks.map((bookmark) => (
            <div key={bookmark.id} className="browser-list-row" data-testid="browser-bookmark-row" data-bookmark-id={bookmark.id} data-url={bookmark.url}>
              <button
                type="button"
                className="browser-list-main"
                data-testid="browser-bookmark-open"
                title={bookmark.url}
                onClick={() => onOpenUrl(bookmark.url, "new")}
              >
                <span className="browser-list-title">{bookmark.title}</span>
                <span className="browser-list-sub" dir="ltr">{hostLabel(bookmark.url)} · {bookmark.url}</span>
              </button>
              <div className="browser-list-actions">
                <button
                  type="button"
                  className="browser-icon-btn"
                  data-testid="browser-bookmark-edit"
                  aria-label={`${t("browser.bookmarksEdit")} ${bookmark.title}`}
                  title={t("browser.bookmarksEdit")}
                  onClick={() => openBrowserBookmarkDialog({ mode: "edit", bookmarkId: bookmark.id, url: bookmark.url, title: bookmark.title })}
                >
                  <Pencil size={14} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="browser-icon-btn"
                  data-testid="browser-bookmark-remove"
                  aria-label={`${t("browser.bookmarksRemove")} ${bookmark.title}`}
                  title={t("browser.bookmarksRemove")}
                  disabled={busy}
                  onClick={() => void remove(bookmark)}
                >
                  <Trash2 size={14} aria-hidden="true" />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
