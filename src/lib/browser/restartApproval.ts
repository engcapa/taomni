/** Restart is not a way around a browser editor's exit decision. Core returns
 * this one preflight signal before any installation or MFA handoff is consumed.
 * Preserve every unrelated failure and make at most one confirmed retry. */
export async function withRestartApproval(run: (operationId?: string) => Promise<void>): Promise<void> {
  try { await run(); return; } catch (e) {
    const detail = e instanceof Error ? e.message : String(e);
    if (detail !== "browser-exit-approval-required") throw e;
  }
  const close = await import("./closeCoordinator");
  const { browserExitOperationId } = await import("../openFile/exitDecisions");
  if (!await close.guardBrowserCloseBeforeExit()) throw new Error("browser-exit-cancelled");
  try {
    const id = browserExitOperationId();
    if (!id) throw new Error("browser-exit-stale");
    await run(id);
    await close.finalizeBrowserExit();
  } finally { await close.releaseBrowserExitGuard(); }
}
