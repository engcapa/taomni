import type { ArchiveTarget } from "../../lib/orchestration/artifactRetirement";
import type { Operation } from "../../lib/orchestration/worktreeRecovery";

let bound: { review: string; generation: string; worktreeId: string } | undefined;

export function checkoutFixture(request: ArchiveTarget & { command: { operation: Operation } }, generation: string) {
  if (request.generation !== generation || request.runId !== "run-billing-1"
    || new URLSearchParams(location.search).get("cleanup") !== "1") throw new Error();
  const target = { generation, runId: request.runId };
  const operation = request.command.operation;
  const row = (i: number) => ({
    worktreeId: "wt-d-" + String(i).padStart(2, "0"), taskId: "T-" + (140 + i), quarantined: i === 2,
    state: i === 3 ? "protected" : i === 4 ? "observed" : "check",
  });
  if (operation.type === "list") {
    if (operation.after !== null && operation.after !== row(10).worktreeId) throw new Error();
    return { ...target, status: "list", archivedAtMs: 1700000005000, more: !operation.after,
      items: operation.after ? [row(11)] : Array.from({ length: 10 }, (_, i) => row(i + 1)) };
  }
  if (operation.type === "dismiss") {
    if (bound?.review !== operation.review || bound.generation !== generation) throw new Error();
    bound = undefined;
    return { ...target, status: "dismissed", review: operation.review };
  }
  const worktreeId = operation.worktreeId;
  if (![row(1).worktreeId, row(2).worktreeId].includes(worktreeId)) return { ...target, status: "protected", worktreeId };
  const known = worktreeId === row(2).worktreeId;
  const { taskId, quarantined } = row(known ? 2 : 1);
  const dispatchId = worktreeId.slice(3);
  const decision = known ? "closeReceipt" : "recordAbsence";
  const selected = { ...target, taskId, quarantined, worktreeId, decision, dispatchId };
  if (operation.type === "inspect") {
    const review = crypto.randomUUID();
    bound = { review, worktreeId, generation };
    return { ...selected, status: "review", review, expiresAtMs: Date.now() + 60000,
      startedAtMs: 1700000000000, verifiedAtMs: known ? 1700000003000 : null,
      repoRoot: "/disposable/source", checkout: "/disposable/trees/" + request.runId + "/" + dispatchId,
      branch: "taomni/attempt/" + dispatchId, head: "a".repeat(40) };
  }
  if (!operation.confirmed || bound?.review !== operation.review || bound.worktreeId !== worktreeId
    || bound.generation !== generation || decision !== operation.decision) throw new Error();
  bound = undefined;
  return { ...selected, review: operation.review, filesChanged: false, status: known ? "receiptClosed" : "absenceRecorded" };
}
