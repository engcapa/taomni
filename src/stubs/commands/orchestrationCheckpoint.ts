// The renderer can review a sample list. It cannot confirm a Git effect.
export function checkpointFixture(params: Record<string, unknown>, requestId: string) {
  const { threadId, turnId, quotaReview, confirmed } = params;
  const review = "b7983e6e-8851-4785-8d38-b6e0bafea393";
  const base = { threadId, turnId, review };
  const prefix = "refs/taomni/checkpoints/" + threadId + "/";
  const receipt = new URLSearchParams(window.location.search).get("checkpointReceipt");
  if (receipt === "1" || receipt === "partial") {
    if (params.mode === "new_worktree") {
      return { ok: false, requestId, error: { messageKey: "orch.error.checkpointChanged" } };
    }
    const skippedFiles = receipt === "partial" ? [
      "oversized:src/main.ts", "oversized:src/index.ts", "oversized:private/example.md",
      "symlink:docs/README.md", "lfs:assets/logo.png", "unreadable:src/App.tsx",
      "unreadable:.env", "unrepresentable:ffeeab", "index_error:scripts/build.sh",
    ] : [];
    return { ok: true, requestId, next: "idempotent_replay", result: {
      threadId, turnId, refName: prefix + turnId, treeOid: "c".repeat(40),
      includedFiles: 1, skippedFiles, prunedRefs: [], completeness: skippedFiles.length ? "partial" : "complete",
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
