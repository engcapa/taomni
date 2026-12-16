/**
 * Detached browser window routing helpers (design §4.2).
 *
 * Real windows use label `browser-<uuid>` and route `index.html#browser=<uuid>`.
 * Browser-preview windows opened through `open_detached_window(kind="browser")`
 * use `?browser=<uuid>`. Only random, safe IDs cross window boundaries; page
 * URLs and restore credentials never travel through the generic handoff store.
 */
import { getCurrentWindow } from "@tauri-apps/api/window";
import { closeCurrentDetachedWindow, openDetachedWindow } from "../detachWindowing";
import { isTauriRuntime } from "../runtime";
import { BROWSER_WINDOW_PREFIX } from "./browserConstants";

const SAFE_WINDOW_ID = /^[A-Za-z0-9_-]{4,80}$/;
const BROWSER_ROUTE_RE = /^#?browser=([^&#]+)/;

export interface BrowserRoute {
  id: string;
}

function decodeRouteValue(raw: string): string | null {
  try {
    const decoded = decodeURIComponent(raw);
    return SAFE_WINDOW_ID.test(decoded) ? decoded : null;
  } catch {
    return null;
  }
}

/** Parse `#browser=<id>` or `?browser=<id>` from a raw URL fragment/search. */
export function parseBrowserRoute(hash: string, search: string): BrowserRoute | null {
  const hashMatch = BROWSER_ROUTE_RE.exec(hash);
  if (hashMatch) {
    const id = decodeRouteValue(hashMatch[1]);
    if (id) return { id };
  }
  if (search) {
    const value = new URLSearchParams(search.startsWith("?") ? search : `?${search}`).get("browser");
    if (value) {
      const id = decodeRouteValue(value);
      if (id) return { id };
    }
  }
  return null;
}

/** Current browser window id when this WebView was opened as a browser window. */
export function detectBrowserRoute(): BrowserRoute | null {
  if (typeof window === "undefined") return null;
  return parseBrowserRoute(window.location.hash, window.location.search);
}

export function browserWindowLabel(id: string): string {
  return `${BROWSER_WINDOW_PREFIX}${id}`;
}

export function browserWindowRouteHash(id: string): string {
  return `#browser=${encodeURIComponent(id)}`;
}

/** Preview URL for browser mode (query parameter form, like other detached routes). */
export function browserDetachedPreviewUrl(id: string): string {
  const url = new URL(window.location.href);
  for (const key of Array.from(url.searchParams.keys())) url.searchParams.delete(key);
  url.searchParams.set("browser", id);
  url.hash = "";
  return url.toString();
}

/** Synchronous best-effort label of the current WebView: `browser-<id>` or `main`. */
export function currentBrowserWindowLabelSync(): string {
  const route = detectBrowserRoute();
  return route ? browserWindowLabel(route.id) : "main";
}

/** Resolve the real window label (native) or the route-derived one (preview). */
export async function currentBrowserWindowLabel(): Promise<string> {
  const route = detectBrowserRoute();
  if (route) return browserWindowLabel(route.id);
  if (!isTauriRuntime()) return "main";
  try {
    return getCurrentWindow().label || "main";
  } catch {
    return "main";
  }
}

/**
 * Open a detached browser window for a pre-created group. In native builds the
 * window is owned by Core; this helper exists for preview and explicit shell
 * requests. Returns nothing; the target window mounts its own browser surface.
 */
export async function openDetachedBrowserWindow(
  id: string,
  options: { width?: number; height?: number } = {},
): Promise<void> {
  if (!SAFE_WINDOW_ID.test(id)) throw new Error("Invalid browser window identifier.");
  const width = options.width ?? 1100;
  const height = options.height ?? 720;
  if (isTauriRuntime()) {
    await openDetachedWindow({
      kind: "browser" as never,
      sessionId: id,
      title: "Browser",
      width,
      height,
    });
    return;
  }
  const url = browserDetachedPreviewUrl(id);
  const handle = window.open(url, `taomni_browser_${id}`, `width=${width},height=${height},resizable=yes,scrollbars=yes`);
  if (!handle) throw new Error("popup-blocked");
}

export async function closeCurrentBrowserWindow(): Promise<void> {
  if (isTauriRuntime()) {
    await closeCurrentDetachedWindow();
    return;
  }
  window.close();
}
