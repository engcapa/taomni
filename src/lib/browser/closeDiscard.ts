/**
 * Deferred discard intents for browser close / transfer / exit (review S01).
 *
 * A discard choice is never applied while prompting: it is bound to the
 * canonical path, frozen edit version, owning tabs and operation id, and only
 * released once the final close/transfer/exit commits successfully. Applying
 * is skipped when a newer edit exists or another open tab still owns the path.
 */
import { documentPathKey } from "../openFile/pathIdentity";
import { useDocumentStore } from "../../stores/documentStore";
import { useBrowserStore } from "../../stores/browserStore";
import { observeOriginalCloseReceipt } from "./sourceReceiptRecovery";

export type CloseDiscardIntentKind = "close" | "transfer" | "exit";

export interface DiscardIntent {
  /** Canonical path key shared by every frozen tab with this document. */
  key: string;
  path: string;
  /** Frozen edit version the user chose to discard. */
  editVersion: number;
  /** Every frozen tab that owned this document in the operation. */
  tabIds: readonly string[];
  /** Prompt operation id this decision belongs to. */
  operationId: number;
  intent: CloseDiscardIntentKind;
}

export function makeDiscardIntent(input: {
  path: string;
  editVersion: number;
  tabIds: readonly string[];
  operationId: number;
  intent: CloseDiscardIntentKind;
}): DiscardIntent {
  return {
    key: documentPathKey(input.path),
    path: input.path,
    editVersion: input.editVersion,
    tabIds: [...input.tabIds],
    operationId: input.operationId,
    intent: input.intent,
  };
}

export type TransferTerminalStatus = "committed" | "rolled_back" | "aborted" | "timeout" | "failed";

export interface TransferReceipt {
  transferId: string;
  status: TransferTerminalStatus;
  sourceWindow?: string;
  sourceGroupId?: string;
  sourceLeaseId?: string;
  sourceEpoch?: number;
  movedTabIds?: readonly string[];
  stayTabIds?: readonly string[];
}

export interface TransferCommittedReceipt extends TransferReceipt {
  status: "committed";
  sourceWindow: string;
  sourceGroupId: string;
  sourceLeaseId: string;
  sourceEpoch: number;
  movedTabIds: readonly string[];
  stayTabIds: readonly string[];
}

export interface TransferReceiptEnvelope {
  epoch?: number;
  groupId?: string;
  sourceWindow?: string;
}

export interface ApplyDiscardOptions {
  /** Canonical keys still owned by an open tab after the operation. */
  remainingKeys?: ReadonlySet<string>;
  /** Tab ids that are still owned by an open tab (checked per intent). */
  remainingTabIds?: ReadonlySet<string>;
}

/**
 * Apply deferred discard decisions after the operation proved successful.
 * Each canonical path is handled at most once. Returns the applied keys.
 */
export function applyDiscardIntents(
  intents: readonly DiscardIntent[],
  options: ApplyDiscardOptions = {},
): string[] {
  const { remainingKeys, remainingTabIds } = options;
  const grouped = new Map<string, DiscardIntent[]>();
  for (const intent of intents) {
    const existing = grouped.get(intent.key);
    if (existing) existing.push(intent);
    else grouped.set(intent.key, [intent]);
  }
  const store = useDocumentStore.getState();
  const applied: string[] = [];
  for (const [key, groupedIntents] of grouped) {
    if (remainingKeys?.has(key)) continue;
    const first = groupedIntents[0];
    // The same canonical path can only be discarded at one frozen version;
    // mixed versions are ambiguous and must not overwrite newer edits.
    if (groupedIntents.some((intent) => intent.editVersion !== first.editVersion)) continue;
    if (remainingTabIds && groupedIntents.some((intent) => intent.tabIds.some((id) => remainingTabIds.has(id)))) {
      continue;
    }
    const version = first.editVersion;
    const released = store.documents[key];
    if (released) {
      if (released.revision !== version) continue;
    }
    if (typeof store.discardIfVersion !== "function") {
      if (released?.revision !== version) continue;
      store.discard(first.path);
      applied.push(key);
      continue;
    }
    if (store.discardIfVersion(first.path, version)) applied.push(key);
  }
  return applied;
}

/** Convenience for tests/helpers: true when every intent targets `version`. */
export function discardIntentMatches(intent: DiscardIntent, path: string, editVersion: number): boolean {
  return intent.key === documentPathKey(path) && intent.editVersion === editVersion;
}


/** Time to observe a transfer/window-merge settle before giving up on release. */
export const DISCARD_SETTLEMENT_TIMEOUT_MS = 15_000;

const settlementWatches = new Map<string, () => void>();
const transferReceiptCache = new Map<string, TransferReceipt[]>();
interface TransferWatch {
  transferId: string;
  frozenTabIds: readonly string[];
  expectedSourceWindow?: string;
  expectedSourceGroupId?: string;
  expectedSourceLeaseId?: string;
  expectedSourceEpoch?: number;
  settle: (receipt: TransferCommittedReceipt) => void;
  cancel: () => void;
}
const transferWatches = new Map<string, TransferWatch>();

function nonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function validStringSet(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string" && item.length > 0);
}

/** Validate a terminal receipt; successful receipts must carry complete source and exact sets. */
function isCompleteCommittedReceipt(value: TransferReceipt): value is TransferCommittedReceipt {
  return value.status === "committed"
    && nonEmptyString(value.sourceWindow)
    && nonEmptyString(value.sourceGroupId)
    && nonEmptyString(value.sourceLeaseId)
    && typeof value.sourceEpoch === "number"
    && Number.isFinite(value.sourceEpoch)
    && validStringSet(value.movedTabIds)
    && validStringSet(value.stayTabIds);
}

function receiptSetsValid(
  receipt: TransferCommittedReceipt,
  frozenTabIds: readonly string[],
): boolean {
  const moved = receipt.movedTabIds;
  const stay = receipt.stayTabIds;
  if (moved.length === 0 && stay.length === 0) return frozenTabIds.length === 0;
  if (new Set(moved).size !== moved.length || new Set(stay).size !== stay.length) return false;
  const staySet = new Set(stay);
  if (moved.some((id) => staySet.has(id))) return false;
  const union = new Set([...moved, ...stay]);
  if (union.size !== frozenTabIds.length) return false;
  return frozenTabIds.every((id) => union.has(id));
}

function receiptMatchesWatch(receipt: TransferReceipt, watch: TransferWatch): boolean {
  return receipt.sourceWindow === watch.expectedSourceWindow
    && receipt.sourceGroupId === watch.expectedSourceGroupId
    && receipt.sourceLeaseId === watch.expectedSourceLeaseId
    && receipt.sourceEpoch === watch.expectedSourceEpoch
    && (receipt.status !== "committed"
      || (isCompleteCommittedReceipt(receipt) && receiptSetsValid(receipt, watch.frozenTabIds)));
}

export function handleBrowserTransferReceipt(raw: unknown, envelope?: TransferReceiptEnvelope): void {
  if (!raw || typeof raw !== "object") return;
  const receipt = raw as TransferReceipt;
  if (!nonEmptyString(receipt.transferId) || !nonEmptyString(receipt.sourceWindow)
    || !nonEmptyString(receipt.sourceGroupId) || !nonEmptyString(receipt.sourceLeaseId)
    || !Number.isSafeInteger(receipt.sourceEpoch)) return;
  if (!["committed", "rolled_back", "aborted", "timeout", "failed"].includes(receipt.status)) return;
  if (envelope?.epoch !== undefined && envelope.epoch !== receipt.sourceEpoch) return;
  if (envelope?.groupId !== undefined && envelope.groupId !== receipt.sourceGroupId) return;
  if (envelope?.sourceWindow !== undefined && envelope.sourceWindow !== receipt.sourceWindow) return;
  if (receipt.status === "committed") {
    if (!isCompleteCommittedReceipt(receipt)) return;
    const ids = [...receipt.movedTabIds, ...receipt.stayTabIds];
    if (new Set(ids).size !== ids.length) return;
  }
  const watch = transferWatches.get(receipt.transferId);
  if (!watch) {
    // The invoke may resolve after several events. Only the frozen watch can
    // decide which candidate covers the requested tabs and owner.
    const candidates = transferReceiptCache.get(receipt.transferId) ?? [];
    candidates.push(receipt);
    transferReceiptCache.set(receipt.transferId, candidates.slice(-16));
    if (transferReceiptCache.size > 64) {
      const oldest = transferReceiptCache.keys().next().value;
      if (oldest) transferReceiptCache.delete(oldest);
    }
    return;
  }
  if (!receiptMatchesWatch(receipt, watch)) return;
  if (isCompleteCommittedReceipt(receipt)) watch.settle(receipt);
  else watch.cancel();
}

/**
 * Bind deferred transfer discards to one explicit Core transfer receipt.
 * Snapshots and unrelated events can never settle this watch.
 */
export function watchTransferSettlement(options: {
  transferId: string;
  tabIds: readonly string[];
  intents: readonly DiscardIntent[];
  sourceWindow?: string;
  sourceGroupId?: string;
  sourceLeaseId?: string;
  sourceEpoch?: number;
  onSettled?: (receipt?: TransferCommittedReceipt) => void;
  recoverEmptySource?: boolean;
  timeoutMs?: number;
}): () => void {
  const { transferId, tabIds, intents } = options;
  const state = useBrowserStore.getState();
  const expectedSourceWindow = options.sourceWindow ?? state.windowLabel ?? undefined;
  const expectedSourceGroupId = options.sourceGroupId ?? state.groupId ?? undefined;
  const expectedSourceLeaseId = options.sourceLeaseId ?? state.leaseId ?? undefined;
  const expectedSourceEpoch = options.sourceEpoch ?? state.epoch;
  cancelTransferSettlement(transferId);
  let done = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopReadback: (() => void) | undefined;
  const cleanup = (receipt?: TransferCommittedReceipt) => {
    if (done) return;
    done = true;
    stopReadback?.();
    if (timer !== undefined) clearTimeout(timer);
    transferWatches.delete(transferId);
    settlementWatches.delete(`transfer:${transferId}`);
    options.onSettled?.(receipt);
  };
  const settle = (receipt: TransferCommittedReceipt) => {
    if (done) return;
    // The source window must still own the frozen lease/epoch/group; a
    // remounted or released window can never apply an old intent.
    const current = useBrowserStore.getState();
    if (current.status !== "ready") { cleanup(); return; }
    if (current.leaseId !== expectedSourceLeaseId || current.epoch !== expectedSourceEpoch) { cleanup(); return; }
    if (expectedSourceWindow && (current.windowLabel ?? undefined) !== expectedSourceWindow) { cleanup(); return; }
    if (expectedSourceGroupId && (current.groupId ?? undefined) !== expectedSourceGroupId) { cleanup(); return; }
    if (receipt.sourceWindow !== expectedSourceWindow) { cleanup(); return; }
    if (receipt.sourceGroupId !== expectedSourceGroupId) { cleanup(); return; }
    if (receipt.sourceLeaseId !== expectedSourceLeaseId) { cleanup(); return; }
    if (receipt.sourceEpoch !== expectedSourceEpoch) { cleanup(); return; }
    if (!receiptSetsValid(receipt, tabIds)) { cleanup(); return; }
    const moved = new Set(receipt.movedTabIds);
    const stay = new Set(receipt.stayTabIds);
    const eligible = intents.filter((intent) =>
      intent.tabIds.length > 0 && intent.tabIds.every((id) => moved.has(id) && !stay.has(id)));
    const snapshot = useBrowserStore.getState().snapshot;
    const remaining = snapshot?.group.tabs ?? [];
    const remainingKeys = new Set<string>();
    const remainingTabIds = new Set<string>();
    for (const tab of remaining) {
      if (moved.has(tab.id)) continue;
      remainingTabIds.add(tab.id);
      if (tab.kind === "local" && tab.local?.path) remainingKeys.add(documentPathKey(tab.local.path));
    }
    applyDiscardIntents(eligible, { remainingKeys, remainingTabIds });
    cleanup(receipt);
  };
  const cancel = () => cleanup();
  transferWatches.set(transferId, {
    transferId,
    frozenTabIds: [...tabIds],
    ...(expectedSourceWindow ? { expectedSourceWindow } : {}),
    ...(expectedSourceGroupId ? { expectedSourceGroupId } : {}),
    ...(expectedSourceLeaseId ? { expectedSourceLeaseId } : {}),
    ...(expectedSourceEpoch !== undefined ? { expectedSourceEpoch } : {}),
    settle,
    cancel,
  });
  settlementWatches.set(`transfer:${transferId}`, cleanup);
  const deadline = options.timeoutMs ?? DISCARD_SETTLEMENT_TIMEOUT_MS;
  timer = setTimeout(cleanup, deadline);
  if (options.recoverEmptySource && expectedSourceWindow && expectedSourceGroupId && expectedSourceLeaseId) {
    const stillOwns = () => {
      const current = useBrowserStore.getState();
      return !done && current.status === "ready" && current.windowLabel === expectedSourceWindow
        && current.groupId === expectedSourceGroupId && current.leaseId === expectedSourceLeaseId
        && current.epoch === expectedSourceEpoch;
    };
    const envelope = { sourceWindow: expectedSourceWindow, groupId: expectedSourceGroupId, epoch: expectedSourceEpoch };
    stopReadback = observeOriginalCloseReceipt({ transferId, leaseId: expectedSourceLeaseId, epoch: expectedSourceEpoch },
      expectedSourceGroupId, stillOwns, (receipt) => handleBrowserTransferReceipt(receipt, envelope), deadline);
  }
  const cached = transferReceiptCache.get(transferId);
  transferReceiptCache.delete(transferId);
  for (const candidate of cached ?? []) {
    if (done) break;
    handleBrowserTransferReceipt(candidate);
  }
  return cleanup;
}

export function cancelTransferSettlement(transferId: string): void {
  const watch = transferWatches.get(transferId);
  if (watch) watch.cancel();
  cancelDiscardSettlement(`transfer:${transferId}`);
}

/** Cancel any watch whose request overlaps the tabs of a new operation. */
export function cancelTransferSettlementsForTabs(tabIds: readonly string[]): void {
  const wanted = new Set(tabIds);
  for (const [id, watch] of [...transferWatches]) {
    if (watch.frozenTabIds.some((id) => wanted.has(id))) cancelTransferSettlement(id);
  }
}

/**
 * Watch the source window until every moved tab left its snapshot. Only then
 * apply deferred discards; abort/rollback/timeout leaves the drafts intact.
 */
export function watchDiscardSettlement(watchKey: string, options: {
  tabIds: readonly string[];
  intents: readonly DiscardIntent[];
  timeoutMs?: number;
}): () => void {
  cancelDiscardSettlement(watchKey);
  const { tabIds, intents } = options;
  const moved = new Set(tabIds);
  let done = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let unsubscribe: (() => void) | undefined;
  const cleanup = () => {
    if (done) return;
    done = true;
    if (timer !== undefined) clearTimeout(timer);
    unsubscribe?.();
    settlementWatches.delete(watchKey);
  };
  const settle = () => {
    if (done) return;
    const snapshot = useBrowserStore.getState().snapshot;
    if (!snapshot) return;
    if (snapshot.group.tabs.some((tab) => moved.has(tab.id))) return;
    cleanup();
    const remaining = snapshot.group.tabs;
    const remainingKeys = new Set<string>();
    for (const tab of remaining) {
      if (tab.kind === "local" && tab.local?.path) remainingKeys.add(documentPathKey(tab.local.path));
    }
    applyDiscardIntents(intents, {
      remainingKeys,
      remainingTabIds: new Set(remaining.map((tab) => tab.id)),
    });
  };
  unsubscribe = useBrowserStore.subscribe(settle);
  timer = setTimeout(cleanup, options.timeoutMs ?? DISCARD_SETTLEMENT_TIMEOUT_MS);
  settlementWatches.set(watchKey, cleanup);
  settle();
  return cleanup;
}

export function cancelDiscardSettlement(watchKey: string): void {
  const existing = settlementWatches.get(watchKey);
  if (existing) {
    settlementWatches.delete(watchKey);
    existing();
  }
}

/** Test hook: drop pending settlement watches without applying them. */
export function resetDiscardSettlementForTests(): void {
  for (const cleanup of [...settlementWatches.values()]) cleanup();
  settlementWatches.clear();
  transferWatches.clear();
  transferReceiptCache.clear();
}
