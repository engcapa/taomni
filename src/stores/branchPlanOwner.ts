import type { StoreApi } from "zustand";
import { branchList } from "../lib/orchestration/branchList";
import { orchestrationRequest, type OrchestrationResponse } from "../lib/orchestration/ipc";
import { ownedRequest } from "./observedOwner";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore } from "./vaultStore";

function sequence(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9]\d{0,19})$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;
}

function branchScope(scope?: string[]): scope is string[] {
  return Array.isArray(scope) && scope.length === 2 && scope.includes("worktree:read") && scope.includes(branchList);
}

// Approval is personal to one pending root. Core still binds the original
// repository, base commit and read-only grant before recording its decision.
export function branchPlanOwner(state: State, id: string) {
  const user = useVaultStore.getState();
  if (!state.connected || state.loading || state.error || !state.generation || !state.subscriptionId
    || state.windowLabel !== "main" || state.page !== "feed" || state.selectedTaskId !== id
    || state.newRunOpen || state.settingsOpen || typeof document === "undefined" || document.hidden
    || !state.capabilities.includes(branchList) || !state.capabilities.includes("run.plan")
    || !state.capabilities.includes("run.approve") || !sequence(state.watermarkSeq)
    || (user.state !== "unlocked" && user.state !== "empty") || user.requiresUnlock || user.transitionPending) return null;
  const tasks = state.tasks.filter((item) => item.id === id);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || task.planOnly !== true || task.state !== "ready"
    || task.attemptCount !== 0 || task.slotHeld || task.parentTaskId != null || task.activeDispatchId != null
    || task.dispatchState != null || task.operationId != null || task.failureReason != null || task.dependsOn?.length
    || !sequence(task.revision) || !branchScope(task.requestedScope)
    || !["Claude Code", "Codex"].includes(task.agentId)
    || state.tasks.some((item) => item.id !== id && item.runId === task.runId)) return null;
  const runs = state.runs.filter((item) => item.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run || run.state !== "active" || !run.projectId.startsWith("/")
    || run.leadAgent !== task.agentId) return null;
  return JSON.stringify([state.generation, state.subscriptionId, user.state, user.securityEpoch,
    run.id, run.projectId, run.baseRef, run.objective, run.createdAtMs, run.policyVersion, task.id,
    task.title, task.branch, task.baseCommit, task.revision, task.agentId, task.createdAtMs, task.updatedAtMs]);
}

function received(response: OrchestrationResponse | null, run: string, before: string) {
  const body = response?.result;
  return response?.ok === true && Object.keys(response).length === 5 && response.next === "observe_run"
    && sequence(response.seq) && BigInt(response.seq) > BigInt(before) && body && Object.keys(body).length === 4
    && body.runId === run && body.decision === "approve" && body.affectedTasks === 1 && body.branchListApproved === true;
}

// Keep a second submit from overtaking the first while the panel is remounted.
const sending = new Set<string>();

export async function approveBranchPlan(
  store: StoreApi<State>, runId: string, project: string | undefined, base: string | undefined, scope: string[] | undefined,
) {
  const state = store.getState();
  const id = state.selectedTaskId;
  const run = state.runs.find((item) => item.id === runId);
  if (!id || !run || !branchScope(scope) || run.projectId !== project || run.baseRef !== base
    || !state.tasks.some((row) => row.id === id && row.runId === runId)) return false;
  const read = () => branchPlanOwner(store.getState(), id);
  const original = read();
  const key = JSON.stringify([state.generation, runId]);
  if (!original || sending.has(key)) return false;
  sending.add(key);
  try {
    const response = await ownedRequest(store.subscribe, read, "approve-branches-", (requestId) =>
      orchestrationRequest("run.approve", { runId, decision: "approve", expectedProjectId: project,
        expectedBaseRef: base, approvedScope: [...scope] }, requestId));
    if (read() !== original) return false;
    if (!received(response, runId, state.watermarkSeq)) {
      store.setState({ error: "orch.error.branchListReceiptMissing" });
      return false;
    }
    await store.getState().refresh();
    return true;
  } finally {
    sending.delete(key);
  }
}
