import { useBrowserStore } from "../../stores/browserStore";
import { browserTransferAck } from "../ipc/browser";
import { isTauriRuntime } from "../runtime";
import { closeCurrentBrowserWindow, detectBrowserRoute } from "./browserWindow";
import type { TransferCommittedReceipt } from "./closeDiscard";

/** Called only after validation and version-guarded document settlement. */
export function finishBrowserHandoff(receipt: TransferCommittedReceipt): void {
  const state = useBrowserStore.getState();
  const { transferId, sourceLeaseId: leaseId, sourceEpoch: epoch } = receipt;
  const drafts: Record<string, string> = {};
  for (const id of receipt.movedTabIds) {
    const text = state.addressDrafts[id];
    if (text && text.length <= 4096) drafts[id] = text;
  }
  void browserTransferAck({ transferId, leaseId, epoch }, drafts).then((accepted) => {
    const current = useBrowserStore.getState();
    if (!accepted || current.leaseId !== leaseId || current.epoch !== epoch) return;
    for (const id of receipt.movedTabIds) {
      if (current.addressDrafts[id] === state.addressDrafts[id]) current.setAddressDraft(id, null);
    }
    if (!isTauriRuntime() && detectBrowserRoute() && !receipt.stayTabIds.length
      && current.snapshot?.group.tabs.every((tab) => receipt.movedTabIds.includes(tab.id))) {
      return closeCurrentBrowserWindow();
    }
  }).catch(() => state.pushNotice({ code: "transfer-failed" }));
}
