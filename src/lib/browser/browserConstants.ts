import type { BrowserCaps } from "../ipc/browser";

/** Shared browser window/label constants (design §4.2). */
export const BROWSER_WINDOW_PREFIX = "browser-";
export const BROWSER_WINDOW_MIN_WIDTH = 640;
export const BROWSER_WINDOW_MIN_HEIGHT = 360;
export const BROWSER_WINDOW_DEFAULT_WIDTH = 1100;
export const BROWSER_WINDOW_DEFAULT_HEIGHT = 720;
/** Window-level layout reports are rate-limited by this interval (ms). */
export const BROWSER_LAYOUT_MIN_INTERVAL_MS = 16;
/** Pending one-time local grants expire rather than leaking across windows. */
export const BROWSER_PENDING_GRANT_TTL_MS = 15_000;

export function emptyBrowserCaps(): BrowserCaps {
  return {
    isolated: false,
    routes: [],
    persistentSites: false,
    liveMove: false,
    find: false,
    downloadKinds: [],
    engine: "",
    limitations: [],
  };
}
