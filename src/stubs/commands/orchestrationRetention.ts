// Browser-only archive projection. No disk or live ledger is reachable.
let pending = "";
let removed = false;
let policy = { auditDays: 90, usageDays: 92, contentDays: 30 };

export function resetRetentionFixture() {
  pending = "";
  removed = false;
  policy = { auditDays: 90, usageDays: 92, contentDays: 30 };
}

export function retentionFixture(params: Record<string, unknown>, requestId: string, generation: string) {
  const refuse = () => ({ ok: false, requestId, error: { messageKey: "orch.error.previewOnly" } });
  const runId = "run-billing-1";
  const query = new URLSearchParams(window.location.search);
  if (query.get("fleetFixture") !== "archived-run"
    || params.generation !== generation || params.runId !== runId) return refuse();
  if (params.mode === "preview") {
    pending = requestId;
    return { ok: true, requestId, result: { runId, policy, previewId: pending, expiresAtMs: Date.now() + 300000,
      items: removed || policy.contentDays > 30 ? [] : [{ kind: query.get("managedHistory") === "1" ? "history" : "message", id: "d".repeat(64) }],
      protectedWorktrees: [{ id: "archived-tree", artifactRef: "refs/taomni/artifacts/archived" }],
      unverifiedHistory: query.get("managedHistory") === "1" ? 2 : 0,
      protectedUsage: 1, protectedSnapshots: 2, backupsChanged: false, more: false, index: "transient" } };
  }
  if (!pending || params.previewId !== pending || params.confirm !== true) return refuse();
  pending = "";
  if (params.mode === "policy") {
    policy = params.policy as typeof policy;
    return { ok: true, requestId, result: { runId, mode: "policy", expired: 0, policy } };
  }
  if (params.mode !== "apply" || removed || policy.contentDays > 30) return refuse();
  removed = true;
  return { ok: true, requestId, result: { runId, mode: "apply", expired: 1, more: false } };
}
