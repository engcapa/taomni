import { useBrowserStore } from "../../stores/browserStore";
import { browserTransferAck } from "../ipc/browser";
import { markOutgoingDrafts, sameDraftLocation, stillOwnsOutgoingDraft } from "./addressHandoffOwnership";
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
  const sentIds = Object.keys(drafts);
  const token = markOutgoingDrafts(state, sentIds);
  void browserTransferAck({ transferId, leaseId, epoch }, drafts).then((accepted) => {
    const current = useBrowserStore.getState();
    if (!accepted || !sameDraftLocation(current, token)) return;
    for (const id of sentIds) {
      const latest = useBrowserStore.getState();
      if (stillOwnsOutgoingDraft(latest, id, token) && latest.addressDrafts[id] === drafts[id]) {
        latest.setAddressDraft(id, null);
      }
    }
    const settled = useBrowserStore.getState();
    if (!isTauriRuntime() && sameDraftLocation(settled, token) && detectBrowserRoute() && !receipt.stayTabIds.length
      && settled.snapshot?.group.tabs.every((tab) => receipt.movedTabIds.includes(tab.id))) {
      return closeCurrentBrowserWindow();
    }
  }).catch(() => {
    const latest = useBrowserStore.getState();
    if (sameDraftLocation(latest, token)) latest.pushNotice({ code: "transfer-failed" });
  })
    .finally(() => { token.active = false; });
}
