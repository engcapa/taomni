import { readAcpPeer } from "../lib/orchestration/acpPeer";
import { canPlanDatabase, databaseTask, sshTreeAction } from "../lib/orchestration/databaseSession";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { withObservedOwner, type Subscribe } from "./observedOwner";
import { useVaultStore } from "./vaultStore";

function authority(state: State, agent: string, refreshing = false) {
  const vault = useVaultStore.getState();
  if (!state.connected || state.windowLabel !== "main" || !state.generation || !state.subscriptionId
    || state.settingsOpen || (!refreshing && state.loading) || vault.state !== "unlocked"
    || vault.requiresUnlock || vault.transitionPending || typeof document === "undefined" || document.hidden) return null;
  const peer = agent === "acp-v2" ? readAcpPeer(state.acpV2Peer) : null;
  if (agent === "acp-v2" && (!peer || peer.isolation)) return null;
  return [state.generation, vault.securityEpoch, state.page, state.newRunOpen, peer];
}

export function treePlanOwner(state: State, agent: string) {
  const owner = authority(state, agent);
  return owner && canPlanDatabase(agent, state.capabilities, sshTreeAction) && state.capabilities.includes("run.approve")
    ? JSON.stringify([owner, state.subscriptionId, state.selectedTaskId, agent]) : null;
}

function target(state: State, id: string) {
  const tasks = state.tasks.filter((t) => t.id === id);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || !/^(0|[1-9][0-9]{0,18})$/.test(task.revision) || !databaseTask(task, state.capabilities)
    || !task.requestedScope?.includes(sshTreeAction) || task.parentTaskId != null) return null;
  const runs = state.runs.filter((r) => r.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run) return null;
  const identity = [run.id, run.createdAtMs, run.leadAgent, run.projectId, run.baseRef, run.objective,
    run.policyVersion, task.id, task.agentId, task.createdAtMs];
  return { task, run, identity };
}

export function treeTaskOwner(state: State, id: string, selected = true) {
  if (selected && (state.page !== "feed" || state.newRunOpen || state.selectedTaskId !== id)) return null;
  const match = target(state, id);
  if (!match) return null;
  const { task, run, identity } = match;
  const owner = authority(state, task.agentId);
  if (!owner) return null;
  if (task.planOnly && (run.state !== "active" || run.leadAgent !== task.agentId || task.state !== "ready"
    || task.activeDispatchId || task.slotHeld || !state.capabilities.includes("run.approve")
    || state.error === "orch.error.sessionReadUnavailable"
    || state.tasks.some((t) => t.runId === run.id && t.id !== id))) return null;
  if (task.activeDispatchId && state.tasks.some((t) => t.id !== id && t.activeDispatchId === task.activeDispatchId)) return null;
  return JSON.stringify([owner, state.subscriptionId, identity, run.state, task.state, task.revision, task.planOnly,
    task.requestedScope, task.attemptCount, task.activeDispatchId, task.dispatchState, task.slotHeld]);
}

// A subscribe response replaces the subscription and can advance the approved task.
// Keep observing the old context while loading, then verify the installed identity.
export async function refreshTree(
  subscribe: Subscribe, get: () => State, agent: string, approved?: string,
) {
  const before = get();
  const original = approved ? target(before, approved) : null;
  let installed: string | undefined;
  const read = () => {
    const state = get();
    const owner = authority(state, agent, true);
    if (!owner || !state.capabilities.includes("run.approve") || !canPlanDatabase(agent, state.capabilities, sshTreeAction)
      || (state.loading && state.subscriptionId !== before.subscriptionId)
      || ((state.loading || before.selectedTaskId) && state.selectedTaskId !== before.selectedTaskId)) return null;
    if (state.loading && installed) return null;
    if (!state.loading && state.subscriptionId !== before.subscriptionId) {
      installed ??= state.subscriptionId ?? undefined;
    }
    if (installed && state.subscriptionId !== installed) return null;
    if (approved) {
      const next = target(state, approved);
      if (!original || !next || next.run.state !== "active" || JSON.stringify(next.identity) !== JSON.stringify(original.identity)
        || (state.loading && (!next.task.planOnly || next.task.revision !== original.task.revision || next.task.activeDispatchId))
        || state.tasks.some((t) => t.runId === next.run.id && t.id !== approved)) return null;
    }
    return JSON.stringify(owner);
  };
  return withObservedOwner(subscribe, read, async () => {
    await before.refresh();
    const state = get();
    if (state.loading) return false;
    if (!approved) return true;
    const next = target(state, approved);
    return !!original && !!next && !next.task.planOnly && BigInt(next.task.revision) > BigInt(original.task.revision)
      && !!treeTaskOwner(state, approved);
  });
}
