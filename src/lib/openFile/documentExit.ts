/**
 * Ordinary exit, updater and MFA restart share one document transaction.
 * The transitional participant issues the application receipt, and each
 * offline window owns its own save, discard and cancellation decisions.
 */
import * as legacy from "../browser/closeCoordinator";
import { browserExitOperationId } from "./exitDecisions";
import { prepareOfflineExit } from "./localHtmlExit";
import { unlockForDocumentReview } from "./localHtmlVault";
import {
  prepareDocumentExitApproval as prepareParticipant,
  type DocumentExitApproval,
  type DocumentExitParticipant,
} from "./documentExitApproval";

export type { DocumentExitApproval } from "./documentExitApproval";

const legacyBrowserParticipant: DocumentExitParticipant = {
  prepare: () => legacy.guardBrowserCloseBeforeExit(),
  verify: () => legacy.verifyBrowserExitGuard(),
  operationId: () => browserExitOperationId(),
  finalize: (receipt) => legacy.finalizeBrowserExit(receipt),
  release: (receipt) => legacy.releaseBrowserExitGuard(receipt),
};

export async function prepareDocumentExitApproval(): Promise<DocumentExitApproval | null> {
  if (!await unlockForDocumentReview()) return null;
  const primary = await prepareParticipant(legacyBrowserParticipant);
  if (!primary) return null;
  const receipt = primary.operationId();
  if (!receipt) return { ...primary, isCurrent: () => false };
  const offline = await prepareOfflineExit(receipt);
  if (!offline) {
    await primary.release();
    return null;
  }
  return {
    isCurrent: () => primary.isCurrent() && offline.current(),
    operationId: primary.operationId,
    async finalize() {
      try { await offline.finalize(); }
      finally { await primary.finalize(); }
    },
    async release() {
      try { await offline.release(); }
      finally { await primary.release(); }
    },
  };
}
