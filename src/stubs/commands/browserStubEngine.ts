import {previewSiteRows} from "./browserStubSites";
import { downloadOwner, pruneDownloadOwners, setDownloadOwner, windowDownloads } from "./browserStubDownloadOwners";
/**
 * Browser-mode stub engine: simulated navigation, page side effects and
 * download task progression. Browser preview only — never native evidence.
 */
import {
  BROWSER_CHANGE_EVENT,
  type BrowserAction,
  type BrowserDownloadTask,
  type BrowserTab,
} from "../../lib/ipc/browser";
import {
  appendTab,
  browserError,
  browserQa,
  bumpRevision,
  createTab,
  emitDownloadDelta,
  emitNoticeDelta,
  emitSnapshot,
  emitTab,
  ensureGroup,
  findTab,
  loadState,
  logNavigation,
  logRequest,
  makeLocalTabLocal,
  nextId,
  normalizeOrders,
  saveState,
  type BrowserStubState,
} from "./browserStubState";
import {
  readBrowserQaScenario,
  resolveStubPage,
  scenarioOrigin,
  type BrowserQaScenario,
} from "../../lib/browser/stubPage";
import { validateWebUrl } from "../../lib/browser/url";
import { openBrowserLocalPreview, releaseBrowserLocalPreview } from "./browserLocalBridge";
import { emitTo } from "../tauri-event";
import { isBrowserError } from "../../lib/ipc/browser";

const SLOW_PAGE_MS = 2500;
const DEFAULT_NAV_MS = 45;
const TERMINAL_DOWNLOAD_STATES = new Set(["completed", "cancelled", "failed"]);

const navTimers = new Map<string, ReturnType<typeof setTimeout>>();
const downloadTimers = new Map<string, ReturnType<typeof setTimeout>>();
const sideTimers = new Map<string, ReturnType<typeof setTimeout>[]>();

interface NavOp {
  label: string;
  tabId: string;
  navId: number;
  requestedUrl: string;
  finalUrl: string;
  failure: {code: "POLICY_DENIED" | "TLS_FAILED" | "UNAVAILABLE"; detail: string; retryable: boolean} | null;
  kind: "push" | "replace" | "traverse" | "reload";
  historyIndex?: number;
}
const navOps = new Map<string, NavOp>();

function scenario(): BrowserQaScenario {
  return readBrowserQaScenario();
}

function clearNavTimer(tabId: string): void {
  const timer = navTimers.get(tabId);
  if (timer !== undefined) clearTimeout(timer);
  navTimers.delete(tabId);
}

function clearSideTimers(tabId: string): void {
  for (const timer of sideTimers.get(tabId) ?? []) clearTimeout(timer);
  sideTimers.delete(tabId);
}

function scheduleSide(tabId: string, delay: number, run: () => void): void {
  const timer = setTimeout(() => {
    const list = sideTimers.get(tabId);
    if (list) sideTimers.set(tabId, list.filter((item) => item !== timer));
    run();
  }, delay);
  sideTimers.set(tabId, [...(sideTimers.get(tabId) ?? []), timer]);
}

function scenarioOriginOf(): string {
  return scenarioOrigin(scenario());
}

function navDelayMs(url: string): number {
  try {
    const route = new URL(url).pathname;
    if (route === "/slow") return SLOW_PAGE_MS;
    if (route === "/redirect") return 60;
  } catch {
    /* default */
  }
  return DEFAULT_NAV_MS;
}

function refusedBeforeLaunch(failure: NavOp["failure"]): boolean {
  return failure?.detail === "sandbox-launch-host-denied" || failure?.detail === "sandbox-launch-display-unavailable";
}

function failReasonFor(url: string, origin: string): NavOp["failure"] {
  const sc = scenario();
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return {code:"UNAVAILABLE", detail:"network", retryable:true};
  }
  if (sc.limitedProcess && parsed.origin === origin) {
    // Only these authored preview fixtures simulate startup outcomes; no
    // native flag, host privilege or real desktop process is changed.
    if (parsed.pathname === "/qa-limited-sandbox") return {code:"POLICY_DENIED", detail:"sandbox-consent-required", retryable:true};
    if (parsed.pathname === "/qa-sandbox-host-denied") return {code:"UNAVAILABLE", detail:"sandbox-launch-host-denied", retryable:false};
    if (parsed.pathname === "/qa-sandbox-no-display") return {code:"UNAVAILABLE", detail:"sandbox-launch-display-unavailable", retryable:false};
  }
  if (parsed.origin==="https://rejected.invalid" && parsed.origin===sc.rejectedTlsOrigin) return {code:"TLS_FAILED", detail:"cert-untrusted", retryable:false};
  if (sc.closedPort && (parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost") && parsed.port === String(sc.closedPort)) {
    return {code:"UNAVAILABLE", detail:"network", retryable:true};
  }
  if (parsed.origin === origin && (sc.failPaths ?? []).includes(parsed.pathname)) return {code:"UNAVAILABLE", detail:"network", retryable:true};
  const page = resolveStubPage(url, sc);
  if (page.kind === "unreachable") return {code:"UNAVAILABLE", detail:"network", retryable:true};
  return null;
}

export function startNavigation(
  state: BrowserStubState,
  label: string,
  tab: BrowserTab,
  url: string,
  options: { kind: NavOp["kind"]; historyIndex?: number },
): void {
  const validated = validateWebUrl(url);
  if (!validated.ok) throw browserError("INVALID_URL", false);
  const href = validated.url.href;
  const origin = scenarioOriginOf();
  const route = validated.url.pathname;
  // Simulate an unverifiable popup separately from a form submission. The
  // source tab keeps its URL and history and no target request is recorded.
  if (validated.url.origin === origin && route === "/unverified-popup"
    && tab.committedUrl === origin + "/new-window" && options.kind === "push") {
    emitNoticeDelta(state, label, { tabId: tab.id, code: "new-window-unknown" });
    return;
  }
  const finalUrl = route === "/redirect" ? `${origin}/b` : href;
  const failure = failReasonFor(href, origin);

  clearNavTimer(tab.id);
  clearSideTimers(tab.id);
  state.navSeq += 1;
  const navId = state.navSeq;
  tab.navId = navId;
  tab.phase = "loading";
  tab.pendingUrl = href;
  delete tab.error;
  delete tab.retry;
  navOps.set(tab.id, {
    label,
    tabId: tab.id,
    navId,
    requestedUrl: href,
    finalUrl,
    failure,
    kind: options.kind,
    historyIndex: options.historyIndex,
  });
  bumpRevision(state);
  saveState(state);
  emitTab(state, label, tab);
  if (!refusedBeforeLaunch(failure)) logRequest(href);
  if (route === "/slow") browserQa.requests.push({ url: `${origin}/slow`, ts: Date.now() });
  if (validated.url.origin === origin && route === "/slow" && scenario().holdSlowDocumentUntilStop === true) {
    // This preview fixture models an outstanding document, not a slow timer
    // that can win the race against the user's real toolbar Stop action.
    return;
  }
  const timer = setTimeout(() => commitNavigation(tab.id, navId), navDelayMs(href));
  navTimers.set(tab.id, timer);
}

function commitNavigation(tabId: string, navId: number): void {
  navTimers.delete(tabId);
  const op = navOps.get(tabId);
  if (!op || op.navId !== navId) return;
  navOps.delete(tabId);
  const state = loadState();
  const located = findTab(state, tabId);
  if (!located) return;
  const { label, tab } = located;
  if (tab.navId !== navId || tab.phase !== "loading") return;
  const sc = scenario();
  if (op.failure) {
    bumpRevision(state);
    tab.phase = "failed";
    tab.error = browserError(op.failure.code, op.failure.retryable, op.failure.detail);
    tab.pendingUrl = op.requestedUrl;
    tab.retry = { url: op.requestedUrl, method: "GET", replayable: !refusedBeforeLaunch(op.failure) };
    saveState(state);
    emitTab(state, label, tab);
    browserQa.navigations.push({ url: op.requestedUrl, ts: Date.now(), failed: true } as never);
    return;
  }
  const page = resolveStubPage(op.finalUrl, sc);
  bumpRevision(state);
  tab.phase = "ready";
  tab.committedUrl = op.finalUrl;
  tab.pendingUrl = null;
  tab.title = page.title;
  delete tab.error;
  delete tab.retry;
  // History stack update.
  const stack = state.tabHistory[tab.id] ?? { entries: [], index: -1 };
  if (op.kind === "push") {
    const entries = [...stack.entries.slice(0, stack.index + 1), op.finalUrl];
    state.tabHistory[tab.id] = { entries, index: entries.length - 1 };
  } else if (op.kind === "traverse") {
    const index = Math.max(0, Math.min(stack.entries.length - 1, op.historyIndex ?? stack.index));
    state.tabHistory[tab.id] = { entries: [...stack.entries], index };
  } else {
    const entries = [...stack.entries];
    if (stack.index >= 0 && stack.index < entries.length) entries[stack.index] = op.finalUrl;
    else {
      entries.push(op.finalUrl);
      stack.index = entries.length - 1;
    }
    state.tabHistory[tab.id] = { entries, index: Math.max(0, stack.index) };
  }
  const updated = state.tabHistory[tab.id];
  tab.canGoBack = updated.index > 0;
  tab.canGoForward = updated.index < updated.entries.length - 1;
  // Top-level committed navigations enter local history only.
  state.history.unshift({
    id: nextId(state, "hist"),
    url: op.finalUrl,
    title: page.title,
    visitedAt: Date.now(),
  });
  if (state.history.length > 500) state.history.length = 500;
  saveState(state);
  emitTab(state, label, tab);
  logNavigation(op.finalUrl);
  // A redirect performs a second request for the final target; a normal
  // navigation was already recorded once when the request started.
  if (op.finalUrl !== op.requestedUrl) logRequest(op.finalUrl);
  schedulePageSideEffects(label, tab.id, navId, op.finalUrl);
}

function schedulePageSideEffects(label: string, tabId: string, navId: number, url: string): void {
  let route: string;
  try {
    route = new URL(url).pathname;
  } catch {
    return;
  }
  if (route === "/title-late") {
    scheduleSide(tabId, 450, () => {
      const state = loadState();
      const located = findTab(state, tabId);
      if (!located || located.tab.navId !== navId || located.tab.phase !== "ready") return;
      bumpRevision(state);
      located.tab.title = "Late Title";
      saveState(state);
      emitTab(state, label, located.tab);
    });
  } else if (route === "/history") {
    scheduleSide(tabId, 200, () => {
      const state = loadState();
      const located = findTab(state, tabId);
      if (!located || located.tab.navId !== navId || located.tab.phase !== "ready") return;
      bumpRevision(state);
      const step2 = `${scenarioOriginOf()}/history/step2`;
      located.tab.committedUrl = step2;
      const stack = state.tabHistory[tabId];
      if (stack && stack.index >= 0 && stack.index < stack.entries.length) {
        stack.entries[stack.index] = step2;
        located.tab.canGoBack = stack.index > 0;
        located.tab.canGoForward = stack.index < stack.entries.length - 1;
      }
      saveState(state);
      emitTab(state, label, located.tab);
      logRequest(step2);
    });
  } else if (route === "/popup") {
    scheduleSide(tabId, 300, () => {
      const state = loadState();
      const located = findTab(state, tabId);
      if (!located || located.tab.navId !== navId) return;
      const request = nextId(state, "popup");
      const origin = scenarioOriginOf();
      const answer=previewSiteRows(state,origin).rows[0]; if(answer&&!answer.allow)return;
      if (answer?.allow) {
        const target = createTab(state, {});
        appendTab(located.group, target);
        located.group.activeTabId = target.id;
        bumpRevision(state);
        saveState(state);
        emitSnapshot(state, label);
        startNavigation(state, label, target, origin + "/b", { kind: "push" });
        return;
      }
      (state.popupRequests ??= {})[request] = { source: tabId, navId, origin };
      saveState(state);
      emitNoticeDelta(state, label, {
        tabId, code: "popup-blocked", detailId: request, action: "popup-consent", url: origin,
      });
    });
  }
}

export function stopTab(state: BrowserStubState, label: string, tab: BrowserTab): boolean {
  if (tab.phase !== "loading") return false;
  clearNavTimer(tab.id);
  navOps.delete(tab.id);
  bumpRevision(state);
  tab.phase = "stopped";
  saveState(state);
  emitTab(state, label, tab);
  return true;
}

/* ── Downloads ─────────────────────────────────────────────────────────── */

export function pruneOffers(state: BrowserStubState): boolean {
  const now = Date.now();
  const expired = state.offers.filter((offer) => offer.expiresAt <= now).map((offer) => offer.offerId);
  if (expired.length === 0) return false;
  state.offers = state.offers.filter((offer) => !expired.includes(offer.offerId));
  for (const id of expired) delete state.offerMeta[id];
  saveState(state);
  emitDownloadDelta(state, { removedOfferId: expired[0] });
  return true;
}

export function offerDownload(state: BrowserStubState, label: string, tabId: string | undefined, url: string): void {
  const sc = scenario();
  const download = sc.download ?? { name: "browser-qa.bin", size: 8192 };
  pruneOffers(state);
  if (state.offers.length >= 10) {
    emitNoticeDelta(state, label, { tabId, code: "download-pending-limit" });
    return;
  }
  pruneDownloadOwners(state);
  const offerId = nextId(state, "offer");
  setDownloadOwner(state, offerId, label);
  state.offers.push({
    offerId,
    tabId,
    sourceOrigin: new URL(url).origin,
    suggestedName: download.name.replace(/[\p{Cf}\p{Cc}]/gu, ""),
    size: download.size ?? null,
    mime: download.mime ?? "application/octet-stream",
    kind: "managed-get",
    createdAt: Date.now(),
    expiresAt: Date.now() + 120_000,
  });
  state.offerMeta[offerId] = {
    existing: !!download.existing,
    lowSpace: !!download.lowSpace,
    routeRevision: state.routeRevision ?? 0,
    sha256: download.sha256,
    fail: download.fail,
    slowMs: download.slowMs,
  };
  bumpRevision(state);
  saveState(state);
  emitDownloadDelta(state, { offer: state.offers.find((offer) => offer.offerId === offerId) });
  browserQa.downloads.push({ event: "offer", offerId, ts: Date.now() });
  logRequest(url);
}

export function startDownloadTask(state: BrowserStubState, offerId: string, path: string, restarted = false): BrowserDownloadTask | null {
  const offer = state.offers.find((item) => item.offerId === offerId);
  if (!offer) return null;
  const meta = state.offerMeta[offerId] ?? { existing: false };
  const fileName = path.split(/[\\/]/).pop() || offer.suggestedName;
  const now = Date.now();
  const task: BrowserDownloadTask = {
    id: nextId(state, "task"),
    fileName,
    targetPath: path,
    tabId: offer.tabId,
    displayHost: offer.sourceOrigin ? new URL(offer.sourceOrigin).hostname : undefined,
    state: "connecting",
    receivedBytes: 0,
    totalBytes: offer.size ?? null,
    percent: offer.size ? 0 : null,
    verifier: { kind: "etag", value: "browser-qa-v1" },
    canPause: true,
    canResume: false,
    canCancel: true,
    canRetry: false,
    canCleanup: false,
    route: state.preferences.network.mode,
    routeChanged: false,
    restarted,
    createdAt: now,
    updatedAt: now,
    version: 1,
  };
  setDownloadOwner(state, task.id, downloadOwner(state, offerId));
  state.downloads.unshift(task);
  state.offers = state.offers.filter((item) => item.offerId !== offerId);
  state.decisions = state.decisions.filter((item) => item.offerId !== offerId);
  state.offerMeta[task.id] = meta;
  bumpRevision(state);
  saveState(state);
  emitDownloadDelta(state, { task, removedOfferId: offerId });
  browserQa.downloads.push({ event: "task", taskId: task.id, offerId, state: "connecting", ts: Date.now() });
  scheduleDownloadProgress(task.id);
  return task;
}

export function clearDownloadTimer(taskId: string): void {
  const timer = downloadTimers.get(taskId);
  if (timer !== undefined) clearTimeout(timer);
  downloadTimers.delete(taskId);
}

export function scheduleDownloadProgress(taskId: string): void {
  clearDownloadTimer(taskId);
  const state = loadState();
  const meta = state.offerMeta[taskId] ?? { existing: false };
  const slow = meta.slowMs ?? 420;
  const steps = 4;
  let step = 0;
  const fail = meta.fail;
  const tick = () => {
    const next = loadState();
    const current = next.downloads.find((item) => item.id === taskId);
    if (!current || (current.state !== "connecting" && current.state !== "downloading" && current.state !== "verifying")) {
      clearDownloadTimer(taskId);
      return;
    }
    if (current.state === "connecting") {
      const active = next.downloads.filter(d => d.id !== current.id && (d.state === "downloading" || d.state === "verifying"));
      if (active.length >= 5 || active.filter(d => d.displayHost === current.displayHost).length >= 3) {
        downloadTimers.set(taskId, setTimeout(tick, Math.max(20, slow / steps))); return;
      }
    }
    step += 1;
    const now = Date.now();
    if (current.state === "verifying") {
      current.state = "completed";
      current.receivedBytes = current.totalBytes ?? current.receivedBytes;
      current.percent = 100;
      current.bytesPerSecond = undefined;
      current.etaSeconds = undefined;
      current.canPause = false;
      current.canCancel = false;
      current.canResume = false;
      current.canRetry = false;
      current.canCleanup = false;
      current.actualSha256 = meta.sha256;
      current.checksumKind = meta.sha256 ? "sha256" : undefined;
      current.completedAt = now;
      current.updatedAt = now;
      current.version += 1;
      bumpRevision(next);
      saveState(next);
      emitDownloadDelta(next, { task: { ...current } });
      browserQa.downloads.push({ event: "completed", taskId, state: "completed", ts: now });
      clearDownloadTimer(taskId);
      return;
    }
    if (current.state === "connecting") {
      current.state = "downloading";
      current.updatedAt = now;
      current.version += 1;
      bumpRevision(next);
      saveState(next);
      emitDownloadDelta(next, { task: { ...current } });
    }
    const total = current.totalBytes ?? 4096;
    const target = fail && step >= 2 ? Math.floor(total * 0.4) : Math.floor((total * step) / steps);
    current.receivedBytes = Math.min(total, Math.max(current.receivedBytes, target));
    current.totalBytes = current.totalBytes ?? total;
    current.percent = Math.round((current.receivedBytes / total) * 100);
    current.bytesPerSecond = Math.round(total / Math.max(0.1, slow / 1000));
    current.etaSeconds = Math.max(0, Math.round(((total - current.receivedBytes) / Math.max(1, current.bytesPerSecond))));
    current.updatedAt = now;
    current.version += 1;
    if (fail === "proxy" && step >= 2) {
      current.state = "failed";
      current.error = browserError("PROXY_FAILED", true, "stub-download");
      current.canPause = false;
      current.canCancel = false;
      current.canRetry = true;
      current.canCleanup = true;
      current.version += 1;
      bumpRevision(next);
      saveState(next);
      emitDownloadDelta(next, { task: { ...current } });
      browserQa.downloads.push({ event: "failed", taskId, state: "failed", ts: now });
      clearDownloadTimer(taskId);
      return;
    }
    if (fail === "restart" && step >= 2) {
      current.state = "restartRequired";
      current.error = browserError("INTEGRITY_FAILED", true, "stub-download");
      current.restartReason = "range-mismatch";
      current.canPause = false;
      current.canCancel = false;
      current.canRetry = true;
      current.version += 1;
      bumpRevision(next);
      saveState(next);
      emitDownloadDelta(next, { task: { ...current } });
      browserQa.downloads.push({ event: "restartRequired", taskId, state: "restartRequired", ts: now });
      clearDownloadTimer(taskId);
      return;
    }
    if (fail === "needsSource" && step >= 2) {
      current.state = "needsSource";
      current.error = browserError("SOURCE_CHANGED", true, "stub-download");
      current.canPause = false;
      current.canCancel = false;
      current.canRetry = true;
      current.canCleanup = true;
      current.version += 1;
      bumpRevision(next);
      saveState(next);
      emitDownloadDelta(next, { task: { ...current } });
      browserQa.downloads.push({ event: "needsSource", taskId, state: "needsSource", ts: now });
      clearDownloadTimer(taskId);
      return;
    }
    bumpRevision(next);
    if (step >= steps) current.state = "verifying";
    saveState(next);
    emitDownloadDelta(next, { task: { ...current } });
    downloadTimers.set(taskId, setTimeout(tick, Math.max(40, Math.round(slow / (steps + 1)))));
  };
  downloadTimers.set(taskId, setTimeout(tick, Math.max(40, Math.round(slow / (steps + 1)))));
}


export function emitEmptySnapshot(state: BrowserStubState, label: string, groupId: string): void {
  const lease = Object.values(state.leases).find((item) => item.label === label);
  if (!lease) return;
  const change = {
    epoch: lease.epoch,
    groupId,
    revision: state.revision,
    kind: "snapshot",
    delta: {
      revision: state.revision,
      group: { id: groupId, windowLabel: label, activeTabId: null, tabs: [] },
      pendingRestore: label === "main" ? state.pendingRestore : null,
      ...windowDownloads(state, label),
    },
  };
  void emitTo(label, BROWSER_CHANGE_EVENT, change);
}


export function clearBrowsingData(state: BrowserStubState, options: { clearHistory?: boolean; clearRestore?: boolean; clearSiteData?: boolean; clearDownloadRecords?: boolean }): { cleared: string[]; failed: { scope: string; error: ReturnType<typeof browserError> }[] } {
  const cleared: string[] = [];
  if (options.clearHistory) {
    state.history = [];
    state.closedStack = [];
    cleared.push("history");
  }
  if (options.clearRestore) {
    state.pendingRestore = null;
    cleared.push("restore");
  }
  if (options.clearSiteData) {
    cleared.push("siteData");
  }
  if (options.clearDownloadRecords) {
    const keep = state.downloads.filter((task) => !TERMINAL_DOWNLOAD_STATES.has(task.state));
    for (const task of state.downloads) {
      if (!keep.includes(task)) {
        clearDownloadTimer(task.id);
        delete state.offerMeta[task.id];
      }
    }
    state.downloads = keep;
    state.offers = [];
    state.decisions = [];
    cleared.push("downloads");
  }
  return { cleared, failed: [] };
}

export function clearLocalTab(state: BrowserStubState, tab: BrowserTab): void {
  if (tab.kind === "local") {
    releaseBrowserLocalPreview(tab.id);
    delete state.tabHistory[tab.id];
  }
}

export function mapLocalError(error: unknown): ReturnType<typeof browserError> {
  if (isBrowserError(error)) return error;
  const message = error instanceof Error ? error.message : String(error ?? "");
  if (/not\s*found|no such|missing|ENOENT/i.test(message)) return browserError("NOT_FOUND", false, "stub-local");
  return browserError("STORAGE_FAILED", true, "stub-local");
}

export async function applyLocalOpen(
  state: BrowserStubState,
  label: string,
  action: Extract<BrowserAction, { type: "local.open" }>,
): Promise<{ accepted: boolean; revision: number; result?: unknown }> {
  const grant = state.grants[action.grantId];
  if (!grant || grant.expiresAt < Date.now()) throw browserError("SOURCE_CHANGED", false, "stub-grant");
  const group = ensureGroup(state, label);
  let tab: BrowserTab | undefined = action.tabId ? group.tabs.find((item) => item.id === action.tabId) : undefined;
  if (!tab) tab = group.tabs.find((item) => item.kind === "local" && item.local?.path === grant.path);
  let created = false;
  if (!tab) {
    tab = createTab(state, { kind: "local", title: grant.name, phase: "blank" });
    tab.local = makeLocalTabLocal(grant, true, state.preferences);
    appendTab(group, tab);
    normalizeOrders(group);
    group.activeTabId = tab.id;
    created = true;
  }
  const existingLocal = tab.local;
  const generation = (existingLocal?.documentGeneration ?? 0) + 1;
  const allowScripts = state.preferences.localHtml.scripts;
  const allowNetwork = existingLocal?.allowNetwork ?? false;
  const proxyMode = state.preferences.localHtml.network.mode;
  // Persist the tab before awaiting the preview adapter so a reload after the
  // await finds it even when this is a brand-new local tab.
  saveState(state);
  try {
    const preview = await openBrowserLocalPreview({
      tabId: tab.id,
      path: grant.path,
      name: grant.name,
      source: grant.source,
      allowScripts,
      allowNetwork,
      proxyMode,
      documentGeneration: generation,
    });
    const fresh = loadState();
    const located = findTab(fresh, tab.id);
    if (!located) throw browserError("STALE_OWNER", true);
    const target = located.tab;
    target.local = {
      ...(existingLocal ?? makeLocalTabLocal(grant, false, fresh.preferences)),
      path: grant.path,
      name: grant.name,
      readOnlyReason: grant.readOnlyReason,
      allowScripts,
      allowNetwork: preview.allowNetwork,
      proxyMode: preview.proxyMode,
      preview,
      needsOpen: false,
      documentGeneration: generation,
      source: grant.source,
    };
    target.kind = "local";
    target.phase = "ready";
    target.title = grant.name;
    target.committedUrl = null;
    target.pendingUrl = null;
    delete target.error;
    delete fresh.grants[action.grantId];
    bumpRevision(fresh);
    saveState(fresh);
    emitSnapshot(fresh, located.label);
    return { accepted: true, revision: fresh.revision, result: { tabId: target.id, local: target.local, created } };
  } catch (error) {
    if (isBrowserError(error)) throw error;
    throw mapLocalError(error);
  }
}


/** Cancel pending navigation timers and navigation ops for a closed tab. */
export function cancelTabNavigation(tabId: string): void {
  clearNavTimer(tabId);
  clearSideTimers(tabId);
  navOps.delete(tabId);
}

/** Reset engine timers/ops between tests. */
export function resetBrowserStubEngineForTests(): void {
  for (const timer of navTimers.values()) clearTimeout(timer);
  navTimers.clear();
  for (const timer of downloadTimers.values()) clearTimeout(timer);
  downloadTimers.clear();
  for (const timers of sideTimers.values()) for (const timer of timers) clearTimeout(timer);
  sideTimers.clear();
  navOps.clear();
}
