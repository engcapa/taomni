import { readAcpPeer } from "../lib/orchestration/acpPeer";
import { canPlanDatabase, databaseTask, remoteSessionAction, selectedDatabase, type DatabaseAction } from "../lib/orchestration/databaseSession";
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

// Before a draft is selected the editor observes the common authority.
// Once chosen, losing that specific capability consumes the choice too.
export function remotePlanOwner(state: State, agent: string, action?: DatabaseAction) {
  const owner = authority(state, agent);
  if (!owner || !state.capabilities.includes("run.approve") || !state.capabilities.includes("run.plan")
    || (action !== undefined && (!remoteSessionAction(action) || !canPlanDatabase(agent, state.capabilities, action)))) return null;
  return JSON.stringify([owner, state.subscriptionId, state.selectedTaskId, agent, action]);
}

function target(state: State, id: string, history = false) {
  const tasks = state.tasks.filter((t) => t.id === id);
  const task = tasks[0];
  const action = selectedDatabase(task?.requestedScope);
  if (tasks.length !== 1 || !task || !/^(0|[1-9][0-9]{0,18})$/.test(task.revision) || !remoteSessionAction(action)
    || task.requestedScope?.length !== 2 || !task.requestedScope.includes("worktree:read")
    || task.parentTaskId != null) return null;
  const permitted = databaseTask(task, state.capabilities);
  if (!permitted && (!history || task.planOnly)) return null;
  const runs = state.runs.filter((r) => r.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run) return null;
  const identity = [run.id, run.createdAtMs, run.leadAgent, run.projectId, run.baseRef, run.objective,
    run.policyVersion, task.id, task.agentId, task.createdAtMs, action, permitted];
  return { task, run, identity, action };
}

// A lost planning capability must discard targets and dialogs, but the
// original owner can still see and stop a pending operation in read-only mode.
export function remoteHistoryOwner(state: State, id: string) {
  return remoteTaskOwner(state, id, true, true);
}

export function remoteTaskOwner(state: State, id: string, selected = true, history = false) {
  if (selected && (state.page !== "feed" || state.newRunOpen || state.selectedTaskId !== id)) return null;
  const match = target(state, id, history);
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
export async function refreshRemote(
  subscribe: Subscribe, get: () => State, agent: string, action: DatabaseAction, approved?: string,
) {
  if (!remoteSessionAction(action)) return false;
  const before = get();
  const original = approved ? target(before, approved) : null;
  let installed: string | undefined;
  const read = () => {
    const state = get();
    const owner = authority(state, agent, true);
    if (!owner || !state.capabilities.includes("run.approve") || !canPlanDatabase(agent, state.capabilities, action)
      || (state.loading && state.subscriptionId !== before.subscriptionId)
      || ((state.loading || before.selectedTaskId) && state.selectedTaskId !== before.selectedTaskId)) return null;
    if (state.loading && installed) return null;
    if (!state.loading && state.subscriptionId !== before.subscriptionId) {
      installed ??= state.subscriptionId ?? undefined;
    }
    if (installed && state.subscriptionId !== installed) return null;
    if (approved) {
      const next = target(state, approved);
      if (!original || !next || next.action !== action || next.run.state !== "active" || JSON.stringify(next.identity) !== JSON.stringify(original.identity)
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
      && !!remoteTaskOwner(state, approved);
  });
}
