import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { checkWinnerBranchResult, checkWinnerCommit, confirmWinnerRecovery, reviewWinnerCommit, reviewWinnerRecovery, saveWinnerCommit } from "./raceCommit";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const wire = vi.mocked(invoke);
const target = {
  subscriptionId: "sub-" + "a".repeat(32), raceId: "r", taskId: "winner",
  dispatchId: "d", revision: "19", eventSeq: "9007199254740993",
};
const envelope = { generation: "g", runId: "run" };
const route = { target, againstRunBase: "main" };
const scope = { ...envelope, ...route };
const candidate = {
  reference: "refs/taomni/candidates/winner/d",
  parent: "a".repeat(40), tree: "b".repeat(40), object: "d42750e5d8f4da0d204a5a199dc2b7da187f3743",
  timestamp: 1700000000, author: "Taomni review <candidate@taomni.invalid>", subject: "Review saved race winner",
};
const another = { ...candidate, parent: "a".repeat(64), tree: "b".repeat(64),
  object: "dd9ea681493c36b917be4f1bdc8ae88eb343af430891e6cc77390f8849191aea" };
const now = 1_800_000_000_000;
const review = "99b8b630-f71b-4705-83d9-d7b7910f7d2c";
const saved = { ...envelope, ...target, againstRunBase: "main", candidate, branchUse: "free", status: "saved" };
const ready = { ...saved, status: "ready", review, expiresAtMs: now + 60_000 };

beforeEach(async () => {
  wire.mockReset();
  vi.stubGlobal("crypto", (await vi.importActual<{ webcrypto: Crypto }>("node:crypto")).webcrypto);
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(now);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function receiveReady(patch: Record<string, unknown> = {}) {
  wire.mockResolvedValueOnce({ ...ready, ...patch });
  return reviewWinnerCommit(scope, candidate);
}

it("sends only the bound object for review, then a separate confirmed token exactly once", async () => {
  const proof = await receiveReady();
  const object = candidate.object;
  expect(wire).toHaveBeenLastCalledWith("orchestration_artifact_retirement", {
    request: { ...envelope, command: { type: "reviewWinnerCommit", ...route, object } },
  });
  wire.mockResolvedValueOnce({ ...saved, branchUse: "inUse" });
  vi.setSystemTime(ready.expiresAtMs - 1);
  expect(await saveWinnerCommit(scope, proof)).toEqual({ candidate, status: "saved", branchUse: "inUse" });
  expect(wire).toHaveBeenLastCalledWith("orchestration_artifact_retirement", {
    request: { ...envelope, command: { type: "saveWinnerCommit", ...route, object, review, confirmed: true } },
  });
  expect(wire).toHaveBeenCalledTimes(2);
});

it.each(["absent", "uncertain", "saved", "recoveryAvailable"])("checks %s independently without resending a preview or authorization", async (status) => {
  wire.mockResolvedValueOnce({ ...saved, candidate: another, status, branchUse: "unknown" });
  expect(await checkWinnerCommit(scope)).toEqual({ candidate: another, status, branchUse: "unknown" });
  expect(wire).toHaveBeenCalledExactlyOnceWith("orchestration_artifact_retirement", {
    request: { ...envelope, command: { type: "checkWinnerCommit", ...route } },
  });
});

it("rejects late, non-v4, enlarged and unbound reviews without attempting a save", async () => {
  for (const patch of [
    { review: review.toUpperCase() }, { review: review.replace("-47", "-17") },
    { review: review.replace("-83", "-c3") }, { review: 1 }, { expiresAtMs: now },
    { expiresAtMs: now + 1.5 }, { expiresAtMs: now + 60_001 }, { expiresAtMs: String(now + 1) },
    { status: "saved" }, { status: "uncertain" }, { status: "absent" }, { candidate: another },
  ]) await expect(receiveReady(patch)).rejects.toThrow("unverified");
  const proof = await receiveReady();
  wire.mockClear();
  for (const next of [
    { ...scope, generation: "new" }, { ...scope, runId: "other" }, { ...scope, againstRunBase: "release" },
    ...Object.keys(target).map((field) => ({ ...scope, target: { ...target, [field]: "other" } })),
  ]) await expect(saveWinnerCommit(next, proof)).rejects.toThrow("unverified");
  vi.setSystemTime(ready.expiresAtMs);
  await expect(saveWinnerCommit(scope, proof)).rejects.toThrow("unverified");
  expect(wire).not.toHaveBeenCalled();
});

it("rejects extra fields, altered owners, invented branch states and invalid private Git objects on all three commands", async () => {
  const proof = await receiveReady();
  for (const patch of [
    ...Object.keys(target).map((field) => ({ [field]: "other" })), { generation: "other" }, { runId: "other" },
    { againstRunBase: "release" }, { branchUse: "busy" }, { branchUse: true }, { branchUse: null },
    { extra: "unexpected" }, { candidate: { ...candidate, reference: "refs/heads/main" } },
    { candidate: { ...candidate, object: "c".repeat(40) } }, { candidate: { ...candidate, timestamp: 1 } },
    { candidate: { ...candidate, text: "unexpected" } },
  ]) {
    await expect(receiveReady(patch)).rejects.toThrow("unverified");
    wire.mockResolvedValueOnce({ ...saved, ...patch });
    await expect(saveWinnerCommit(scope, proof)).rejects.toThrow("unverified");
    wire.mockResolvedValueOnce({ ...saved, ...patch });
    await expect(checkWinnerCommit(scope)).rejects.toThrow("unverified");
  }
});

it("does not turn an ambiguous acknowledgement or a different valid object into success", async () => {
  const proof = await receiveReady();
  for (const patch of [{ candidate: another }, { status: "ready" }, { status: "pending" }, { review }]) {
    wire.mockResolvedValueOnce({ ...saved, ...patch });
    await expect(saveWinnerCommit(scope, proof)).rejects.toThrow("unverified");
    wire.mockResolvedValueOnce({ ...saved, ...patch });
    await expect(checkWinnerCommit(scope, candidate)).rejects.toThrow("unverified");
  }
  wire.mockResolvedValueOnce({ ...saved, status: "absent" });
  await expect(saveWinnerCommit(scope, proof)).rejects.toThrow("unverified");
  wire.mockResolvedValueOnce({ ...saved, status: "uncertain" });
  expect(await saveWinnerCommit(scope, proof)).toEqual({ candidate, status: "uncertain", branchUse: "free" });
});

it("separates read, exact pending-record review and confirmed recovery from any Git save", async () => {
  wire.mockResolvedValueOnce({ ...saved, status: "recoveryAvailable" });
  const check = await checkWinnerCommit(scope);
  expect(check).toEqual({ candidate, status: "recoveryAvailable", branchUse: "free" });
  wire.mockResolvedValueOnce({ ...ready, status: "recoveryReady" });
  const proof = await reviewWinnerRecovery(scope, check.candidate);
  expect(proof).not.toHaveProperty("review");
  expect(wire).toHaveBeenLastCalledWith("orchestration_artifact_retirement", {
    request: { ...envelope, command: { type: "reviewWinnerRecovery", ...route, object: candidate.object } },
  });
  wire.mockResolvedValueOnce({ ...saved, status: "recoveryClosed" });
  expect(await confirmWinnerRecovery(scope, proof)).toEqual({ candidate, status: "recoveryClosed", branchUse: "free" });
  expect(wire).toHaveBeenLastCalledWith("orchestration_artifact_retirement", {
    request: { ...envelope, command: { type: "confirmWinnerRecovery", ...route, object: candidate.object, review, confirmed: true } },
  });
  expect(wire).toHaveBeenCalledTimes(3);
});

it("rejects ordinary save reviews, stale ownership and mismatched recovery receipts", async () => {
  for (const patch of [
    { status: "ready" }, { status: "recoveryAvailable" }, { candidate: another },
    { subscriptionId: "sub-" + "b".repeat(32) }, { expiresAtMs: now },
  ]) {
    wire.mockResolvedValueOnce({ ...ready, status: "recoveryReady", ...patch });
    await expect(reviewWinnerRecovery(scope, candidate)).rejects.toThrow("unverified");
  }
  wire.mockResolvedValueOnce({ ...ready, status: "recoveryReady" });
  const proof = await reviewWinnerRecovery(scope, candidate);
  wire.mockClear();
  await expect(confirmWinnerRecovery({ ...scope, target: { ...target, revision: "20" } }, proof)).rejects.toThrow("unverified");
  expect(wire).not.toHaveBeenCalled();
  for (const patch of [{ status: "saved" }, { status: "recoveryAvailable" }, { status: "absent" }, { candidate: another }, { after: "unexpected" }]) {
    wire.mockResolvedValueOnce({ ...saved, status: "recoveryClosed", ...patch });
    await expect(confirmWinnerRecovery(scope, proof)).rejects.toThrow("unverified");
  }
  wire.mockResolvedValueOnce({ ...saved, status: "recoveryClosed" });
  await expect(checkWinnerCommit(scope)).rejects.toThrow("unverified");
  wire.mockResolvedValueOnce({ ...saved, status: "uncertain" });
  expect(await confirmWinnerRecovery(scope, proof)).toEqual({ candidate, status: "uncertain", branchUse: "free" });
  wire.mockClear();
  vi.setSystemTime(proof.expiresAtMs);
  await expect(confirmWinnerRecovery(scope, proof)).rejects.toThrow("unverified");
  expect(wire).not.toHaveBeenCalled();
});

it.each(["branchMatchesSaved", "branchAtOriginalBase", "branchElsewhere", "uncertain"])(
  "observes %s using only the current owner scope, without a target object or mutation",
  async (status) => {
    wire.mockResolvedValueOnce({ ...saved, status });
    expect(await checkWinnerBranchResult(scope, candidate)).toEqual({ candidate, status, branchUse: "free" });
    expect(wire).toHaveBeenCalledExactlyOnceWith("orchestration_artifact_retirement", {
      request: { ...envelope, command: { type: "checkWinnerBranchResult", ...route } },
    });
  },
);

it("requires the earlier verified private candidate and rejects claims of successful branch writes", async () => {
  for (const patch of [
    { candidate: another }, { status: "saved" }, { status: "applied" }, { reviewedTip: candidate.object },
    { againstRunBase: "elsewhere" }, { eventSeq: "9007199254740995" }, { branchUse: "exclusive" },
  ]) {
    wire.mockResolvedValueOnce({ ...saved, status: "branchMatchesSaved", ...patch });
    await expect(checkWinnerBranchResult(scope, candidate)).rejects.toThrow("unverified");
  }
});
