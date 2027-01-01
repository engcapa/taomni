import type { StoreApi } from "zustand";
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../lib/orchestration/ipc";
import type { OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";

function hasReceipt(task: OrchestrationTask) {
  return task.acpResident !== undefined || task.codexResident !== undefined || task.claudeResident !== undefined;
}

function withoutReceipt(task: OrchestrationTask): OrchestrationTask {
  if (!hasReceipt(task)) return task;
  const { acpResident, codexResident, claudeResident, ...rest } = task;
  return rest;
}

function unlocked() {
  const user = vault.getState();
  return user.state === "unlocked" && !user.transitionPending && !user.requiresUnlock;
}

// A subscription replaces its task list and owner atomically. Recognize just
// that publication so a normal refresh can rotate the subscription, while a
// standalone owner change clears counts even if React batches both changes.
export function watchResidentSnapshots(store: StoreApi<OrchestrationUiState>) {
  let revision = 0;
  const published = new WeakSet<OrchestrationTask[]>();
  function clear() {
    const { tasks } = store.getState();
    if (tasks.some(hasReceipt)) store.setState({ tasks: tasks.map(withoutReceipt) });
  }
  const offStore = store.subscribe((next, prior) => {
    const fresh = next.tasks !== prior.tasks && published.delete(next.tasks);
    if (next.connected === prior.connected && next.windowLabel === prior.windowLabel
      && next.subscriptionId === prior.subscriptionId && next.generation === prior.generation) return;
    revision++;
    if (!fresh) clear();
  });
  const offVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch === prior.securityEpoch && next.state === prior.state
      && next.transitionPending === prior.transitionPending && next.requiresUnlock === prior.requiresUnlock) return;
    revision++;
    clear();
  });

  return {
    begin() {
      const issued = unlocked() ? revision : null;
      return (snap: OrchestrationSubscriptionSnapshot, tasks: OrchestrationTask[]) => {
        if (issued !== revision || !unlocked() || snap.windowLabel !== "main"
          || !snap.generation || !snap.subscriptionId) return tasks.map(withoutReceipt);
        published.add(tasks);
        return tasks;
      };
    },
    dispose() {
      offStore();
      offVault();
    },
  };
}
