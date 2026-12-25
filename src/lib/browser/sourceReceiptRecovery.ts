import { browserTransferCloseReceipt, type BrowserTransferOwner } from "../ipc/browser";

/** Bounded reads of Core's actual terminal record. Never prepare, confirm,
 * acknowledge or close on the strength of a timer or an IPC failure. */
export function observeOriginalCloseReceipt(
  owner: BrowserTransferOwner,
  sourceGroupId: string,
  stillOwns: () => boolean,
  deliver: (receipt: unknown) => void,
  timeout: number,
): () => void {
  let disposed = false;
  let reading = false;
  const read = async () => {
    if (disposed || reading || !stillOwns()) return;
    reading = true;
    try {
      const receipt = await browserTransferCloseReceipt(owner, sourceGroupId);
      if (!disposed && stillOwns() && receipt && typeof receipt === "object"
        && "transferId" in receipt && receipt.transferId === owner.transferId
        && "sourceGroupId" in receipt && receipt.sourceGroupId === sourceGroupId
        && "sourceLeaseId" in receipt && receipt.sourceLeaseId === owner.leaseId
        && "sourceEpoch" in receipt && receipt.sourceEpoch === owner.epoch
        && "status" in receipt && receipt.status === "committed") deliver(receipt);
    } catch {
      // An unavailable response is not a terminal outcome or authority to close.
    } finally {
      reading = false;
    }
  };
  // After a fast commit, then after the unchanged 10 s Core preparation
  // deadline. Neither read extends the source's original settlement deadline.
  const timers = [1200, 11_000].filter((delay) => delay < timeout).map((delay) => setTimeout(read, delay));
  return () => {
    disposed = true;
    for (const timer of timers) clearTimeout(timer);
  };
}
