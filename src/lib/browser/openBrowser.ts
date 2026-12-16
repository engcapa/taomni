/**
 * Shared entry helpers for opening the built-in browser from shell surfaces.
 *
 * Callers (primary rail, tools panel, menus, web links, local HTML files) only
 * submit an open request to Core. Core selects the target window, adds/reuses
 * the page and focuses the owning window. A `"opened"` disposition means the
 * main window should reveal the browser surface; `"focused"` means an existing
 * window (usually a detached browser window) was focused and the main window
 * keeps its current workspace.
 */
import { useAppStore } from "../../stores/appStore";
import { applyLocalOpenGrant } from "../../stores/browserStore";
import {
  browserRequestOpen,
  nextBrowserRequestId,
  type BrowserOpenDisposition,
  type BrowserOpenRequest,
  type BrowserOpenResult,
  type BrowserOpenResource,
} from "../ipc/browser";

export function applyBrowserOpenDisposition(result: Pick<BrowserOpenResult, "disposition">): void {
  if (result.disposition === "opened") {
    const app = useAppStore.getState();
    if (app.activeSideTab !== "browser") app.setActiveSideTab("browser");
  }
}

export async function requestBrowserOpen(args: {
  resource: BrowserOpenResource;
  source: string;
  requestId?: string;
}): Promise<BrowserOpenResult> {
  const request: BrowserOpenRequest = {
    requestId: args.requestId ?? nextBrowserRequestId("open"),
    source: args.source,
    resource: args.resource,
  };
  const result = await browserRequestOpen(request);
  applyBrowserOpenDisposition(result);
  return result;
}

/** Primary-rail / tools-panel / menu entry: focus or create the browser group. */
export function openBrowserHome(source = "primary-rail"): Promise<BrowserOpenResult> {
  return requestBrowserOpen({ resource: { kind: "home" }, source });
}

/** Open an already validated absolute HTTP(S) URL in the built-in browser. */
export function openBrowserUrl(url: string, source: string, requestId?: string): Promise<BrowserOpenResult> {
  return requestBrowserOpen({ resource: { kind: "web", url }, source, requestId });
}

export interface BrowserLocalOpenResult extends BrowserOpenResult {
  /** Tab that received the local grant when the owning window was already mounted. */
  tabId?: string;
}

/**
 * Open a locally granted HTML document in the browser.
 *
 * Flow (contract §1/§5): `browserLocalGrant` → `browser_request_open(local)` →
 * the owning window consumes the grant through `apply(local.open)` as soon as
 * its browser lease is ready. When that window is already mounted the created
 * `tabId` is returned; otherwise `tabId` is undefined and the pending grant is
 * queued for the target window's mount (short TTL, one-time).
 */
export async function openBrowserLocalGrant(
  grantId: string,
  source: string,
  requestId?: string,
): Promise<BrowserLocalOpenResult> {
  const effectiveRequestId = requestId ?? nextBrowserRequestId("open");
  const result = await browserRequestOpen({
    requestId: effectiveRequestId,
    source,
    resource: { kind: "local", grantId },
  });
  applyBrowserOpenDisposition(result);
  let tabId: string | undefined;
  // `focused` means an existing detached browser window owns the grant; that
  // window consumes it after receiving `browser://open-request`. Applying it
  // from this (source) window would target the wrong lease and burn the
  // one-time grant.
  if (result.disposition === "opened") {
    try {
      const opened = await applyLocalOpenGrant(grantId, { requestId: effectiveRequestId });
      tabId = opened?.tabId;
    } catch {
      // The notice is emitted by the store; the request itself already succeeded.
    }
  }
  return { ...result, ...(tabId ? { tabId } : {}) };
}

export function isBrowserDisposition(value: string): value is BrowserOpenDisposition {
  return value === "opened" || value === "focused" || value === "queued";
}
