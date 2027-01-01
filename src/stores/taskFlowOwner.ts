import type { StoreApi } from "zustand";
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../lib/orchestration/ipc";
import { taskFlows, type TaskFlows } from "../lib/orchestration/taskFlow";
import type { OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

function accessible() {
  const owner = vault.getState();
  return (owner.state === "empty" || owner.state === "unlocked") && !owner.requiresUnlock && !owner.transitionPending;
}

// The same subscription may mark a review viewed locally. A change of the
// graph, task revision or execution instead requires a fresh projection.
function sameGraph(next: OrchestrationTask[], prior: OrchestrationTask[]) {
  return next === prior || (next.length === prior.length && next.every((row, i) => {
    const old = prior[i];
    return row === old || (row.id === old.id && row.runId === old.runId && row.dependsOn === old.dependsOn &&
      row.createdAtMs === old.createdAtMs && row.agentId === old.agentId && row.attemptCount === old.attemptCount &&
      row.state === old.state && row.revision === old.revision && row.activeDispatchId === old.activeDispatchId);
  }));
}

export function visibleTaskFlows(state: OrchestrationUiState) {
  return state.connected && state.windowLabel === "main" && state.subscriptionId && accessible() ? state.taskFlows : null;
}

export function watchTaskFlows(store: StoreApi<OrchestrationUiState>) {
  let revision = 0;
  const fresh = new WeakSet<TaskFlows>();
  function clear() {
    revision++;
    if (store.getState().taskFlows) store.setState({ taskFlows: null });
  }
  const offVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state ||
      next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) clear();
  });
  const offWorkspace = workspace.subscribe((next, prior) => {
    if (next.activeWorkspaceId !== prior.activeWorkspaceId) clear();
  });
  const offStore = store.subscribe((next, prior) => {
    const changed = next.connected !== prior.connected || next.windowLabel !== prior.windowLabel ||
      next.subscriptionId !== prior.subscriptionId || next.generation !== prior.generation ||
      next.runs !== prior.runs || !sameGraph(next.tasks, prior.tasks);
    if (changed) revision++;
    if (!next.taskFlows) return;
    const published = prior.taskFlows !== next.taskFlows && fresh.delete(next.taskFlows);
    if (!visibleTaskFlows(next) || (!published && (changed || next.taskFlows !== prior.taskFlows))) clear();
  });
  return {
    begin() {
      const started = accessible() ? revision : null;
      return (snap: OrchestrationSubscriptionSnapshot) => {
        if (started !== revision || !accessible()) return null;
        const index = taskFlows(snap);
        if (index) fresh.add(index);
        return index;
      };
    },
    dispose() {
      offStore();
      offVault();
      offWorkspace();
    },
  };
}
