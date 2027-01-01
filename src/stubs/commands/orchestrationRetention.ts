// Browser-only archive projection. No disk or live ledger is reachable.
let pending = "";
let removed = false;
let skipped = false;
let eligible = false;
let deadline = 0;
let policy = { auditDays: 90, usageDays: 92, contentDays: 30 };

export function resetRetentionFixture() {
  pending = "";
  removed = false;
  skipped = false;
  eligible = false;
  policy = { auditDays: 90, usageDays: 92, contentDays: 30 };
}

export function retentionFixture(params: Record<string, unknown>, requestId: string, generation: string) {
  const refuse = () => ({ ok: false, requestId, error: { messageKey: "orch.error.previewOnly" } });
  const runId = "run-billing-1";
  const query = new URLSearchParams(window.location.search);
  if (query.get("fleetFixture") !== "archived-run"
    || params.generation !== generation || params.runId !== runId) return refuse();
  if (params.mode === "preview") {
    pending = crypto.randomUUID();
    deadline = Date.now() + 300000;
    const page = query.get("managedHistory") === "skipped";
    const empty = page && !skipped;
    const history = page || query.get("managedHistory") === "1";
    skipped ||= page;
    eligible = !empty && !removed && policy.contentDays <= 30;
    return { ok: true, requestId, result: { runId, policy, previewId: pending, expiresAtMs: deadline,
      items: !eligible ? [] : [{ kind: history ? "history" : "message", id: "d".repeat(64) }],
      protectedWorktrees: [{ id: "wt-disp-143", artifactRef: "refs/taomni/artifacts/archived/disp-143" }],
      unverifiedHistory: empty ? 100 : history ? 2 : 0,
      protectedUsage: 1, protectedSnapshots: 2, backupsChanged: false, more: empty, index: "transient" } };
  }
  if (!pending || deadline <= Date.now() || params.previewId !== pending || params.confirm !== true) return refuse();
  pending = "";
  if (params.mode === "policy") {
    policy = params.policy as typeof policy;
    return { ok: true, requestId, result: { runId, mode: "policy", expired: 0, policy } };
  }
  if (params.mode !== "apply" || !eligible) return refuse();
  removed = true;
  return { ok: true, requestId, result: { runId, mode: "apply", expired: 1, more: false, digest: "e".repeat(64),
    ...(["1", "skipped"].includes(query.get("managedHistory") ?? "") ? { historyIntent: crypto.randomUUID(), executeBefore: deadline, historyAfter: "" } : {}),
  } };
}
