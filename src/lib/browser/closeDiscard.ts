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
}
