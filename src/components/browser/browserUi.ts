/** Small pure display helpers shared by browser components. */
import type { TranslateFn } from "../../lib/i18n";
import type { BrowserError, BrowserFindDelta, BrowserTab } from "../../lib/ipc/browser";
import { hostLabel } from "../../lib/browser/url";

export function tabDisplayTitle(tab: BrowserTab, t: TranslateFn): string {
  const title = tab.title?.trim();
  if (title) return title;
  if (tab.kind === "local") return tab.local?.name ?? t("browser.localFileTag");
  if (tab.phase === "blank") return t("browser.newTab");
  if (tab.phase === "loading") return hostLabel(tab.pendingUrl ?? tab.committedUrl) || t("browser.pageLoading");
  if (tab.phase === "failed" || tab.phase === "crashed") return t("browser.tabError");
  return hostLabel(tab.committedUrl) || t("browser.newTab");
}

export function tabAddressHint(tab: BrowserTab, t: TranslateFn): string {
  if (tab.kind === "local") return tab.local?.path ?? "";
  if (tab.phase === "loading") return t("browser.loadingTab");
  if (tab.phase === "deferred") return t("browser.pageDeferred");
  if (tab.phase === "failed" || tab.phase === "crashed") return t("browser.tabError");
  return tab.committedUrl ?? "";
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2)} ${units[unit]}`;
}

export function formatEta(t: TranslateFn, seconds: number | undefined): string {
  if (seconds === undefined || !Number.isFinite(seconds) || seconds < 0) return "";
  if (seconds < 60) return t("browser.downloadEtaSeconds", { seconds: Math.max(1, Math.round(seconds)) });
  const minutes = Math.floor(seconds / 60);
  const rest = Math.round(seconds % 60);
  return t("browser.downloadEtaValue", { minutes, seconds: rest });
}

export function formatClock(timestamp: number): string {
  try {
    return new Date(timestamp).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  } catch {
    return "";
  }
}

export function historyDayKey(timestamp: number, now = Date.now()): "today" | "yesterday" | "earlier" {
  const startOfToday = new Date(now);
  startOfToday.setHours(0, 0, 0, 0);
  const dayMs = 24 * 60 * 60 * 1000;
  if (timestamp >= startOfToday.getTime()) return "today";
  if (timestamp >= startOfToday.getTime() - dayMs) return "yesterday";
  return "earlier";
}

export function historyDayLabel(timestamp: number): string {
  try {
    return new Date(timestamp).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
  } catch {
    return new Date(timestamp).toISOString().slice(0, 10);
  }
}

export function browserErrorText(error: BrowserError | undefined, t: TranslateFn): string {
  const code = error?.code ?? "UNKNOWN";
  const key = `browser.errorCode.${code}`;
  const label = t(key);
  return label === key ? t("browser.errorCode.UNKNOWN") : label;
}

export function browserErrorHint(error: BrowserError | undefined, t: TranslateFn): string {
  switch (error?.code) {
    case "TLS_FAILED": return t("browser.errorTlsHint");
    case "PROXY_FAILED":
      return error.detailId === "proxy-loopback-unverified"
        ? t("browser.errorProxyLoopbackHint")
        : t("browser.errorProxyHint");
    case "TIMEOUT": return t("browser.errorTimeoutHint");
    case "ENGINE_CRASHED": return t("browser.errorCrashHint");
    case "UNAVAILABLE": return t("browser.errorUnavailableHint");
    case "UNSUPPORTED": return t("browser.errorUnsupportedHint");
    case "POLICY_DENIED": case "INVALID_URL": return t("browser.errorPolicyHint");
    case "STORAGE_FAILED": return t("browser.errorStorageHint");
    case "SOURCE_CHANGED": return t("browser.errorSourceChangedHint");
    default: return t("browser.errorGenericHint");
  }
}

export function noticeText(code: string, t: TranslateFn): string {
  const key = `browser.notices.${code}`;
  const text = t(key);
  return text === key ? t("browser.notices.action-failed") : text;
}

export function findSummary(find: BrowserFindDelta, t: TranslateFn): string {
  if (find.failed) return t("browser.findFailed");
  // WKFindResult only confirms a match. Do not present a fabricated total.
  if (find.matches === -1 && find.current > 0) return t("browser.findMatchFound");
  // WebKit reports `found-text` with the current match number even when the
  // total-match count is not available yet (or is reported as 0 for a single
  // page). Treat a positive current match as at least one total match.
  const total = find.matches > 0 ? find.matches : (find.current > 0 ? find.current : 0);
  if (total <= 0) return t("browser.findNoResults");
  return t("browser.findResults", { current: Math.max(1, find.current), total });
}

/** Resolve the tab displayed in a browser surface (active tab or first tab). */
export function resolveActiveTab(tabs: BrowserTab[], activeTabId: string | null): BrowserTab | null {
  if (activeTabId) {
    const found = tabs.find((tab) => tab.id === activeTabId);
    if (found) return found;
  }
  return tabs[0] ?? null;
}

export function truncateMiddle(value: string, max = 60): string {
  if (value.length <= max) return value;
  const head = Math.ceil((max - 1) / 2);
  const tail = Math.floor((max - 1) / 2);
  return `${value.slice(0, head)}…${value.slice(-tail)}`;
}
