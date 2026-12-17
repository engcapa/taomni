import { browserTransferTake } from "../ipc/browser";
import type { BrowserStoreState } from "../../stores/browserStore";

/** The notification carries an id only. Core releases text once to the
 * original destination lease. A later local edit always wins. */
export async function receiveAddressDrafts(get: () => BrowserStoreState, transferId: string): Promise<void> {
  const { leaseId, epoch, groupId } = get();
  if (!leaseId || !transferId) return;
  const drafts = await browserTransferTake({ leaseId, epoch, transferId }).catch(() => null);
  if (!drafts) return;
  const current = get();
  if (current.leaseId !== leaseId || current.epoch !== epoch || current.groupId !== groupId) return;
  for (const [id, text] of Object.entries(drafts)) {
    if (get().addressDrafts[id] === undefined) current.setAddressDraft(id, text);
  }
}
