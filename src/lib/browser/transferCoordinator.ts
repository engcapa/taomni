/**
 * R05 transfer preflight and reload/leave confirmation coordinator.
 *
 * Dirty local HTML documents are resolved (save/discard/cancel) before Core's
 * `transfer.prepare`, whose shell document snapshots cover every target local
 * tab. Non-live moves confirm reload/leave impact through `transfer.confirm`.
 */
import { documentPathKey } from "../openFile/pathIdentity";
import type { BrowserApplyResult, LocalDocSnapshot } from "../ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import {
  beginOperation,
  endOperation,
  nextOperationId,
  orderedTabs,
  sendBrowserAction,
  type BrowserTransferConfirmResult,
  type BrowserTransferPreflightResult,
  type BrowserTransferPrepareResult,
  type CoreLocalItem,
  type CoreTransferConfirmResult,
  type ExpectedDirty,
  COMMIT_ATTEMPTS,
  MAX_RESTARTS,
} from "./closeProtocol";
import {
  captureReturnFocus,
  closePrompt,
  decisionError,
  requestLeaveConfirmation,
  useBrowserClosePromptStore,
  waitForDecision,
  type DirtyBrowserDocument,
} from "./closePromptStore";
import {
  cancelDiscardSettlement,
  makeDiscardIntent,
  watchDiscardSettlement,
  type DiscardIntent,
} from "./closeDiscard";

interface TransferContext {
  tabIds: string[];
  items: CoreLocalItem[];
  leaseId: string;
  epoch: number;
  groupId: string | null;
}

function buildTransferDocs(
  ctx: TransferContext,
  resolved: ReadonlyMap<string, { decision: "saved" | "discarded"; editVersion: number }>,
): LocalDocSnapshot[] {
  const documents = useDocumentStore.getState().documents;
  const docs: LocalDocSnapshot[] = [];
  for (const item of ctx.items) {
    if (!item.local) continue;
    const key = documentPathKey(item.local.path);
    const document = documents[key];
    const resolvedEntry = resolved.get(item.tabId);
    docs.push({
      tabId: item.tabId,
      path: item.local.path,
      editVersion: resolvedEntry ? resolvedEntry.editVersion : (document?.revision ?? 0),
      dirty: resolvedEntry ? true : Boolean(document?.dirty),
      readOnly: Boolean(item.local.readOnlyReason),
      decision: resolvedEntry ? resolvedEntry.decision : "none",
    });
  }
  return docs;
}

function transferPromptEntries(items: CoreLocalItem[]): DirtyBrowserDocument[] {
  const documents = useDocumentStore.getState().documents;
  const groups = new Map<string, DirtyBrowserDocument>();
  for (const item of items) {
    if (!item.local) continue;
    const key = documentPathKey(item.local.path);
    const document = documents[key];
    if (!document?.dirty) continue;
    const existing = groups.get(key);
    if (existing) {
      if (!existing.tabIds.includes(item.tabId)) existing.tabIds.push(item.tabId);
      continue;
    }
    const readOnlyReason = item.local.readOnlyReason ?? document.readOnlyReason ?? undefined;
    groups.set(key, {
      tabId: item.tabId,
      tabIds: [item.tabId],
      path: item.local.path,
      key,
      name: item.local.name || item.local.path.split("/").pop() || item.local.path,
      editVersion: document.revision,
      readOnly: Boolean(readOnlyReason || document.readOnly),
      canSave: !readOnlyReason && !document.readOnly,
      ...(readOnlyReason ? { readOnlyReason } : {}),
      conflict: Boolean(document.external),
      source: item.local.source,
    });
  }
  return [...groups.values()];
}

function buildTransferContext(selectedIds: readonly string[]): { ctx: TransferContext; entries: DirtyBrowserDocument[] } | null {
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.snapshot || !state.leaseId) return null;
  const snapshot = state.snapshot;
  const wanted = new Set(selectedIds);
  const tabs = orderedTabs(snapshot).filter((tab) => wanted.has(tab.id));
  if (tabs.length !== wanted.size || tabs.length !== selectedIds.length) return null;
  const items: CoreLocalItem[] = tabs.map((tab, index) => ({
    tabId: tab.id,
    kind: tab.kind,
    title: tab.title,
    pinned: tab.pinned,
    order: index,
    navId: tab.navId,
    phase: tab.phase,
    ...(tab.local ? { local: {
      path: tab.local.path,
      name: tab.local.name,
      ...(tab.local.readOnlyReason ? { readOnlyReason: tab.local.readOnlyReason } : {}),
      documentGeneration: tab.local.documentGeneration,
      needsOpen: tab.local.needsOpen,
      source: tab.local.source,
      allowNetwork: tab.local.allowNetwork,
      hasPreview: Boolean(tab.local.preview),
    } } : {}),
  }));
  const ctx: TransferContext = {
    tabIds: tabs.map((tab) => tab.id),
    items,
    leaseId: state.leaseId,
    epoch: state.epoch,
    groupId: state.groupId,
  };
  return { ctx, entries: transferPromptEntries(items) };
}

function validateTransfer(
  ctx: TransferContext,
  entries: readonly DirtyBrowserDocument[],
  index: number,
  pendingDiscards: ReadonlyMap<string, number> = new Map(),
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
  const snapshot = state.snapshot;
  const wanted = new Set(ctx.tabIds);
  const currentIds = orderedTabs(snapshot).filter((tab) => wanted.has(tab.id)).map((tab) => tab.id);
  if (currentIds.length !== ctx.tabIds.length || currentIds.some((id, i) => id !== ctx.tabIds[i])) return "changed";
  const byId = new Map(snapshot.group.tabs.map((tab) => [tab.id, tab] as const));
  for (const item of ctx.items) {
    const tab = byId.get(item.tabId);
    if (!tab || tab.kind !== item.kind) return "changed";
    if (item.local && (!tab.local || tab.local.path !== item.local.path)) return "changed";
  }
  const documents = useDocumentStore.getState().documents;
  const remaining = entries.slice(index);
  const expectedByTab = new Map<string, ExpectedDirty>();
  for (const entry of remaining) {
    for (const tabId of entry.tabIds) {
      expectedByTab.set(tabId, { tabId, key: entry.key, editVersion: entry.editVersion, conflict: entry.conflict });
    }
  }
  const expected: ExpectedDirty[] = [];
  for (const item of ctx.items) {
    if (!item.local) continue;
    const key = documentPathKey(item.local.path);
    const document = documents[key];
    if (!document?.dirty) continue;
    // Deferred discard intent at the same frozen version counts as resolved;
    // any newer edit drops the exemption and invalidates the transfer.
    if (pendingDiscards.get(key) === document.revision) continue;
    const expectedEntry = expectedByTab.get(item.tabId);
    if (!expectedEntry) return "changed";
    expected.push({ tabId: item.tabId, key, editVersion: document.revision, conflict: Boolean(document.external) });
    if (document.revision !== expectedEntry.editVersion || Boolean(document.external) !== expectedEntry.conflict) return "changed";
  }
  return expected.every((entry) => expectedByTab.has(entry.tabId)) && expected.length === expectedByTab.size ? "ok" : "changed";
}

function transferWatchKey(tabIds: readonly string[]): string {
  return `transfer:${[...tabIds].sort().join(",")}`;
}

export async function prepareBrowserTransfer(
  tabIds: readonly string[],
  _target: "detached" | "main",
): Promise<BrowserTransferPreflightResult> {
  const empty: BrowserTransferPreflightResult = { ok: false, reason: "failed", tabIds: [], baseRevision: 0, leaseId: null, epoch: 0, docs: [] };
  if (!beginOperation("transfer")) return { ...empty, reason: "busy" };
  if (tabIds.length === 0) { endOperation(); return { ...empty, reason: "unavailable" }; }
  try {
    for (let attempt = 0; attempt < MAX_RESTARTS; attempt += 1) {
      const built = buildTransferContext(tabIds);
      if (!built) return { ...empty, reason: "unavailable" };
      const { ctx } = built;
      const resolved = new Map<string, { decision: "saved" | "discarded"; editVersion: number }>();
      let entries = built.entries;
      let index = 0;
      let restart = false;
      const discardIntents: DiscardIntent[] = [];
      const pendingDiscards = () => new Map(discardIntents.map((item) => [item.key, item.editVersion] as const));
      while (index < entries.length) {
        const entry = entries[index];
        const operationId = nextOperationId();
        useBrowserClosePromptStore.setState({
          active: true,
          operationId,
          intent: "transfer",
          entries,
          index,
          pending: null,
          error: null,
          returnFocus: captureReturnFocus(),
        });
        let decided = false;
        while (!decided) {
          const decision = await waitForDecision();
          const pending = pendingDiscards();
          const check = validateTransfer(ctx, entries, index, pending);
          if (check !== "ok") {
            closePrompt();
            if (check === "unavailable") return { ...empty, reason: "unavailable" };
            restart = true;
            break;
          }
          if (decision === "cancel") {
            closePrompt();
            return { ...empty, tabIds: [...ctx.tabIds], reason: "cancelled" };
          }
          const current = useDocumentStore.getState().documents[entry.key];
          if (!current || !current.dirty || current.revision !== entry.editVersion) {
            closePrompt();
            restart = true;
            break;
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
            const after = useDocumentStore.getState().documents[entry.key];
            if (!after || after.dirty) {
              closePrompt();
              restart = true;
              break;
            }
            for (const tabId of entry.tabIds) resolved.set(tabId, { decision: "saved", editVersion: entry.editVersion });
          } else {
            // Deferred: keep the draft (and disk recovery copy) intact until
            // Core proves the transfer actually moved the tabs.
            useBrowserClosePromptStore.setState({ pending: null, error: null });
            discardIntents.push(makeDiscardIntent({
              path: current.path,
              editVersion: entry.editVersion,
              tabIds: entry.tabIds,
              operationId,
              intent: "transfer",
            }));
            for (const tabId of entry.tabIds) resolved.set(tabId, { decision: "discarded", editVersion: entry.editVersion });
          }
          decided = true;
        }
        if (restart) break;
        index += 1;
        const afterCheck = validateTransfer(ctx, entries, index, pendingDiscards());
        if (afterCheck !== "ok") {
          closePrompt();
          if (afterCheck === "unavailable") return { ...empty, reason: "unavailable" };
          restart = true;
          break;
        }
      }
      closePrompt();
      if (restart) continue;
      if (validateTransfer(ctx, entries, entries.length, pendingDiscards()) !== "ok") continue;
      const finalState = useBrowserStore.getState();
      if (finalState.status !== "ready" || !finalState.leaseId) return { ...empty, reason: "unavailable" };
      // A transfer is only successful once the moved tabs actually leave this
      // window's snapshot; rollback/abort/timeout times out without releasing.
      if (discardIntents.length > 0) {
        watchDiscardSettlement(transferWatchKey(ctx.tabIds), { tabIds: ctx.tabIds, intents: discardIntents });
      }
      return {
        ok: true,
        reason: "ready",
        tabIds: ctx.tabIds,
        baseRevision: finalState.revision,
        leaseId: finalState.leaseId,
        epoch: finalState.epoch,
        docs: buildTransferDocs(ctx, resolved),
      };
    }
    return { ...empty, tabIds: [...tabIds], reason: "changed" };
  } catch {
    closePrompt();
    return { ...empty, tabIds: [...tabIds], reason: "failed" };
  } finally {
    closePrompt();
    endOperation();
  }
}

async function confirmTransferBlocked(
  transferId: string,
  confirmedLeave: readonly string[],
): Promise<{ ok: true; confirmedLeave: string[] } | { ok: false; reason: "cancelled" | "failed" }> {
  let confirmed = [...confirmedLeave];
  for (let attempt = 0; attempt < COMMIT_ATTEMPTS; attempt += 1) {
    const state = useBrowserStore.getState();
    if (state.status !== "ready" || !state.leaseId) return { ok: false, reason: "failed" };
    let result: BrowserApplyResult;
    try {
      result = await sendBrowserAction({ type: "transfer.confirm", transferId, confirmedLeave: confirmed }, { baseRevision: state.revision });
    } catch {
      return { ok: false, reason: "failed" };
    }
    if (!result.accepted) return { ok: false, reason: "failed" };
    const payload = result.result as CoreTransferConfirmResult | undefined;
    if (!payload) return { ok: false, reason: "failed" };
    if (payload.blocked) {
      const leave = payload.leave ?? [];
      const supported = payload.platformLeaveSupported ?? true;
      const ok = await requestLeaveConfirmation({
        intent: "transfer",
        leave,
        platformLeaveSupported: supported,
        generic: payload.leaveState === "unknown" || (payload.leaveState === undefined && leave.length === 0 && !supported),
        reloadCount: 0,
      });
      if (!ok) {
        try { await sendBrowserAction({ type: "transfer.abort", transferId }, { baseRevision: useBrowserStore.getState().revision }); } catch { /* best effort */ }
        return { ok: false, reason: "cancelled" };
      }
      confirmed = [...new Set([...confirmed, ...leave.map((item) => item.tabId)])];
      continue;
    }
    if (payload.confirmed || payload.committed || payload.already) return { ok: true, confirmedLeave: confirmed };
    return { ok: false, reason: "failed" };
  }
  return { ok: false, reason: "failed" };
}

/**
 * Handle reload/leave impact confirmation after `transfer.prepare` succeeded.
 * When `requiresReloadConfirm` is false no confirm call is needed. On cancel
 * the transfer is aborted; on confirm Core proceeds to commit when ready.
 */
export async function confirmBrowserTransfer(
  result: BrowserTransferPrepareResult,
): Promise<BrowserTransferConfirmResult> {
  if (!result.requiresReloadConfirm) return { ok: true, reason: "confirmed" };
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.leaseId) return { ok: false, reason: "unavailable" };
  // A non-live move always warns about reloading pages, even when no leave
  // probe items were reported.
  const confirmed = await requestLeaveConfirmation({
    intent: "transfer",
    leave: result.leave ?? [],
    platformLeaveSupported: result.platformLeaveSupported,
    // Unknown probe state (unsupported platform, timeout, missing view) keeps
    // loaded pages behind the conservative impact warning; a lossless move has
    // requiresReloadConfirm=false and never reaches this prompt.
    generic: result.leaveState === "unknown"
      || (result.leaveState === undefined && !result.platformLeaveSupported && (result.leave?.length ?? 0) === 0),
    reloadCount: result.reloadTabIds?.length ?? 0,
  });
  if (!confirmed) {
    cancelDiscardSettlement(transferWatchKey(result.tabIds));
    try { await sendBrowserAction({ type: "transfer.abort", transferId: result.transferId }, { baseRevision: useBrowserStore.getState().revision }); } catch { /* best effort */ }
    return { ok: false, reason: "cancelled" };
  }
  const outcome = await confirmTransferBlocked(result.transferId, (result.leave ?? []).map((item) => item.tabId));
  if (!outcome.ok) {
    cancelDiscardSettlement(transferWatchKey(result.tabIds));
    return { ok: false, reason: outcome.reason };
  }
  return { ok: true, reason: "confirmed" };
}
