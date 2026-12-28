/**
 * Shared close-coordinator test harness (extracted from closeCoordinator.test.ts
 * for S01 review-2 regressions and future close/exit tests).
 */
import { expect, vi } from "vitest";
import type {
  BrowserAction,
  BrowserApplyResult,
  BrowserExitStatusEvent,
  BrowserSnapshot,
  BrowserTab,
  LocalDocDecision,
  LocalDocSnapshot,
} from "../ipc/browser";
import { documentPathKey } from "../openFile/pathIdentity";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import {
  resetBrowserCloseCoordinatorForTests,
  useBrowserClosePromptStore,
  useBrowserLeavePromptStore,
} from "./closeCoordinator";
import { resetLocalHtmlTransferStateForTests } from "../openFile/localHtmlTransferState";

const hoistedHarness = vi.hoisted(() => ({
  applyCalls: [] as { action: BrowserAction; baseRevision: number; leaseId: string; epoch: number }[],
  snapshotResult: null as BrowserSnapshot | null,
  snapshot: null as BrowserSnapshot | null,
  guards: new Map<string, {
    operationId: string;
    kind: "tab" | "others" | "right" | "all" | "window";
    anchorTabId?: string;
    tabIds: string[];
    revision: number;
    docs: { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[];
    leave: { tabId: string; source: string }[];
    platformLeaveSupported: boolean;
    destructive: boolean;
  }>(),
  guardCounter: 0,
  conflictPrepareOnce: false,
  conflictCommitOnce: false,
  failCommitOnce: false,
  leave: [] as { tabId: string; source: string }[],
  platformLeaveSupported: true,
  commitLeaveExtra: [] as { tabId: string; source: string }[],
  requiresReloadConfirm: false,
  transferGuards: new Map<string, { transferId: string; tabIds: string[]; requiresReloadConfirm: boolean }>(),
  transferConfirmBlockedOnce: false,
  transferConfirmLeave: [] as { tabId: string; source: string }[],
  exitWindows: [] as {
    window: string; groupId?: string; hasLease?: boolean; status?: string;
    tabIds?: string[]; localTabs?: { tabId: string; path: string; name: string }[];
  }[],
  exitDirty: [] as { tabId: string; path: string; editVersion: number; readOnly?: boolean }[],
  exitChild: false,
  lastExitOperationId: "",
}));

export { hoistedHarness as harness };
const harness = hoistedHarness;

export const saveMock = vi.fn<(path: string) => Promise<void>>();
export const discardMock = vi.fn<(path: string) => void>();
export const releaseMock = vi.fn<(path: string) => void>();

export function webTab(id: string, order: number, url = `https://example.test/${id}`): BrowserTab {
  return {
    id, kind: "web", order, pinned: false, title: `Page ${id}`, committedUrl: url,
    pendingUrl: null, navId: 1, phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
  };
}

export function localTab(id: string, order: number, path: string, local: Partial<NonNullable<BrowserTab["local"]>> = {}): BrowserTab {
  return {
    id, kind: "local", order, pinned: false, title: path.split("/").pop() ?? path, committedUrl: null,
    pendingUrl: null, navId: 1, phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
    local: {
      path, name: path.split("/").pop() ?? path, allowScripts: true, allowNetwork: false,
      needsOpen: false, documentGeneration: 1, source: "local", ...local,
    },
  };
}

export function docFor(path: string, overrides: Record<string, unknown> = {}) {
  return {
    key: documentPathKey(path), path, kind: "html", content: "<h1>draft</h1>", savedContent: "<h1>saved</h1>",
    savedHash: "hash", encoding: "UTF-8", savedEncoding: "UTF-8", bom: false, savedBom: false, eol: "LF", savedEol: "LF",
    originalLineEndings: [], dirty: true, mtime: 1, size: 10, readOnly: false, loading: false, saving: false,
    large: false, truncated: false, revision: 3, chunkOffset: 0, nextOffset: 10, eof: true, ...overrides,
  };
}

export function seedDoc(path: string, overrides: Record<string, unknown> = {}): void {
  const document = docFor(path, overrides);
  useDocumentStore.setState((state) => ({ documents: { ...state.documents, [document.key]: document as never } }));
}

export function snapshotOf(tabs: BrowserTab[], activeTabId?: string, revision = 5): BrowserSnapshot {
  return {
    revision,
    group: { id: "group-main", windowLabel: "main", activeTabId: activeTabId ?? tabs[0]?.id ?? null, tabs },
    pendingRestore: null, downloads: [], offers: [], decisions: [],
  };
}

export function readyTabs(tabs: BrowserTab[], options: { activeTabId?: string; revision?: number; epoch?: number; leaseId?: string } = {}): BrowserSnapshot {
  const revision = options.revision ?? 5;
  const snapshot = snapshotOf(tabs, options.activeTabId, revision);
  harness.snapshot = snapshot;
  useBrowserStore.setState({
    status: "ready",
    mountId: "browser-mount-main-1",
    leaseId: options.leaseId ?? "lease-1",
    epoch: options.epoch ?? 7,
    groupId: "group-main",
    windowLabel: "main",
    revision,
    snapshot,
    notices: [],
    transfer: null,
  });
  return snapshot;
}

export function ordered(snapshot: BrowserSnapshot): BrowserTab[] {
  return [...snapshot.group.tabs].sort((a, b) => a.order - b.order);
}

export function targetIdsFor(kind: string, anchor: string | undefined, snapshot: BrowserSnapshot): string[] {
  const tabs = ordered(snapshot);
  if (kind === "window" || kind === "all") return tabs.map((tab) => tab.id);
  const index = tabs.findIndex((tab) => tab.id === anchor);
  if (kind === "tab") return anchor ? [anchor] : [];
  if (kind === "others") return tabs.filter((tab) => tab.id !== anchor).map((tab) => tab.id);
  return tabs.slice(index + 1).map((tab) => tab.id);
}

export function itemsFor(snapshot: BrowserSnapshot, tabIds: string[], docs: { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[]) {
  return tabIds.map((id, order) => {
    const tab = snapshot.group.tabs.find((item) => item.id === id)!;
    const doc = docs.find((entry) => entry.tabId === id);
    return {
      tabId: tab.id, kind: tab.kind, title: tab.title, pinned: tab.pinned, order, navId: tab.navId, phase: tab.phase,
      ...(tab.local ? { local: {
        path: tab.local.path, name: tab.local.name,
        ...(tab.local.readOnlyReason ? { readOnlyReason: tab.local.readOnlyReason } : {}),
        documentGeneration: tab.local.documentGeneration, needsOpen: tab.local.needsOpen,
        source: tab.local.source, allowNetwork: tab.local.allowNetwork, hasPreview: Boolean(tab.local.preview),
      } } : {}),
      ...(doc ? { doc: { path: doc.path, editVersion: doc.editVersion, dirty: doc.dirty, readOnly: doc.readOnly, canSave: doc.canSave } } : {}),
    };
  });
}

export function ok(result: unknown, revision = harness.snapshot?.revision ?? 5) {
  return { accepted: true, revision, result };
}

export async function fakeApply(args: { action: BrowserAction; baseRevision: number; leaseId: string; epoch: number }) {
  const snapshot = harness.snapshot;
  if (!snapshot) throw { code: "STALE_OWNER", retryable: false, detailId: "group" };
  const action = args.action;
  if (action.type === "close.prepare") {
    if (harness.conflictPrepareOnce) {
      harness.conflictPrepareOnce = false;
      const next = { ...snapshot, revision: snapshot.revision + 1 };
      harness.snapshot = next;
      harness.snapshotResult = next;
      return { accepted: false, revision: next.revision };
    }
    const tabIds = targetIdsFor(action.kind, action.tabId, snapshot);
    const localTabs = tabIds.map((id) => snapshot.group.tabs.find((tab) => tab.id === id)!).filter((tab) => tab.kind === "local");
    for (const tab of localTabs) {
      const entries = action.docs.filter((doc) => doc.tabId === tab.id);
      if (entries.length === 0) throw { code: "POLICY_DENIED", retryable: false, detailId: "close-doc-missing" };
      if (entries.length > 1) throw { code: "POLICY_DENIED", retryable: false, detailId: "close-doc-duplicate" };
      if (entries[0].path !== tab.local!.path) throw { code: "POLICY_DENIED", retryable: false, detailId: "close-doc-path" };
      if (Boolean(entries[0].readOnly) !== Boolean(tab.local!.readOnlyReason)) {
        throw { code: "POLICY_DENIED", retryable: false, detailId: "close-doc-readonly" };
      }
    }
    if (action.docs.length !== localTabs.length) throw { code: "POLICY_DENIED", retryable: false, detailId: "close-doc-target" };
    const docs = action.docs.map((doc) => ({
      tabId: doc.tabId, path: doc.path, editVersion: doc.editVersion ?? 0,
      dirty: Boolean(doc.dirty), readOnly: Boolean(doc.readOnly), canSave: !doc.readOnly,
    }));
    const operationId = `op-${++harness.guardCounter}`;
    const leave = harness.leave.filter((item) => tabIds.includes(item.tabId));
    const destructive = action.kind === "window" ? (harness.snapshot?.group.windowLabel === "main" || harness.exitChild) : true;
    harness.guards.set(operationId, {
      operationId, kind: action.kind, anchorTabId: action.tabId, tabIds, revision: snapshot.revision,
      docs, leave, platformLeaveSupported: harness.platformLeaveSupported, destructive,
    });
    return ok({
      operationId, kind: action.kind, target: action.kind === "window" ? "window" : "close",
      ownerWindow: snapshot.group.windowLabel, groupId: snapshot.group.id, revision: snapshot.revision,
      tabIds, items: itemsFor(snapshot, tabIds, docs), dirty: docs.filter((doc) => doc.dirty),
      leave, platformLeaveSupported: harness.platformLeaveSupported, destructive,
      ...(harness.exitChild ? { exitBatch: true } : {}),
    });
  }
  if (action.type === "close.commit") {
    const guard = harness.guards.get(action.operationId);
    if (!guard) throw { code: "STALE_OWNER", retryable: false, detailId: "close-stale" };
    if (harness.conflictCommitOnce) {
      harness.conflictCommitOnce = false;
      harness.guards.delete(action.operationId);
      const next = { ...snapshot, revision: snapshot.revision + 1 };
      harness.snapshot = next;
      harness.snapshotResult = next;
      throw { code: "STALE_OWNER", retryable: false, detailId: "close-stale" };
    }
    if (harness.failCommitOnce) {
      harness.failCommitOnce = false;
      harness.guards.delete(action.operationId);
      throw { code: "UNAVAILABLE", retryable: true, detailId: "commit-failed" };
    }
    if (snapshot.revision !== guard.revision) {
      harness.guards.delete(action.operationId);
      throw { code: "STALE_OWNER", retryable: false, detailId: "close-stale" };
    }
    const extra = harness.commitLeaveExtra.filter((item) => !action.confirmedLeave?.includes(item.tabId));
    const allLeave = [...guard.leave, ...harness.commitLeaveExtra];
    if (allLeave.length > 0 && (extra.length > 0 || guard.leave.some((item) => !action.confirmedLeave?.includes(item.tabId)))) {
      return ok({
        operationId: action.operationId, cancelled: false, blocked: true, mode: "leave-required",
        leave: allLeave, platformLeaveSupported: harness.platformLeaveSupported,
        closedTabs: [], activeTabId: snapshot.group.activeTabId, merged: false, closing: false,
      });
    }
    const decisions = action.decisions ?? [];
    if (decisions.some((decision) => decision.decision === "cancelled")) {
      harness.guards.delete(action.operationId);
      return ok({ operationId: action.operationId, cancelled: true, blocked: false, mode: "cancelled", closedTabs: [], activeTabId: snapshot.group.activeTabId, merged: false, closing: false });
    }
    const seen = new Set(decisions.map((decision) => decision.tabId));
    if (guard.docs.some((doc) => doc.dirty && !seen.has(doc.tabId))) {
      throw { code: "POLICY_DENIED", retryable: false, detailId: "close-decision-missing" };
    }
    harness.guards.delete(action.operationId);
    if (guard.kind === "window") {
      return ok({ operationId: action.operationId, cancelled: false, blocked: false, mode: "confirmed", closedTabs: [], activeTabId: snapshot.group.activeTabId, merged: false, closing: false, ...(harness.exitChild ? { exitBatch: true } : {}) });
    }
    return ok({
      operationId: action.operationId, cancelled: false, blocked: false, mode: "closed",
      closedTabs: guard.tabIds, activeTabId: null, merged: false, closing: false,
    });
  }
  if (action.type === "close.cancel") {
    const existed = harness.guards.delete(action.operationId);
    return ok({ operationId: action.operationId, cancelled: true, already: !existed, closedTabs: [] });
  }
  if (action.type === "transfer.prepare") {
    const tabIds = action.tabIds;
    const docs = action.docs ?? [];
    const localTabs = tabIds.map((id) => snapshot.group.tabs.find((tab) => tab.id === id)!).filter((tab) => tab.kind === "local");
    for (const tab of localTabs) {
      const entry = docs.find((doc) => doc.tabId === tab.id);
      if (!entry) throw { code: "POLICY_DENIED", retryable: false, detailId: "transfer-doc-missing" };
      if (Boolean(entry.readOnly) !== Boolean(tab.local!.readOnlyReason)) throw { code: "POLICY_DENIED", retryable: false, detailId: "transfer-doc-readonly" };
      if (entry.dirty && entry.decision !== "saved" && entry.decision !== "discarded") throw { code: "POLICY_DENIED", retryable: false, detailId: "transfer-doc-decision" };
    }
    const transferId = `xfer-${++harness.guardCounter}`;
    const requiresReloadConfirm = harness.requiresReloadConfirm;
    const reloadTabIds = requiresReloadConfirm ? tabIds.filter((id) => snapshot.group.tabs.find((tab) => tab.id === id)?.kind === "web") : [];
    if (requiresReloadConfirm) harness.transferGuards.set(transferId, { transferId, tabIds, requiresReloadConfirm });
    const frozen = docs.map((doc) => ({ tabId: doc.tabId, path: doc.path, editVersion: doc.editVersion ?? 0, dirty: Boolean(doc.dirty), readOnly: Boolean(doc.readOnly), canSave: !doc.readOnly }));
    return ok({
      transferId, operationId: transferId, targetWindow: action.target === "main" ? "main" : "browser-x",
      targetGroupId: "group-x", target: action.target, tabIds,
      items: itemsFor(snapshot, tabIds, frozen), dirty: frozen.filter((doc) => doc.dirty),
      requiresReloadConfirm, reloadTabIds, stayTabIds: [],
      leave: requiresReloadConfirm ? harness.leave.filter((item) => reloadTabIds.includes(item.tabId)) : [],
      platformLeaveSupported: harness.platformLeaveSupported, destructive: requiresReloadConfirm,
    });
  }
  if (action.type === "transfer.confirm") {
    const guard = harness.transferGuards.get(action.transferId);
    if (!guard) return ok({ transferId: action.transferId, confirmed: true, blocked: false, already: true, committed: true });
    if (harness.transferConfirmBlockedOnce) {
      harness.transferConfirmBlockedOnce = false;
      return ok({ transferId: action.transferId, confirmed: false, blocked: true, leave: harness.transferConfirmLeave, platformLeaveSupported: true, committed: false });
    }
    harness.transferGuards.delete(action.transferId);
    return ok({ transferId: action.transferId, confirmed: true, blocked: false, committed: true });
  }
  if (action.type === "transfer.abort") {
    harness.transferGuards.delete(action.transferId);
    return ok({ transferId: action.transferId, aborted: true });
  }
  return ok(undefined);
}

export function actionsOfType(type: string) {
  return harness.applyCalls.map((call) => call.action).filter((action) => action.type === type);
}

export async function waitForPrompt(index = 0): Promise<void> {
  await vi.waitFor(() => {
    const prompt = useBrowserClosePromptStore.getState();
    expect(prompt.active).toBe(true);
    expect(prompt.index).toBe(index);
  });
}

export async function waitForLeave(): Promise<void> {
  await vi.waitFor(() => expect(useBrowserLeavePromptStore.getState().active).toBe(true));
}

/**
 * Deferred IPC hooks consumed by test files' `vi.mock("../ipc/browser", ...)`
 * factories. Kept on globalThis so the mock factory never imports this module
 * (avoids a circular import while the browser store is being initialized).
 */
export interface CloseTestHooks {
  apply(args: { action: BrowserAction; baseRevision: number; leaseId: string; epoch: number }): Promise<unknown>;
  snapshot(): BrowserSnapshot | null;
  exitPrepare(docs: LocalDocSnapshot[]): Promise<unknown>;
  exitCommit(operationId: string, decisions: LocalDocDecision[], confirmedLeave: string[]): Promise<unknown>;
  exitCancel(operationId: string): Promise<unknown>;
  registerExitStatus(handler: (event: BrowserExitStatusEvent) => void): void;
}

const exitStatusHandlers = new Set<(event: BrowserExitStatusEvent) => void>();

/** Simulate a directed Core `browser://exit-status` event in tests. */
export function lastExitOperationId(): string {
  return harness.lastExitOperationId ?? "";
}

export function emitExitStatus(event: Partial<BrowserExitStatusEvent> & { status: BrowserExitStatusEvent["status"] }): void {
  const full: BrowserExitStatusEvent = {
    operationId: "op",
    window: "main",
    sourceWindow: "main",
    remaining: [],
    ...event,
  };
  for (const handler of [...exitStatusHandlers]) handler(full);
}

function exitWindowsFor(snapshot: BrowserSnapshot | null) {
  if (harness.exitWindows.length > 0) {
    return harness.exitWindows.map((entry) => ({
      window: entry.window,
      groupId: entry.groupId ?? "group-x",
      hasLease: entry.hasLease ?? true,
      status: entry.status ?? "pending",
      tabIds: entry.tabIds ?? [],
      localTabs: entry.localTabs ?? [],
    }));
  }
  if (!snapshot) {
    return [{ window: "main", groupId: "", hasLease: false, status: "approved", tabIds: [], localTabs: [] }];
  }
  return [{
    window: snapshot.group.windowLabel,
    groupId: snapshot.group.id,
    hasLease: true,
    status: "pending",
    tabIds: snapshot.group.tabs.map((tab) => tab.id),
    localTabs: [],
  }];
}

async function recordedApply(action: BrowserAction, revision: number): Promise<BrowserApplyResult> {
  const args = { action, baseRevision: revision, leaseId: "lease-1", epoch: 7 };
  harness.applyCalls.push({ action, baseRevision: revision, leaseId: "lease-1", epoch: 7 });
  return fakeApply(args);
}

function accepted(result: unknown, revision: number): BrowserApplyResult {
  return { accepted: true, revision, result };
}

async function defaultExitPrepare(docs: LocalDocSnapshot[]): Promise<BrowserApplyResult> {
  const snapshot = harness.snapshot;
  const revision = snapshot?.revision ?? 5;
  if (snapshot) {
    const prepared = await recordedApply({ type: "close.prepare", kind: "window", docs }, revision);
    if (!prepared.accepted) return prepared;
    const value = prepared.result as Record<string, unknown>;
    if (typeof value.operationId === "string") harness.lastExitOperationId = value.operationId;
    return accepted({ ...value, exitBatch: true, exitWindows: exitWindowsFor(snapshot) }, prepared.revision);
  }
  // Main browser surface unmounted (e.g. Explorer active): Core still knows
  // hidden main groups + detached windows.
  const dirtyDocs = docs.filter((doc) => doc.dirty);
  if (dirtyDocs.length > 0 || harness.exitWindows.some((entry) => entry.window !== "main")) {
    const operationId = `exit-${++harness.guardCounter}`;
    harness.lastExitOperationId = operationId;
    const items = dirtyDocs.map((doc, order) => ({
      tabId: doc.tabId || `hidden-${order}`,
      kind: "local" as const,
      title: doc.path.split("/").pop() ?? doc.path,
      pinned: false,
      order,
      navId: 1,
      phase: "ready",
      local: {
        path: doc.path,
        name: doc.path.split("/").pop() ?? doc.path,
        documentGeneration: 1,
        needsOpen: false,
        source: "local",
        allowNetwork: false,
        hasPreview: false,
      },
    }));
    const finalItems = items.length > 0 ? items : harness.exitWindows.flatMap((entry) =>
      (entry.localTabs ?? []).map((tab, order) => ({
        tabId: tab.tabId,
        kind: "local" as const,
        title: tab.name,
        pinned: false,
        order,
        navId: 1,
        phase: "ready",
        local: {
          path: tab.path,
          name: tab.name,
          documentGeneration: 1,
          needsOpen: false,
          source: "local",
          allowNetwork: false,
          hasPreview: false,
        },
      })),
    );
    const dirty = finalItems.map((item) => {
      const doc = dirtyDocs.find((candidate) => documentPathKey(candidate.path) === documentPathKey(item.local.path));
      return {
        tabId: item.tabId,
        path: item.local.path,
        editVersion: doc?.editVersion ?? 0,
        readOnly: doc?.readOnly ?? false,
        canSave: !(doc?.readOnly ?? false),
      };
    });
    return accepted({
      operationId,
      kind: "window",
      target: "window",
      ownerWindow: "main",
      groupId: "",
      revision,
      tabIds: finalItems.map((item) => item.tabId),
      items: finalItems,
      dirty,
      leave: harness.leave,
      platformLeaveSupported: harness.platformLeaveSupported,
      destructive: finalItems.length > 0,
      exitBatch: true,
      exitWindows: exitWindowsFor(snapshot),
    }, revision);
  }
  const emptyOperationId = `exit-${++harness.guardCounter}`;
  harness.lastExitOperationId = emptyOperationId;
  return accepted({
    operationId: emptyOperationId,
    kind: "window",
    target: "window",
    ownerWindow: "main",
    groupId: "",
    revision,
    tabIds: [],
    items: [],
    dirty: [],
    leave: [],
    platformLeaveSupported: true,
    destructive: false,
    exitBatch: true,
    exitWindows: exitWindowsFor(snapshot),
  }, revision);
}

async function defaultExitCommit(operationId: string, decisions: LocalDocDecision[], confirmedLeave: string[]): Promise<BrowserApplyResult> {
  if (harness.guards.has(operationId)) {
    const committed = await recordedApply({ type: "close.commit", operationId, decisions, confirmedLeave }, harness.snapshot?.revision ?? 5);
    if (!committed.accepted) return committed;
    return accepted({ ...(committed.result as Record<string, unknown>), exitBatch: true }, committed.revision);
  }
  return accepted({
    operationId,
    cancelled: false,
    blocked: false,
    mode: "confirmed",
    closedTabs: [],
    activeTabId: null,
    merged: false,
    closing: false,
    exitBatch: true,
  }, harness.snapshot?.revision ?? 5);
}

async function defaultExitCancel(operationId: string): Promise<BrowserApplyResult> {
  return recordedApply({ type: "close.cancel", operationId }, harness.snapshot?.revision ?? 5);
}

(globalThis as unknown as { __closeTestHooks?: CloseTestHooks }).__closeTestHooks = {
  apply: async (args) => {
    harness.applyCalls.push({ action: args.action, baseRevision: args.baseRevision, leaseId: args.leaseId, epoch: args.epoch });
    return fakeApply(args);
  },
  snapshot: () => harness.snapshotResult,
  exitPrepare: defaultExitPrepare,
  exitCommit: defaultExitCommit,
  exitCancel: defaultExitCancel,
  registerExitStatus: (handler) => { exitStatusHandlers.add(handler); },
};

/** Reset coordinator/browser/document state and install store method mocks. */
export function resetCloseHarness(): void {
  resetBrowserStoreForTests();
  resetBrowserCloseCoordinatorForTests();
  resetLocalHtmlTransferStateForTests();
  harness.applyCalls = [];
  harness.snapshot = null;
  harness.snapshotResult = null;
  harness.guards.clear();
  harness.guardCounter = 0;
  harness.conflictPrepareOnce = false;
  harness.conflictCommitOnce = false;
  harness.failCommitOnce = false;
  harness.leave = [];
  harness.platformLeaveSupported = true;
  harness.commitLeaveExtra = [];
  harness.requiresReloadConfirm = false;
  harness.transferGuards.clear();
  harness.transferConfirmBlockedOnce = false;
  harness.transferConfirmLeave = [];
  harness.exitWindows = [];
  harness.exitDirty = [];
  harness.exitChild = false;
  harness.lastExitOperationId = "";
  exitStatusHandlers.clear();
  saveMock.mockReset();
  discardMock.mockReset();
  releaseMock.mockReset();
  useDocumentStore.setState({
    documents: {},
    moduleDrafts: {},
    save: saveMock as never,
    discard: discardMock as never,
    release: releaseMock as never,
  });
  saveMock.mockImplementation(async (path: string) => {
    const key = documentPathKey(path);
    useDocumentStore.setState((state) => {
      const document = state.documents[key];
      if (!document) return state;
      return { documents: { ...state.documents, [key]: { ...document, dirty: false, savedContent: document.content, revision: document.revision + 1 } } };
    });
  });
  discardMock.mockImplementation((path: string) => {
    const key = documentPathKey(path);
    useDocumentStore.setState((state) => {
      const document = state.documents[key];
      if (!document) return state;
      return { documents: { ...state.documents, [key]: { ...document, dirty: false, content: document.savedContent, revision: document.revision + 1 } } };
    });
  });
}

export function closeHarnessAfterEach(): void {
  resetBrowserCloseCoordinatorForTests();
  resetBrowserStoreForTests();
  resetLocalHtmlTransferStateForTests();
  exitStatusHandlers.clear();
  vi.restoreAllMocks();
}
