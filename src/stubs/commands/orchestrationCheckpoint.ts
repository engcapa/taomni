// The renderer can review a sample list. It cannot confirm a Git effect.
export function checkpointFixture(params: Record<string, unknown>, requestId: string) {
  const { threadId, turnId, quotaReview, confirmed } = params;
  const review = "b7983e6e-8851-4785-8d38-b6e0bafea393";
  const base = { threadId, turnId, review };
  const prefix = "refs/taomni/checkpoints/" + threadId + "/";
  if (new URLSearchParams(window.location.search).get("checkpointReceipt") === "1") {
    if (params.mode === "new_worktree") {
      return { ok: false, requestId, error: { messageKey: "orch.error.checkpointChanged" } };
    }
    return { ok: true, requestId, next: "idempotent_replay", result: {
      threadId, turnId, refName: prefix + turnId, treeOid: "c".repeat(40),
      includedFiles: 1, skippedFiles: [], prunedRefs: [], completeness: "complete",
    } };
  }
  if (quotaReview === undefined && confirmed === undefined) {
    return { ok: true, requestId, result: { ...base, status: "quotaReview", expiresAtMs: Date.now() + 60000,
      treeOid: "b".repeat(40), refName: prefix + turnId, quota: 50, repoQuota: 500,
      candidates: [{ refName: prefix + "old-example", treeOid: "a".repeat(40), createdAtMs: 1700000000000 }] } };
  }
  if (quotaReview === review && confirmed === false) {
    return { ok: true, requestId, result: { ...base, status: "dismissed" } };
  }
  return { ok: false, requestId, error: { messageKey: "orch.error.checkpointChanged" } };
}
