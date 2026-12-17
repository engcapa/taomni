/**
 * R02/R05 browser-mode stub protocol: two-phase close guards, leave probes and
 * transfer prepare/confirm/abort. Kept separate from `browserStubActions.ts` so
 * the action router stays within the source-size budget while browser preview
 * stays truthful to Core semantics.
 */
import type { BrowserAction, BrowserApplyResult, BrowserGroup, BrowserTab } from "../../lib/ipc/browser";
import { browserDetachedPreviewUrl, browserWindowLabel } from "../../lib/browser/browserWindow";
import { readBrowserQaScenario } from "../../lib/browser/stubPage";
import { emitTo } from "../tauri-event";
import {
  appendTab,
  browserError,
  bumpRevision,
  emptyCaps,
  emitSnapshot,
  ensureBlankTab,
  ensureGroup,
  loadState,
  nextId,
  normalizeOrders,
  pickActiveAfterRemoval,
  saveState,
  sortedTabs,
  type BrowserStubState,
} from "./browserStubState";
import { cancelTabNavigation, clearLocalTab, emitEmptySnapshot } from "./browserStubEngine";
import { BROWSER_CHANGE_EVENT, BROWSER_OPEN_REQUEST_EVENT, type BrowserOpenRequestEvent } from "../../lib/ipc/browser";
import { exitBatchForLabel, stubExitChildApprove, stubExitChildCancel } from "./browserStubExit";

function scenario() {
  return readBrowserQaScenario();
}

export type StubScenarioExtras = {
  leave?: { url?: string; source?: string }[];
  platformLeaveSupported?: boolean;
  transferRequiresReload?: boolean;
};

export interface StubDocSnapshot {
  tabId: string;
  path: string;
  editVersion?: number;
  dirty?: boolean;
  readOnly?: boolean;
  decision?: string;
}

export interface StubCloseGuard {
  operationId: string;
  label: string;
  groupId: string;
  kind: "tab" | "others" | "right" | "all" | "window";
  revision: number;
  createdAt: number;
  tabIds: string[];
  anchorTabId?: string;
  items: Record<string, unknown>[];
  docs: { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[];
  leave: { tabId: string; source: string }[];
  platformLeaveSupported: boolean;
  destructive: boolean;
  exitBatchId?: string;
}

export interface StubTransferGuard {
  transferId: string;
  label: string;
  target: "detached" | "main";
  tabIds: string[];
  requiresReloadConfirm: boolean;
  reloadTabIds: string[];
  stayTabIds: string[];
  leave: { tabId: string; source: string }[];
  platformLeaveSupported: boolean;
  confirmedLeave: string[];
}

export interface StubTransferTerminal {
  transferId: string;
  status: "committed" | "rolled_back";
  confirmed: boolean;
  committed: boolean;
  sourceWindow?: string;
  sourceGroupId?: string;
  sourceLeaseId?: string;
  sourceEpoch?: number;
  movedTabIds?: string[];
  stayTabIds?: string[];
}

export const stubCloseGuards = new Map<string, StubCloseGuard>();
export const stubTransferGuards = new Map<string, StubTransferGuard>();
export const stubTransferTerminals = new Map<string, StubTransferTerminal>();
const CLOSE_GUARD_TTL_MS = 10 * 60 * 1000;

export function pruneStubGuards(): void {
  const now = Date.now();
  for (const [id, guard] of stubCloseGuards) {
    if (now - guard.createdAt > CLOSE_GUARD_TTL_MS) stubCloseGuards.delete(id);
  }
}

export function closeGuardForLabel(label: string): StubCloseGuard | undefined {
  pruneStubGuards();
  return [...stubCloseGuards.values()].find((guard) => guard.label === label);
}

export function transferGuardForLabel(label: string): StubTransferGuard | undefined {
  return [...stubTransferGuards.values()].find((guard) => guard.label === label);
}

export function scenarioLeave(tabs: BrowserTab[]): { leave: { tabId: string; source: string }[]; supported: boolean } {
  const extras = scenario() as unknown as StubScenarioExtras;
  const supported = extras.platformLeaveSupported !== false;
  if (!supported) return { leave: [], supported: false };
  const configured = Array.isArray(extras.leave) ? extras.leave : [];
  const leave: { tabId: string; source: string }[] = [];
  for (const tab of tabs) {
    if (tab.kind !== "web") continue;
    const url = tab.committedUrl ?? "";
    for (const entry of configured) {
      if (!entry || typeof entry !== "object") continue;
      const expected = typeof entry.url === "string" ? entry.url : "";
      const matched = !expected || url === expected || (expected.startsWith("/") && url.endsWith(expected));
      if (!matched) continue;
      let source = typeof entry.source === "string" && entry.source ? entry.source : tab.title || url;
      if (!entry.source && url) {
        try { source = new URL(url).host; } catch { /* keep title */ }
      }
      leave.push({ tabId: tab.id, source });
      break;
    }
  }
  return { leave, supported: true };
}

export function validateStubDocs(
  group: BrowserGroup,
  tabIds: readonly string[],
  docs: StubDocSnapshot[],
  requireDecision: boolean,
): { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[] {
  const prefix = requireDecision ? "transfer" : "close";
  const targetTabs = tabIds.map((id) => group.tabs.find((tab) => tab.id === id)).filter((tab): tab is BrowserTab => Boolean(tab));
  const localByTab = new Map(targetTabs.filter((tab) => tab.kind === "local" && tab.local).map((tab) => [tab.id, tab] as const));
  const seen = new Set<string>();
  const frozen: { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[] = [];
  for (const snapshot of docs) {
    const tab = localByTab.get(snapshot.tabId);
    if (!tab?.local) throw browserError("POLICY_DENIED", false, `${prefix}-doc-target`);
    if (seen.has(snapshot.tabId)) throw browserError("POLICY_DENIED", false, `${prefix}-doc-duplicate`);
    seen.add(snapshot.tabId);
    if (snapshot.path !== tab.local.path) throw browserError("POLICY_DENIED", false, `${prefix}-doc-path`);
    const readOnly = Boolean(tab.local.readOnlyReason);
    if (Boolean(snapshot.readOnly) !== readOnly) throw browserError("POLICY_DENIED", false, `${prefix}-doc-readonly`);
    if (requireDecision) {
      const decision = snapshot.decision;
      if (decision === "saved" && readOnly) throw browserError("POLICY_DENIED", false, "transfer-doc-readonly");
      if (decision !== "saved" && decision !== "discarded" && decision !== "none" && decision !== undefined) {
        throw browserError("POLICY_DENIED", false, "transfer-doc-decision");
      }
      if (snapshot.dirty && decision !== "saved" && decision !== "discarded") {
        throw browserError("POLICY_DENIED", false, "transfer-doc-decision");
      }
    }
    frozen.push({
      tabId: snapshot.tabId,
      path: tab.local.path,
      editVersion: snapshot.editVersion ?? 0,
      dirty: Boolean(snapshot.dirty),
      readOnly,
      canSave: !readOnly,
    });
  }
  for (const id of localByTab.keys()) {
    if (!seen.has(id)) throw browserError("POLICY_DENIED", false, `${prefix}-doc-missing`);
  }
  return frozen;
}

export function stubCloseItems(
  group: BrowserGroup,
  tabIds: readonly string[],
  docs: readonly { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[],
): Record<string, unknown>[] {
  return tabIds.map((id, order) => {
    const tab = group.tabs.find((item) => item.id === id)!;
    const item: Record<string, unknown> = {
      tabId: tab.id, kind: tab.kind, title: tab.title, pinned: tab.pinned, order, navId: tab.navId, phase: tab.phase,
    };
    if (tab.local) {
      item.local = {
        path: tab.local.path, name: tab.local.name,
        ...(tab.local.readOnlyReason ? { readOnlyReason: tab.local.readOnlyReason } : {}),
        documentGeneration: tab.local.documentGeneration, needsOpen: tab.local.needsOpen,
        source: tab.local.source, allowNetwork: tab.local.allowNetwork, hasPreview: Boolean(tab.local.preview),
      };
    }
    const doc = docs.find((entry) => entry.tabId === id);
    if (doc) {
      item.doc = { path: doc.path, editVersion: doc.editVersion, dirty: doc.dirty, readOnly: doc.readOnly, canSave: doc.canSave };
    }
    return item;
  });
}

export function stubDirtyList(docs: readonly { tabId: string; path: string; editVersion: number; dirty: boolean; readOnly: boolean; canSave: boolean }[]): Record<string, unknown>[] {
  return docs.filter((doc) => doc.dirty).map((doc) => ({
    tabId: doc.tabId, path: doc.path, editVersion: doc.editVersion, readOnly: doc.readOnly, canSave: doc.canSave,
  }));
}

export function removeStubTabs(
  state: BrowserStubState,
  label: string,
  group: BrowserGroup,
  removedIds: readonly string[],
  mode: "close" | "closeOthers" | "closeRight" | "closeAll",
  anchorId?: string,
): { closedTabs: string[]; activeTabId: string | null } {
  const activeBefore = group.activeTabId;
  const activeIndex = sortedTabs(group).findIndex((item) => item.id === activeBefore);
  const removed = new Set(removedIds);
  const tabsToRemove = group.tabs.filter((tab) => removed.has(tab.id));
  for (const tab of tabsToRemove) {
    cancelTabNavigation(tab.id);
    clearLocalTab(state, tab);
    if (tab.kind === "web" && tab.committedUrl) state.closedStack.push({ url: tab.committedUrl, title: tab.title });
  }
  if (state.closedStack.length > 20) state.closedStack.splice(0, state.closedStack.length - 20);
  group.tabs = group.tabs.filter((tab) => !removed.has(tab.id));
  normalizeOrders(group);
  if (mode === "closeAll") {
    const blank = ensureBlankTab(state, label);
    group.activeTabId = blank.id;
  } else if (mode === "closeOthers") {
    group.activeTabId = anchorId ?? group.tabs[0]?.id ?? null;
  } else if (mode === "closeRight") {
    if (!group.activeTabId || removed.has(group.activeTabId)) {
      group.activeTabId = pickActiveAfterRemoval(group.tabs, activeIndex, null);
    }
  } else {
    if (group.tabs.length === 0) {
      const blank = ensureBlankTab(state, label);
      group.activeTabId = blank.id;
    } else if (!group.activeTabId || removed.has(group.activeTabId)) {
      group.activeTabId = pickActiveAfterRemoval(group.tabs, activeIndex, null);
    }
  }
  if (!group.activeTabId && group.tabs.length > 0) group.activeTabId = group.tabs[0].id;
  return { closedTabs: [...removedIds], activeTabId: group.activeTabId };
}

export function mergeStubTabsToMain(state: BrowserStubState, label: string, tabIds: readonly string[]): void {
  const source = state.groups[label];
  if (!source) return;
  const main = ensureGroup(state, "main");
  const moved = new Set(tabIds);
  const moving = source.tabs.filter((tab) => moved.has(tab.id));
  const oldActive = source.activeTabId;
  source.tabs = source.tabs.filter((tab) => !moved.has(tab.id));
  for (const tab of moving) appendTab(main, tab);
  normalizeOrders(main);
  const movedActive = moving.find((tab) => tab.id === oldActive)?.id ?? moving[moving.length - 1]?.id ?? main.activeTabId;
  main.activeTabId = movedActive ?? main.tabs[0]?.id ?? null;
  if (source.tabs.length === 0) {
    delete state.groups[label];
    emitEmptySnapshot(state, label, source.id);
  } else {
    normalizeOrders(source);
    if (!source.activeTabId || !source.tabs.some((tab) => tab.id === source.activeTabId)) {
      source.activeTabId = pickActiveAfterRemoval(source.tabs, 0, null);
    }
    emitSnapshot(state, label);
  }
  emitSnapshot(state, "main");
}

function emitStubTransferCommitted(
  state: BrowserStubState,
  label: string,
  transferId: string,
  sourceGroupId: string,
  sourceLeaseId: string,
  sourceEpoch: number,
  targetWindow: string,
  targetGroupId: string,
  movedTabIds: readonly string[],
  stayTabIds: readonly string[],
): void {
  const change = {
    epoch: sourceEpoch,
    groupId: sourceGroupId,
    revision: state.revision,
    kind: "transfer",
    delta: {
      transferId,
      status: "committed",
      sourceWindow: label,
      sourceGroupId,
      sourceLeaseId,
      sourceEpoch,
      targetWindow,
      targetGroupId,
      movedTabIds: [...movedTabIds],
      stayTabIds: [...stayTabIds],
    },
  };
  void emitTo(label, BROWSER_CHANGE_EVENT, change);
}

export function performStubTransfer(
  state: BrowserStubState,
  label: string,
  group: BrowserGroup,
  tabIds: readonly string[],
  target: "detached" | "main",
  fixedTransferId?: string,
): { transferId: string; windowLabel: string; groupId: string; windowId?: string } {
  const sourceTabs = tabIds.map((id) => group.tabs.find((item) => item.id === id)).filter((item): item is BrowserTab => !!item);
  if (sourceTabs.length === 0 || sourceTabs.length !== tabIds.length) throw browserError("NOT_FOUND", false);
  const transferId = fixedTransferId ?? nextId(state, "transfer");
  const oldActive = group.activeTabId;
  const oldIndex = sortedTabs(group).findIndex((item) => item.id === oldActive);
  const movedActive = sourceTabs.find((item) => item.id === oldActive)?.id ?? sourceTabs[sourceTabs.length - 1].id;
  if (target === "detached") {
    const windowId = `b${nextId(state, "win").replace(/[^a-z0-9]/gi, "")}${Math.random().toString(36).slice(2, 8)}`;
    const targetLabel = browserWindowLabel(windowId);
    const targetGroup = ensureGroup(state, targetLabel);
    const snapshotSource = group.tabs.filter((item) => !tabIds.includes(item.id));
    group.tabs = snapshotSource;
    for (const tab of sourceTabs) appendTab(targetGroup, tab);
    targetGroup.activeTabId = movedActive;
    if (group.tabs.length === 0) {
      delete state.groups[label];
    } else {
      normalizeOrders(group);
      if (!group.activeTabId || !group.tabs.some((item) => item.id === group.activeTabId)) {
        group.activeTabId = pickActiveAfterRemoval(group.tabs, oldIndex, null);
      }
    }
    bumpRevision(state);
    saveState(state);
    let opened: Window | null = null;
    if (!label.startsWith("browser-")) {
      try {
        opened = window.open(browserDetachedPreviewUrl(windowId), `taomni_browser_${windowId}`, "width=1100,height=720,resizable=yes,scrollbars=yes");
      } catch {
        opened = null;
      }
      if (!opened) {
        // Roll back: tabs stay in the source window.
        const fresh = loadState();
        const revertTarget = fresh.groups[targetLabel];
        const revertSource = ensureGroup(fresh, label);
        for (const tab of revertTarget?.tabs ?? []) revertSource.tabs.push(tab);
        delete fresh.groups[targetLabel];
        normalizeOrders(revertSource);
        revertSource.activeTabId = revertSource.tabs.some((item) => item.id === oldActive) ? oldActive : (revertSource.tabs[0]?.id ?? null);
        saveState(fresh);
        emitSnapshot(fresh, label);
        throw browserError("UNAVAILABLE", true, "popup-blocked");
      }
    }
    if (state.groups[label]) emitSnapshot(state, label);
    else emitEmptySnapshot(state, label, group.id);
    return { transferId, windowLabel: targetLabel, groupId: targetGroup.id, windowId };
  }
  // target === "main": merge into the main group.
  const mainGroup = ensureGroup(state, "main");
  group.tabs = group.tabs.filter((item) => !tabIds.includes(item.id));
  for (const tab of sourceTabs) appendTab(mainGroup, tab);
  normalizeOrders(mainGroup);
  mainGroup.activeTabId = movedActive;
  if (label !== "main") {
    if (group.tabs.length === 0) {
      delete state.groups[label];
    } else {
      normalizeOrders(group);
      if (!group.activeTabId || !group.tabs.some((item) => item.id === group.activeTabId)) {
        group.activeTabId = pickActiveAfterRemoval(group.tabs, oldIndex, null);
      }
    }
  }
  bumpRevision(state);
  saveState(state);
  if (label !== "main") {
    if (state.groups[label]) emitSnapshot(state, label);
    else emitEmptySnapshot(state, label, group.id);
  }
  emitSnapshot(state, "main");
  const openRequest: BrowserOpenRequestEvent = {
    operationId: nextId(state, "op"),
    groupId: mainGroup.id,
    resource: { kind: "home" },
    mode: "open",
  };
  void emitTo("main", BROWSER_OPEN_REQUEST_EVENT, openRequest);
  return { transferId, windowLabel: "main", groupId: mainGroup.id };
}


/** Test hook: drop pending guards between cases. */
export function resetStubCloseStateForTests(): void {
  stubCloseGuards.clear();
  stubTransferGuards.clear();
  stubTransferTerminals.clear();
}

function result(state: BrowserStubState, requestId: string | undefined, value?: unknown): BrowserApplyResult {
  return {
    accepted: true,
    revision: state.revision,
    ...(requestId ? { operationId: requestId } : {}),
    ...(value !== undefined ? { result: value } : {}),
  };
}

/** Freeze a close batch (R02). */
export function stubClosePrepare(state: BrowserStubState, group: BrowserGroup, label: string, action: Extract<BrowserAction, { type: "close.prepare" }>, requestId?: string): BrowserApplyResult {
      pruneStubGuards();
      if (closeGuardForLabel(label) || transferGuardForLabel(label)) {
        throw browserError("STALE_OWNER", false, "close-busy");
      }
      const kind = action.kind;
      if (!["tab", "others", "right", "all", "window"].includes(kind)) {
        throw browserError("POLICY_DENIED", false, "close-kind");
      }
      let anchorTabId: string | undefined;
      let tabIds: string[];
      if (kind === "tab" || kind === "others" || kind === "right") {
        anchorTabId = action.tabId?.trim();
        if (!anchorTabId) throw browserError("POLICY_DENIED", false, "close-anchor");
        const anchorIndex = group.tabs.findIndex((tab) => tab.id === anchorTabId);
        if (anchorIndex < 0) throw browserError("NOT_FOUND", false, "close-anchor");
        if (kind === "tab") tabIds = [anchorTabId];
        else if (kind === "others") tabIds = group.tabs.filter((tab) => tab.id !== anchorTabId).map((tab) => tab.id);
        else tabIds = group.tabs.slice(anchorIndex + 1).map((tab) => tab.id);
      } else {
        tabIds = group.tabs.map((tab) => tab.id);
      }
      const frozenDocs = validateStubDocs(group, tabIds, action.docs ?? [], false);
      const tabs = tabIds.map((id) => group.tabs.find((tab) => tab.id === id)).filter((tab): tab is BrowserTab => Boolean(tab));
      const exitBatch = kind === "window" && label !== "main" ? exitBatchForLabel(state, label) : null;
      if (exitBatch && exitBatch.group && exitBatch.group.id !== group.id) {
        throw browserError("STALE_OWNER", false, "exit-stale");
      }
      const exitBatchId = exitBatch?.batchId;
      const destructive = exitBatchId ? true : kind === "window" ? (label === "main" || !emptyCaps().liveMove) : true;
      const probed = destructive ? scenarioLeave(tabs) : { leave: [], supported: true };
      const operationId = nextId(state, "closeguard");
      const guard: StubCloseGuard = {
        operationId, label, groupId: group.id, kind, revision: state.revision, createdAt: Date.now(),
        tabIds, ...(anchorTabId ? { anchorTabId } : {}), items: stubCloseItems(group, tabIds, frozenDocs),
        docs: frozenDocs, leave: probed.leave, platformLeaveSupported: probed.supported, destructive,
        ...(exitBatchId ? { exitBatchId } : {}),
      };
      stubCloseGuards.set(operationId, guard);
      return result(state, requestId, {
        operationId, kind, target: kind === "window" ? "window" : "close", ownerWindow: label,
        groupId: group.id, revision: state.revision, tabIds, items: guard.items,
        dirty: stubDirtyList(frozenDocs), leave: guard.leave,
        platformLeaveSupported: guard.platformLeaveSupported, destructive,
        ...(exitBatchId ? { exitBatch: true, exitBatchId } : {}),
      });
}
/** Commit a prepared close batch atomically (R02). */
export function stubCloseCommit(state: BrowserStubState, group: BrowserGroup, label: string, action: Extract<BrowserAction, { type: "close.commit" }>, requestId?: string): BrowserApplyResult {
      const operationId = action.operationId.trim();
      const guard = stubCloseGuards.get(operationId);
      if (!guard) throw browserError("STALE_OWNER", false, "close-stale");
      if (guard.label !== label) throw browserError("STALE_OWNER", false, "close-owner");
      if (state.revision !== guard.revision) {
        stubCloseGuards.delete(operationId);
        throw browserError("STALE_OWNER", false, "close-stale");
      }
      const currentIds = group.tabs.map((tab) => tab.id);
      const itemsById = new Map(guard.items.map((item) => [String(item.tabId), item] as const));
      const frozenValid = guard.tabIds.every((id) => {
        const tab = group.tabs.find((item) => item.id === id);
        const frozen = itemsById.get(id) as { kind?: string; navId?: number; local?: { path?: string } } | undefined;
        return Boolean(
          tab && frozen
          && tab.kind === frozen.kind
          && tab.navId === frozen.navId
          && (tab.kind !== "local" || tab.local?.path === frozen.local?.path),
        );
      });
      let structureValid = frozenValid;
      if (structureValid && guard.kind === "others") {
        structureValid = currentIds.length === guard.tabIds.length + 1
          && Boolean(guard.anchorTabId && currentIds.includes(guard.anchorTabId))
          && currentIds.filter((id) => id !== guard.anchorTabId).every((id, index) => id === guard.tabIds[index]);
      } else if (structureValid && guard.kind === "right") {
        const anchorPos = guard.anchorTabId ? currentIds.indexOf(guard.anchorTabId) : -1;
        const suffix = anchorPos >= 0 ? currentIds.slice(anchorPos + 1) : [];
        structureValid = anchorPos >= 0 && suffix.length === guard.tabIds.length && suffix.every((id, index) => id === guard.tabIds[index]);
      } else if (structureValid && (guard.kind === "all" || guard.kind === "window")) {
        structureValid = currentIds.length === guard.tabIds.length && currentIds.every((id, index) => id === guard.tabIds[index]);
      } else if (structureValid && guard.kind === "tab") {
        structureValid = guard.tabIds.length === 1 && currentIds.includes(guard.tabIds[0]);
      }
      if (!structureValid) {
        stubCloseGuards.delete(operationId);
        throw browserError("STALE_OWNER", false, "close-stale");
      }
      const docsByTab = new Map(guard.docs.map((doc) => [doc.tabId, doc] as const));
      const seen = new Set<string>();
      let cancelled = false;
      for (const decision of action.decisions ?? []) {
        const doc = docsByTab.get(decision.tabId);
        if (!doc) throw browserError("POLICY_DENIED", false, "close-decision-target");
        if (seen.has(decision.tabId)) throw browserError("POLICY_DENIED", false, "close-decision-duplicate");
        seen.add(decision.tabId);
        if ((decision.editVersion ?? 0) !== doc.editVersion) {
          stubCloseGuards.delete(operationId);
          throw browserError("STALE_OWNER", false, "close-stale");
        }
        if (decision.decision === "saved") {
          if (!doc.canSave) throw browserError("POLICY_DENIED", false, "close-readonly");
        } else if (decision.decision === "discarded") {
          /* accepted */
        } else if (decision.decision === "cancelled") {
          cancelled = true;
        } else {
          throw browserError("POLICY_DENIED", false, "close-decision");
        }
      }
      if (cancelled) {
        stubCloseGuards.delete(operationId);
        if (guard.exitBatchId) stubExitChildCancel(state, label, guard.exitBatchId);
        return result(state, requestId, { operationId, cancelled: true, blocked: false, mode: "cancelled", closedTabs: [], activeTabId: group.activeTabId, merged: false, closing: false, ...(guard.exitBatchId ? { exitBatch: true } : {}) });
      }
      for (const doc of guard.docs) {
        if (doc.dirty && !seen.has(doc.tabId)) throw browserError("POLICY_DENIED", false, "close-decision-missing");
      }
      if (guard.destructive && guard.platformLeaveSupported && guard.leave.length > 0) {
        const confirmed = new Set(action.confirmedLeave ?? []);
        if (!guard.leave.every((item) => confirmed.has(item.tabId))) {
          return result(state, requestId, {
            operationId, cancelled: false, blocked: true, mode: "leave-required", leave: guard.leave,
            platformLeaveSupported: true, closedTabs: [], activeTabId: group.activeTabId, merged: false, closing: false,
          });
        }
      }
      stubCloseGuards.delete(operationId);
      if (guard.exitBatchId) {
        const approved = stubExitChildApprove(state, label, guard.exitBatchId, action.decisions ?? []);
        return approved ?? result(state, requestId, { operationId, cancelled: true, blocked: false, mode: "cancelled", closedTabs: [], activeTabId: group.activeTabId, merged: false, closing: false, exitBatch: true });
      }
      if (guard.kind === "window") {
        if (label === "main") {
          return result(state, requestId, { operationId, cancelled: false, blocked: false, mode: "confirmed", closedTabs: [], activeTabId: group.activeTabId, merged: false, closing: false });
        }
        bumpRevision(state);
        mergeStubTabsToMain(state, label, guard.tabIds);
        saveState(state);
        return result(state, requestId, { operationId, cancelled: false, blocked: false, mode: "merge", merged: true, closing: true, closedTabs: [], activeTabId: null });
      }
      const mode: "close" | "closeOthers" | "closeRight" | "closeAll" =
        guard.kind === "tab" ? "close" : guard.kind === "others" ? "closeOthers" : guard.kind === "right" ? "closeRight" : "closeAll";
      const removed = removeStubTabs(state, label, group, guard.tabIds, mode, guard.anchorTabId);
      bumpRevision(state);
      saveState(state);
      emitSnapshot(state, label);
      return result(state, requestId, {
        operationId, cancelled: false, blocked: false, mode: "closed",
        closedTabs: removed.closedTabs, activeTabId: removed.activeTabId, merged: false, closing: false,
      });
}
/** Cancel a prepared close guard (R02). */
export function stubCloseCancel(state: BrowserStubState, label: string, action: Extract<BrowserAction, { type: "close.cancel" }>, requestId?: string): BrowserApplyResult {
      const operationId = action.operationId.trim();
      const guard = stubCloseGuards.get(operationId);
      if (guard && guard.label !== label) throw browserError("STALE_OWNER", false, "close-owner");
      const existed = guard ? stubCloseGuards.delete(operationId) : false;
      if (guard?.exitBatchId) stubExitChildCancel(state, label, guard.exitBatchId);
      return result(state, requestId, { operationId, cancelled: true, already: !existed, closedTabs: [] });
}
/** Resolve transfer docs and freeze a transfer (R05). */
export function stubTransferPrepare(state: BrowserStubState, group: BrowserGroup, label: string, action: Extract<BrowserAction, { type: "transfer.prepare" }>, requestId?: string): BrowserApplyResult {
      if (closeGuardForLabel(label)) throw browserError("STALE_OWNER", false, "close-busy");
      if (transferGuardForLabel(label)) throw browserError("STALE_OWNER", false, "transfer-busy");
      const unique: string[] = [];
      for (const id of action.tabIds) {
        if (!id || unique.includes(id)) throw browserError("UNSUPPORTED", false, "transfer-tabs");
        unique.push(id);
      }
      if (unique.length === 0 || unique.length > 64) throw browserError("UNSUPPORTED", false, "transfer-tabs");
      const sourceTabs = unique.map((id) => group.tabs.find((item) => item.id === id));
      if (sourceTabs.some((tab) => !tab)) throw browserError("NOT_FOUND", false);
      const target = action.target === "detached" ? "detached" : action.target === "main" ? "main" : null;
      if (!target) throw browserError("UNSUPPORTED", false, "transfer-target");
      const tabs = sourceTabs as BrowserTab[];
      const frozenDocs = validateStubDocs(group, unique, action.docs ?? [], true);
      const extras = scenario() as unknown as StubScenarioExtras;
      const requiresReloadConfirm = extras.transferRequiresReload === true && tabs.some((tab) => tab.kind === "web");
      const reloadTabIds = requiresReloadConfirm ? tabs.filter((tab) => tab.kind === "web").map((tab) => tab.id) : [];
      const reloadTabs = tabs.filter((tab) => reloadTabIds.includes(tab.id));
      const probed = requiresReloadConfirm ? scenarioLeave(reloadTabs) : { leave: [], supported: true };
      const items = stubCloseItems(group, unique, frozenDocs);
      const base = {
        target, tabIds: unique, items, dirty: stubDirtyList(frozenDocs),
        requiresReloadConfirm, reloadTabIds, stayTabIds: [] as string[],
        leave: probed.leave, platformLeaveSupported: probed.supported, destructive: requiresReloadConfirm,
      };
      if (requiresReloadConfirm) {
        const transferId = nextId(state, "transfer");
        const guard: StubTransferGuard = {
          transferId, label, target, tabIds: unique, requiresReloadConfirm, reloadTabIds,
          stayTabIds: [], leave: probed.leave, platformLeaveSupported: probed.supported, confirmedLeave: [],
        };
        stubTransferGuards.set(transferId, guard);
        return result(state, requestId, {
          ...base, transferId, operationId: transferId,
          targetWindow: target === "main" ? "main" : "",
          targetGroupId: "",
        });
      }
      const sourceLease = Object.values(state.leases).find((lease) => lease.label === label);
      const sourceGroupId = group.id;
      const sourceLeaseId = sourceLease?.leaseId ?? "";
      const sourceEpoch = sourceLease?.epoch ?? state.epochCounter;
      const performed = performStubTransfer(state, label, group, unique, target);
      emitStubTransferCommitted(
        state, label, performed.transferId, sourceGroupId, sourceLeaseId, sourceEpoch,
        performed.windowLabel, performed.groupId, unique, [],
      );
      const payload = {
        ...base, transferId: performed.transferId, operationId: performed.transferId,
        targetWindow: performed.windowLabel,
        targetGroupId: performed.groupId,
        sourceWindow: label,
        sourceGroupId,
        sourceLeaseId,
        sourceEpoch,
        committed: true,
        movedTabIds: unique,
        stayTabIds: [],
        ...(performed.windowId ? { windowId: performed.windowId } : {}),
      };
      stubTransferTerminals.set(performed.transferId, {
        transferId: performed.transferId,
        status: "committed",
        confirmed: true,
        committed: true,
        sourceWindow: label,
        sourceGroupId,
        sourceLeaseId,
        sourceEpoch,
        movedTabIds: unique,
        stayTabIds: [],
      });
      return result(state, requestId, payload);
}
/** Confirm reload/leave impact and perform a deferred transfer (R05). */
export function stubTransferConfirm(state: BrowserStubState, group: BrowserGroup, label: string, action: Extract<BrowserAction, { type: "transfer.confirm" }>, requestId?: string): BrowserApplyResult {
      const transferId = action.transferId.trim();
      const guard = stubTransferGuards.get(transferId);
      if (!guard) {
        const terminal = stubTransferTerminals.get(transferId);
        if (!terminal) throw browserError("STALE_OWNER", false, "transfer-stale");
        return result(state, requestId, {
          transferId,
          confirmed: terminal.confirmed,
          blocked: false,
          already: true,
          committed: terminal.committed,
          status: terminal.status,
          sourceWindow: terminal.sourceWindow,
          sourceGroupId: terminal.sourceGroupId,
          sourceLeaseId: terminal.sourceLeaseId,
          sourceEpoch: terminal.sourceEpoch,
          movedTabIds: terminal.movedTabIds ?? [],
          stayTabIds: terminal.stayTabIds ?? [],
        });
      }
      if (guard.label !== label) throw browserError("STALE_OWNER", false, "transfer-owner");
      if (guard.platformLeaveSupported && guard.leave.length > 0) {
        const confirmed = new Set([...(guard.confirmedLeave ?? []), ...(action.confirmedLeave ?? [])]);
        if (!guard.leave.every((item) => confirmed.has(item.tabId))) {
          return result(state, requestId, {
            transferId, confirmed: false, blocked: true, leave: guard.leave,
            platformLeaveSupported: true, committed: false,
          });
        }
        guard.confirmedLeave = [...confirmed];
      }
      stubTransferGuards.delete(transferId);
      const sourceLease = Object.values(state.leases).find((lease) => lease.label === label);
      const sourceGroupId = group.id;
      const sourceLeaseId = sourceLease?.leaseId ?? "";
      const sourceEpoch = sourceLease?.epoch ?? state.epochCounter;
      const performed = performStubTransfer(state, label, group, guard.tabIds, guard.target, transferId);
      emitStubTransferCommitted(
        state, label, transferId, sourceGroupId, sourceLeaseId, sourceEpoch,
        performed.windowLabel, performed.groupId, guard.tabIds, [],
      );
      stubTransferTerminals.set(transferId, {
        transferId,
        status: "committed",
        confirmed: true,
        committed: true,
        sourceWindow: label,
        sourceGroupId,
        sourceLeaseId,
        sourceEpoch,
        movedTabIds: guard.tabIds,
        stayTabIds: [],
      });
      return result(state, requestId, {
        transferId,
        confirmed: true,
        blocked: false,
        committed: true,
        sourceWindow: label,
        sourceGroupId,
        sourceLeaseId,
        sourceEpoch,
        movedTabIds: guard.tabIds,
        stayTabIds: [],
      });
}
/** Abort a deferred transfer (R05). */
export function stubTransferAbort(state: BrowserStubState, label: string, action: Extract<BrowserAction, { type: "transfer.abort" }>, requestId?: string): BrowserApplyResult {
      const transferId = action.transferId.trim();
      const guard = stubTransferGuards.get(transferId);
      if (guard && guard.label !== label) throw browserError("STALE_OWNER", false, "transfer-owner");
      if (guard) {
        stubTransferGuards.delete(transferId);
        stubTransferTerminals.set(transferId, {
          transferId,
          status: "rolled_back",
          confirmed: false,
          committed: false,
          sourceWindow: label,
          sourceGroupId: state.groups[label]?.id,
          stayTabIds: guard.tabIds,
        });
      }
      return result(state, requestId, { transferId, aborted: Boolean(guard) });
}
