/** Keep tab activation and an immediate cross-window move on one Core revision. */
import { runBrowserAction, useBrowserStore, type BrowserStoreState } from "../../stores/browserStore";
import type { BrowserTab } from "../ipc/browser";
import { draftLocation, sameDraftLocation } from "./addressHandoffOwnership";

interface PendingSelection {
  readonly owner: ReturnType<typeof draftLocation>;
  readonly tabId: string;
  result: Promise<boolean>;
}

let pending: PendingSelection | undefined;

function belongsTo(selection: PendingSelection, state: BrowserStoreState): boolean {
  return state.status === "ready" && sameDraftLocation(selection.owner, state);
}

export function pendingSelection(state: BrowserStoreState): PendingSelection | undefined {
  return pending && belongsTo(pending, state) ? pending : undefined;
}

export function confirmedSelection(selection: PendingSelection, state: BrowserStoreState): boolean {
  return belongsTo(selection, state) && !pendingSelection(state)
    && state.snapshot?.group.activeTabId === selection.tabId;
}

async function applySelection(selection: PendingSelection, previous?: PendingSelection): Promise<boolean> {
  // A second click must use the revision after the previous request. The
  // superseded request may finish, but cannot move focus or start a transfer.
  if (previous) await previous.result;
  const state = useBrowserStore.getState();
  if (pending !== selection || !belongsTo(selection, state)
    || !state.snapshot?.group.tabs.some(tab => tab.id === selection.tabId)) return false;
  if (state.snapshot.group.activeTabId === selection.tabId) return true;
  const result = await runBrowserAction({ type: "select", tabId: selection.tabId });
  const current = useBrowserStore.getState();
  if (!belongsTo(selection, current) || !result?.accepted) return false;
  // A tab delta can advance the projection before the group snapshot at
  // the same revision. A deferred page can even finish loading before this
  // reply. Only a full group snapshot confirms who owns the selection.
  let settled = current;
  for (let reads = 0; reads < 3 && (!settled.snapshot || settled.snapshot.revision < result.revision); reads++) {
    // The store rejects a stale full snapshot if a newer tab-only change
    // arrived during the read. Retry the read only while that clock advances.
    const revision = settled.revision;
    const response = await settled.refreshBrowserSnapshot();
    settled = useBrowserStore.getState();
    if (!response || !belongsTo(selection, settled) || settled.revision <= revision) break;
  }
  return pending === selection && belongsTo(selection, settled)
    && !!settled.snapshot && settled.snapshot.revision >= result.revision
    && settled.snapshot.group.activeTabId === selection.tabId;
}

export function selectTab(tab: BrowserTab | null): Promise<boolean> {
  const state = useBrowserStore.getState();
  if (!tab || !state.snapshot || state.status !== "ready") return Promise.resolve(false);
  const previous = pendingSelection(state);
  if (previous?.tabId === tab.id) return previous.result;
  if (!previous && state.snapshot.group.activeTabId === tab.id) return Promise.resolve(true);
  const selection: PendingSelection = {
    owner: draftLocation(state), tabId: tab.id, result: Promise.resolve(false),
  };
  pending = selection;
  selection.result = applySelection(selection, previous).finally(() => {
    if (pending === selection) pending = undefined;
  });
  return selection.result;
}
