// Explicit renderer example. Uses neither the Web nor the system clipboard.
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import { loadStubVault } from "./vault";

const id = "task-22222222222242229222222222222222";
const runId = "run-11111111111141118111111111111111";
let owner: { generation: string; subscriptionId: string } | undefined;

export function subscribeTaskCopy(snapshot: OrchestrationSubscriptionSnapshot) {
  const task = snapshot.tasks.find((t) => t.id === "T-141");
  const run = snapshot.runs.find((r) => r.id === task?.runId);
  if (!task || !run) return;
  owner = { generation: snapshot.generation, subscriptionId: snapshot.subscriptionId };
  snapshot.windowLabel = "main";
  snapshot.tasks = [{ ...task, id, runId, revision: "7", createdAtMs: 100, updatedAtMs: 120,
    state: "completed", uiKind: "done", slotHeld: false, planOnly: false, activeDispatchId: null, dispatchState: null }];
  snapshot.runs = [{ ...run, id: runId, state: "active" }];
  snapshot.capabilities = ["clipboard.taskReference"];
  snapshot.approvals = [];
  snapshot.questions = [];
}

export function taskCopyFixture(params: Record<string, unknown>, requestId: string) {
  const query = new URLSearchParams(location.search);
  const ref = params.taskReference as Record<string, unknown> | undefined;
  const at = ref?.reviewedAtMs;
  if (query.get("fleetFixture") !== "task-copy" || !owner || !ref || loadStubVault().state !== "unlocked"
    || ref.subscriptionId !== owner.subscriptionId || ref.generation !== owner.generation || ref.runId !== runId
    || ref.revision !== "7" || ref.createdAtMs !== 100 || ref.updatedAtMs !== 120
    || typeof at !== "number" || !Number.isSafeInteger(at) || at > Date.now() || Date.now() - at >= 60_000
    || params.text !== id || params.humanConfirmed !== true || Object.keys(params).length !== 4
    || Object.keys(ref).length !== 7 || query.get("outcome") === "lost") {
    return { ok: false, requestId, error: { code: "DENIED", retryable: false, messageKey: "denied" } };
  }
  return { ok: true, requestId, seq: "10", result: { written: true, bytes: id.length, sanitized: false } };
}
