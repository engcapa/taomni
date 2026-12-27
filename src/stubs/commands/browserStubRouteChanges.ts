/** Compare preview policies privately: never put endpoints or credential material in a quote or event. */
import type { BrowserDownloadTask, BrowserNetworkPreferences } from "../../lib/ipc/browser";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { clearDownloadTimer } from "./browserStubEngine";
import type { BrowserStubState } from "./browserStubState";

function selected(network: BrowserNetworkPreferences, app: AppProxyConfig): AppProxyConfig | null {
  if (network.mode === "none" || (network.mode === "app" && !app.enabled)) return null;
  return network.mode === "app" ? app : network.custom;
}

/** An installed native endpoint is not observable in a browser preview. Model the
 * known settings inputs only: equivalent direct selections never create a quote;
 * a changed proxy endpoint, opaque session or credential reference requires one.
 */
export function previewEgressChanged(
  before: BrowserNetworkPreferences, after: BrowserNetworkPreferences,
  oldApp: AppProxyConfig, newApp: AppProxyConfig = oldApp,
): boolean {
  const a = selected(before, oldApp), b = selected(after, newApp);
  if (!a || !b) return a !== b;
  if (a.mode !== b.mode) return true;
  if (a.mode === "session") return a.session_id !== b.session_id;
  return a.kind !== b.kind || a.host !== b.host || a.port !== b.port
    || a.username !== b.username || a.password_ref !== b.password_ref;
}

type DownloadScope = Pick<BrowserStubState, "routeRevision" | "downloads">;
export function invalidatePreviewTransfers(scope: DownloadScope): BrowserDownloadTask[] {
  scope.routeRevision = (scope.routeRevision ?? 0) + 1;
  const changed: BrowserDownloadTask[] = [];
  for (const task of scope.downloads) {
    if (task.state !== "downloading" && task.state !== "connecting" && task.state !== "verifying") continue;
    clearDownloadTimer(task.id);
    task.state = "paused"; task.canPause = false; task.canResume = true;
    // Leave the transport originally used on the task until the user accepts
    // the new, revision-bound route for this task.
    task.routeChanged = true; task.updatedAt = Date.now(); task.version += 1;
    changed.push({ ...task });
  }
  return changed;
}
