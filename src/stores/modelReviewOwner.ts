import { deepSeekAgent } from "../lib/orchestration/deepSeekReview";
import { geminiAgent } from "../lib/orchestration/geminiReview";
import { canReviewModel } from "../lib/orchestration/modelReview";
import type { OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore } from "./vaultStore";

// Project only the public dispatch identity. Core checks the actual login,
// signed key, route, grant and isolation again before issuing the request.
export function modelReviewOwner(state: OrchestrationUiState, taskId: string) {
  const vault = useVaultStore.getState();
  if (!state.connected || state.windowLabel !== "main" || !state.generation || !state.subscriptionId
    || state.page !== "feed" || state.selectedTaskId !== taskId || typeof document === "undefined" || document.hidden
    || vault.state !== "unlocked" || vault.transitionPending || vault.requiresUnlock) return null;

  const tasks = state.tasks.filter((item) => item.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || !task.revision || task.planOnly || task.parentTaskId != null
    || !task.activeDispatchId || task.dispatchState !== "active"
    || task.requestedScope?.length !== 2 || !task.requestedScope.includes("worktree:read")
    || !task.requestedScope.includes("model.request") || !canReviewModel(task.agentId, state.capabilities)
    || state.tasks.some((item) => item.id !== taskId && item.activeDispatchId === task.activeDispatchId)) return null;
  const runs = state.runs.filter((item) => item.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run || run.state !== "active") return null;
  const deepSeek = task.agentId === deepSeekAgent;
  const gemini = task.agentId === geminiAgent;
  if ((deepSeek || gemini) && (task.state !== "running" || task.attemptCount !== 1)) return null;

  // DispatchDecision uses generation and dispatchId. Preserve the stricter
  // DeepSeek subscription pin without treating every routine refresh as a loss.
  return JSON.stringify([state.generation, vault.securityEpoch, deepSeek ? state.subscriptionId : null,
    run.id, run.createdAtMs, run.leadAgent, run.policyVersion, task.id, task.createdAtMs, task.revision,
    task.agentId, task.attemptCount, task.activeDispatchId, task.state, task.slotHeld,
    task.agentId === "Codex" && state.capabilities.includes("model.responsesJson"),
    gemini && state.capabilities.includes("model.geminiDialog")]);
}
