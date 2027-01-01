// Only the renderer fixture carries these example names. No Git operation
// or directory enumeration takes place in the browser preview.
export function branchesFixture(params: Record<string, unknown>, requestId: string) {
  const query = new URLSearchParams(window.location.search);
  const scenario = query.get("branches");
  const cursor = params.cursor as { offset: number; proof: string } | undefined;
  const denied = { ok: false, requestId, result: undefined,
    error: { code: "PREVIEW_STALE", retryable: false, messageKey: "orch.error.branchIdentityChanged" } };
  const proof = "b".repeat(64);
  if (query.get("fleetFixture") !== "run-tools" || (scenario !== "1" && scenario !== "changed")
    || params.action !== "git.list_branches" || params.runId !== "run-billing-1"
    || params.taskId !== "T-141" || params.dispatchId !== "disp-141" || params.confirmed !== true
    || Object.keys(params).length !== (cursor ? 6 : 5)
    || (cursor && (scenario === "changed" || cursor.offset !== 16 || cursor.proof !== proof))) return denied;
  const offset = cursor ? cursor.offset : 0;
  const names = ["feature/docs.v2", "main", ...Array.from({ length: 15 }, (_, i) => "release/r" + String(i).padStart(2, "0")),
    "taomni/attempt/current", "topic/review"];
  return { ok: true, requestId, seq: "32", result: {
    action: "git.list_branches", runId: params.runId, taskId: params.taskId, dispatchId: params.dispatchId,
    review: "a".repeat(64), offset, total: names.length, next: offset ? null : { offset: 16, proof },
    entries: names.slice(offset, offset + 16).map((name) => ({ name, current: name === "taomni/attempt/current" })),
  } };
}
