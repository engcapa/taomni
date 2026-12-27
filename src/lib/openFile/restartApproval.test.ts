import { beforeEach, describe, expect, it, vi } from "vitest";
const state = vi.hoisted(() => ({ guard: vi.fn(), release: vi.fn(), finalize: vi.fn(), verify: vi.fn(), id: vi.fn() }));
vi.mock("../browser/closeCoordinator", () => ({ guardBrowserCloseBeforeExit: state.guard, releaseBrowserExitGuard: state.release, finalizeBrowserExit: state.finalize, verifyBrowserExitGuard: state.verify }));
vi.mock("./exitDecisions", () => ({ browserExitOperationId: state.id }));
import { withRestartApproval } from "./restartApproval";
beforeEach(() => { vi.resetAllMocks(); state.guard.mockResolvedValue(true); state.verify.mockReturnValue(true); state.id.mockReturnValue("confirmed-operation"); });
describe("Core restart decisions", () => {
  it("retries only the specific pre-mutation request with the current confirmed operation", async () => {
    const run=vi.fn().mockRejectedValueOnce("browser-exit-approval-required").mockResolvedValueOnce(undefined);
    await withRestartApproval(run);
    expect(run.mock.calls).toEqual([[],["confirmed-operation"]]); expect(state.finalize).toHaveBeenCalledOnce(); expect(state.release).toHaveBeenCalledOnce();
  });
  it("keeps all work after cancellation without calling restart again", async () => {
    state.guard.mockResolvedValue(false); const run=vi.fn().mockRejectedValueOnce(new Error("browser-exit-approval-required"));
    await expect(withRestartApproval(run)).rejects.toThrow("browser-exit-cancelled"); expect(run).toHaveBeenCalledOnce(); expect(state.finalize).not.toHaveBeenCalled();
  });
  it("does not retry without the original operation receipt", async () => {
    state.id.mockReturnValueOnce(undefined);
    const run = vi.fn().mockRejectedValueOnce("browser-exit-approval-required");
    await expect(withRestartApproval(run)).rejects.toThrow("browser-exit-stale");
    expect(run).toHaveBeenCalledOnce();
    expect(state.finalize).not.toHaveBeenCalled();
    expect(state.release).toHaveBeenCalledOnce();
  });
  it("rechecks a confirmed receipt immediately before retrying", async () => {
    state.verify.mockReturnValueOnce(false);
    const run = vi.fn().mockRejectedValueOnce("browser-exit-approval-required");
    await expect(withRestartApproval(run)).rejects.toThrow("browser-exit-stale");
    expect(run).toHaveBeenCalledOnce();
    expect(state.finalize).not.toHaveBeenCalled();
    expect(state.release).toHaveBeenCalledOnce();
  });
  it("does not turn a failed restart into a success, or repeat a side effect on unrelated errors", async () => {
    const run=vi.fn().mockRejectedValueOnce("browser-exit-approval-required").mockRejectedValueOnce(new Error("recording still active"));
    await expect(withRestartApproval(run)).rejects.toThrow("recording still active"); expect(state.finalize).not.toHaveBeenCalled();expect(state.release).toHaveBeenCalledOnce();
    const rejected=vi.fn().mockRejectedValueOnce(new Error("update failed")); await expect(withRestartApproval(rejected)).rejects.toThrow("update failed"); expect(rejected).toHaveBeenCalledOnce();
  });
});
