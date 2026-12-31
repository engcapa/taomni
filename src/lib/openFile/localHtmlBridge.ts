import { isTauriRuntime } from "../runtime";

/**
 * Core token-bound bridge helpers for a local HTML document surface.
 *
 * The message protocol
 * (`taomni-html-preview`), token root rules, safe relative navigation, external
 * link classification and address display stay byte-for-byte compatible with
 * the Rust `viewer/local_html` bridge and the QA observer fixtures.
 */
export interface LocalHtmlSession { url: string; token: string }

/** Only the explicit browser stub may return blob documents. Native never accepts them. */
export function browserPreviewSession(session: LocalHtmlSession): boolean {
  return !isTauriRuntime() && /^[\w-]+$/.test(session.token) && session.url.startsWith("blob:");
}

export function validatePreviewSession(session: LocalHtmlSession): void {
  if (browserPreviewSession(session)) { new URL(session.url); return; }
  previewRoot(session);
}
export type LocalHtmlConsoleLevel = "log" | "info" | "warn" | "error" | "debug";
export interface LocalHtmlBridgeMessage {
  type: "taomni-html-preview";
  token: string;
  kind: "console" | "navigate" | "external" | "blocked";
  level?: LocalHtmlConsoleLevel;
  message?: string;
  href?: string;
}

export function previewRoot(session: LocalHtmlSession): URL {
  const url = new URL(session.url);
  if (url.username || url.password || !session.token || !/^[\w-]+$/.test(session.token)) throw new Error("Invalid HTML preview session");
  const protocol = url.protocol;
  const loopback = protocol === "http:" && url.hostname === "127.0.0.1" && Boolean(url.port);
  if (
    !(protocol === "taomni-preview:" && url.hostname === "localhost") &&
    !((protocol === "http:" || protocol === "https:") && url.hostname === "taomni-preview.localhost") &&
    !loopback
  ) throw new Error("Invalid HTML preview protocol");
  if ((!loopback && url.port) || !url.pathname.startsWith(`/${session.token}/`)) throw new Error("Invalid HTML preview token root");
  return new URL(`/${session.token}/`, url);
}

/** Never let a forged bridge message turn the preview into an arbitrary browser or IPC client. */
export function localPreviewHref(href: string, session: LocalHtmlSession, current = session.url): string | null {
  try {
    if (browserPreviewSession(session)) {
      const base = session.url.split("#")[0];
      const url = new URL(href, current);
      return url.href.split("#")[0] === base ? url.href : null;
    }
    const root = previewRoot(session);
    const url = new URL(href, current);
    if (url.protocol !== root.protocol || url.host !== root.host || url.username || url.password || !url.pathname.startsWith(root.pathname)) return null;
    const relative = url.pathname.slice(root.pathname.length);
    for (const segment of relative.split("/")) {
      let decoded = decodeURIComponent(segment);
      // The native protocol decodes once; reject layered traversal too, while
      // keeping ordinary percent signs in filenames (e.g. 50%25.html) valid.
      for (let pass = 0; pass < 4 && /%[\da-f]{2}/i.test(decoded); pass++) {
        const next = decodeURIComponent(decoded);
        if (next === decoded) break;
        decoded = next;
      }
      if (decoded === "." || decoded === ".." || /[\\/\u0000-\u001f\u007f]/.test(decoded)) return null;
    }
    return url.href;
  } catch { return null; }
}

/** Keep the active preview capability out of local history, diagnostics
 * and external proposals. Check local routes after validating the root. */
export function includesPreviewToken(text: string, token: string): boolean {
  if (!token) return false;
  const needle = token.toLowerCase();
  let value = text.toLowerCase();
  for (let pass = 0; pass <= 4; pass++) {
    if (value.includes(needle)) return true;
    if (!value.includes("%")) return false;
    // Decode only bytes. A malformed escape elsewhere cannot mask a match.
    const decoded = value.replace(/%([\da-f]{2})/g, (_match, pair: string) =>
      String.fromCharCode(Number.parseInt(pair, 16)).toLowerCase());
    if (decoded === value) return false;
    value = decoded;
  }
  // Deeper quoting is ambiguous in an exposed route.
  return true;
}

export function previewRoute(href: string, session: LocalHtmlSession): string | null {
  const safe = localPreviewHref(href, session);
  if (!safe) return null;
  const route = browserPreviewSession(session) ? new URL(safe).hash : safe.slice(previewRoot(session).href.length);
  return includesPreviewToken(route, session.token) ? null : route;
}

export function previewRouteUrl(route: string, session: LocalHtmlSession): string | null {
  if (includesPreviewToken(route, session.token)) return null;
  if (browserPreviewSession(session)) return route === "" || route.startsWith("#") ? session.url.split("#")[0] + route : null;
  return localPreviewHref(route, session, previewRoot(session).href);
}

/** Entry route of the granted document, used to offer "return to entry file". */
export function entryPreviewRoute(session: LocalHtmlSession): string {
  return previewRoute(session.url, session) ?? "";
}

/** True when the approved route still names a readable child of the grant root. */
export function isRouteValid(route: string, session: LocalHtmlSession): boolean {
  return previewRouteUrl(route, session) !== null;
}

export function externalPreviewHref(href: string): string | null {
  try {
    const url = new URL(href);
    const hostname = url.hostname.toLowerCase().replace(/\.$/, "");
    return ["http:", "https:"].includes(url.protocol) && !url.username && !url.password &&
      hostname !== "localhost" && !hostname.endsWith(".localhost") && !/^127\./.test(hostname) &&
      hostname !== "[::1]" && !/^\[::ffff:7f[\da-f]{2}:/i.test(hostname) ? url.href : null;
  } catch { return null; }
}

export function readHtmlBridgeMessage(event: MessageEvent, frame: Window | null, session: LocalHtmlSession): LocalHtmlBridgeMessage | null {
  if (!frame || event.source !== frame || !event.data || typeof event.data !== "object") return null;
  const data = event.data as Partial<LocalHtmlBridgeMessage>;
  if (data.type !== "taomni-html-preview" || data.token !== session.token ||
    typeof data.kind !== "string" || !["console", "navigate", "external", "blocked"].includes(data.kind)) return null;
  if (data.href !== undefined && (typeof data.href !== "string" || data.href.length > 16384)) return null;
  if (data.message !== undefined && typeof data.message !== "string") return null;
  const diagnostic = (text?: string) => {
    if (!text) return text;
    const bounded = text.slice(0, 16384);
    return includesPreviewToken(bounded, session.token) ? "…" : bounded.slice(0, 8192);
  };
  return { type: "taomni-html-preview", token: session.token, kind: data.kind,
    href: data.kind === "console" || data.kind === "blocked" ? diagnostic(data.href) : data.href,
    message: diagnostic(data.message),
    level: typeof data.level === "string" && ["log", "info", "warn", "error", "debug"].includes(data.level)
      ? data.level : "log" };
}

export function htmlFileAddress(path: string, route?: string, initialRoute?: string): string {
  const windows = /^[a-z]:[\\/]|^\\\\/i.test(path);
  const normalized = windows ? path.replace(/\\/g, "/") : path;
  const slash = normalized.lastIndexOf("/");
  const relative = route?.split(/[?#]/, 1)[0];
  const initial = initialRoute?.split(/[?#]/, 1)[0];
  let displayPath = normalized;
  if (relative && route !== "" && route !== "#" && relative !== initial) {
    try { displayPath = normalized.slice(0, slash + 1) + relative.split("/").map(decodeURIComponent).join("/"); }
    catch { /* Keep the original readable address on malformed percent input. */ }
  }
  if (windows && displayPath.startsWith("//")) return `file:${displayPath}`;
  return `file://${displayPath.startsWith("/") ? "" : "/"}${displayPath}`;
}

export interface LocalHtmlHistory { entries: string[]; index: number }
export function pushHtmlHistory(history: LocalHtmlHistory, route: string): LocalHtmlHistory {
  if (history.entries[history.index] === route) return history;
  const entries = [...history.entries.slice(0, history.index + 1), route];
  const bounded = entries.slice(-100);
  return { entries: bounded, index: bounded.length - 1 };
}

/** Drop history entries whose files are no longer inside the approved grant root. */
export function pruneHtmlHistory(history: LocalHtmlHistory, session: LocalHtmlSession): LocalHtmlHistory {
  const entries = history.entries.filter((route) => isRouteValid(route, session));
  if (entries.length === history.entries.length) return history;
  const current = history.entries[history.index] ?? "";
  const index = Math.max(0, entries.indexOf(current));
  return { entries, index };
}

/** Append a fragment-only change to the current route without adding a duplicate entry. */
export function replaceRouteFragment(route: string, fragment: string): string {
  const base = route.split("#", 1)[0];
  const hash = fragment ? (fragment.startsWith("#") ? fragment : `#${fragment}`) : "";
  return `${base}${hash}`;
}
