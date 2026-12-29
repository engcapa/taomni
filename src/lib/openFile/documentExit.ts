/** Ordinary exit, updater and MFA restart share one Core document transaction.
 * One main-window command obtains a bounded native reservation. The isolated
 * renderer preview never calls a native command or simulates another owner.
 */
import { localHtmlExitIpc } from "../ipc/localHtmlExit";
import { isTauriRuntime } from "../runtime";
import { beginOperation, endOperation } from "./localHtmlClosePrompt";
import { prepareOfflineExit, type OfflineApproval } from "./localHtmlExit";
import { unlockForDocumentReview } from "./localHtmlVault";
import {
  prepareDocumentExitApproval as prepareParticipant,
  type DocumentExitApproval,
} from "./documentExitApproval";

export type { DocumentExitApproval } from "./documentExitApproval";

export async function prepareDocumentExitApproval(): Promise<DocumentExitApproval | null> {
  if (!beginOperation("exit")) return null;
  let active = true;
  const unlock = () => {
    if (!active) return;
    active = false;
    endOperation();
  };
  let held: OfflineApproval | null = null;
  let receipt: string | undefined;

  async function finish(operation: string | undefined, commit: boolean) {
    if (!held || operation !== receipt) return;
    const review = held;
    held = null;
    try {
      if (commit) await review.finalize();
      else await review.release();
    } finally {
      unlock();
    }
  }

  try {
    return await prepareParticipant({
      async prepare() {
        if (!await unlockForDocumentReview()) return false;
        const issued = isTauriRuntime() ? await localHtmlExitIpc.begin() : crypto.randomUUID().replaceAll("-", "");
        if (typeof issued !== "string" || !/^[a-f0-9]{32}$/.test(issued)) return false;
        receipt = issued;
        // The review owns release of a refused or interrupted native hold.
        held = await prepareOfflineExit(receipt);
        return held !== null;
      },
      operationId: () => held ? receipt : undefined,
      verify: () => held?.current() ?? false,
      finalize: operation => finish(operation, true),
      release: operation => finish(operation, false),
    });
  } catch {
    // No valid reservation means the caller must not proceed to shutdown.
    if (held) await finish(receipt, false);
    else if (receipt && isTauriRuntime()) await localHtmlExitIpc.release(receipt).catch(() => undefined);
    return null;
  } finally {
    if (!held) unlock();
  }
}
