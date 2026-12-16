/** Bookmark editor helpers and a tiny change bus for browser panels/home. */
import type { BrowserTab } from "../../lib/ipc/browser";
import { hostLabel, normalizeUrlKey } from "../../lib/browser/url";
import { openBrowserBookmarkDialog, readBrowserBookmarks } from "../../stores/browserStore";

type LibraryListener = () => void;
const listeners = new Set<LibraryListener>();

export function onBrowserLibraryChange(listener: LibraryListener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function emitBrowserLibraryChange(): void {
  for (const listener of [...listeners]) listener();
}

/** Open the add/edit bookmark dialog for a committed web tab. */
export async function openBookmarkEditorForTab(tab: BrowserTab | null): Promise<boolean> {
  if (!tab || tab.kind !== "web" || !tab.committedUrl) return false;
  const url = tab.committedUrl;
  let bookmarks: Awaited<ReturnType<typeof readBrowserBookmarks>> = [];
  try {
    bookmarks = await readBrowserBookmarks();
  } catch {
    bookmarks = [];
  }
  const key = normalizeUrlKey(url);
  const existing = key ? bookmarks.find((item) => normalizeUrlKey(item.url) === key) : undefined;
  if (existing) {
    openBrowserBookmarkDialog({ mode: "edit", bookmarkId: existing.id, url, title: existing.title });
  } else {
    openBrowserBookmarkDialog({ mode: "add", url, title: tab.title?.trim() || hostLabel(url) });
  }
  return true;
}

export function isBookmarkedUrl(bookmarks: { url: string }[], url: string | null | undefined): boolean {
  if (!url) return false;
  const key = normalizeUrlKey(url);
  if (!key) return false;
  return bookmarks.some((item) => normalizeUrlKey(item.url) === key);
}
