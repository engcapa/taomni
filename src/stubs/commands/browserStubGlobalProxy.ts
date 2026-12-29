/** Modeled settings/leave protocol only. The preview never changes a system proxy. */
import { view, planned, resetProxyEditors, editorCommand } from "./browserStubProxyEditor";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import type { BrowserDownloadTask, BrowserLeaveRequirement, BrowserPreferences } from "../../lib/ipc/browser";
import {
  browserError, bumpRevision, currentWindowLabel, emitDownloadDelta, emitPreferencesChanged,
  existingPreviewState, loadState, nextId, saveState, type BrowserStubState,
} from "./browserStubState";
import { invalidatePreviewTransfers, previewEgressChanged } from "./browserStubRouteChanges";
import {
  PREVIEW_APP_PROXY_KEY, readPreviewAppProxy, readPreviewAppProxyStrict, writePreviewAppProxy,
} from "./browserStubAppProxyStorage";
import { loadStubVault } from "./vault";

let reviews: { key: string; resources: string; until: number }[] = [];

function config(c?: AppProxyConfig) {
  return c ? [c.enabled, c.mode, c.session_id, c.kind, c.host, c.port, c.username, c.password_ref] : null;
}

function readSettings() {
  try {
    return readPreviewAppProxyStrict();
  } catch {
    throw browserError("UNAVAILABLE", true, "proxy-config-read");
  }
}

export function resetProxyPreview() {
  localStorage.removeItem(PREVIEW_APP_PROXY_KEY);
  reviews = [];
  resetProxyEditors();
}

/** All browser settings entry points commit through the same route boundary,
 * after revision and editor validation. Unrelated writes do not stop a transfer.
 */
export function commitPreviewPreferences(state: BrowserStubState, next: BrowserPreferences) {
  const current = next.network.mode === "app" ? readSettings() : readPreviewAppProxy();
  const changed = previewEgressChanged(state.preferences.network, next.network, current);
  const paused = changed ? invalidatePreviewTransfers(state) : [];
  state.preferences = { ...next, revision: state.preferences.revision + 1 };
  if (changed) bumpRevision(state);
  saveState(state);
  for (const task of paused) emitDownloadDelta(state, { task });
  emitPreferencesChanged(state);
}

function reviewResources(
  state: BrowserStubState, current: AppProxyConfig, candidate: AppProxyConfig | undefined, editId: unknown,
) {
  const all = Object.entries(state.storedIdentities ?? {}).map(([id, scope]) => ({ id, scope }));
  all.push({ id: state.currentIdentity ?? state.defaultIdentityId!, scope: state });
  const views: string[] = [];
  const impact = all.sort((a, b) => a.id.localeCompare(b.id)).map(({ id, scope }) => {
    const tabs = Object.values(scope.groups).flatMap(g => g.tabs.map(t => [g.id, t.id, t.navId, t.phase]));
    if (scope.preferences.network.mode === "app") {
      for (const row of tabs) {
        if (row[3] === "ready" || row[3] === "loading") {
          views.push(id === state.currentIdentity ? String(row[1]) : "private-view-" + views.length);
        }
      }
    }
    return [id, scope.preferences.revision, tabs];
  });
  const resources = JSON.stringify([state.generation, editId, config(current), config(candidate), impact]);
  return { all, views, resources };
}

function preflight(state: BrowserStubState, review: ReturnType<typeof reviewResources>): BrowserLeaveRequirement {
  const { views, resources } = review;
  let entry = reviews.find(r => r.resources === resources);
  if (!entry) {
    entry = { key: nextId(state, "proxy-review"), resources, until: Date.now() + 120000 };
    reviews = reviews.slice(-15);
    reviews.push(entry);
    saveState(state);
  }
  return { token: entry.key, state: "allowed", items: [], rebuildViews: views, platformLeaveSupported: false };
}

function refreshRoutes(
  state: BrowserStubState, review: ReturnType<typeof reviewResources>,
  current: AppProxyConfig, candidate: AppProxyConfig,
) {
  let changed = false;
  const visible: BrowserDownloadTask[] = [];
  for (const { scope } of review.all) {
    if (!previewEgressChanged(scope.preferences.network, scope.preferences.network, current, candidate)) continue;
    changed = true;
    const paused = invalidatePreviewTransfers(scope);
    // Never broadcast an inactive identity's filenames.
    if (scope === state) visible.push(...paused);
  }
  if (changed) {
    bumpRevision(state);
    saveState(state);
    for (const task of visible) emitDownloadDelta(state, { task });
  }
}

export function globalProxyPreview(cmd: string, args: Record<string, unknown>) {
  if (currentWindowLabel() !== "main") throw browserError("POLICY_DENIED", false, "proxy-settings-owner");
  const locked = loadStubVault().state === "locked";
  if (cmd === "get_app_proxy_config") return view("application", readSettings(), !locked);
  if (locked) throw browserError("POLICY_DENIED", false, "proxy-editor-owner");
  if (cmd.startsWith("proxy_editor_")) {
    const area = args.area;
    if (area === "application") return editorCommand(cmd, area, readSettings(), args);
    if (area !== "web" && area !== "local-html") throw browserError("POLICY_DENIED", false, "proxy-editor-input");
    const p = loadState().preferences;
    return editorCommand(cmd, area, area === "web" ? p.network.custom : p.localHtml.network.custom, args);
  }

  const current = readSettings();
  const candidate = args.config ? planned("application", current, args.config) : undefined;
  const expected = args.expected ? planned("application", current, args.expected) : undefined;
  const editId = (args.config as { editId?: string } | undefined)?.editId;
  const state = existingPreviewState();
  const review = state && reviewResources(state, current, candidate, editId);
  reviews = reviews.filter(r => r.until > Date.now());
  if (cmd === "browser_app_proxy_preflight") {
    if (expected && JSON.stringify(config(expected)) !== JSON.stringify(config(current))) {
      throw browserError("STALE_OWNER", true, "proxy-preflight-stale");
    }
    return state && review ? preflight(state, review) : null;
  }
  if (cmd !== "save_app_proxy_config") throw browserError("POLICY_DENIED", false, "proxy-settings-command");
  if (!candidate) throw browserError("POLICY_DENIED", false, "proxy-editor-input");
  if (JSON.stringify(config(candidate)) === JSON.stringify(config(current))) return view("application", current);
  const approval = reviews.find(r => r.key === args.approvalToken);
  reviews = reviews.filter(r => r !== approval);
  if (review ? approval?.resources !== review.resources : args.approvalToken != null) {
    throw browserError("STALE_OWNER", true, "proxy-preflight-stale");
  }
  try {
    // Persist only the redacted endpoint, never the receipt or edit ID.
    writePreviewAppProxy(candidate);
  } catch {
    throw browserError("UNAVAILABLE", true, "proxy-save-failed");
  }
  if (state && review) refreshRoutes(state, review, current, candidate);
  return view("application", candidate);
}
