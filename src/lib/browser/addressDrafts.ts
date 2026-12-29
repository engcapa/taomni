import { browserTransferPending, browserTransferTake } from "../ipc/browser";
import { draftLocation, mayAdoptIncomingDraft, sameDraftLocation } from "./addressHandoffOwnership";
import type { BrowserChange, BrowserMount } from "../ipc/browser";
import type { BrowserStoreState } from "../../stores/browserStore";

export function addressHandoffId(change: BrowserChange): string | null {
  const delta = change.delta;
  if (change.kind !== "address" || !delta || typeof delta !== "object" || !("transferId" in delta)) return null;
  const id = delta.transferId;
  return typeof id === "string" && id.length > 0 && id.length <= 128 ? id : null;
}

/** Core can emit an ID after preparing the open response but before it reaches
 * this window. Keep IDs (never text) only for the lifetime of that one open. */
export function mountHandoffInbox() {
  const waiting: { id: string; group: string; epoch: number }[] = [];
  return {
    remember(change: BrowserChange) {
      const id = addressHandoffId(change);
      if (!id || !change.groupId || change.groupId.length > 128
        || !Number.isSafeInteger(change.epoch) || change.epoch <= 0) return;
      if (!waiting.some((item) => item.id === id && item.group === change.groupId && item.epoch === change.epoch)
        && waiting.length < 64) waiting.push({ id, group: change.groupId, epoch: change.epoch });
    },
    drain(mount: BrowserMount) {
      const ids = new Set(mount.pendingHandoffs ?? []);
      for (const item of waiting.splice(0)) {
        if (item.group === mount.groupId && item.epoch === mount.epoch) ids.add(item.id);
      }
      return ids;
    },
  };
}

type ReadBrowser = () => BrowserStoreState;

/** A returning tab can regain focus after its address event was lost with
 * an old listener. Never request text based on the tab or address alone. */
export async function reconcileAddressDraft(get: ReadBrowser, tabId: string): Promise<void> {
  const source = draftLocation(get());
  const { leaseId, groupId, epoch } = source;
  const selected = () => {
    const state = get();
    const group = state.snapshot?.group;
    return state.status === "ready" && sameDraftLocation(source, state) && group?.id === groupId
      && group?.activeTabId === tabId && group.tabs.some(t => t.id === tabId && t.kind === "web")
      && mayAdoptIncomingDraft(state, tabId);
  };
  if (!leaseId || !groupId || !selected()) return;
  let id: string | null;
  try {
    id = await browserTransferPending({ leaseId, groupId, epoch, tabId });
  } catch {
    // The original event path remains authoritative on transport failure.
    return;
  }
  if (typeof id !== "string" || !id || id.length > 128 || !selected()) return;
  await receiveAddressDrafts(get, id);
}

// A focus change and the original event can race. Only a live take for the
// very same destination can be shared. Neither keys nor entries hold text.
const taking = new Map<string, ReturnType<typeof draftLocation>>();

/** The notification carries an id only. Core releases text once to the
 * original destination lease. A later local edit always wins. */
export async function receiveAddressDrafts(get: () => BrowserStoreState, transferId: string): Promise<void> {
  if (get().status !== "ready" || !transferId) return;
  const source = draftLocation(get());
  const { leaseId, epoch } = source;
  if (!leaseId) return;
  const reading = taking.get(transferId);
  if (reading && sameDraftLocation(reading, source)) return;
  taking.set(transferId, source);
  try {
    const drafts = await browserTransferTake({ leaseId, epoch, transferId }).catch(() => null);
    if (!drafts) return;
    for (const [id, text] of Object.entries(drafts)) {
      const current = get();
      if (current.status !== "ready" || !sameDraftLocation(source, current)) return;
      if (mayAdoptIncomingDraft(current, id)) current.setAddressDraft(id, text);
    }
  } finally {
    if (taking.get(transferId) === source) taking.delete(transferId);
  }
}
