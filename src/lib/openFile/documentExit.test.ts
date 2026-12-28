import { describe, expect, it, vi } from "vitest";
import { prepareDocumentExitApproval, type DocumentExitParticipant } from "./documentExitApproval";

function fixture() {
  return {
    prepare: vi.fn(async () => true),
    verify: vi.fn(() => true),
    operationId: vi.fn((): string | undefined => "approved-operation"),
    finalize: vi.fn(async () => undefined),
    release: vi.fn(async () => undefined),
  } satisfies DocumentExitParticipant;
}

describe("Core document exit approval", () => {
  it("does not claim a participant which refused preparation", async () => {
    const owner = fixture();
    owner.prepare.mockResolvedValueOnce(false);
    expect(await prepareDocumentExitApproval(owner)).toBeNull();
    expect(owner.finalize).not.toHaveBeenCalled();
    expect(owner.release).not.toHaveBeenCalled();
  });

  it("rechecks the held participant and cannot reuse a cancelled approval", async () => {
    const owner = fixture();
    const approval = (await prepareDocumentExitApproval(owner))!;
    expect(approval.isCurrent()).toBe(true);
    expect(approval.operationId()).toBe("approved-operation");
    owner.verify.mockReturnValueOnce(false);
    expect(approval.isCurrent()).toBe(false);
    await approval.release();
    await approval.release();
    await approval.finalize();
    expect(approval.isCurrent()).toBe(false);
    expect(approval.operationId()).toBeUndefined();
    expect(owner.release).toHaveBeenCalledOnce();
    expect(owner.finalize).not.toHaveBeenCalled();
  });

  it("cannot substitute a different operation for the prepared receipt", async () => {
    const owner = fixture();
    const approval = (await prepareDocumentExitApproval(owner))!;
    owner.operationId.mockReturnValue("replacement-operation");
    expect(approval.isCurrent()).toBe(false);
    expect(approval.operationId()).toBe("approved-operation");
    await approval.finalize();
    await approval.release();
    expect(owner.finalize).toHaveBeenCalledWith("approved-operation");
    expect(owner.release).toHaveBeenCalledWith("approved-operation");
    expect(owner.release).toHaveBeenCalledOnce();
  });

  it("finalizes only once and leaves restart cleanup idempotent", async () => {
    const owner = fixture();
    const approval = (await prepareDocumentExitApproval(owner))!;
    await approval.finalize();
    await approval.finalize();
    expect(approval.isCurrent()).toBe(false);
    expect(approval.operationId()).toBeUndefined();
    await approval.release();
    await approval.release();
    expect(owner.finalize).toHaveBeenCalledOnce();
    expect(owner.release).toHaveBeenCalledOnce();
  });

  it("releases the held participant when finalization fails without a second commit", async () => {
    const owner = fixture();
    owner.finalize.mockRejectedValueOnce(new Error("finalization-refused"));
    const approval = (await prepareDocumentExitApproval(owner))!;
    await expect(approval.finalize()).rejects.toThrow("finalization-refused");
    await approval.release();
    await approval.finalize();
    expect(owner.release).toHaveBeenCalledOnce();
    expect(owner.finalize).toHaveBeenCalledOnce();
  });
});
