/** Pure failure-notice helpers extracted from `browserStore.ts`. */
import { nextBrowserRequestId, type BrowserAction, type BrowserError } from "../lib/ipc/browser";

export function noticeFromFailure(action: BrowserAction, error: BrowserError): string {
  if (error.code === "NOT_FOUND" && action.type.startsWith("download.")) return "download-offer-expired";
  if ((action.type === "back" || action.type === "forward") && error.code === "UNAVAILABLE" &&
      ["history-target-unavailable", "history-not-submitted", "history-driver-unavailable", "history-availability-unknown", "navigation-owner-changed", "navigation"].includes(error.detailId ?? "")) {
    return "history-not-submitted";
  }
  switch (error.code) {
    case "PROXY_FAILED": return "proxy-failed";
    case "TLS_FAILED": return "tls-failed";
    case "TIMEOUT": return "timeout";
    case "POLICY_DENIED": return "policy-denied";
    case "STALE_OWNER": return "stale-owner";
    case "INVALID_URL": return "invalid-url";
    case "ENGINE_CRASHED": return "engine-crashed";
    case "SOURCE_CHANGED": return "transfer-failed";
    default: break;
  }
  if (action.type === "transfer.prepare" || action.type === "transfer.ready" || action.type === "transfer.abort") return "transfer-failed";
  if (action.type.startsWith("local.")) return "local-open-failed";
  if (action.type.startsWith("download.")) return "download-answer-failed";
  return "action-failed";
}

const SILENT_FAILURE_ACTIONS = new Set<BrowserAction["type"]>(["layout", "focus", "history.read", "library.read", "preferences.read", "network.read"]);

export function shouldNotifyFailure(action: BrowserAction): boolean {
  return !SILENT_FAILURE_ACTIONS.has(action.type);
}

export function actionRequestId(action: BrowserAction): string {
  if (action.type === "local.open" && action.requestId) return action.requestId;
  return nextBrowserRequestId(action.type.replace(/[^a-z0-9]+/gi, "-"));
}
