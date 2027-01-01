import type { OrchestrationRun, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "./ipc";

export interface TaskFlow {
  blockedDownstream: number;
  waitingOn: number;
  failedDependencies: number;
  gates: { open: number; denied: number; expired: number; approved: number };
}

export type TaskFlows = ReadonlyMap<string, TaskFlow>;

const taskStates = new Set(["pending", "ready", "running", "waiting_input", "blocked_dependency",
  "completed", "failed", "cancelled", "circuit_broken"]);
const interrupted = new Set(["failed", "cancelled", "circuit_broken"]);
const key = (value: unknown): value is string => typeof value === "string" && !!value;
const count = (value: number) => Number.isInteger(value) && value >= 0 && value <= 0xffffffff;

function counts(flow: TaskFlow | undefined): TaskFlow | null {
  if (!flow || typeof flow !== "object" || Array.isArray(flow) || Object.keys(flow).length !== 4) return null;
  const { blockedDownstream, waitingOn, failedDependencies, gates } = flow;
  if (!gates || typeof gates !== "object" || Array.isArray(gates) || Object.keys(gates).length !== 4) return null;
  const { open, denied, expired, approved } = gates;
  if (![blockedDownstream, waitingOn, failedDependencies, open, denied, expired, approved].every(count)) return null;
  return { blockedDownstream, waitingOn, failedDependencies, gates: { open, denied, expired, approved } };
}

// Check only the complete subscription, never the search results. Do not
// reconstruct an omitted projection from the graph or from open approvals.
export function taskFlows(snap: OrchestrationSubscriptionSnapshot): TaskFlows | null {
  if (snap.windowLabel !== "main" || !key(snap.generation) || !key(snap.subscriptionId) ||
    !/^sub-[a-f0-9]{32}$/.test(snap.subscriptionId) || !snap.tasks.some((task) => task.flow !== undefined)) return null;

  const runs = new Map<string, boolean>();
  for (const run of snap.runs) runs.set(run.id, !runs.has(run.id));
  const tasks = new Map<string, OrchestrationTask>();
  const verified = new Map<string, TaskFlow>();
  for (const task of snap.tasks) {
    if (!key(task.id) || !key(task.runId) || tasks.has(task.id) || !Array.isArray(task.dependsOn)) return null;
    tasks.set(task.id, task);
    const flow = counts(task.flow);
    if (flow && runs.get(task.runId) && taskStates.has(task.state)) verified.set(task.id, flow);
  }

  const blocked = new Map<string, number>();
  for (const task of tasks.values()) {
    let waiting = 0;
    let failed = 0;
    for (const id of new Set(task.dependsOn)) {
      if (!key(id)) return null;
      const source = tasks.get(id);
      if (!source) {
        verified.delete(task.id);
        continue;
      }
      if (task === source || task.runId !== source.runId || !taskStates.has(task.state) || !taskStates.has(source.state)) {
        verified.delete(task.id);
        verified.delete(id);
        continue;
      }
      if ((task.state !== "pending" && task.state !== "blocked_dependency") || source.state === "completed") continue;
      blocked.set(id, (blocked.get(id) ?? 0) + 1);
      waiting++;
      if (interrupted.has(source.state)) failed++;
    }
    const flow = verified.get(task.id);
    if (flow && (flow.waitingOn !== waiting || flow.failedDependencies !== failed)) verified.delete(task.id);
  }
  for (const [id, flow] of verified) {
    if (flow.blockedDownstream !== (blocked.get(id) ?? 0)) verified.delete(id);
  }
  return verified;
}

export function withoutTaskFlow(task: OrchestrationTask): OrchestrationTask {
  if (!Object.hasOwn(task, "flow")) return task;
  const { flow, ...rest } = task;
  return rest;
}

export function blockingGates(flow?: TaskFlow) {
  return flow ? flow.gates.open + flow.gates.expired + flow.gates.denied : 0;
}

export function flowNext(task: OrchestrationTask, run: OrchestrationRun | undefined, flow: TaskFlow) {
  if (task.operationId || task.uiKind === "unknown" || task.failureReason === "EFFECT_UNKNOWN" ||
    task.acpRecovery === "unverified" || task.acpInterruption === "unconfirmed") return "orchestration.flowOutcome";
  if (run?.state !== "active" || task.state === "completed" || interrupted.has(task.state)) return "orchestration.flowHistory";
  if (task.uiKind === "approve") return "orchestration.flowApproval";
  if (task.uiKind === "ask") return "orchestration.flowQuestion";
  if (task.uiKind === "handoff") return "orchestration.flowHandoff";
  if (task.state === "waiting_input") return "orchestration.flowInput";
  if (task.state === "running") return "orchestration.flowProgress";
  if (flow.failedDependencies) return "orchestration.flowFailedNext";
  if (blockingGates(flow)) return "orchestration.flowGateNext";
  if (flow.waitingOn) return "orchestration.flowWait";
  if (task.planOnly) return "orchestration.flowPlan";
  return "orchestration.flowSchedule";
}
