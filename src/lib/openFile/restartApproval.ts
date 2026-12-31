import { prepareDocumentExitApproval } from "./documentExit";

/**
 * Retry the compatible pre-mutation signal once, after Core reviews the current documents.
 */
export async function withRestartApproval(run: (operationId?: string) => Promise<void>): Promise<void> {
  try {
    await run();
    return;
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    if (detail !== "browser-exit-approval-required") throw error;
  }
  const approval = await prepareDocumentExitApproval();
  if (!approval) throw new Error("browser-exit-cancelled");
  try {
    const id = approval.operationId();
    if (!id || !approval.isCurrent()) throw new Error("browser-exit-stale");
    await run(id);
    await approval.finalize();
  } finally {
    await approval.release();
  }
}
