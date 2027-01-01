/**
 * Core document-close approval held while application exit/restart is prepared.
 *
 * The participant supplies an approved owner/revision receipt. This state
 * machine is independent of Browser, renderer, IPC and native application
 * lifecycles; callers must not finalize decisions on their own.
 */
export interface DocumentExitParticipant {
  prepare(): Promise<boolean>;
  verify(): boolean;
  operationId(): string | undefined;
  // Native finalization can free this participant before the IPC returns.
  // Terminal callbacks may only act on the receipt captured during prepare.
  finalize(operationId: string | undefined): Promise<void>;
  release(operationId: string | undefined): Promise<void>;
}

export interface DocumentExitApproval {
  isCurrent(): boolean;
  operationId(): string | undefined;
  finalize(): Promise<void>;
  release(): Promise<void>;
}

/**
 * Every successful preparation has one owner and one terminal decision.
 * A released or finalized approval must not be reused or finalize again.
 * Release is idempotent even after finalization (restart callers retain
 * the existing cleanup in their finally block).
 */
export async function prepareDocumentExitApproval(
  owner: DocumentExitParticipant,
): Promise<DocumentExitApproval | null> {
  if (!await owner.prepare()) return null;
  const receipt = owner.operationId();
  let phase: "held" | "finalized" | "released" = "held";
  return {
    isCurrent: () => phase === "held" && owner.verify() && owner.operationId() === receipt,
    operationId: () => phase === "held" ? receipt : undefined,
    async finalize() {
      if (phase !== "held") return;
      phase = "finalized";
      await owner.finalize(receipt);
    },
    async release() {
      if (phase === "released") return;
      phase = "released";
      await owner.release(receipt);
    },
  };
}
