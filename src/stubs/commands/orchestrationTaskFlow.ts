import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../lib/orchestration/ipc";
import type { TaskFlow } from "../../lib/orchestration/taskFlow";

// Snapshot-only fixture. There is no Gate decision endpoint in this example.
export function subscribeTaskFlow(snapshot: OrchestrationSubscriptionSnapshot) {
  snapshot.windowLabel = "main";
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  const gates = { open: 0, denied: 0, expired: 0, approved: 0 };
  const counts = (blockedDownstream = 0, waitingOn = 0, failedDependencies = 0): TaskFlow =>
    ({ blockedDownstream, waitingOn, failedDependencies, gates: { ...gates } });
  const examples: Record<string, TaskFlow> = {
    "T-141": { ...counts(1), gates: { ...gates, open: 1 } },
    "T-142": counts(1),
    // T-143 intentionally omits the optional projection.
    "T-145": counts(1),
    "T-146": counts(1),
    "T-147": { ...counts(), gates: { open: 1, denied: 2, expired: 3, approved: 4 } },
  };
  const pending = (id: string, title: string, source: string, dependsOn: string[], failed: number): OrchestrationTask => {
    const { runId, createdAtMs, updatedAtMs } = snapshot.tasks.find((task) => task.id === source)!;
    return {
      id, runId, title, createdAtMs, updatedAtMs, agentId: "Codex", branch: "task/verify",
      state: failed ? "blocked_dependency" : "pending", attemptCount: 0, retryFailureStreak: 0,
      revision: "1", dependsOn, flow: counts(0, 2, failed),
    };
  };
  snapshot.tasks = [
    ...snapshot.tasks.map((task) => ({ ...task, dependsOn: [], ...(examples[task.id] && { flow: examples[task.id] }) })),
    pending("T-148", "Verify settlement follow-up", "T-145", ["T-145", "T-146"], 1),
    pending("T-149", "Check callback retries", "T-141", ["T-141", "T-142"], 0),
  ];
}
