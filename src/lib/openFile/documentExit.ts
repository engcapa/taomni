/**
 * Core entry for the document-close transaction. Until local preview ownership
 * is independent, the old Browser coordinator is the sole transitional
 * participant. Ordinary exit, updater and MFA callers use only this entry.
 */
import * as legacy from "../browser/closeCoordinator";
import { browserExitOperationId } from "./exitDecisions";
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

export function prepareDocumentExitApproval(): Promise<DocumentExitApproval | null> {
  return prepareParticipant(legacyBrowserParticipant);
}
