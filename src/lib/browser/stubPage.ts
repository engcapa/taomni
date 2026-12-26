/**
 * Browser-mode simulated page model.
 *
 * Shared by the browser-mode IPC stub (which decides navigation/title/error
 * state) and the renderer's `BrowserStubPage` (which renders the same
 * `browser-site-*` structure as the native QA fixture). Browser-mode pages are
 * simulations and never claim native WebView or network evidence.
 *
 * Scenario source: `localStorage['taomni.browser.qa.v1']` seeded by the QA
 * `browser_site` fixture (origin, nonce, download metadata, pages).
 */
import type { BrowserBookmark, BrowserHistoryEntry, BrowserPendingRestore, BrowserPreferences, BrowserRect, BrowserRestoreEntry } from "../ipc/browser";

export const BROWSER_QA_SCENARIO_KEY = "taomni.browser.qa.v1";
export const DEFAULT_STUB_ORIGIN = "https://example.test";

export interface BrowserQaPage {
  title: string;
  heading: string;
  testid: string;
}

export interface BrowserQaDownload {
  name: string;
  size: number;
  sha256?: string;
  mime?: string;
  lowSpace?: boolean;
  /** Simulate an existing file so choosing it requires overwrite confirmation. */
  existing?: boolean;
  fail?: "proxy" | "needsSource" | "restart";
  slowMs?: number;
}

export interface BrowserQaScenario {
  version?: number;
  origin?: string;
  nonce?: string;
  pages?: Record<string, BrowserQaPage>;
  download?: BrowserQaDownload;
  restore?: BrowserRestoreEntry[];
  restoreGeneration?: number;
  restorePromptDismissed?: boolean;
  bookmarks?: BrowserBookmark[];
  history?: BrowserHistoryEntry[];
  preferences?: Partial<BrowserPreferences>;
  /** Paths under the simulated origin that fail to load (simulated network error). */
  failPaths?: string[];
  /** One owned Stop-button scenario; ordinary preview navigations retain their normal delays. */
  holdSlowDocumentUntilStop?: boolean;
  /** Request this many revision gaps/duplicates from the stub for recovery testing. */
  faults?: { skipRevisions?: number[]; conflictClear?: boolean };
  /** Loopback port that refuses connections (simulated unavailable page). */
  closedPort?: number;
  /** Browser QA model only: synthetic TLS rejection, never an engine probe. */
  rejectedTlsOrigin?: string;
  /** Preview-only model, never a native process policy. */
  limitedProcess?: boolean;
  /** Simulated layout/visibility probe values for tests. */
  layout?: { width?: number; height?: number };
}

export const DEFAULT_QA_PAGES: Record<string, BrowserQaPage> = {
  "/": { title: "Browser QA Home", heading: "Browser QA Home", testid: "browser-site-home" },
  "/a": { title: "Page A", heading: "Page A", testid: "browser-site-page-a" },
  "/b": { title: "Page B", heading: "Page B", testid: "browser-site-page-b" },
  "/docs": { title: "Docs", heading: "Docs", testid: "browser-site-docs" },
  "/form": { title: "Form Page", heading: "Form Page", testid: "browser-site-form" },
  "/popup": { title: "Popup Page", heading: "Popup Page", testid: "browser-site-popup" },
  "/isolation": { title: "Isolation Probe", heading: "Isolation Probe", testid: "browser-site-isolation" },
  "/error": { title: "Server Error", heading: "Server Error Page", testid: "browser-site-error" },
  "/title-late": { title: "Lazy Title", heading: "Late Title", testid: "browser-site-title" },
  "/history": { title: "History Page", heading: "History Step 1", testid: "browser-site-history" },
  "/cookies": { title: "Cookie Page", heading: "Cookie Page", testid: "browser-site-cookies" },
  "/slow": { title: "Slow Page", heading: "Slow Page", testid: "browser-site-slow" },
};

export interface StubAnchor {
  testId: string;
  href: string;
  label: string;
  download?: boolean;
  newTab?: boolean;
}

export const QA_ANCHORS: Record<string, StubAnchor[]> = {
  "/new-window": [
    { testId: "browser-site-unknown", href: "/unverified-popup", label: "Unverified window request" },
    { testId: "browser-site-link-popup", href: "/b?order=1&next=2#part", label: "Open B in new tab", newTab: true },
  ],
  "/a": [{ testId: "browser-site-link-b", href: "/b", label: "Go to B" }],
  "/b": [{ testId: "browser-site-link-a", href: "/a", label: "Go to A" }],
  "/": [
    { testId: "browser-site-link-a", href: "/a", label: "Page A" },
    { testId: "browser-site-link-b", href: "/b", label: "Page B" },
    { testId: "browser-site-link-download", href: "/download", label: "Download file", download: true },
    { testId: "browser-site-link-popup", href: "/b", label: "Open B in new tab", newTab: true },
    { testId: "browser-site-link-external", href: "https://qa-external.invalid/EXT", label: "External" },
  ],
};

const SEARCH_HOSTS = new Set(["www.bing.com", "bing.com", "www.google.com", "google.com", "duckduckgo.com", "www.duckduckgo.com"]);

export function readBrowserQaScenario(storage: Pick<Storage, "getItem"> | null = typeof localStorage !== "undefined" ? localStorage : null): BrowserQaScenario {
  if (!storage) return {};
  try {
    const raw = storage.getItem(BROWSER_QA_SCENARIO_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as BrowserQaScenario;
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

export function scenarioOrigin(scenario: BrowserQaScenario): string {
  const raw = scenario.origin;
  if (raw) {
    try {
      const url = new URL(raw);
      if (url.protocol === "http:" || url.protocol === "https:") return url.origin;
    } catch {
      /* fall through to the default */
    }
  }
  return DEFAULT_STUB_ORIGIN;
}

export function scenarioPages(scenario: BrowserQaScenario): Record<string, BrowserQaPage> {
  return { ...DEFAULT_QA_PAGES, ...(scenario.pages ?? {}) };
}

export interface StubPageModel {
  url: string;
  host: string;
  kind: "site" | "search" | "generic" | "unreachable";
  title: string;
  heading: string;
  testid: string;
  path: string;
  query: string | null;
  anchors: StubAnchor[];
  notFound: boolean;
  insecure: boolean;
}

function searchModel(url: URL, route: string): StubPageModel {
  const query = url.searchParams.get("q") ?? url.searchParams.get("query") ?? "";
  return {
    url: url.href,
    host: url.hostname.toLowerCase(),
    kind: "search",
    title: "Search Result",
    heading: "Search Result",
    testid: "browser-site-search",
    path: route,
    query,
    anchors: [],
    notFound: false,
    insecure: url.protocol === "http:",
  };
}

/** Resolve the simulated page model for a committed URL. */
export function resolveStubPage(rawUrl: string, scenario: BrowserQaScenario = readBrowserQaScenario()): StubPageModel {
  let url: URL;
  try {
    url = new URL(rawUrl);
  } catch {
    return {
      url: rawUrl,
      host: "",
      kind: "unreachable",
      title: "Invalid URL",
      heading: "Invalid URL",
      testid: "browser-site-error",
      path: "",
      query: null,
      anchors: [],
      notFound: true,
      insecure: false,
    };
  }
  const origin = scenarioOrigin(scenario);
  const host = url.hostname.toLowerCase();
  const route = url.pathname || "/";
  const insecure = url.protocol === "http:";

  if (SEARCH_HOSTS.has(host)) return searchModel(url, route);

  if (url.origin === origin || rawUrl.startsWith(origin)) {
    if (route === "/search") return searchModel(url, route);
    const pages = scenarioPages(scenario);
    if (route === "/redirect") {
      const target = new URL("/b", origin);
      return resolveStubPage(target.href, scenario);
    }
    const page = pages[route];
    if (page) {
      return {
        url: url.href,
        host,
        kind: "site",
        title: page.title,
        heading: page.heading,
        testid: page.testid,
        path: route,
        query: null,
        anchors: (QA_ANCHORS[route] ?? []).map((anchor) => ({ ...anchor })),
        notFound: false,
        insecure,
      };
    }
    return {
      url: url.href,
      host,
      kind: "site",
      title: "Browser QA",
      heading: "Browser QA",
      testid: "browser-site-generic",
      path: route,
      query: null,
      anchors: [],
      notFound: false,
      insecure,
    };
  }

  if (host.endsWith(".invalid")) {
    return {
      url: url.href,
      host,
      kind: "unreachable",
      title: "Site unreachable",
      heading: "Site unreachable",
      testid: "browser-site-unreachable",
      path: route,
      query: null,
      anchors: [],
      notFound: false,
      insecure: false,
    };
  }

  return {
    url: url.href,
    host,
    kind: "generic",
    title: host,
    heading: `Simulated page for ${host}`,
    testid: "browser-site-generic",
    path: route,
    query: null,
    anchors: [],
    notFound: false,
    insecure,
  };
}

/** Resolve an anchor href against the current committed URL. */
export function resolveStubHref(baseUrl: string | null, href: string): string {
  try {
    return new URL(href, baseUrl ?? `${DEFAULT_STUB_ORIGIN}/`).href;
  } catch {
    return href;
  }
}

/** Whether a URL is the fixture's download path on the simulated origin. */
export function isStubDownloadUrl(rawUrl: string, scenario: BrowserQaScenario = readBrowserQaScenario()): boolean {
  try {
    const url = new URL(rawUrl);
    return (url.origin === scenarioOrigin(scenario) || rawUrl.startsWith(scenarioOrigin(scenario))) && url.pathname === "/download";
  } catch {
    return false;
  }
}

export type { BrowserPendingRestore, BrowserRect };
