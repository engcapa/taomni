import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import type { Review, ReviewNote } from "../../lib/orchestration/reanchor";
import type { StubState } from "./orchestrationSeed";

const enabled = () => new URLSearchParams(location.search).get("fleetFixture") === "diff-reanchor";
const taskId = "T-141";
const review: Review = {
  id: "snap-current", path: "src/payments/callback_v2.ts", oldPath: "src/payments/callback.ts",
  baseBlob: "b".repeat(40), reviewedBlob: "d".repeat(40), viewed: false,
  lines: [
    { line: 1, kind: "ctx", text: "function callback() {" },
    { line: 2, kind: "del", text: "  const key = event.id;" },
    { line: 2, kind: "add", text: "  const key = payment.id;" },
    { line: 3, kind: "ctx", text: "  check(key);" },
    { line: 4, kind: "add", text: "  update(key);" },
    { line: 5, kind: "add", text: "  check(key);" },
    { line: 6, kind: "ctx", text: "}" },
    { line: 7, kind: "del", text: "// removed" },
  ],
};
const previous: ReviewNote = {
  taskId, id: "outdated-payment", snapshotId: "snap-original", filePath: "src/payments/callback.ts",
  startLine: 2, endLine: 3, originalSnippet: "  const key = event.id;\n  check(key);",
  baseBlob: "a".repeat(40), reviewedBlob: "c".repeat(40), body: "Check the callback key.",
  revision: "1", side: "modified", status: "outdated",
};

const annotations = new WeakMap<StubState, ReviewNote[]>();

export function withReviewFixture(state: StubState, snapshot: OrchestrationSubscriptionSnapshot) {
  if (!enabled()) return snapshot;
  if (!annotations.has(state)) annotations.set(state, [previous]);
  return {
    ...snapshot, capabilities: ["diff.reanchor", "diff-review", "plan-review"], windowLabel: "main",
    tasks: snapshot.tasks.map((task) => task.id === taskId ? { ...task, review: structuredClone(review) } : task),
    annotations: structuredClone(annotations.get(state)),
  };
}

function matches(source: unknown, expected: Record<string, unknown>) {
  if (!source || typeof source !== "object" || Object.keys(source).length !== Object.keys(expected).length) return false;
  return Object.entries(expected).every(([key, value]) => (source as Record<string, unknown>)[key] === value);
}

export function reviewFixture(state: StubState, command: string, params: Record<string, unknown>, requestId: string) {
  if (!enabled() || !["review.resolve", "review.annotate"].includes(command)) return;
  const denied = { ok: false, requestId, error: { code: "CONFLICT", retryable: false } };
  if (annotations.get(state)?.[0]?.status !== "outdated" || params.taskId !== taskId
    || params.generation !== state.generation) return denied;
  const { id, snapshotId, revision, filePath, baseBlob, reviewedBlob, startLine, endLine, body } = previous;
  const next: ReviewNote[] = [{ ...previous, revision: "2", status: "resolved", originalSnippet: null }];
  if (command === "review.resolve") {
    if (!matches(params, { generation: state.generation, taskId, id, snapshotId, revision, currentSnapshotId: review.id })) return denied;
  } else {
    const first = params.startLine;
    const last = params.endLine;
    if (typeof params.id !== "string" || !params.id || params.id === id || params.snapshotId !== review.id
      || typeof first !== "number" || typeof last !== "number" || !Number.isInteger(first) || !Number.isInteger(last)
      || first < 1 || last < first || last > 6 || "body" in params || params.filePath !== review.path
      || params.baseBlob !== review.baseBlob || params.reviewedBlob !== review.reviewedBlob
      || !matches(params.reanchor, { id, snapshotId, revision, filePath, baseBlob, reviewedBlob, startLine, endLine, body })) return denied;
    next.push({
      taskId, id: params.id, snapshotId: review.id, filePath: review.path, startLine: first, endLine: last,
      baseBlob: review.baseBlob!, reviewedBlob: review.reviewedBlob!, body, status: "draft", revision: "1", side: "modified",
    });
  }
  annotations.set(state, next);
  return { ok: true, requestId, seq: String(state.seq), result: { taskId } };
}
