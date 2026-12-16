import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BrowserAction, BrowserSnapshot, BrowserTab } from "../ipc/browser";
import { documentPathKey } from "../openFile/pathIdentity";

const harness = vi.hoisted(() => ({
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
}));

vi.mock("../ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../ipc/browser")>();
  return {
    ...actual,
    browserApply: vi.fn(async (args: { action: BrowserAction; baseRevision: number; leaseId: string; epoch: number }) => {
      harness.applyCalls.push({ action: args.action, baseRevision: args.baseRevision, leaseId: args.leaseId, epoch: args.epoch });
      return fakeApply(args);
    }),
    browserSnapshot: vi.fn(async () => harness.snapshotResult),
    browserRelease: vi.fn(async () => undefined),
    listenBrowserChanges: vi.fn(async () => () => undefined),
    listenBrowserOpenRequests: vi.fn(async () => () => undefined),
    listenBrowserPreferences: vi.fn(async () => () => undefined),
  };
});

import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import {
  browserCloseTabIds,
  collectDirtyLocalDocuments,
  confirmBrowserTransfer,
  guardBrowserCloseBeforeExit,
  isBrowserWindowCloseApproved,
  prepareBrowserTransfer,
  requestBrowserClose,
  requestBrowserWindowClose,
  resetBrowserCloseCoordinatorForTests,
  resetBrowserWindowCloseApproval,
  submitBrowserCloseDecision,
  useBrowserClosePromptStore,
  useBrowserLeavePromptStore,
  type BrowserTransferPrepareResult,
} from "./closeCoordinator";
import { resetLocalHtmlTransferStateForTests } from "./localHtmlTransferState";

const saveMock = vi.fn<(path: string) => Promise<void>>();
const discardMock = vi.fn<(path: string) => void>();
const releaseMock = vi.fn<(path: string) => void>();

function webTab(id: string, order: number, url = `https://example.test/${id}`): BrowserTab {
  return {
    id, kind: "web", order, pinned: false, title: `Page ${id}`, committedUrl: url,
    pendingUrl: null, navId: 1, phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
  };
}

function localTab(id: string, order: number, path: string, local: Partial<NonNullable<BrowserTab["local"]>> = {}): BrowserTab {
  return {
    id, kind: "local", order, pinned: false, title: path.split("/").pop() ?? path, committedUrl: null,
    pendingUrl: null, navId: 1, phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
    local: {
      path, name: path.split("/").pop() ?? path, allowScripts: true, allowNetwork: false,
      needsOpen: false, documentGeneration: 1, source: "local", ...local,
    },
  };
}

function docFor(path: string, overrides: Record<string, unknown> = {}) {
  return {
    key: documentPathKey(path), path, kind: "html", content: "<h1>draft</h1>", savedContent: "<h1>saved</h1>",
    savedHash: "hash", encoding: "UTF-8", savedEncoding: "UTF-8", bom: false, savedBom: false, eol: "LF", savedEol: "LF",
    originalLineEndings: [], dirty: true, mtime: 1, size: 10, readOnly: false, loading: false, saving: false,
    large: false, truncated: false, revision: 3, chunkOffset: 0, nextOffset: 10, eof: true, ...overrides,
  };
}

function seedDoc(path: string, overrides: Record<string, unknown> = {}): void {
  const document = docFor(path, overrides);
  useDocumentStore.setState((state) => ({ documents: { ...state.documents, [document.key]: document as never } }));
}

function snapshotOf(tabs: BrowserTab[], activeTabId?: string, revision = 5): BrowserSnapshot {
  return {
    revision,
    group: { id: "group-main", windowLabel: "main", activeTabId: activeTabId ?? tabs[0]?.id ?? null, tabs },
    pendingRestore: null, downloads: [], offers: [], decisions: [],
  };
}

function readyTabs(tabs: BrowserTab[], options: { activeTabId?: string; revision?: number; epoch?: number; leaseId?: string } = {}): BrowserSnapshot {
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

function ordered(snapshot: BrowserSnapshot): BrowserTab[] {
  return [...snapshot.group.tabs].sort((a, b) => a.order - b.order);
}

function targetIdsFor(kind: string, anchor: string | undefined, snapshot: BrowserSnapshot): string[] {
  const tabs = ordered(snapshot);
  if (kind === "window" || kind === "all") return tabs.map((tab) => tab.id);
  const index = tabs.findIndex((tab) => tab.id === anchor);
  if (kind === "tab") return anchor ? [anchor] : [];
  if (kind === "others") return tabs.filter((tab) => tab.id !== anchor).map((tab) => tab.id);
  return tabs.slice(index + 1).map((tab) => tab.id);
}

function itemsFor(snapshot: BrowserSnapshot, tabIds: string[], docs: { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[]) {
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

function ok(result: unknown, revision = harness.snapshot?.revision ?? 5) {
  return { accepted: true, revision, result };
}

async function fakeApply(args: { action: BrowserAction; baseRevision: number; leaseId: string; epoch: number }) {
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
    const destructive = action.kind === "window" ? harness.snapshot?.group.windowLabel === "main" : true;
    harness.guards.set(operationId, {
      operationId, kind: action.kind, anchorTabId: action.tabId, tabIds, revision: snapshot.revision,
      docs, leave, platformLeaveSupported: harness.platformLeaveSupported, destructive,
    });
    return ok({
      operationId, kind: action.kind, target: action.kind === "window" ? "window" : "close",
      ownerWindow: snapshot.group.windowLabel, groupId: snapshot.group.id, revision: snapshot.revision,
      tabIds, items: itemsFor(snapshot, tabIds, docs), dirty: docs.filter((doc) => doc.dirty),
      leave, platformLeaveSupported: harness.platformLeaveSupported, destructive,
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
      return ok({ operationId: action.operationId, cancelled: false, blocked: false, mode: "confirmed", closedTabs: [], activeTabId: snapshot.group.activeTabId, merged: false, closing: false });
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

function actionsOfType(type: string) {
  return harness.applyCalls.map((call) => call.action).filter((action) => action.type === type);
}

async function waitForPrompt(index = 0): Promise<void> {
  await vi.waitFor(() => {
    const prompt = useBrowserClosePromptStore.getState();
    expect(prompt.active).toBe(true);
    expect(prompt.index).toBe(index);
  });
}

async function waitForLeave(): Promise<void> {
  await vi.waitFor(() => expect(useBrowserLeavePromptStore.getState().active).toBe(true));
}

beforeEach(() => {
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
});

afterEach(() => {
  resetBrowserCloseCoordinatorForTests();
  resetBrowserStoreForTests();
  resetLocalHtmlTransferStateForTests();
  vi.restoreAllMocks();
});
describe("browserCloseTabIds and dirty collection", () => {
  it("freezes close candidates in visible tab order for every close command", () => {
    const snapshot = snapshotOf([webTab("a", 0), webTab("b", 1), webTab("c", 2), webTab("d", 3)], "b");
    expect(browserCloseTabIds("close", "b", snapshot)).toEqual(["b"]);
    expect(browserCloseTabIds("closeOthers", "b", snapshot)).toEqual(["a", "c", "d"]);
    expect(browserCloseTabIds("closeRight", "b", snapshot)).toEqual(["c", "d"]);
    expect(browserCloseTabIds("closeAll", undefined, snapshot)).toEqual(["a", "b", "c", "d"]);
    expect(browserCloseTabIds("close", "missing", snapshot)).toBeNull();
    expect(browserCloseTabIds("closeRight", "d", snapshot)).toEqual([]);
  });
  it("collects dirty local documents by canonical path and includes background tabs", () => {
    const tabs = [webTab("a", 0), localTab("b", 1, "/docs/report.html"), localTab("c", 2, "/docs/clean.html"), localTab("d", 3, "/docs/report.html")];
    readyTabs(tabs);
    seedDoc("/docs/report.html", { revision: 4 });
    seedDoc("/docs/clean.html", { dirty: false });
    const dirty = collectDirtyLocalDocuments(["a", "b", "c", "d"]);
    expect(dirty).toHaveLength(1);
    expect(dirty[0]).toMatchObject({ tabId: "b", path: "/docs/report.html", key: "/docs/report.html", editVersion: 4 });
  });
});
describe("requestBrowserClose", () => {
  it("passes clean closes through prepare/commit with the frozen base revision", async () => {
    readyTabs([webTab("a", 0), localTab("b", 1, "/docs/clean.html")]);
    seedDoc("/docs/clean.html", { dirty: false });
    const result = await requestBrowserClose("close", { tabId: "a" });
    expect(result).toMatchObject({ handled: true, closed: true, requestedTabIds: ["a"], reason: "done", mode: "closed" });
    expect(actionsOfType("close.prepare")).toEqual([{ type: "close.prepare", kind: "tab", tabId: "a", docs: [] }]);
    expect(harness.applyCalls[0]).toMatchObject({ baseRevision: 5, leaseId: "lease-1", epoch: 7 });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(actionsOfType("close.cancel")).toHaveLength(0);
  });
  it("routes close others, right and all through prepare/commit with frozen anchors", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1), webTab("c", 2)], { activeTabId: "b" });
    expect(await requestBrowserClose("closeOthers", { tabId: "b" })).toMatchObject({ closed: true, requestedTabIds: ["a", "c"] });
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "others", tabId: "b" });
    expect(await requestBrowserClose("closeRight", { tabId: "a" })).toMatchObject({ closed: true, requestedTabIds: ["b", "c"] });
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "right", tabId: "a" });
    expect(await requestBrowserClose("closeAll")).toMatchObject({ closed: true, requestedTabIds: ["a", "b", "c"] });
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "all" });
  });
  it("prompts for a dirty local HTML tab and cancels Core's guard without closing on cancel", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    expect(useBrowserClosePromptStore.getState().entries[0]).toMatchObject({ path: "/docs/report.html", editVersion: 3, canSave: true });
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    expect(saveMock).not.toHaveBeenCalled();
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
  });
  it("saves a dirty local HTML document before committing saved decisions", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(saveMock).toHaveBeenCalledWith("/docs/report.html");
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({
      type: "close.commit",
      decisions: [{ tabId: "local", editVersion: 3, decision: "saved" }],
    });
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(false);
  });
  it("discards changes without saving when the user discards", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).not.toHaveBeenCalled();
    expect(discardMock).toHaveBeenCalledWith("/docs/report.html");
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ decisions: [{ tabId: "local", editVersion: 3, decision: "discarded" }] });
  });
  it("keeps the dialog open with an inline conflict error when saving fails, then retries", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    saveMock.mockRejectedValueOnce(new Error("conflict: File changed on disk"));
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => {
      const prompt = useBrowserClosePromptStore.getState();
      expect(prompt.active).toBe(true);
      expect(prompt.pending).toBeNull();
      expect(prompt.error?.kind).toBe("conflict");
    });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(2);
    expect(actionsOfType("close.commit")).toHaveLength(1);
  });
  it("aborts a batch when a later document is cancelled and commits only after every decision", async () => {
    readyTabs([localTab("local-a", 0, "/docs/a.html"), localTab("local-b", 1, "/docs/b.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    seedDoc("/docs/b.html", { revision: 4 });
    const first = requestBrowserClose("closeAll");
    await waitForPrompt(0);
    expect(useBrowserClosePromptStore.getState().entries.map((entry) => entry.path)).toEqual(["/docs/a.html", "/docs/b.html"]);
    submitBrowserCloseDecision("save");
    await waitForPrompt(1);
    submitBrowserCloseDecision("cancel");
    await expect(first).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    expect(useDocumentStore.getState().documents["/docs/b.html"]?.dirty).toBe(true);

    const second = requestBrowserClose("closeAll");
    await waitForPrompt(0);
    expect(useBrowserClosePromptStore.getState().entries).toHaveLength(1);
    submitBrowserCloseDecision("save");
    await expect(second).resolves.toMatchObject({ closed: true, requestedTabIds: ["local-a", "local-b"] });
    // local-a was already saved by the first attempt, so only local-b is dirty now.
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({
      type: "close.commit",
      decisions: [{ tabId: "local-b", editVersion: 4, decision: "saved" }],
    });
  });
  it("ignores duplicate submissions while saving and rejects overlapping operations", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    let finishSave!: () => void;
    saveMock.mockImplementationOnce(() => new Promise<void>((resolve) => {
      finishSave = () => {
        useDocumentStore.setState((state) => {
          const document = state.documents["/docs/report.html"];
          return { documents: { ...state.documents, "/docs/report.html": { ...document, dirty: false, revision: document.revision + 1 } } };
        });
        resolve();
      };
    }));
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    await expect(requestBrowserClose("closeAll")).resolves.toMatchObject({ handled: true, closed: false, reason: "busy" });
    await expect(prepareBrowserTransfer(["local"], "detached")).resolves.toMatchObject({ ok: false, reason: "busy" });
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => expect(saveMock).toHaveBeenCalledTimes(1));
    expect(useBrowserClosePromptStore.getState().pending).toBe("save");
    submitBrowserCloseDecision("save");
    submitBrowserCloseDecision("discard");
    submitBrowserCloseDecision("cancel");
    expect(useBrowserClosePromptStore.getState().pending).toBe("save");
    finishSave();
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit")).toHaveLength(1);
  });
  it("cancels and re-prepares when the frozen state changes while the dialog is open", async () => {
    readyTabs([webTab("a", 0), localTab("b", 1, "/docs/b.html")], { activeTabId: "a" });
    seedDoc("/docs/b.html", { revision: 3 });
    const run = requestBrowserClose("closeOthers", { tabId: "a" });
    await waitForPrompt(0);
    readyTabs([webTab("a", 0), localTab("b", 1, "/docs/b.html"), localTab("c", 2, "/docs/c.html")], { activeTabId: "a", revision: 6 });
    seedDoc("/docs/c.html", { revision: 2 });
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => {
      const prompt = useBrowserClosePromptStore.getState();
      expect(prompt.active).toBe(true);
      expect(prompt.entries.map((entry) => entry.path)).toEqual(["/docs/b.html", "/docs/c.html"]);
    });
    expect(saveMock).not.toHaveBeenCalled();
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    expect(actionsOfType("close.prepare")).toHaveLength(2);
    submitBrowserCloseDecision("save");
    await waitForPrompt(1);
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true, requestedTabIds: ["b", "c"] });
    expect(saveMock.mock.calls.map(([path]) => path)).toEqual(["/docs/b.html", "/docs/c.html"]);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ type: "close.commit" });
    expect(harness.applyCalls.at(-1)?.baseRevision).toBe(6);
  });
  it("re-collects when a document editVersion changes before the decision applies", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt(0);
    seedDoc("/docs/report.html", { revision: 5, content: "<h1>newer</h1>" });
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => {
      const prompt = useBrowserClosePromptStore.getState();
      expect(prompt.active).toBe(true);
      expect(prompt.entries[0].editVersion).toBe(5);
    });
    expect(saveMock).not.toHaveBeenCalled();
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ decisions: [{ tabId: "local", editVersion: 5, decision: "saved" }] });
  });
  it("re-prepares after a Core close-stale rejection", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    harness.conflictCommitOnce = true;
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    const prepares = harness.applyCalls.filter((call) => call.action.type === "close.prepare");
    expect(prepares.map((call) => call.baseRevision)).toEqual([5, 6]);
    expect(actionsOfType("close.commit")).toHaveLength(2);
  });
  it("re-prompts for leave after Core blocks a commit with a newly blocked page", async () => {
    readyTabs([webTab("web", 0)]);
    harness.commitLeaveExtra = [{ tabId: "web", source: "form.example" }];
    const run = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "close", generic: false, leave: [{ tabId: "web", source: "form.example" }] });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(true);
    await vi.waitFor(() => expect(actionsOfType("close.commit")).toHaveLength(2));
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ type: "close.commit", confirmedLeave: ["web"] });
    await expect(run).resolves.toMatchObject({ closed: true });
  });
  it("confirms reported platform leave sources before closing and aborts on cancel", async () => {
    readyTabs([webTab("web", 0)]);
    harness.leave = [{ tabId: "web", source: "form.example" }];
    const cancelled = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "close", leave: [{ tabId: "web", source: "form.example" }], generic: false });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(false);
    await expect(cancelled).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);

    const confirmed = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    submitBrowserLeaveDecision(true);
    await expect(confirmed).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ confirmedLeave: ["web"] });
  });
  it("shows the generic unsupported-leave warning for destructive batches and passes no confirmedLeave", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1)]);
    harness.platformLeaveSupported = false;
    const run = requestBrowserClose("closeAll");
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "close", generic: true, platformLeaveSupported: false, leave: [] });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(true);
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ confirmedLeave: [] });
  });
  it("releases background local tabs once and leaves the active tab to its pane cleanup", async () => {
    readyTabs([webTab("web", 0), localTab("bg", 1, "/docs/bg.html")], { activeTabId: "web" });
    seedDoc("/docs/bg.html", { revision: 3 });
    const run = requestBrowserClose("closeAll");
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(releaseMock).toHaveBeenCalledTimes(1);
    expect(releaseMock).toHaveBeenCalledWith("/docs/bg.html");
  });
  it("does not release the active local tab from the coordinator", async () => {
    readyTabs([localTab("active", 0, "/docs/active.html")], { activeTabId: "active" });
    seedDoc("/docs/active.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "active" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(releaseMock).not.toHaveBeenCalled();
  });
  it("reports a failed Core commit and keeps the document state", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    harness.failCommitOnce = true;
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ handled: true, closed: false, reason: "failed" });
    expect(useBrowserStore.getState().notices.some((notice) => notice.code === "action-failed")).toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(1);
  });
});
describe("prepareBrowserTransfer", () => {
  it("prompts for dirty local documents before a transfer and aborts without Core on cancel", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html"), webTab("web", 1)]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = prepareBrowserTransfer(["local", "web"], "detached");
    await waitForPrompt();
    expect(useBrowserClosePromptStore.getState().intent).toBe("transfer");
    expect(harness.applyCalls).toHaveLength(0);
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ ok: false, reason: "cancelled" });
    expect(harness.applyCalls).toHaveLength(0);
    expect(saveMock).not.toHaveBeenCalled();
  });
  it("resolves dirty docs and returns snapshots for every target local tab", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html"), webTab("web", 1), localTab("clean", 2, "/docs/clean.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    seedDoc("/docs/clean.html", { dirty: false, revision: 1 });
    const run = prepareBrowserTransfer(["local", "web", "clean"], "main");
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    const result = await run;
    expect(result).toMatchObject({ ok: true, reason: "ready", tabIds: ["local", "web", "clean"], baseRevision: 5 });
    expect(result.docs).toEqual([
      { tabId: "local", path: "/docs/report.html", editVersion: 3, dirty: true, readOnly: false, decision: "saved" },
      { tabId: "clean", path: "/docs/clean.html", editVersion: 1, dirty: false, readOnly: false, decision: "none" },
    ]);
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(harness.applyCalls).toHaveLength(0);
  });
  it("does not prompt for clean, read-only or needs-open local tabs", async () => {
    readyTabs([
      localTab("ro", 0, "/docs/remote.html", { readOnlyReason: "Remote temporary copy", source: "remote-temp" }),
      localTab("needs", 1, "/docs/restored.html", { needsOpen: true }),
    ]);
    seedDoc("/docs/remote.html", { dirty: false, readOnly: true, readOnlyReason: "Remote temporary copy" });
    const result = await prepareBrowserTransfer(["ro", "needs"], "detached");
    expect(result).toMatchObject({ ok: true, reason: "ready", tabIds: ["ro", "needs"] });
    expect(result.docs).toEqual([
      { tabId: "ro", path: "/docs/remote.html", editVersion: 3, dirty: false, readOnly: true, decision: "none" },
      { tabId: "needs", path: "/docs/restored.html", editVersion: 0, dirty: false, readOnly: false, decision: "none" },
    ]);
    expect(useBrowserClosePromptStore.getState().active).toBe(false);
  });
});
describe("confirmBrowserTransfer", () => {
  function prepareResult(overrides: Partial<BrowserTransferPrepareResult> = {}): BrowserTransferPrepareResult {
    return {
      transferId: "xfer-1", operationId: "xfer-1", targetWindow: "browser-x", targetGroupId: "group-x",
      target: "detached", tabIds: ["a", "b"], items: [], dirty: [], requiresReloadConfirm: true,
      reloadTabIds: ["a", "b"], stayTabIds: [], leave: [], platformLeaveSupported: true, destructive: true,
      ...overrides,
    };
  }
  it("shows the reload warning, cancels with transfer.abort, and confirms with transfer.confirm", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1)]);
    const result = prepareResult({ leave: [{ tabId: "a", source: "form.example" }] });
    const cancelled = confirmBrowserTransfer(result);
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "transfer", reloadCount: 2, leave: [{ tabId: "a", source: "form.example" }] });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(false);
    await expect(cancelled).resolves.toMatchObject({ ok: false, reason: "cancelled" });
    expect(actionsOfType("transfer.abort")).toHaveLength(1);

    harness.transferGuards.set("xfer-1", { transferId: "xfer-1", tabIds: ["a", "b"], requiresReloadConfirm: true });
    const confirmed = confirmBrowserTransfer(result);
    await waitForLeave();
    submitBrowserLeaveDecision(true);
    await expect(confirmed).resolves.toMatchObject({ ok: true, reason: "confirmed" });
    expect(actionsOfType("transfer.confirm").at(-1)).toMatchObject({ type: "transfer.confirm", transferId: "xfer-1", confirmedLeave: ["a"] });
  });
  it("re-prompts when Core blocks transfer.confirm with a newly blocked leave page", async () => {
    readyTabs([webTab("a", 0)]);
    harness.transferGuards.set("xfer-1", { transferId: "xfer-1", tabIds: ["a"], requiresReloadConfirm: true });
    harness.transferConfirmBlockedOnce = true;
    harness.transferConfirmLeave = [{ tabId: "a", source: "late.example" }];
    const run = confirmBrowserTransfer(prepareResult({ tabIds: ["a"], reloadTabIds: ["a"] }));
    await waitForLeave();
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(true);
    await vi.waitFor(() => expect(useBrowserLeavePromptStore.getState().active).toBe(true));
    expect(useBrowserLeavePromptStore.getState().request?.leave).toEqual([{ tabId: "a", source: "late.example" }]);
    submitBrowserLeaveDecision(true);
    await expect(run).resolves.toMatchObject({ ok: true, reason: "confirmed" });
    expect(actionsOfType("transfer.confirm")).toHaveLength(2);
    expect(actionsOfType("transfer.confirm").at(-1)).toMatchObject({ confirmedLeave: ["a"] });
  });
});
describe("window close and exit guards", () => {
  it("allows exit when no browser surface is mounted", async () => {
    useBrowserStore.setState({ status: "idle", snapshot: null });
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(true);
  });
  it("confirms a clean main-window exit through close.prepare/commit (mode confirmed)", async () => {
    readyTabs([webTab("a", 0)]);
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(true);
    expect(actionsOfType("close.prepare")).toEqual([{ type: "close.prepare", kind: "window", docs: [] }]);
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(actionsOfType("close.cancel")).toHaveLength(0);
  });
  it("aborts exit on cancel and keeps unsaved source intact", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt();
    expect(useBrowserClosePromptStore.getState().intent).toBe("exit");
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toBe(false);
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
  });
  it("saves dirty source then confirms exit without mutating tabs", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toBe(true);
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ decisions: [{ tabId: "local", editVersion: 3, decision: "saved" }] });
  });
  it("approves detached window close through the window close flow and resets on rollback", async () => {
    readyTabs([webTab("a", 0)]);
    harness.snapshot = { ...harness.snapshot!, group: { ...harness.snapshot!.group, windowLabel: "browser-win-1" } };
    const run = requestBrowserWindowClose();
    await expect(run).resolves.toMatchObject({ approved: true });
    expect(isBrowserWindowCloseApproved()).toBe(true);
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "window" });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    resetBrowserWindowCloseApproval();
    expect(isBrowserWindowCloseApproved()).toBe(false);
  });
});
