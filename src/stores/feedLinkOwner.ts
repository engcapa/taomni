import type { StoreApi } from "zustand";
import { feedRegistry, keepFeedLinks, type FeedRegistry } from "../lib/orchestration/feedLinks";
import type { OrchestrationSubscriptionSnapshot } from "../lib/orchestration/ipc";
import type { OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

function unlocked() {
  const identity = vault.getState();
  return identity.state === "unlocked" && !identity.requiresUnlock && !identity.transitionPending;
}

const granted = (state: OrchestrationUiState) => state.capabilities.includes("feed.links");

export function visibleRegistry(state: OrchestrationUiState) {
  const catalog = state.feedRegistry;
  if (!catalog || !state.connected || !unlocked() || state.windowLabel !== "main" || !granted(state) ||
    catalog.generation !== state.generation || catalog.subscriptionId !== state.subscriptionId) return null;
  return catalog;
}

// Only a complete snapshot may replace the subscription atomically.
// A partial owner change withdraws the index before React can batch a return.
export function watchFeedLinks(store: StoreApi<OrchestrationUiState>) {
  let revision = 0;
  const fresh = new WeakSet<FeedRegistry>();
  function clear() {
    revision++;
    if (store.getState().feedRegistry) store.setState({ feedRegistry: null });
  }
  const stopVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state ||
      next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) clear();
  });
  const stopWorkspace = workspace.subscribe((next, prior) => {
    if (next.activeWorkspaceId !== prior.activeWorkspaceId) clear();
  });
  const stopStore = store.subscribe((next, prior) => {
    const changed = next.connected !== prior.connected || next.windowLabel !== prior.windowLabel ||
      next.subscriptionId !== prior.subscriptionId || next.generation !== prior.generation ||
      granted(next) !== granted(prior);
    if (changed) revision++;
    const index = next.feedRegistry;
    if (!index) return;
    const approved = index !== prior.feedRegistry && fresh.delete(index);
    if (!visibleRegistry(next) || (!approved && (changed || index !== prior.feedRegistry))) {
      clear();
      return;
    }
    if (!approved && (next.tasks !== prior.tasks || next.runs !== prior.runs)) {
      const retained = keepFeedLinks(index, next.tasks, next.runs);
      if (retained !== index) {
        if (retained) fresh.add(retained);
        store.setState({ feedRegistry: retained });
      }
    }
  });
  return {
    begin() {
      const started = unlocked() ? revision : null;
      return (snapshot: OrchestrationSubscriptionSnapshot) => {
        if (started !== revision || !unlocked()) return null;
        const index = feedRegistry(snapshot);
        if (index) fresh.add(index);
        return index;
      };
    },
    dispose() {
      stopVault();
      stopWorkspace();
      stopStore();
    },
  };
}
