// Only the explicit browser QA fixture contains a local watch.
const ticket = "54d49142-77fe-4995-b2b4-5a006c87a832";
let observed = 0;
export function prChecksFixture(params: Record<string, unknown>, requestId: string) {
  const query = new URLSearchParams(location.search);
  const mode = query.get("prChecks");
  const cursor = params.cursor as { ticket: string; offset: number } | undefined;
  const reject = { ok: false, requestId, error: { code: "PREVIEW_STALE", messageKey: "orch.error.previewStale" } };
  if (query.get("fleetFixture") !== "run-tools" || !["1", "changed"].includes(mode ?? "")
    || params.generation !== "browser-stub-gen-1" || params.runId !== "run-billing-1" || params.taskId !== "T-141"
    || params.repoId !== "example/widget" || params.mode !== "checks" || Object.keys(params).length !== (cursor ? 7 : 6)
    || (cursor && (cursor.ticket !== ticket || cursor.offset !== 16 || Object.keys(cursor).length !== 2))) return reject;
  const states: Record<number, string> = { 9: "observed", 10: "waiting", 11: "paused", 12: "failed", 13: "terminated" };
  const status = typeof params.prNumber === "number" && states[params.prNumber];
  if (!status || (cursor && (status !== "observed" || observed <= 0))) return reject;
  if (!cursor) observed = Date.now() - 250;
  const head = (cursor && mode === "changed" ? "b" : "a").repeat(40);
  const all = Array.from({ length: 17 }, (_, i) => ({
    id: String(101 + i),
    name: i === 2 ? null : i === 16 ? "Windows CLI" : "Matrix " + (i + 1),
    state: i === 0 ? "failure" : i === 1 ? "running" : i === 2 ? "neutral" : "success",
  }));
  return { ok: true, requestId, seq: "16", result: {
    status, generation: params.generation, runId: params.runId, taskId: params.taskId, head,
    repoId: params.repoId, prNumber: params.prNumber, failures: status === "failed" ? 2 : 0,
    nextPollAtMs: status === "waiting" ? null : observed + 30_000,
    ...(status === "observed" && { report: {
      ticket, observedAtMs: observed, expiresAtMs: observed + 30_000, offset: cursor ? 16 : 0, total: 17,
      next: cursor ? null : 16, checks: cursor ? all.slice(16) : all.slice(0, 16), excluded: 1,
      totals: { passed: 14, attention: 1, pending: 1, other: 1 },
      reviews: { approved: 1, changesRequested: 1, commented: 2, dismissed: 0, other: 0, previous: 3, unlinked: 1 },
      issueComments: 8, inlineComments: 3,
    } }),
  } };
}
