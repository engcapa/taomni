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

interface RefreshState {
  id: string;
  number: number;
  at: number;
  expires: number;
}

let session: RefreshState | undefined;
let saved: Record<string, unknown> = { mode: "settings" };
export function refreshFixture(params: Record<string, unknown>, requestId: string) {
  const query = new URLSearchParams(location.search);
  const target = params.target as Record<string, unknown>;
  const op = params.operation as Record<string, unknown>;
  const error = (messageKey: string) => ({ ok: false, requestId, error: { code: "PREVIEW_STALE", messageKey } });
  const invalid = () => error("orch.error.previewStale");
  const reply = (result: Record<string, unknown>) => ({ ok: true, requestId, seq: "17", result });
  if (params.mode !== "manual" || query.get("fleetFixture") !== "run-tools" || query.get("prRefresh") !== "1" || !target || !op
    || target.generation !== "browser-stub-gen-1" || target.runId !== "run-billing-1" || target.taskId !== "T-141"
    || target.repoId !== "example/widget" || typeof target.prNumber !== "number" || ![9, 20, 21, 22, 23].includes(target.prNumber)
    || Object.keys(params).length !== 3 || Object.keys(target).length !== 5) return invalid();
  const n = target.prNumber;
  const head = "a".repeat(40);
  if (op.type === "review" && Object.keys(op).length === 1) {
    if (n === 20) return error("orch.error.prRateLimited");
    session = { id: crypto.randomUUID(), number: n, expires: Date.now() + 60_000, at: 0 };
    return reply({ status: "review", ticket: session.id, head, target, route: saved, authenticated: false, expiresAtMs: session.expires });
  }
  if (!session || session.number !== n || op.ticket !== session.id) return invalid();
  if (op.type === "stop") {
    session = undefined;
    return reply({ status: "stopped", ticket: op.ticket, target });
  }
  if (op.type === "fetch") {
    if (session.at || session.expires <= Date.now() || !op.route || op.confirmed !== true || op.head !== head
      || Object.keys(op).length !== 5) return invalid();
    saved = op.route as Record<string, unknown>;
    session.at = Date.now() - 100;
    if (n === 21) return error("orch.error.prHeadChanged");
    if (n === 22) return error("orch.error.proxyUnavailable");
  } else if (op.type !== "next" || op.offset !== 16 || !session.at || Object.keys(op).length !== 3) return invalid();
  const last = op.type === "next";
  const checks = Array.from({ length: 17 }, (_, i) => ({
    name: i === 16 ? "Fixture lint" : "Fixture build " + (i + 1),
    id: String(301 + i), state: i === 0 ? "running" : "success",
  }));
  return reply({ status: "manual", page: {
    ...target, head: last && n === 23 ? "b".repeat(40) : head, status: "observed", failures: 0, nextPollAtMs: null,
    report: {
      ticket: session.id, observedAtMs: session.at, expiresAtMs: session.at + 30_000,
      offset: last ? 16 : 0, next: last ? null : 16, total: 17,
      checks: last ? checks.slice(16) : checks.slice(0, 16), excluded: 0,
      totals: { passed: 16, attention: 0, pending: 1, other: 0 },
      reviews: { approved: 0, changesRequested: 0, commented: 1, dismissed: 0, other: 0, previous: 1, unlinked: 0 },
      issueComments: 3, inlineComments: 0,
    },
  } });
}

export function resetPrChecksFixture() {
  session = undefined;
  observed = 0;
  saved = { mode: "settings" };
}
