// Independent renderer-only dispatch holds. Nothing is scheduled or executed.
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../lib/orchestration/ipc";
import type { StubState } from "./orchestrationSeed";

const query = () => new URLSearchParams(location.search);
const enabled = () => query().get("fleetFixture") === "dispatch-gate";
const versions = new WeakMap<StubState, number>();
const gateId = (version: number) => "gate-main-" + version.toString(16).padStart(32, "0");
function expected(state: StubState) {
  const version = versions.get(state) ?? 1;
  return {
    writer: "inst-" + "b".repeat(32), generation: state.generation, vaultEpoch: "8",
    runId: "run-checkout-2", taskId: "T-147", taskRevision: String(version),
    gateId: version % 2 ? null : gateId(version), revision: version % 2 ? null : "1",
  };
}

export function withGateFixture(state: StubState, snapshot: OrchestrationSubscriptionSnapshot) {
  if (!enabled()) return snapshot;
  const review = expected(state);
  const started = !review.gateId && review.taskRevision !== "1" && query().get("gateStart") === "immediate";
  const tasks = snapshot.tasks.map<OrchestrationTask>((row) => row.id !== review.taskId ? row : {
    ...row, planOnly: false, slotHeld: started, activeDispatchId: started ? "disp-checkout-1" : null,
    attemptCount: started ? 1 : 0, dispatchState: started ? "active" : null,
    state: started ? "running" : review.gateId ? "blocked_dependency" : "ready",
    revision: started ? String(Number(review.taskRevision) + 1) : review.taskRevision,
    ...(started ? {} : { dispatchGate: review }),
  });
  return { ...snapshot, windowLabel: "main", capabilities: ["gate.create"], tasks };
}

export function gateFixture(state: StubState, command: string, params: Record<string, unknown>, requestId: string) {
  const review = expected(state);
  const input = params.expected as Record<string, unknown>;
  const version = versions.get(state) ?? 1;
  const valid = review.gateId
    ? command === "gate.resolve" && Object.keys(params).length === 4 && params.gateId === review.gateId
      && params.revision === review.revision && params.decision === "allow"
    : command === "gate.create" && Object.keys(params).length === 1
      && (version === 1 || query().get("gateStart") !== "immediate");
  if (!enabled() || !valid || !input || Object.keys(input).length !== 8
    || Object.entries(review).some(([key, value]) => input[key] !== value)) {
    return { ok: false, requestId, error: { code: "CONFLICT", retryable: false, messageKey: "orch.error.previewStale" } };
  }
  versions.set(state, version + 1);
  return { ok: true, requestId, seq: String(state.seq), result: {
    runId: review.runId, taskId: query().get("gateReceipt") === "conflict" ? "T-elsewhere" : review.taskId,
    gateId: review.gateId ?? gateId(version + 1), revision: review.gateId ? "2" : "1",
    state: review.gateId ? "approved" : "open",
  } };
}
