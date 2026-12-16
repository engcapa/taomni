/**
 * Shared browser close coordinator (review R02/R05).
 *
 * All destructive browser paths use Core's two-phase protocol: `close.prepare`
 * freezes the exact tab set, ownership, revision, local document state and
 * platform leave probes; the shell resolves dirty local HTML documents
 * (save/discard/cancel) and leave confirmation; `close.commit` applies the
 * batch atomically or rejects without mutation (`close.cancel` releases the
 * guard). Transfer preflight lives in `transferCoordinator.ts`.
 */
import { documentPathKey } from "../openFile/pathIdentity";
import { toBrowserError, type BrowserSnapshot, type LocalDocDecision, type LocalDocSnapshot } from "../ipc/browser";
import { pushBrowserNotice, useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import { viewerReleaseTemp } from "../viewer";
import {
  beginOperation,
  endOperation,
  errorDetailOf,
  nextOperationId,
  orderedTabs,
  resetOperationStateForTests,
  sendBrowserAction,
  sendCloseCancel,
  type BrowserCloseKind,
  type BrowserCloseResult,
  type BrowserWindowCloseResult,
  type CoreCloseCommitResult,
  type CoreCloseKind,
  type CoreClosePrepareResult,
  type ExpectedDirty,
  MAX_RESTARTS,
  COMMIT_ATTEMPTS,
} from "./closeProtocol";
import {
  captureReturnFocus,
  closeLeavePrompt,
  closePrompt,
  decisionError,
  requestLeaveConfirmation,
  useBrowserClosePromptStore,
  waitForDecision,
  type BrowserCloseIntent,
  type DirtyBrowserDocument,
} from "./closePromptStore";
import { resetLocalHtmlTabUiState, retainLocalHtmlForTransfer, stashLocalHtmlTransferUiState } from "./localHtmlTransferState";

export type {
  BrowserCloseKind,
  BrowserCloseResult,
  BrowserWindowCloseResult,
  CoreCloseKind,
  CoreLocalItem,
  CoreLeaveItem,
  CoreCloseDirty,
  CoreClosePrepareResult,
  CoreCloseCommitResult,
  BrowserTransferPrepareResult,
  BrowserTransferPreflightResult,
  BrowserTransferConfirmResult,
} from "./closeProtocol";
export type { BrowserCloseIntent, DirtyBrowserDocument, BrowserClosePromptError, BrowserClosePromptState } from "./closePromptStore";
export { submitBrowserCloseDecision, submitBrowserLeaveDecision, useBrowserClosePromptStore, useBrowserLeavePromptStore } from "./closePromptStore";
export { prepareBrowserTransfer, confirmBrowserTransfer } from "./transferCoordinator";

interface CloseContext {
  prepared: CoreClosePrepareResult;
  snapshotTabIds: string[];
  leaseId: string;
  epoch: number;
  groupId: string | null;
}

const PREPARE_ATTEMPTS = 4;

let windowCloseApproved = false;
let windowCloseRetentionRelease: (() => void) | null = null;

function legacyKindOf(coreKind: CoreCloseKind): BrowserCloseKind {
  if (coreKind === "tab") return "close";
  if (coreKind === "others") return "closeOthers";
  if (coreKind === "right") return "closeRight";
  return "closeAll";
}

/** Candidate tab ids to close for a command, in visible tab order. */
export function browserCloseTabIds(
  kind: BrowserCloseKind,
  anchorTabId: string | undefined,
  snapshot: BrowserSnapshot,
): string[] | null {
  const tabs = orderedTabs(snapshot);
  if (kind === "closeAll") return tabs.map((tab) => tab.id);
  if (kind === "close") {
    const tab = tabs.find((item) => item.id === anchorTabId);
    return tab ? [tab.id] : null;
  }
  const index = tabs.findIndex((item) => item.id === anchorTabId);
  if (index < 0) return null;
  if (kind === "closeOthers") return tabs.filter((_, position) => position !== index).map((tab) => tab.id);
  return tabs.slice(index + 1).map((tab) => tab.id);
}

/** Dirty local documents for a tab set (deduped by canonical path). */
export function collectDirtyLocalDocuments(
  tabIds: readonly string[],
  snapshot: BrowserSnapshot | null = useBrowserStore.getState().snapshot,
): DirtyBrowserDocument[] {
  if (!snapshot) return [];
  const wanted = new Set(tabIds);
  const documents = useDocumentStore.getState().documents;
  const seen = new Set<string>();
  const dirty: DirtyBrowserDocument[] = [];
  for (const tab of orderedTabs(snapshot)) {
    if (!wanted.has(tab.id) || tab.kind !== "local") continue;
    const local = tab.local;
    if (!local?.path) continue;
    const key = documentPathKey(local.path);
    if (seen.has(key)) continue;
    const document = documents[key];
    if (!document?.dirty) continue;
    seen.add(key);
    const readOnlyReason = local.readOnlyReason ?? document.readOnlyReason;
    dirty.push({
      tabId: tab.id,
      tabIds: [tab.id],
      path: local.path,
      key,
      name: local.name || local.path,
      editVersion: document.revision,
      readOnly: Boolean(readOnlyReason || document.readOnly),
      canSave: !readOnlyReason && !document.readOnly,
      ...(readOnlyReason ? { readOnlyReason } : {}),
      conflict: Boolean(document.external),
      source: local.source,
    });
  }
  return dirty;
}

/** One shell document snapshot per target local tab (never missing). */
function collectLocalDocSnapshots(tabIds: readonly string[], snapshot: BrowserSnapshot): LocalDocSnapshot[] {
  const wanted = new Set(tabIds);
  const documents = useDocumentStore.getState().documents;
  const docs: LocalDocSnapshot[] = [];
  for (const tab of orderedTabs(snapshot)) {
    if (!wanted.has(tab.id) || tab.kind !== "local" || !tab.local) continue;
    const document = documents[documentPathKey(tab.local.path)];
    docs.push({
      tabId: tab.id,
      path: tab.local.path,
      editVersion: document?.revision ?? 0,
      dirty: Boolean(document?.dirty),
      readOnly: Boolean(tab.local.readOnlyReason),
      decision: "none",
    });
  }
  return docs;
}

function currentDirtyFor(prepared: CoreClosePrepareResult): ExpectedDirty[] {
  const documents = useDocumentStore.getState().documents;
  const result: ExpectedDirty[] = [];
  for (const item of prepared.items) {
    if (!item.local) continue;
    const key = documentPathKey(item.local.path);
    const document = documents[key];
    if (!document?.dirty) continue;
    result.push({ tabId: item.tabId, key, editVersion: document.revision, conflict: Boolean(document.external) });
  }
  return result;
}

function expectedDirtyFor(entries: readonly DirtyBrowserDocument[], index: number, prepared: CoreClosePrepareResult): ExpectedDirty[] {
  const remaining = entries.slice(index);
  const byTab = new Map<string, ExpectedDirty>();
  for (const entry of remaining) {
    for (const tabId of entry.tabIds) {
      byTab.set(tabId, { tabId, key: entry.key, editVersion: entry.editVersion, conflict: entry.conflict });
    }
  }
  return prepared.dirty
    .map((dirty) => byTab.get(dirty.tabId))
    .filter((entry): entry is ExpectedDirty => Boolean(entry));
}

function sameDirty(current: readonly ExpectedDirty[], expected: readonly ExpectedDirty[]): boolean {
  if (current.length !== expected.length) return false;
  return current.every((entry, index) => {
    const other = expected[index];
    return entry.tabId === other.tabId
      && entry.key === other.key
      && entry.editVersion === other.editVersion
      && entry.conflict === other.conflict;
  });
}

function validatePreparedClose(
  ctx: CloseContext,
  entries: readonly DirtyBrowserDocument[],
  index: number,
): "ok" | "changed" | "unavailable" {
  const state = useBrowserStore.getState();
  if (
    state.status !== "ready"
    || !state.snapshot
    || state.leaseId !== ctx.leaseId
    || state.epoch !== ctx.epoch
    || (state.groupId ?? null) !== (ctx.groupId ?? null)
  ) {
    return "unavailable";
  }
  if (state.revision !== ctx.prepared.revision) return "changed";
  const snapshot = state.snapshot;
  const currentIds = orderedTabs(snapshot).map((tab) => tab.id);
  if (currentIds.length !== ctx.snapshotTabIds.length || currentIds.some((id, i) => id !== ctx.snapshotTabIds[i])) {
    return "changed";
  }
  const byId = new Map(snapshot.group.tabs.map((tab) => [tab.id, tab] as const));
  for (const item of ctx.prepared.items) {
    const tab = byId.get(item.tabId);
    if (!tab || tab.kind !== item.kind || tab.navId !== item.navId) return "changed";
    if (item.local && (tab.kind !== "local" || !tab.local || tab.local.path !== item.local.path)) return "changed";
  }
  return sameDirty(currentDirtyFor(ctx.prepared), expectedDirtyFor(entries, index, ctx.prepared)) ? "ok" : "changed";
}

function buildPromptEntries(prepared: CoreClosePrepareResult): DirtyBrowserDocument[] {
  const items = new Map(prepared.items.map((item) => [item.tabId, item] as const));
  const documents = useDocumentStore.getState().documents;
  const groups = new Map<string, DirtyBrowserDocument>();
  for (const dirty of prepared.dirty) {
    const item = items.get(dirty.tabId);
    const key = documentPathKey(dirty.path);
    const existing = groups.get(key);
    if (existing) {
      if (!existing.tabIds.includes(dirty.tabId)) existing.tabIds.push(dirty.tabId);
      existing.canSave = existing.canSave && dirty.canSave;
      existing.readOnly = existing.readOnly || !dirty.canSave;
      continue;
    }
    const document = documents[key];
    const readOnlyReason = item?.local?.readOnlyReason ?? document?.readOnlyReason ?? undefined;
    groups.set(key, {
      tabId: dirty.tabId,
      tabIds: [dirty.tabId],
      path: dirty.path,
      key,
      name: item?.local?.name || dirty.path.split("/").pop() || dirty.path,
      editVersion: dirty.editVersion ?? 0,
      readOnly: !dirty.canSave,
      canSave: dirty.canSave,
      ...(readOnlyReason ? { readOnlyReason } : {}),
      conflict: Boolean(document?.external),
      source: item?.local?.source ?? "local",
    });
  }
  return [...groups.values()];
}

async function resolveCloseLeave(
  ctx: CloseContext,
  coreKind: CoreCloseKind,
  intent: BrowserCloseIntent,
): Promise<{ ok: true; confirmedLeave: string[] } | { ok: false }> {
  const prepared = ctx.prepared;
  const leave = prepared.leave ?? [];
  const batch = coreKind === "others" || coreKind === "right" || coreKind === "all" || coreKind === "window";
  const generic = leave.length === 0
    && Boolean(prepared.destructive)
    && !prepared.platformLeaveSupported
    && batch
    && prepared.items.some((item) => item.kind === "web");
  if (leave.length === 0 && !generic) return { ok: true, confirmedLeave: [] };
  const confirmed = await requestLeaveConfirmation({
    intent,
    leave,
    platformLeaveSupported: prepared.platformLeaveSupported,
    generic,
    reloadCount: 0,
  });
  if (!confirmed) return { ok: false };
  return { ok: true, confirmedLeave: leave.map((item) => item.tabId) };
}

async function confirmCommitLeave(
  prepared: CoreClosePrepareResult,
  commit: CoreCloseCommitResult,
  intent: BrowserCloseIntent,
  alreadyConfirmed: readonly string[],
): Promise<{ ok: true; confirmedLeave: string[] } | { ok: false }> {
  const leave = commit.leave ?? [];
  const supported = commit.platformLeaveSupported ?? prepared.platformLeaveSupported;
  const confirmed = await requestLeaveConfirmation({
    intent,
    leave,
    platformLeaveSupported: supported,
    generic: leave.length === 0 && !supported,
    reloadCount: 0,
  });
  if (!confirmed) return { ok: false };
  return {
    ok: true,
    confirmedLeave: [...new Set([...alreadyConfirmed, ...leave.map((item) => item.tabId)])],
  };
}

interface DocDecisionOutcome {
  status: "decided" | "cancelled" | "changed" | "unavailable";
  decisions: LocalDocDecision[];
}

async function runPreparedDocDecisions(
  ctx: CloseContext,
  entries: DirtyBrowserDocument[],
  operationId: number,
  intent: BrowserCloseIntent,
): Promise<DocDecisionOutcome> {
  const decisions: LocalDocDecision[] = [];
  if (entries.length === 0) return { status: "decided", decisions };
  for (let index = 0; index < entries.length; index += 1) {
    const entry = entries[index];
    useBrowserClosePromptStore.setState({
      active: true,
      operationId,
      intent,
      entries,
      index,
      pending: null,
      error: null,
      returnFocus: captureReturnFocus(),
    });
    let decided = false;
    while (!decided) {
      const decision = await waitForDecision();
      const check = validatePreparedClose(ctx, entries, index);
      if (check !== "ok") {
        closePrompt();
        return { status: check, decisions };
      }
      if (decision === "cancel") {
        closePrompt();
        return { status: "cancelled", decisions };
      }
      const current = useDocumentStore.getState().documents[entry.key];
      if (!current || !current.dirty || current.revision !== entry.editVersion) {
        closePrompt();
        return { status: "changed", decisions };
      }
      if (decision === "save") {
        if (!entry.canSave || current.readOnly) {
          useBrowserClosePromptStore.setState({ pending: null, error: { kind: "readOnly" } });
          continue;
        }
        useBrowserClosePromptStore.setState({ pending: "save", error: null });
        try {
          await useDocumentStore.getState().save(current.path);
        } catch (error) {
          useBrowserClosePromptStore.setState({ pending: null, error: decisionError(current.path, error) });
          continue;
        }
      } else {
        useBrowserClosePromptStore.setState({ pending: "discard", error: null });
        try {
          await useDocumentStore.getState().discard(current.path);
        } catch (error) {
          useBrowserClosePromptStore.setState({ pending: null, error: decisionError(current.path, error) });
          continue;
        }
      }
      const after = useDocumentStore.getState().documents[entry.key];
      if (!after || after.dirty) {
        closePrompt();
        return { status: "changed", decisions };
      }
      for (const tabId of entry.tabIds) {
        decisions.push({ tabId, editVersion: entry.editVersion, decision: decision === "save" ? "saved" : "discarded" });
      }
      decided = true;
    }
    const remainingCheck = validatePreparedClose(ctx, entries, index + 1);
    if (remainingCheck !== "ok") {
      closePrompt();
      return { status: remainingCheck, decisions };
    }
  }
  closePrompt();
  return { status: "decided", decisions };
}

interface LocalTabResource {
  tabId: string;
  path: string;
  key: string;
  temporary: boolean;
  readOnly: boolean;
}

function collectLocalResources(prepared: CoreClosePrepareResult): LocalTabResource[] {
  const resources: LocalTabResource[] = [];
  for (const item of prepared.items) {
    if (!item.local) continue;
    const temporary = item.local.source === "remote-temp" || item.local.source === "mail-attachment";
    resources.push({
      tabId: item.tabId,
      path: item.local.path,
      key: documentPathKey(item.local.path),
      temporary,
      readOnly: Boolean(item.local.readOnlyReason),
    });
  }
  return resources;
}

/**
 * Release resources for closed background local tabs. The active tab's pane
 * unmounts through LocalHtmlPane cleanup; background tabs are never rendered
 * at close time, so the coordinator releases them once no other tab still owns
 * the same canonical path.
 */
function releaseClosedLocalResources(
  resources: readonly LocalTabResource[],
  remainingKeys: ReadonlySet<string>,
  activeTabId: string | null,
): void {
  const store = useDocumentStore.getState();
  for (const resource of resources) {
    if (resource.tabId === activeTabId || remainingKeys.has(resource.key)) continue;
    resetLocalHtmlTabUiState(resource.tabId);
    if (store.documents[resource.key]) {
      store.release(resource.path);
    } else if (resource.temporary) {
      void viewerReleaseTemp(resource.path).catch(() => undefined);
    }
  }
}

function remainingLocalKeys(closedIds: ReadonlySet<string>, snapshot: BrowserSnapshot): Set<string> {
  const keys = new Set<string>();
  for (const tab of orderedTabs(snapshot)) {
    if (closedIds.has(tab.id) || tab.kind !== "local" || !tab.local?.path) continue;
    keys.add(documentPathKey(tab.local.path));
  }
  return keys;
}

interface RunCloseOptions {
  tabId?: string;
  intent: BrowserCloseIntent;
  /** Called right before close.commit; returns disarm cleanup on failure. */
  armCommit?: (prepared: CoreClosePrepareResult) => () => void;
}

type CloseRunOutcome =
  | { status: "done"; prepared: CoreClosePrepareResult; commit: CoreCloseCommitResult; tabIds: string[] }
  | { status: "cancelled" | "busy" | "unavailable" | "changed" | "noop" }
  | { status: "failed"; keepApproval?: boolean };

async function runCloseFlow(coreKind: CoreCloseKind, options: RunCloseOptions): Promise<CloseRunOutcome> {
  const legacyKind = legacyKindOf(coreKind);
  let lastError: unknown = null;
  for (let attempt = 0; attempt < MAX_RESTARTS; attempt += 1) {
    let prepared: CoreClosePrepareResult | null = null;
    let ctx: CloseContext | null = null;
    for (let prepareAttempt = 0; prepareAttempt < PREPARE_ATTEMPTS; prepareAttempt += 1) {
      const state = useBrowserStore.getState();
      if (state.status !== "ready" || !state.snapshot || !state.leaseId) return { status: "unavailable" };
      let targetIds: string[] | null;
      if (coreKind === "window") {
        targetIds = orderedTabs(state.snapshot).map((tab) => tab.id);
      } else {
        targetIds = browserCloseTabIds(legacyKind, options.tabId, state.snapshot);
        if (!targetIds) return { status: "unavailable" };
        if (targetIds.length === 0) return { status: "noop" };
      }
      const docs = collectLocalDocSnapshots(targetIds, state.snapshot);
      try {
        const result = await sendBrowserAction(
          { type: "close.prepare", kind: coreKind, ...(options.tabId ? { tabId: options.tabId } : {}), docs },
          { baseRevision: state.revision },
        );
        if (!result.accepted) {
          await useBrowserStore.getState().refreshBrowserSnapshot();
          continue;
        }
        const candidate = result.result as CoreClosePrepareResult | undefined;
        if (!candidate?.operationId || !Array.isArray(candidate.tabIds)) {
          if (candidate?.operationId) await sendCloseCancel(candidate.operationId);
          lastError = { code: "UNAVAILABLE", retryable: true, detailId: "close-prepare-result" };
          break;
        }
        prepared = candidate;
        ctx = {
          prepared,
          snapshotTabIds: orderedTabs(state.snapshot).map((tab) => tab.id),
          leaseId: state.leaseId,
          epoch: state.epoch,
          groupId: state.groupId,
        };
        break;
      } catch (error) {
        lastError = error;
        const browserError = toBrowserError(error);
        const detail = errorDetailOf(error);
        if (browserError.code === "STALE_OWNER" && (detail.includes("close-busy") || detail.includes("transfer-busy"))) {
          return { status: "busy" };
        }
        await useBrowserStore.getState().refreshBrowserSnapshot();
      }
    }
    if (!prepared || !ctx) {
      const browserError = lastError ? toBrowserError(lastError) : null;
      if (browserError && browserError.code === "POLICY_DENIED") {
        pushBrowserNotice({ code: "action-failed" });
        return { status: "failed" };
      }
      return { status: "changed" };
    }
    if (prepared.tabIds.length === 0 && coreKind !== "window") {
      await sendCloseCancel(prepared.operationId);
      return { status: "noop" };
    }
    const leave = await resolveCloseLeave(ctx, coreKind, options.intent);
    if (!leave.ok) {
      await sendCloseCancel(prepared.operationId);
      return { status: "cancelled" };
    }
    const entries = buildPromptEntries(prepared);
    const promptOperationId = nextOperationId();
    const docOutcome = await runPreparedDocDecisions(ctx, entries, promptOperationId, options.intent);
    if (docOutcome.status !== "decided") {
      await sendCloseCancel(prepared.operationId);
      if (docOutcome.status === "cancelled") return { status: "cancelled" };
      if (docOutcome.status === "unavailable") return { status: "unavailable" };
      continue;
    }
    if (validatePreparedClose(ctx, entries, entries.length) !== "ok") {
      await sendCloseCancel(prepared.operationId);
      continue;
    }
    const preCommitSnapshot = useBrowserStore.getState().snapshot;
    const preCommitActiveTabId = preCommitSnapshot?.group.activeTabId ?? null;
    const closingLocal = collectLocalResources(prepared);
    const preCommitRemaining = new Set<string>();
    if (preCommitSnapshot) {
      for (const key of remainingLocalKeys(new Set(prepared.tabIds), preCommitSnapshot)) preCommitRemaining.add(key);
    }
    let confirmedLeave = leave.confirmedLeave;
    let armed = false;
    let disarm: (() => void) | null = null;
    let committed = false;
    let resultCommit: CoreCloseCommitResult | null = null;
    for (let commitAttempt = 0; commitAttempt < COMMIT_ATTEMPTS; commitAttempt += 1) {
      const commitState = useBrowserStore.getState();
      const snapshot = commitState.snapshot;
      if (!snapshot || commitState.status !== "ready") {
        if (armed) { disarm?.(); armed = false; }
        await sendCloseCancel(prepared.operationId);
        return { status: "unavailable" };
      }
      if (!armed && options.armCommit) {
        disarm = options.armCommit(prepared);
        armed = true;
      }
      try {
        const result = await sendBrowserAction(
          { type: "close.commit", operationId: prepared.operationId, decisions: docOutcome.decisions, confirmedLeave },
          { baseRevision: commitState.revision },
        );
        if (!result.accepted) {
          if (armed) { disarm?.(); armed = false; }
          await sendCloseCancel(prepared.operationId);
          await useBrowserStore.getState().refreshBrowserSnapshot();
          break;
        }
        const commit = result.result as CoreCloseCommitResult | undefined;
        if (!commit) {
          if (armed) { disarm?.(); armed = false; }
          await sendCloseCancel(prepared.operationId);
          return { status: "failed" };
        }
        if (commit.cancelled || commit.mode === "cancelled") {
          if (armed) { disarm?.(); armed = false; }
          return { status: "cancelled" };
        }
        if (commit.blocked || commit.mode === "leave-required") {
          if (armed) { disarm?.(); armed = false; }
          const nextLeave = await confirmCommitLeave(prepared, commit, options.intent, confirmedLeave);
          if (!nextLeave.ok) {
            await sendCloseCancel(prepared.operationId);
            return { status: "cancelled" };
          }
          confirmedLeave = nextLeave.confirmedLeave;
          continue;
        }
        resultCommit = commit;
        committed = true;
        break;
      } catch (error) {
        const browserError = toBrowserError(error);
        const detail = errorDetailOf(error);
        if (browserError.code === "STALE_OWNER" && detail.includes("close-stale")) {
          if (armed) { disarm?.(); armed = false; }
          await sendCloseCancel(prepared.operationId);
          await useBrowserStore.getState().refreshBrowserSnapshot();
          break;
        }
        if (browserError.code === "STALE_OWNER" || browserError.code === "POLICY_DENIED") {
          if (armed) { disarm?.(); armed = false; }
          await sendCloseCancel(prepared.operationId);
          pushBrowserNotice({ code: "action-failed" });
          return { status: "failed" };
        }
        // A detached window commit can tear down the renderer during the IPC
        // flush; keep the approval armed so rollback/close handling stays
        // consistent and let the caller observe the rejection.
        if (armed) return { status: "failed", keepApproval: true };
        await sendCloseCancel(prepared.operationId);
        pushBrowserNotice({ code: "action-failed" });
        return { status: "failed" };
      }
    }
    if (!committed || !resultCommit) {
      if (armed) { disarm?.(); armed = false; }
      continue;
    }
    const closedIds = new Set(resultCommit.closedTabs ?? []);
    if (resultCommit.mode === "closed" || coreKind !== "window") {
      const resources = closedIds.size === 0 ? closingLocal : closingLocal.filter((resource) => closedIds.has(resource.tabId));
      releaseClosedLocalResources(resources, preCommitRemaining, preCommitActiveTabId);
    }
    return { status: "done", prepared, commit: resultCommit, tabIds: prepared.tabIds };
  }
  return { status: "changed" };
}

/** Shared close coordinator entry point (tab strip, menu, keyboard commands). */
export async function requestBrowserClose(
  kind: BrowserCloseKind,
  options: { tabId?: string; source?: string } = {},
): Promise<BrowserCloseResult> {
  if (!beginOperation("close")) {
    return { handled: true, closed: false, requestedTabIds: [], reason: "busy" };
  }
  const coreKind: CoreCloseKind = kind === "close" ? "tab" : kind === "closeOthers" ? "others" : kind === "closeRight" ? "right" : "all";
  try {
    const outcome = await runCloseFlow(coreKind, { tabId: options.tabId, intent: "close" });
    if (outcome.status === "done") {
      const mode = outcome.commit.mode;
      return {
        handled: true,
        closed: true,
        requestedTabIds: outcome.tabIds,
        reason: "done",
        mode: mode === "closed" || mode === "merge" || mode === "confirmed" ? mode : undefined,
      };
    }
    return {
      handled: outcome.status !== "unavailable",
      closed: false,
      requestedTabIds: [],
      reason: outcome.status,
    };
  } catch {
    closePrompt();
    closeLeavePrompt();
    return { handled: true, closed: false, requestedTabIds: [], reason: "failed" };
  } finally {
    closePrompt();
    closeLeavePrompt();
    endOperation();
  }
}

/** True while a detached window close preflight/merge has been approved. */
export function isBrowserWindowCloseApproved(): boolean {
  return windowCloseApproved;
}

/** Roll back a pending window-close approval (merge rolled back). */
export function resetBrowserWindowCloseApproval(): void {
  windowCloseApproved = false;
  windowCloseRetentionRelease?.();
  windowCloseRetentionRelease = null;
}

/** Detached window system close: Core holds the close and waits for preflight. */
export async function requestBrowserWindowClose(): Promise<BrowserWindowCloseResult> {
  if (!beginOperation("close")) return { approved: false, reason: "busy" };
  try {
    const outcome = await runCloseFlow("window", {
      intent: "close",
      armCommit: (prepared) => {
        const release = retainLocalTabsForWindowMerge(prepared);
        windowCloseRetentionRelease = release;
        windowCloseApproved = true;
        return () => {
          windowCloseApproved = false;
          windowCloseRetentionRelease?.();
          windowCloseRetentionRelease = null;
        };
      },
    });
    if (outcome.status === "done") {
      const mode = outcome.commit.mode;
      // On non-live platforms a POST/unknown page may stay in the source
      // window after the rest merged: the window stays open and a later close
      // must run preflight again.
      const stayTabsRemain = mode === "merge" && outcome.commit.merged === true && outcome.commit.closing === false;
      const approved = !stayTabsRemain && (mode === "merge" || mode === "closed" || mode === "confirmed");
      if (!approved) resetBrowserWindowCloseApproval();
      return { approved, reason: "done", mode: approved ? mode : undefined };
    }
    if (outcome.status === "failed" && outcome.keepApproval) {
      return { approved: windowCloseApproved, reason: "failed" };
    }
    resetBrowserWindowCloseApproval();
    return { approved: false, reason: outcome.status };
  } catch {
    closePrompt();
    closeLeavePrompt();
    // Keep an armed approval: the renderer may be tearing down mid-commit.
    if (!windowCloseApproved) resetBrowserWindowCloseApproval();
    return { approved: windowCloseApproved, reason: "failed" };
  } finally {
    closePrompt();
    closeLeavePrompt();
    endOperation();
  }
}

function retainLocalTabsForWindowMerge(prepared: CoreClosePrepareResult | null): () => void {
  if (!prepared) return () => undefined;
  const localTabs = prepared.items
    .filter((item) => item.local)
    .map((item) => ({ id: item.tabId, path: item.local!.path }));
  const release = retainLocalHtmlForTransfer(localTabs);
  stashLocalHtmlTransferUiState(localTabs.map((tab) => tab.id));
  return release;
}

/** Main-window exit guard: Core-confirmed window close without mutation. */
export async function guardBrowserCloseBeforeExit(): Promise<boolean> {
  if (!beginOperation("exit")) return false;
  try {
    const state = useBrowserStore.getState();
    if (state.status !== "ready" || !state.snapshot) return true;
    const outcome = await runCloseFlow("window", { intent: "exit" });
    return outcome.status === "done";
  } catch {
    closePrompt();
    closeLeavePrompt();
    return false;
  } finally {
    closePrompt();
    closeLeavePrompt();
    endOperation();
  }
}

/** Test hook: drop prompt/operation state between cases. */
export function resetBrowserCloseCoordinatorForTests(): void {
  resetOperationStateForTests();
  windowCloseApproved = false;
  windowCloseRetentionRelease = null;
  closePrompt();
  closeLeavePrompt();
}
