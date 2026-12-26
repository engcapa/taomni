import { useBrowserStore } from "../../stores/browserStore";
import { sendBrowserAction, type CoreClosePrepareResult } from "./closeProtocol";

interface Owner {
  leaseId: string;
  epoch: number;
  groupId: string | null;
  windowLabel?: string;
  prepared: CoreClosePrepareResult;
}

/** The ordinary dirty-tab dialog, not app exit or the detached-window protocol. */
export function ownsTabCloseDialog(owner: Owner, intent: string): boolean {
  return intent === "close" && owner.prepared.kind !== "window" && !owner.prepared.exitBatch;
}

function sameOwner(owner: Owner): boolean {
  const state = useBrowserStore.getState();
  return state.status === "ready" && state.leaseId === owner.leaseId && state.epoch === owner.epoch
    && state.groupId === owner.groupId && (state.windowLabel ?? undefined) === owner.windowLabel;
}

/** Confirm only this exact original cancellation. Never retry it under a new owner,
 * infer acknowledgement from an exception, or request save/discard as recovery. */
export async function releaseTabClose(owner: Owner): Promise<boolean> {
  const id = owner.prepared.operationId;
  if (!id || !sameOwner(owner)) return false;
  try {
    const response = await sendBrowserAction({ type: "close.cancel", operationId: id });
    if (!sameOwner(owner)) return false;
    const data = response.result as { operationId?: unknown; cancelled?: unknown; closedTabs?: unknown } | null;
    if (response.accepted && data?.operationId === id && data.cancelled === true
      && Array.isArray(data.closedTabs) && data.closedTabs.length === 0) return true;
  } catch { /* The draft is not discarded on an ambiguous transport result. */ }
  if (sameOwner(owner)) useBrowserStore.getState().pushNotice({ code: "close-cancel-unconfirmed" });
  return false;
}
