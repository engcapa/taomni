import type { StoreApi } from "zustand";
import {
  orchestrationRequest, type OrchestrationResponse, type OrchestrationSubscriptionSnapshot, type OrchestrationTask,
} from "../lib/orchestration/ipc";
import { canReviewModel } from "../lib/orchestration/modelReview";
import { ownedRequest } from "./observedOwner";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore } from "./vaultStore";

function modelScope(scope?: string[]) {
  return Array.isArray(scope) && scope.length === 2 && scope.includes("worktree:read") && scope.includes("model.request");
}

function sequence(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9]\d{0,19})$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;
}

function pending(task: OrchestrationTask) {
  return task.planOnly === true && task.state === "ready" && !task.slotHeld && task.attemptCount === 0
    && task.parentTaskId == null && task.activeDispatchId == null && task.dispatchState == null && task.operationId == null
    && task.failureReason == null && (task.dependsOn === undefined || (Array.isArray(task.dependsOn) && !task.dependsOn.length))
    && sequence(task.revision)
    && modelScope(task.requestedScope);
}

// run.approve consumes one pending root. This checks the visible plan only.
// Core independently checks the pinned repository, grant and actual provider.
export function modelPlanOwner(state: State, id: string, shown?: OrchestrationTask) {
  const vault = useVaultStore.getState();
  if (!state.connected || state.loading || state.error || !sequence(state.watermarkSeq)
    || state.windowLabel !== "main" || !state.generation || !state.subscriptionId
    || state.settingsOpen || state.newRunOpen || state.page !== "feed" || state.selectedTaskId !== id
    || typeof document === "undefined" || document.hidden || vault.state !== "unlocked"
    || vault.requiresUnlock || vault.transitionPending || !state.capabilities.includes("run.approve")) return null;
  const tasks = state.tasks.filter((t) => t.id === id);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || !pending(task) || !canReviewModel(task.agentId, state.capabilities)
    || state.tasks.some((t) => t.id !== id && t.runId === task.runId)) return null;
  const runs = state.runs.filter((r) => r.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run || run.state !== "active" || run.leadAgent !== task.agentId) return null;
  if (shown && (!pending(shown) || shown.id !== id || shown.runId !== run.id || shown.agentId !== task.agentId
    || shown.revision !== task.revision || shown.createdAtMs !== task.createdAtMs || shown.baseCommit !== task.baseCommit)) return null;
  return JSON.stringify([state.generation, state.subscriptionId, vault.securityEpoch, run.id, run.createdAtMs,
    run.leadAgent, run.policyVersion, run.projectId, run.baseRef, run.objective, task.id, task.createdAtMs,
    task.revision, task.baseCommit]);
}

export type ModelPlanStatus = "pending" | "received" | "rejected" | "unknown";
interface Check {
  generation: string;
  runId: string;
  taskId: string;
  status: ModelPlanStatus;
  acceptedSeq?: string;
}
export type ModelPlanChecks = Readonly<Record<string, Check>>;

export function modelPlanKey(generation: string, runId: string) {
  return JSON.stringify([generation, runId]);
}

// A cancelled view cannot undo a command already submitted. Keep only the
// identity, status and accepted event sequence for the next authorized snapshot.
export function reconcileModelPlans(
  started: ModelPlanChecks, current: ModelPlanChecks, snapshot: OrchestrationSubscriptionSnapshot,
): ModelPlanChecks {
  const entries = Object.entries(current);
  if (!entries.length) return current;
  const vault = useVaultStore.getState();
  const authorized = snapshot.windowLabel === "main" && !!snapshot.subscriptionId
    && snapshot.capabilities?.includes("run.approve") && vault.state === "unlocked"
    && !vault.transitionPending && !vault.requiresUnlock;
  return Object.fromEntries(entries.filter(([key, check]) => {
    if (check.status === "pending") return true;
    if (check.generation !== snapshot.generation) return false;
    if (!authorized || started[key] !== check) return true;
    // A missing or ambiguous row says nothing about whether the root was unlocked.
    const rows = snapshot.tasks.filter((row) => row.id === check.taskId);
    const task = rows[0];
    if (rows.length !== 1 || !task || task.runId !== check.runId || !sequence(snapshot.watermarkSeq)) return true;
    if (check.status === "received") {
      return task.planOnly !== false || !check.acceptedSeq || BigInt(snapshot.watermarkSeq) < BigInt(check.acceptedSeq);
    }
    if (task.planOnly === false) return false;
    return !pending(task) || !canReviewModel(task.agentId, snapshot.capabilities ?? []);
  }));
}

const denials = new Set(["INVALID_INPUT", "UNAUTHORIZED", "SCOPE_DENIED", "NOT_FOUND", "PREVIEW_STALE",
  "CONFLICT", "VAULT_LOCKED", "STALE_REVISION", "PROFILE_CHANGED", "HUMAN_REQUIRED", "OWNER_CHANGED", "EXPIRED"]);

function outcome(response: OrchestrationResponse | null, runId: string, before: string): ModelPlanStatus {
  const body = response?.result;
  const error = response?.error;
  if (response?.ok === false && Object.keys(response).length === 3 && error && denials.has(error.code)
    && typeof error.retryable === "boolean" && typeof error.messageKey === "string" && error.messageKey.startsWith("orch.error.")) {
    return "rejected";
  }
  if (response?.ok !== true || Object.keys(response).length !== 5 || !body || Object.keys(body).length !== 3
    || !sequence(response.seq) || BigInt(response.seq) <= BigInt(before) || response.next !== "observe_run"
    || body.runId !== runId || body.decision !== "approve" || body.affectedTasks !== 1) return "unknown";
  return "received";
}

export async function approveModelPlan(
  store: StoreApi<State>, runId: string, project: string | undefined, base: string | undefined,
  approvedScope: string[] | undefined,
) {
  const state = store.getState();
  const taskId = state.selectedTaskId;
  const run = state.runs.find((row) => row.id === runId);
  const key = modelPlanKey(state.generation, runId);
  if (!taskId || !run || state.modelPlanChecks[key] || run.projectId !== project || run.baseRef !== base
    || !modelScope(approvedScope) || !state.tasks.some((task) => task.id === taskId && task.runId === runId)) return false;
  const owner = () => modelPlanOwner(store.getState(), taskId);
  const original = owner();
  if (!original) return false;
  const entry: Check = { generation: state.generation, runId, taskId, status: "pending" };
  store.setState({ modelPlanChecks: { ...state.modelPlanChecks, [key]: entry } });
  let status: ModelPlanStatus = "unknown";
  let acceptedSeq: string | undefined;
  try {
    if (owner() === original) {
      const reply = await ownedRequest(store.subscribe, owner, "model-plan-", (requestId) =>
        orchestrationRequest("run.approve", { runId, decision: "approve", expectedProjectId: project,
          expectedBaseRef: base, approvedScope }, requestId));
      status = outcome(reply, runId, state.watermarkSeq);
      if (status === "received") acceptedSeq = reply?.seq;
    }
  } catch {
    // Never surface untrusted diagnostics or send a second approval.
  }
  const current = store.getState();
  if (current.modelPlanChecks[key] !== entry) return false;
  const checks = { ...current.modelPlanChecks };
  if (state.generation !== current.generation) delete checks[key];
  else checks[key] = { ...entry, status, acceptedSeq };
  store.setState({ modelPlanChecks: checks });
  if (status !== "received" || original !== owner()) return false;
  await store.getState().refresh();
  return true;
}
