import { prepareDocumentExitApproval } from "./documentExit";

/**
 * Restart must not bypass document exit approval. The Core currently emits
 * the legacy Browser's one pre-mutation signal; preserve its exact compatibility
 * error and every unrelated failure and make at most one confirmed retry.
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
