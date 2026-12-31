import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { prepareDocumentExitApproval } from "./documentExit";
import { beginOperation, endOperation, resetOperationStateForTests } from "./localHtmlClosePrompt";

const calls = vi.hoisted(() => ({
  native: true, unlock: vi.fn(), begin: vi.fn(), abandon: vi.fn(),
  review: vi.fn(), current: vi.fn(), finalize: vi.fn(), release: vi.fn(),
}));
vi.mock("../runtime", async original => ({
  ...await original<typeof import("../runtime")>(), isTauriRuntime: () => calls.native,
}));
vi.mock("../ipc/localHtmlExit", () => ({ localHtmlExitIpc: { begin: calls.begin, release: calls.abandon } }));
vi.mock("./localHtmlExit", () => ({ prepareOfflineExit: calls.review }));
vi.mock("./localHtmlVault", () => ({ unlockForDocumentReview: calls.unlock }));

const first = "a".repeat(32);
const second = "c".repeat(32);
beforeEach(() => {
  vi.resetAllMocks();
  calls.native = true;
  calls.unlock.mockResolvedValue(true);
  calls.begin.mockResolvedValue(first);
  calls.abandon.mockResolvedValue(undefined);
  calls.current.mockReturnValue(true);
  calls.review.mockResolvedValue({ current: calls.current, finalize: calls.finalize, release: calls.release });
});
afterEach(resetOperationStateForTests);

describe("main-window application close coordinator", () => {
  it("reserves one receipt after unlock and excludes edits until a terminal decision", async () => {
    const approval = (await prepareDocumentExitApproval())!;
    expect(calls.begin).toHaveBeenCalledExactlyOnceWith();
    expect(calls.unlock.mock.invocationCallOrder[0]).toBeLessThan(calls.begin.mock.invocationCallOrder[0]);
    expect(calls.review).toHaveBeenCalledExactlyOnceWith(first);
    expect(approval.operationId()).toBe(first);
    expect(approval.isCurrent()).toBe(true);
    expect(beginOperation("close")).toBe(false);
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.begin).toHaveBeenCalledOnce();
    calls.current.mockReturnValue(false);
    expect(approval.isCurrent()).toBe(false);
    await approval.release();
    await approval.release();
    expect(approval.operationId()).toBeUndefined();
    expect(calls.release).toHaveBeenCalledOnce();
    expect(calls.finalize).not.toHaveBeenCalled();
    expect(beginOperation("transfer")).toBe(true);
    endOperation();
  });

  it("cannot release another hold when a restart finally block follows a successful exit", async () => {
    const previous = (await prepareDocumentExitApproval())!;
    await previous.finalize();
    calls.begin.mockResolvedValueOnce(second);
    const next = (await prepareDocumentExitApproval())!;
    await previous.release();
    expect(calls.release).not.toHaveBeenCalled();
    expect(next.operationId()).toBe(second);
    expect(next.isCurrent()).toBe(true);
    expect(beginOperation("close")).toBe(false);
    await next.release();
    expect(calls.release).toHaveBeenCalledOnce();
    expect(calls.finalize).toHaveBeenCalledOnce();
  });

  it("fails closed on lock or a competing transfer without starting an application reservation", async () => {
    expect(beginOperation("transfer")).toBe(true);
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.unlock).not.toHaveBeenCalled();
    endOperation();
    calls.unlock.mockResolvedValueOnce(false);
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.begin).not.toHaveBeenCalled();
    expect(calls.review).not.toHaveBeenCalled();
    expect(beginOperation("close")).toBe(true);
  });

  it.each(["", "A".repeat(32), "a".repeat(33), null, {}, 9])("rejects an invalid native receipt %j", async id => {
    calls.begin.mockResolvedValueOnce(id);
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.review).not.toHaveBeenCalled();
    expect(calls.abandon).not.toHaveBeenCalled();
    expect(beginOperation("transfer")).toBe(true);
  });

  it("releases only a verified reservation on unexpected failure and accepts a later retry", async () => {
    calls.begin.mockRejectedValueOnce(new Error("denied"));
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.abandon).not.toHaveBeenCalled();
    calls.review.mockRejectedValueOnce(new Error("unmounted"));
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.abandon).toHaveBeenCalledExactlyOnceWith(first);
    calls.begin.mockResolvedValueOnce(second);
    const next = (await prepareDocumentExitApproval())!;
    await next.finalize();
    expect(calls.finalize).toHaveBeenCalledOnce();
    expect(calls.abandon).toHaveBeenCalledTimes(1);
  });

  it("does not release a refused review twice", async () => {
    calls.review.mockResolvedValueOnce(null);
    expect(await prepareDocumentExitApproval()).toBeNull();
    expect(calls.abandon).not.toHaveBeenCalled();
    expect(calls.finalize).not.toHaveBeenCalled();
    expect(beginOperation("close")).toBe(true);
  });

  it("keeps a browser-mode review local to the renderer", async () => {
    calls.native = false;
    const approval = (await prepareDocumentExitApproval())!;
    expect(approval.operationId()).toMatch(/^[a-f0-9]{32}$/);
    expect(calls.begin).not.toHaveBeenCalled();
    expect(calls.review).toHaveBeenCalledExactlyOnceWith(approval.operationId());
    await approval.release();
    expect(calls.abandon).not.toHaveBeenCalled();
    expect(calls.release).toHaveBeenCalledOnce();
  });
});
