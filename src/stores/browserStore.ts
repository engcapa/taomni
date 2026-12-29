/**
 * Browser UI store: lease/epoch projection, layout reporting and window-level
 * UI state for the built-in browser (design §4.1/§5.1, contract §1/§2).
 *
 * The store is mounted once per WebView (main window while the browser surface
 * is visible, or a detached `browser-<uuid>` window). Mounting always subscribes
 * to `browser://change` before calling `browser_open`, drops stale epochs,
 * duplicate revisions and superseded navigation ids, and re-reads the snapshot
 * when a revision gap is observed. Releasing revokes the lease first.
 */
import { create } from "zustand";
import { observeLegacyProxyBinding } from "../lib/browser/appProxyOwner";
import {
  BROWSER_OPEN_REQUEST_EVENT,
  browserApply,
  browserOpen,
  browserRelease,
  browserSnapshot,
  listenBrowserChanges,
  listenBrowserOpenRequests,
  listenBrowserPreferences,
  toBrowserError,
  type BrowserAction,
  type BrowserApplyResult,
  type BrowserCaps,
  type BrowserChange,
  type BrowserError,
  type BrowserFindDelta,
  type BrowserMount,
  type BrowserOpenRequestEvent,
  type BrowserSnapshot,
  type BrowserTab,
  type BrowserHistoryEntry,
} from "../lib/ipc/browser";
import {
  activeTabOf,
  projectionFromSnapshot,
  reduceBrowserChange,
  type BrowserProjection,
} from "../lib/browser/browserChangeReducer";
import { addressHandoffId, mountHandoffInbox, receiveAddressDrafts } from "../lib/browser/addressDrafts";
import { carryUneditedDraftMarks } from "../lib/browser/addressHandoffOwnership";
import { currentBrowserWindowLabelSync } from "../lib/browser/browserWindow";
import { BROWSER_PREFERENCES_CHANGED_EVENT } from "../lib/settingsNavigation";
import {
  browserOcclude,
  browserReleaseOcclusion,
  countDomOverlays,
  flushBrowserLayout,
  installBrowserOcclusionObserver,
  installBrowserWindowOcclusionObserver,
  reportBrowserLayout,
  resetBrowserLayoutReport,
  resetBrowserLayoutStateForTests,
  setBrowserShellOcclusion,
  setBrowserWindowHidden,
} from "../lib/browser/browserLayout";
import { BROWSER_PENDING_GRANT_TTL_MS, emptyBrowserCaps } from "../lib/browser/browserConstants";
import { browserIdentityDraft,listenBrowserIdentityChanges } from "../lib/ipc/browserIdentity";
import {
  createBrowserIdentityActions,
  initialIdentityState,
  type BrowserIdentityState,
} from "./browserIdentityState";
import { actionRequestId, noticeFromFailure, shouldNotifyFailure } from "./browserStoreNotices";
import { confirmsHistoryRequest, isHistoryAction, ownsHistoryNotice } from "./browserHistoryReceipt";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {deliverNotice} from "./browserNoticeDelivery";
import type {
  BrowserBookmarkDialogState,
  BrowserLocalNavState,
  BrowserNoticeItem,
} from "./browserStoreTypes";
export type {
  BrowserBookmarkDialogState,
  BrowserLocalNavState,
  BrowserNoticeItem,
} from "./browserStoreTypes";

export type BrowserPanel = "downloads" | "bookmarks" | "history" | null;

export interface BrowserViewState {
  mounted: boolean;
  visible: boolean;
}

export interface BrowserTransferState {
  direction: "detached" | "main";
  tabIds: string[];
  startedAt: number;
}

export type BrowserStatus = "idle" | "mounting" | "ready" | "error";

export interface BrowserStoreState extends BrowserIdentityState {
  status: BrowserStatus;
  mountId: string | null;
  leaseId: string | null;
  epoch: number;
  groupId: string | null;
  windowLabel: string | null;
  caps: BrowserCaps | null;
  revision: number;
  snapshot: BrowserSnapshot | null;
  find: BrowserFindDelta | null;
  panel: BrowserPanel;
  notices: BrowserNoticeItem[];
  addressDrafts: Record<string, string>;
  localNav: Record<string, BrowserLocalNavState>;
  occlusionCount: number;
  shellOcclusionCount: number;
  windowHidden: boolean;
  loadError: BrowserError | null;
  pendingRestoreDismissed: boolean;
  bookmarkDialog: BrowserBookmarkDialogState | null;
  clearDialogOpen: boolean;
  views: Record<string, BrowserViewState>;
  transfer: BrowserTransferState | null;
  restoreBusy: boolean;
  pageFocusToken: number;
  // Actions
  mountBrowser: (options?: { groupId?: string; transferId?: string }) => Promise<BrowserMount | null>;
  releaseBrowser: () => Promise<void>;
  refreshBrowserSnapshot: () => Promise<BrowserSnapshot | null>;
  applyBrowserAction: (action: BrowserAction, options?: { requestId?: string; baseRevision?: number }) => Promise<BrowserApplyResult>;
  applyBrowserChange: (change: BrowserChange) => void;
  pushNotice: (notice: Omit<BrowserNoticeItem, "id" | "createdAt"> & { id?: string; createdAt?: number }) => string;
  dismissNotice: (id: string) => void;
  setPanel: (panel: BrowserPanel) => void;
  togglePanel: (panel: Exclude<BrowserPanel, null>) => void;
  setFind: (find: BrowserFindDelta | null) => void;
  setAddressDraft: (tabId: string, value: string | null) => void;
  setLocalNav: (tabId: string, value: BrowserLocalNavState | null) => void;
  setWindowHidden: (hidden: boolean) => void;
  setPendingRestoreDismissed: (dismissed: boolean) => void;
  openBookmarkDialog: (state: BrowserBookmarkDialogState | null) => void;
  setClearDialogOpen: (open: boolean) => void;
  setViewState: (tabId: string, state: BrowserViewState | null) => void;
  setRestoreBusy: (busy: boolean) => void;
  setTransfer: (transfer: BrowserTransferState | null) => void;
  requestPageFocus: () => void;
}

let mountGeneration = 0;
let mountCounter = 0;
let listenerCleanup: (() => void) | null = null;
let noticeCounter = 0;

interface PendingGrant {
  grantId: string;
  tabId?: string;
  requestId?: string;
  expiresAt: number;
}
const pendingGrants: PendingGrant[] = [];
const consumedGrants = new Map<string, number>();

function now(): number {
  return Date.now();
}

export function inFlightDownloadCount(snapshot: BrowserSnapshot | null): number {
  if (!snapshot) return 0;
  return snapshot.downloads.filter((task) =>
    task.state === "connecting"
    || task.state === "downloading"
    || task.state === "verifying"
    || task.state === "pausing"
    || task.state === "paused"
    || task.state === "cancelling"
    || task.state === "needsSource"
  ).length;
}

export function selectInFlightDownloadCount(state: BrowserStoreState): number {
  return inFlightDownloadCount(state.snapshot);
}

export function selectActiveTab(state: BrowserStoreState): BrowserTab | null {
  return activeTabOf(state.snapshot);
}

export function selectBrowserReady(state: BrowserStoreState): boolean {
  return state.status === "ready" && !!state.leaseId;
}

export function selectTabById(state: BrowserStoreState, tabId: string | null | undefined): BrowserTab | null {
  if (!tabId || !state.snapshot) return null;
  return state.snapshot.group.tabs.find((tab) => tab.id === tabId) ?? null;
}

export function selectPendingRestore(state: BrowserStoreState): BrowserSnapshot["pendingRestore"] {
  return state.snapshot?.pendingRestore ?? null;
}

/** Drop expired pending grants and already-consumed duplicates. */
function prunePendingGrants(): void {
  const cutoff = now();
  for (let index = pendingGrants.length - 1; index >= 0; index -= 1) {
    if (pendingGrants[index].expiresAt <= cutoff) pendingGrants.splice(index, 1);
  }
}

function wasConsumed(grantId: string): boolean {
  const stamp = consumedGrants.get(grantId);
  if (stamp === undefined) return false;
  if (now() - stamp > BROWSER_PENDING_GRANT_TTL_MS) {
    consumedGrants.delete(grantId);
    return false;
  }
  return true;
}

function markConsumed(grantId: string): void {
  consumedGrants.set(grantId, now());
  if (consumedGrants.size > 128) {
    const oldest = consumedGrants.keys().next().value;
    if (oldest !== undefined) consumedGrants.delete(oldest);
  }
}

async function registerListeners(onChange: (change: BrowserChange) => void): Promise<{ stop: () => void }> {
  const stops: UnlistenFn[] = [];
  try {
    stops.push(await listenBrowserChanges(onChange));
    stops.push(await listenBrowserOpenRequests((event: BrowserOpenRequestEvent) => {
      if (event.resource.kind === "local") {
        void applyLocalOpenGrant(event.resource.grantId, { requestId: event.operationId });
      }
    }));
    stops.push(await listenBrowserPreferences((event) => {
      // Shell settings/link consumers refresh from this DOM event in-window.
      try {
        window.dispatchEvent(new CustomEvent(BROWSER_PREFERENCES_CHANGED_EVENT, { detail: { revision: event.revision } }));
      } catch {
        /* CustomEvent may be unavailable in tests */
      }
    }));
    stops.push(await listenBrowserIdentityChanges((event) => {
      useBrowserStore.getState().applyIdentityChangeEvent(event);
    }));
  } catch (error) {
    for (const stop of stops) {
      try {
        stop();
      } catch {
        /* best effort */
      }
    }
    throw error;
  }
  let stopped = false;
  return {
    stop: () => {
      if (stopped) return;
      stopped = true;
      for (const stop of stops) {
        try {
          stop();
        } catch {
          /* best effort */
        }
      }
    },
  };
}

function clearListeners(): void {
  listenerCleanup?.();
  listenerCleanup = null;
}

/** Drain one-time local open grants once the lease is ready. */
async function drainPendingLocalGrants(): Promise<void> {
  prunePendingGrants();
  const snapshot = useBrowserStore.getState();
  if (snapshot.status !== "ready") return;
  for (const entry of [...pendingGrants]) {
    const index = pendingGrants.indexOf(entry);
    if (index >= 0) pendingGrants.splice(index, 1);
    if (wasConsumed(entry.grantId)) continue;
    markConsumed(entry.grantId);
    try {
      await useBrowserStore.getState().applyBrowserAction(
        { type: "local.open", grantId: entry.grantId, ...(entry.tabId ? { tabId: entry.tabId } : {}), ...(entry.requestId ? { requestId: entry.requestId } : {}) },
        { requestId: entry.requestId ? `local-open-${entry.requestId}` : undefined },
      );
    } catch {
      // Failure notices are emitted by applyBrowserAction; the grant is gone.
    }
  }
}

/**
 * Consume a one-time local grant. When the surface is mounted the grant is
 * applied immediately; otherwise it is queued for the owning window's mount.
 */
export async function applyLocalOpenGrant(
  grantId: string,
  options: { requestId?: string; tabId?: string } = {},
): Promise<{ tabId?: string } | null> {
  if (!grantId) return null;
  prunePendingGrants();
  if (wasConsumed(grantId)) return null;
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.leaseId) {
    if (!pendingGrants.some((entry) => entry.grantId === grantId && entry.tabId === options.tabId)) {
      pendingGrants.push({
        grantId,
        tabId: options.tabId,
        requestId: options.requestId,
        expiresAt: now() + BROWSER_PENDING_GRANT_TTL_MS,
      });
    }
    return null;
  }
  markConsumed(grantId);
  try {
    const result = await state.applyBrowserAction(
      { type: "local.open", grantId, ...(options.tabId ? { tabId: options.tabId } : {}), ...(options.requestId ? { requestId: options.requestId } : {}) },
      { requestId: options.requestId ? `local-open-${options.requestId}` : undefined },
    );
    const tabId = (result.result as { tabId?: string } | undefined)?.tabId;
    return { tabId };
  } catch {
    return null;
  }
}

/** Test hook: reset module-level listeners/queues without touching IPC state. */
export function resetBrowserStoreForTests(): void {
  mountGeneration += 1;
  clearListeners();
  pendingGrants.length = 0;
  consumedGrants.clear();
  noticeCounter = 0;
  resetBrowserLayoutStateForTests();
  useBrowserStore.setState({
    ...initialIdentityState(),
    status: "idle",
    mountId: null,
    leaseId: null,
    epoch: 0,
    groupId: null,
    windowLabel: null,
    caps: null,
    revision: 0,
    snapshot: null,
    find: null,
    panel: null,
    notices: [],
    addressDrafts: {},
    localNav: {},
    occlusionCount: 0,
    shellOcclusionCount: 0,
    windowHidden: false,
    loadError: null,
    pendingRestoreDismissed: false,
    bookmarkDialog: null,
    clearDialogOpen: false,
    views: {},
    transfer: null,
    restoreBusy: false,
    pageFocusToken: 0,
  });
}

export const useBrowserStore = create<BrowserStoreState>((set, get) => ({
  ...initialIdentityState(),
  ...createBrowserIdentityActions({ get, set }),
  status: "idle",
  mountId: null,
  leaseId: null,
  epoch: 0,
  groupId: null,
  windowLabel: null,
  caps: null,
  revision: 0,
  snapshot: null,
  find: null,
  panel: null,
  notices: [],
  addressDrafts: {},
  localNav: {},
  occlusionCount: 0,
  shellOcclusionCount: 0,
  windowHidden: false,
  loadError: null,
  pendingRestoreDismissed: false,
  bookmarkDialog: null,
  clearDialogOpen: false,
  views: {},
  transfer: null,
  restoreBusy: false,
  pageFocusToken: 0,

  async mountBrowser(options = {}) {
    const current = get();
    if (current.status === "ready" && current.leaseId && current.snapshot) {
      return {
        leaseId: current.leaseId,
        epoch: current.epoch,
        groupId: current.groupId ?? current.snapshot.group.id,
        caps: current.caps ?? emptyBrowserCaps(),
        snapshot: current.snapshot,
      };
    }
    if (current.status === "mounting") return null;
    const generation = ++mountGeneration;
    const windowLabel = currentBrowserWindowLabelSync();
    const mountId = `browser-mount-${windowLabel}-${++mountCounter}`;
    set({ status: "mounting", mountId, windowLabel, loadError: null, epoch: 0, leaseId: null, snapshot: null });
    let listeners: { stop: () => void } | null = null;
    try {
      const inbox = mountHandoffInbox();
      listeners = await registerListeners((change) => {
        if (generation !== mountGeneration) return;
        if (get().status === "mounting" && change.kind === "address") inbox.remember(change);
        else get().applyBrowserChange(change);
      });
      if (generation !== mountGeneration) {
        listeners.stop();
        return null;
      }
      listenerCleanup = listeners.stop;
      const mount = await browserOpen({
        mountId,
        ...(options.groupId ? { groupId: options.groupId } : {}),
        ...(options.transferId ? { transferId: options.transferId } : {}),
      });
      if (generation !== mountGeneration) {
        // Superseded while browser_open was in flight (unmount/release or a
        // newer mount). Drop only this attempt's listeners and lease; never
        // clear listeners or state owned by a newer mount.
        const own = listeners;
        if (listenerCleanup === own.stop) listenerCleanup = null;
        own.stop();
        void browserRelease(mount.leaseId, mount.epoch).catch(() => undefined);
        return null;
      }
      set({
        status: "ready",
        leaseId: mount.leaseId,
        epoch: mount.epoch,
        groupId: mount.groupId,
        windowLabel: mount.snapshot?.group.windowLabel || windowLabel,
        caps: mount.caps,
        revision: mount.snapshot.revision,
        snapshot: mount.snapshot,
        find: null,
        pendingRestoreDismissed: mount.snapshot.pendingRestore?.promptDismissed ?? false,
        loadError: null,
        identityBinding: mount.binding ?? null,
      });
      if (mount.binding) void get().refreshIdentityList().catch(() => undefined);
      for (const id of inbox.drain(mount)) void receiveAddressDrafts(get, id);
      flushBrowserLayout(true);
      await drainPendingLocalGrants();
      return generation === mountGeneration ? mount : null;
    } catch (error) {
      if (listeners && listenerCleanup === listeners.stop) listenerCleanup = null;
      listeners?.stop();
      if (generation !== mountGeneration) return null;
      set({ status: "error", loadError: toBrowserError(error), leaseId: null, epoch: 0, snapshot: null });
      return null;
    }
  },

  async releaseBrowser() {
    // Detach the old lease, listeners and layout synchronously so a re-entrant
    // mount during the release RPC never reuses the dying lease, and the
    // release can only clean up what it captured here.
    const generation = ++mountGeneration;
    const state = get();
    const leaseId = state.leaseId;
    const epoch = state.epoch;
    const cleanup = listenerCleanup;
    listenerCleanup = null;
    cleanup?.();
    resetBrowserLayoutReport();
    set({
      status: "idle",
      mountId: null,
      leaseId: null,
      epoch: 0,
      groupId: null,
      caps: null,
      revision: 0,
      snapshot: null,
      find: null,
      loadError: null,
      views: {},
      transfer: null,
      bookmarkDialog: null,
      clearDialogOpen: false,
      restoreBusy: false,
      identityBinding: null,
      identitySwitch: null,
      identityError: null,
      identityDirectory: null,
      identityRevision: 0,
    });
    if (leaseId) {
      // Revoke the captured lease; a failed revoke (already gone) is harmless.
      try {
        await browserRelease(leaseId, epoch);
      } catch {
        // A lease that is already gone needs no further cleanup.
      }
    }
    if (generation !== mountGeneration) return;
  },

  async refreshBrowserSnapshot() {
    const state = get();
    if (!state.leaseId || state.status !== "ready") return null;
    const leaseId = state.leaseId;
    const epoch = state.epoch;
    try {
      const snapshot = await browserSnapshot(leaseId, epoch);
      const latest = get();
      if (latest.leaseId !== leaseId || latest.epoch !== epoch || latest.status !== "ready") return null;
      if (latest.snapshot && snapshot.revision < latest.revision) return latest.snapshot;
      const projection = projectionFromSnapshot(snapshot, latest.find);
      set({
        revision: projection.revision,
        snapshot,
        find: projection.find,
        pendingRestoreDismissed: snapshot.pendingRestore?.promptDismissed ?? latest.pendingRestoreDismissed,
      });
      return snapshot;
    } catch (error) {
      const latest = get();
      if (latest.leaseId === leaseId) {
        const browserError = toBrowserError(error);
        if (browserError.code === "STALE_OWNER" || browserError.code === "UNAVAILABLE") {
          set({ status: "error", loadError: browserError, snapshot: null, leaseId: null });
        }
      }
      return null;
    }
  },

  async applyBrowserAction(action, options = {}) {
    const state = get();
    const leaseId = state.leaseId;
    const epoch = state.epoch;
    const baseRevision = options.baseRevision ?? state.revision;
    if (!leaseId || state.status !== "ready") {
      return { accepted: false, revision: state.revision };
    }
    const requestId = options.requestId ?? actionRequestId(action);
    try {
      const result = await browserApply({ leaseId, epoch, requestId, baseRevision, action });
      const latest = get();
      if (latest.leaseId !== leaseId || latest.epoch !== epoch) {
        // The mount changed while the request was in flight; Core's answer is stale here.
        return result;
      }
      if (!result.accepted && result.revision > latest.revision) {
        await get().refreshBrowserSnapshot();
      }
      if (isHistoryAction(action) && !confirmsHistoryRequest(result) && ownsHistoryNotice(state, get(), action)) {
        get().pushNotice({ code: "history-unconfirmed", tabId: action.tabId });
      }
      return result;
    } catch (error) {
      const browserError = toBrowserError(error);
      const latest = get();
      if (isHistoryAction(action)) {
        if (ownsHistoryNotice(state, latest, action)) get().pushNotice({ code: noticeFromFailure(action, browserError), tabId: action.tabId });
      } else if (latest.leaseId === leaseId && latest.epoch === epoch && shouldNotifyFailure(action)) {
        get().pushNotice({ code: noticeFromFailure(action, browserError), tabId: activeTabOf(latest.snapshot)?.id });
      }
      throw browserError;
    }
  },

  applyBrowserChange(change) {
    const state = get();
    if (change.kind === "transfer") {
      if (state.status !== "ready") return;
      if (change.epoch !== state.epoch) return;
      if (state.groupId && change.groupId && change.groupId !== state.groupId) return;
      const envelope = { epoch: change.epoch, groupId: change.groupId };
      void import("../lib/browser/closeDiscard").then(({ handleBrowserTransferReceipt }) =>
        handleBrowserTransferReceipt(change.delta, envelope));
      return;
    }
    if (state.status !== "ready") return;
    if (change.epoch !== state.epoch) return;
    if (state.groupId && change.groupId && change.groupId !== state.groupId) return;
    if (change.kind === "address") {
      const id = addressHandoffId(change);
      if (id && state.groupId && change.groupId === state.groupId) void receiveAddressDrafts(get, id);
      return;
    }
    const projection: BrowserProjection = {
      revision: state.revision,
      snapshot: state.snapshot,
      find: state.find,
    };
    const outcome = reduceBrowserChange(projection, change, state.epoch, state.groupId);
    if (outcome.action === "ignore") return;
    if (outcome.action === "refresh") {
      void get().refreshBrowserSnapshot();
      return;
    }
    const { projection: next, notice } = outcome;
    set({
      revision: next.revision,
      snapshot: next.snapshot,
      find: next.find,
      ...(next.snapshot?.pendingRestore ? { pendingRestoreDismissed: next.snapshot.pendingRestore.promptDismissed } : {}),
    });
    if (notice) {
      get().pushNotice({ origin: notice.url, code: notice.code, detailId: notice.detailId, tabId: notice.tabId, action: notice.action });
    }
    if (outcome.refreshAfter) void get().refreshBrowserSnapshot();
  },

  pushNotice(notice) {
    const entry: BrowserNoticeItem = {
      id: notice.id ?? `notice-${++noticeCounter}`,
      code: notice.code,
      detailId: notice.detailId,
      origin: notice.origin,
      tabId: notice.tabId,
      action: notice.action,
      createdAt: notice.createdAt ?? now(),
    };
    const state = get();
    const result = deliverNotice(state.notices, entry, state.snapshot, state.epoch);
    if (result.notices !== state.notices) set({notices:result.notices});
    return result.id;
  },

  dismissNotice(id) {
    set((state) => ({ notices: state.notices.filter((item) => item.id !== id) }));
  },

  setPanel(panel) {
    set({ panel });
  },

  togglePanel(panel) {
    set((state) => ({ panel: state.panel === panel ? null : panel }));
  },

  setFind(find) {
    set({ find });
  },

  setAddressDraft(tabId, value) {
    const state=get();
    if(state.leaseId&&Boolean(state.addressDrafts[tabId])!==Boolean(value))void browserIdentityDraft(state.leaseId,state.epoch,tabId,Boolean(value)).catch(()=>{});
    set((state) => {
      const next = { ...state.addressDrafts };
      if (value === null) delete next[tabId];
      else next[tabId] = value;
      carryUneditedDraftMarks(state.addressDrafts, next, tabId);
      return { addressDrafts: next };
    });
  },

  setLocalNav(tabId, value) {
    set((state) => {
      const next = { ...state.localNav };
      if (value === null) delete next[tabId];
      else next[tabId] = value;
      return { localNav: next };
    });
  },

  setWindowHidden(hidden) {
    setBrowserWindowHidden(hidden);
  },

  setPendingRestoreDismissed(dismissed) {
    set({ pendingRestoreDismissed: dismissed });
  },

  openBookmarkDialog(dialog) {
    set({ bookmarkDialog: dialog });
  },

  setClearDialogOpen(open) {
    set({ clearDialogOpen: open });
  },

  setViewState(tabId, view) {
    set((state) => {
      const next = { ...state.views };
      if (view === null) delete next[tabId];
      else next[tabId] = view;
      return { views: next };
    });
  },

  setRestoreBusy(busy) {
    set({ restoreBusy: busy });
  },

  setTransfer(transfer) {
    set({ transfer });
  },

  requestPageFocus() {
    set((state) => ({ pageFocusToken: state.pageFocusToken + 1 }));
  },
}));

useBrowserStore.subscribe(observeLegacyProxyBinding);

/* Named action wrappers used by browser components and html-dev's LocalHtmlPane. */

export function mountBrowser(options?: { groupId?: string; transferId?: string }): Promise<BrowserMount | null> {
  return useBrowserStore.getState().mountBrowser(options);
}

export function releaseBrowser(): Promise<void> {
  return useBrowserStore.getState().releaseBrowser();
}

export function refreshBrowserSnapshot(): Promise<BrowserSnapshot | null> {
  return useBrowserStore.getState().refreshBrowserSnapshot();
}

export function applyBrowserChange(change: BrowserChange): void {
  useBrowserStore.getState().applyBrowserChange(change);
}

export function applyBrowserAction(
  action: BrowserAction,
  options?: { requestId?: string; baseRevision?: number },
): Promise<BrowserApplyResult> {
  return useBrowserStore.getState().applyBrowserAction(action, options);
}

/**
 * Fire-and-forget wrapper for UI handlers: action failures already surface as
 * notices in the store, so callers do not need to handle rejections.
 */
export async function runBrowserAction(
  action: BrowserAction,
  options?: { requestId?: string; baseRevision?: number },
): Promise<BrowserApplyResult | null> {
  try {
    return await useBrowserStore.getState().applyBrowserAction(action, options);
  } catch {
    return null;
  }
}

export function pushBrowserNotice(notice: Omit<BrowserNoticeItem, "id" | "createdAt">): string {
  return useBrowserStore.getState().pushNotice(notice);
}

export function openBrowserBookmarkDialog(state: BrowserBookmarkDialogState | null): void {
  useBrowserStore.getState().openBookmarkDialog(state);
}

export function setBrowserPanel(panel: BrowserPanel): void {
  useBrowserStore.getState().setPanel(panel);
}

/** Fetch local history through the browser read action (never network). */
export {
  activeBrowserTab,
  applyBrowserLibraryOperation,
  isTerminalPhase,
  orderedBrowserTabs,
  readBrowserBookmarks,
  readBrowserHistory,
  readBrowserPreferences,
  tabShowsNativeView,
} from "./browserData";
export {
  browserOcclude,
  browserReleaseOcclusion,
  countDomOverlays,
  installBrowserOcclusionObserver,
  installBrowserWindowOcclusionObserver,
  reportBrowserLayout,
  resetBrowserLayoutReport,
  setBrowserShellOcclusion,
  setBrowserWindowHidden,
};
export { BROWSER_OPEN_REQUEST_EVENT };
export type { BrowserHistoryEntry };
