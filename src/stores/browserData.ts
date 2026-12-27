/**
 * Browser data/read helpers shared by browser panels, home and html-dev's
 * LocalHtmlPane. Re-exported from `browserStore` for compatibility.
 */
import type {
  BrowserApplyResult,
  BrowserBookmark,
  BrowserHistoryPage,
  BrowserLibraryOperation,
  BrowserPreferences,
  BrowserTab,
  BrowserTabPhase,
} from "../lib/ipc/browser";
import { activeTabOf } from "../lib/browser/browserChangeReducer";
import { applyBrowserAction, useBrowserStore } from "./browserStore";

export async function readBrowserHistory(options: { query?: string; site?: string; cursor?: string; limit?: number } = {}): Promise<BrowserHistoryPage> {
  const result = await applyBrowserAction({
    type: "history.read",
    ...(options.cursor ? { cursor: options.cursor } : {}),
    ...(options.limit ? { limit: options.limit } : {}),
    ...(options.query ? { query: options.query } : {}),
    ...(options.site ? { site: options.site } : {}),
  });
  const page = result.result as BrowserHistoryPage | undefined;
  return page && Array.isArray(page.entries) ? page : { entries: [] };
}

export async function readBrowserBookmarks(): Promise<BrowserBookmark[]> {
  const result = await applyBrowserAction({ type: "library.read" });
  const library = result.result as { bookmarks?: BrowserBookmark[] } | BrowserBookmark[] | undefined;
  if (Array.isArray(library)) return library;
  if (library && Array.isArray(library.bookmarks)) return library.bookmarks;
  return [];
}

export async function applyBrowserLibraryOperation(operation: BrowserLibraryOperation): Promise<BrowserApplyResult> {
  return applyBrowserAction({ type: "library.apply", operation });
}

export async function readBrowserPreferences(): Promise<BrowserPreferences | null> {
  try {
    const result = await applyBrowserAction({ type: "preferences.read" });
    const data=result.result as {preferences?:BrowserPreferences}&Partial<BrowserPreferences>|undefined;
    const prefs=data?.preferences??(data as BrowserPreferences|undefined);
    return prefs && typeof prefs.searchTemplate === "string" ? prefs : null;
  } catch {
    return null;
  }
}

export function activeBrowserTab(): BrowserTab | null {
  return activeTabOf(useBrowserStore.getState().snapshot);
}

export function orderedBrowserTabs(): BrowserTab[] {
  return [...(useBrowserStore.getState().snapshot?.group.tabs ?? [])].sort((a, b) => a.order - b.order);
}

/** Whether a web tab currently has a native view that should be shown. */
export function tabShowsNativeView(tab: BrowserTab | null): boolean {
  if (!tab || tab.kind !== "web") return false;
  if (tab.error) return false;
  return tab.phase === "loading" || tab.phase === "ready" || tab.phase === "stopped";
}

export function isTerminalPhase(phase: BrowserTabPhase): boolean {
  return phase === "failed" || phase === "crashed";
}
