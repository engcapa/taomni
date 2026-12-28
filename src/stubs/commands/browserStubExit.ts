/**
 * Browser-preview app-exit batch stub (review round 3 T05).
 * Mirrors Core's prepare/commit/cancel semantics across preview windows.
 */
import {
  BROWSER_EXIT_REQUEST_EVENT,
  BROWSER_EXIT_STATUS_EVENT,
  type BrowserApplyResult,
  type BrowserGroup,
  type LocalDocDecision,
  type LocalDocSnapshot,
} from "../../lib/ipc/browser";
import { emitTo } from "../tauri-event";
import { documentPathKey } from "../../lib/openFile/pathIdentity";
import {
  browserError,
  loadState,
  nextId,
  saveState,
  type BrowserStubState,
} from "./browserStubState";

export const STUB_EXIT_TTL_MS = 10 * 60 * 1000;

export interface StubExitWindow {
  window: string;
  groupId: string;
  hasLease: boolean;
  status: "pending" | "approved" | "cancelled" | "failed";
  tabIds: string[];
  localTabs: { tabId: string; path: string; name: string }[];
}

export interface StubExitBatch {
  operationId: string;
  revision: number;
  createdAt: number;
  docs: LocalDocSnapshot[];
  windows: StubExitWindow[];
}

export interface StubExitFinalize {
  operationId: string;
  windows: string[];
  phase: "approved" | "emitted" | "ended" | "cancelled";
  expiresAt: number;
  sentWindows?: string[];
  acked?: string[];
}

function itemsForGroup(group: BrowserGroup | undefined, docs: readonly LocalDocSnapshot[]) {
  if (!group) return [];
  return group.tabs.map((tab, order) => {
    const doc = tab.local
      ? docs.find((entry) => entry.tabId === tab.id || (entry.tabId === "" && entry.path === tab.local?.path))
      : undefined;
    const item: Record<string, unknown> = {
      tabId: tab.id,
      kind: tab.kind,
      title: tab.title,
      pinned: tab.pinned,
      order,
      navId: tab.navId,
      phase: tab.phase,
    };
    if (tab.local) {
      item.local = {
        path: tab.local.path,
        name: tab.local.name,
        ...(tab.local.readOnlyReason ? { readOnlyReason: tab.local.readOnlyReason } : {}),
        documentGeneration: tab.local.documentGeneration,
        needsOpen: tab.local.needsOpen,
        source: tab.local.source,
        allowNetwork: tab.local.allowNetwork,
        hasPreview: Boolean(tab.local.preview),
      };
      if (doc) {
        item.doc = {
          path: tab.local.path,
          editVersion: doc.editVersion ?? 0,
          dirty: Boolean(doc.dirty),
          readOnly: Boolean(doc.readOnly),
          canSave: !doc.readOnly,
        };
      }
    }
    return item;
  });
}

function emitExitStatus(
  state: BrowserStubState,
  batch: StubExitBatch,
  sourceWindow: string,
  status: "approved" | "cancelled" | "failed" | "aborted" | "finalized",
  reason?: string,
): void {
  const remaining = batch.windows.filter((w) => w.status === "pending").map((w) => w.window);
  for (const entry of batch.windows) {
    const payload = {
      operationId: batch.operationId,
      window: entry.window,
      sourceWindow,
      status,
      ...(reason ? { reason } : {}),
      remaining,
    };
    void emitTo(entry.window, BROWSER_EXIT_STATUS_EVENT, payload);
    void emitTo("*", BROWSER_EXIT_STATUS_EVENT, payload);
  }
  void state;
}

function abortBatch(
  state: BrowserStubState,
  batch: StubExitBatch,
  sourceWindow: string,
  status: "cancelled" | "failed" | "aborted",
  reason: string,
): void {
  delete state.exitBatch;
  emitExitStatus(state, batch, sourceWindow, status, reason);
  saveState(state);
}

export function pruneStubExitBatch(state: BrowserStubState): void {
  const batch = state.exitBatch;
  if (!batch) return;
  if (Date.now() - batch.createdAt >= STUB_EXIT_TTL_MS) {
    abortBatch(state, batch, "main", "failed", "exit-expired");
  }
}

export function stubExitPrepare(state: BrowserStubState, docs: readonly LocalDocSnapshot[]): BrowserApplyResult {
  pruneStubExitBatch(state);
  if (state.exitBatch) {
    abortBatch(state, state.exitBatch, "main", "aborted", "exit-superseded");
  }
  const revision = state.revision;
  const mainGroup = state.groups.main;
  const windows: StubExitWindow[] = [];
  const localTabs = (group: BrowserGroup | undefined) => (group?.tabs ?? []).flatMap((tab) => (
    tab.local ? [{ tabId: tab.id, path: tab.local.path, name: tab.local.name }] : []
  ));
  windows.push({
    window: "main",
    groupId: mainGroup?.id ?? "",
    hasLease: Boolean(state.leases.main),
    status: mainGroup ? "pending" : "approved",
    tabIds: (mainGroup?.tabs ?? []).map((tab) => tab.id),
    localTabs: localTabs(mainGroup),
  });
  for (const [label, group] of Object.entries(state.groups)) {
    if (label === "main") continue;
    const lease = Boolean(state.leases[label]);
    const hasTabs = group.tabs.length > 0;
    windows.push({
      window: label,
      groupId: group.id,
      hasLease: lease,
      status: lease && hasTabs ? "pending" : "approved",
      tabIds: group.tabs.map((tab) => tab.id),
      localTabs: localTabs(group),
    });
  }
  // A path-only snapshot may belong to another document participant.
  // Match only a real local tab before taking responsibility for its edit.
  const owned = docs.flatMap(doc => {
    const match = windows[0].localTabs.find(tab =>
      (!doc.tabId || doc.tabId === tab.tabId) && documentPathKey(doc.path) === documentPathKey(tab.path));
    if (!match && doc.tabId) throw browserError("STALE_OWNER", false, "close-stale");
    return match ? [{ ...doc, tabId: match.tabId, path: match.path }] : [];
  });
  const operationId = nextId(state, "exit");
  const batch: StubExitBatch = { operationId, revision, createdAt: Date.now(), docs: owned, windows };
  state.exitBatch = batch;
  delete state.pendingExitFinalize;
  saveState(state);
  for (const entry of windows) {
    if (entry.window === "main" || entry.status !== "pending") continue;
    void emitTo(entry.window, BROWSER_EXIT_REQUEST_EVENT, {
      operationId,
      window: entry.window,
      groupId: entry.groupId,
      intent: "exit",
    });
    void emitTo("*", BROWSER_EXIT_REQUEST_EVENT, {
      operationId,
      window: entry.window,
      groupId: entry.groupId,
      intent: "exit",
    });
  }
  const dirty = owned
    .filter((doc) => doc.dirty)
    .map((doc) => ({
      tabId: doc.tabId,
      path: doc.path,
      editVersion: doc.editVersion ?? 0,
      readOnly: Boolean(doc.readOnly),
      canSave: !doc.readOnly,
    }));
  const result = {
    operationId,
    kind: "window",
    target: "window",
    ownerWindow: "main",
    groupId: mainGroup?.id ?? "",
    revision,
    tabIds: mainGroup ? mainGroup.tabs.map((tab) => tab.id) : [],
    items: itemsForGroup(mainGroup, owned),
    dirty,
    leave: [],
    platformLeaveSupported: true,
    destructive: Boolean(mainGroup),
    exitBatch: true,
    exitWindows: windows,
  };
  return { accepted: true, revision, result };
}

export function stubExitCommit(
  state: BrowserStubState,
  operationId: string,
  decisions: readonly LocalDocDecision[],
  _confirmedLeave: readonly string[],
): BrowserApplyResult {
  pruneStubExitBatch(state);
  const batch = state.exitBatch?.operationId === operationId ? state.exitBatch : undefined;
  if (!batch) throw browserError("STALE_OWNER", false, "close-stale");
  if (state.revision !== batch.revision) {
    abortBatch(state, batch, "main", "failed", "exit-stale");
    throw browserError("STALE_OWNER", false, "close-stale");
  }
  const seen = new Set<string>();
  let cancelled = false;
  for (const decision of decisions) {
    if (seen.has(decision.tabId)) {
      throw browserError("POLICY_DENIED", false, "close-decision-duplicate");
    }
    seen.add(decision.tabId);
    if (decision.decision === "cancelled") cancelled = true;
  }
  if (cancelled) {
    abortBatch(state, batch, "main", "cancelled", "exit-cancelled");
    return {
      accepted: true,
      revision: state.revision,
      result: {
        operationId,
        cancelled: true,
        blocked: false,
        mode: "cancelled",
        closedTabs: [],
        activeTabId: null,
        merged: false,
        closing: false,
        exitBatch: true,
      },
    };
  }
  for (const doc of batch.docs) {
    if (!doc.dirty) continue;
    const expectedTabId = doc.tabId || `hidden-${doc.path}`;
    const decision = decisions.find((item) => item.tabId === expectedTabId);
    if (!decision) throw browserError("POLICY_DENIED", false, "close-decision-missing");
    if ((decision.editVersion ?? 0) !== (doc.editVersion ?? 0)) {
      abortBatch(state, batch, "main", "failed", "close-stale");
      throw browserError("STALE_OWNER", false, "close-stale");
    }
  }
  const pending = batch.windows.filter((entry) => entry.window !== "main" && entry.status === "pending").map((entry) => entry.window);
  if (pending.length > 0) {
    return {
      accepted: true,
      revision: state.revision,
      result: {
        operationId,
        cancelled: false,
        blocked: false,
        mode: "exit-pending",
        exitPending: pending,
        closedTabs: [],
        activeTabId: null,
        merged: false,
        closing: false,
        exitBatch: true,
      },
    };
  }
  if (batch.windows.some((entry) => entry.window !== "main" && entry.status !== "approved")) {
    abortBatch(state, batch, "main", "failed", "exit-window-failed");
    return {
      accepted: true,
      revision: state.revision,
      result: {
        operationId,
        cancelled: true,
        blocked: false,
        mode: "cancelled",
        closedTabs: [],
        activeTabId: null,
        merged: false,
        closing: false,
        exitBatch: true,
      },
    };
  }
  delete state.exitBatch;
  state.pendingExitFinalize = {
    operationId,
    windows: batch.windows.map((entry) => entry.window),
    phase: "approved",
    expiresAt: Date.now() + STUB_EXIT_TTL_MS,
  };
  saveState(state);
  return {
    accepted: true,
    revision: state.revision,
    result: {
      operationId,
      cancelled: false,
      blocked: false,
      mode: "confirmed",
      closedTabs: [],
      activeTabId: null,
      merged: false,
      closing: false,
      exitBatch: true,
    },
  };
}

export function stubExitCancel(state: BrowserStubState, operationId: string): BrowserApplyResult {
  pruneStubExitBatch(state);
  const batch = state.exitBatch;
  const existed = Boolean(batch && batch.operationId === operationId);
  if (batch && existed) abortBatch(state, batch, "main", "cancelled", "exit-cancelled");
  if (state.pendingExitFinalize?.operationId === operationId) {
    state.pendingExitFinalize.phase = "cancelled";
    delete state.pendingExitFinalize;
    saveState(state);
  }
  return {
    accepted: true,
    revision: state.revision,
    result: { operationId, cancelled: true, already: !existed, closedTabs: [] },
  };
}

/** Approve a detached window's part of the active exit batch. */
export function stubExitChildApprove(
  state: BrowserStubState,
  label: string,
  batchId: string,
  decisions: readonly LocalDocDecision[],
): BrowserApplyResult | null {
  const batch = state.exitBatch;
  if (!batch || batch.operationId !== batchId) return null;
  const entry = batch.windows.find((item) => item.window === label);
  if (!entry) return null;
  if (decisions.some((item) => item.decision === "cancelled")) {
    entry.status = "cancelled";
    abortBatch(state, batch, label, "cancelled", "exit-cancelled");
    return {
      accepted: true,
      revision: state.revision,
      result: {
        operationId: batchId,
        cancelled: true,
        blocked: false,
        mode: "cancelled",
        closedTabs: [],
        activeTabId: null,
        merged: false,
        closing: false,
        exitBatch: true,
      },
    };
  }
  entry.status = "approved";
  saveState(state);
  emitExitStatus(state, batch, label, "approved");
  return {
    accepted: true,
    revision: state.revision,
    result: {
      operationId: batchId,
      cancelled: false,
      blocked: false,
      mode: "confirmed",
      closedTabs: [],
      activeTabId: null,
      merged: false,
      closing: false,
      exitBatch: true,
    },
  };
}

export function stubExitChildCancel(state: BrowserStubState, label: string, batchId: string): void {
  const batch = state.exitBatch;
  if (!batch || batch.operationId !== batchId) return;
  const entry = batch.windows.find((item) => item.window === label);
  if (entry) entry.status = "cancelled";
  abortBatch(state, batch, label, "cancelled", "exit-cancelled");
}

/** Called by preview `exit_app`: release finalized discards at exit time. */
export function finalizeStubExitOnExitApp(): void {
  const state = loadStateSafe();
  if (!state) return;
  const pending = state.pendingExitFinalize;
  if (!pending || pending.phase !== "approved" || pending.expiresAt <= Date.now()) return;
  pending.expiresAt = Date.now() + 2500;
  const batch: StubExitBatch = {
    operationId: pending.operationId,
    revision: state.revision,
    createdAt: Date.now(),
    docs: [],
    windows: pending.windows.map((window) => ({
      window,
      groupId: "",
      hasLease: false,
      status: "approved",
      tabIds: [],
      localTabs: [],
    })),
  };
  pending.phase = "emitted";
  pending.sentWindows = [...pending.windows];
  pending.acked = [];
  saveState(state);
  emitExitStatus(state, batch, "main", "finalized");
}

/** Acknowledge finalized discards once per participating preview window. */
export function stubExitFinalizeAck(state: BrowserStubState, operationId: string, window: string): { accepted: boolean } {
  const pending = state.pendingExitFinalize;
  if (!pending || pending.operationId !== operationId) return { accepted: false };
  if (pending.phase !== "emitted") return { accepted: false };
  if (!(pending.expiresAt > Date.now())) {
    delete state.pendingExitFinalize;
    saveState(state);
    return { accepted: false };
  }
  if (!(pending.sentWindows ?? []).includes(window)) return { accepted: false };
  const acked = pending.acked ?? [];
  if (acked.includes(window)) return { accepted: false };
  pending.acked = [...acked, window];
  if (pending.windows.every((entry) => pending.acked?.includes(entry))) {
    pending.phase = "ended";
  }
  saveState(state);
  return { accepted: true };
}

function loadStateSafe(): BrowserStubState | null {
  try {
    return loadState();
  } catch {
    return null;
  }
}

export function exitBatchForLabel(state: BrowserStubState, label: string): { batchId: string; group: BrowserGroup | undefined } | null {
  const batch = state.exitBatch;
  if (!batch) return null;
  const entry = batch.windows.find((item) => item.window === label);
  if (!entry || entry.status !== "pending") return null;
  return { batchId: batch.operationId, group: state.groups[label] };
}
