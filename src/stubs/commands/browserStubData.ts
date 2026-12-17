/**
 * Browser-mode stub library/history helpers (bookmarks + 30-day history).
 */
import type {
  BrowserBookmark,
  BrowserHistoryPage,
  BrowserLibraryOperation,
} from "../../lib/ipc/browser";
import {
  browserError,
  nextId,
  saveState,
  type BrowserStubState,
} from "./browserStubState";
import { validateWebUrl } from "../../lib/browser/url";

export function applyLibrary(state: BrowserStubState, operation: BrowserLibraryOperation): unknown {
  if (operation.kind === "add") {
    const url = validateWebUrl(operation.url);
    if (!url.ok) throw browserError("INVALID_URL", false);
    const existing = state.bookmarks.find((item) => item.url === url.url.href);
    if (existing) return { bookmark: existing };
    const bookmark: BrowserBookmark = {
      id: nextId(state, "bm"),
      title: operation.title.trim() || url.url.hostname,
      url: url.url.href,
      createdAt: Date.now(),
    };
    state.bookmarks.unshift(bookmark);
    saveState(state);
    return { bookmark };
  }
  if (operation.kind === "update") {
    const url = validateWebUrl(operation.url);
    if (!url.ok) throw browserError("INVALID_URL", false);
    const bookmark = state.bookmarks.find((item) => item.id === operation.id);
    if (!bookmark) throw browserError("NOT_FOUND", false);
    bookmark.title = operation.title.trim() || bookmark.title;
    bookmark.url = url.url.href;
    bookmark.updatedAt = Date.now();
    saveState(state);
    return { bookmark };
  }
  const bookmark = state.bookmarks.find((item) => item.id === operation.id);
  state.bookmarks = state.bookmarks.filter((item) => item.id !== operation.id);
  saveState(state);
  return { removed: !!bookmark };
}

export function readHistory(state: BrowserStubState, args: { cursor?: string; limit?: number; query?: string; site?: string }): BrowserHistoryPage {
  const cutoff = Date.now() - 30 * 24 * 60 * 60 * 1000;
  const query = (args.query ?? "").trim().toLowerCase();
  const site = (args.site ?? "").trim().toLowerCase();
  let entries = state.history.filter((entry) => entry.visitedAt >= cutoff);
  if (query) entries = entries.filter((entry) => entry.title.toLowerCase().includes(query) || entry.url.toLowerCase().includes(query));
  if (site) {
    entries = entries.filter((entry) => {
      try {
        return new URL(entry.url).hostname.toLowerCase() === site || new URL(entry.url).hostname.toLowerCase().endsWith(`.${site}`);
      } catch {
        return false;
      }
    });
  }
  entries = [...entries].sort((a, b) => b.visitedAt - a.visitedAt);
  const offset = Math.max(0, Number.parseInt(args.cursor ?? "0", 10) || 0);
  const limit = Math.min(200, Math.max(1, args.limit ?? 50));
  const slice = entries.slice(offset, offset + limit);
  const next = offset + slice.length < entries.length ? String(offset + slice.length) : undefined;
  return { entries: slice, nextCursor: next, total: entries.length };
}

