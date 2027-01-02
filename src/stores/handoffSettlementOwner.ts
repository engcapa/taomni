import type { StoreApi } from "zustand";
import type { OrchestrationSubscriptionSnapshot as Snapshot, OrchestrationTask as Task } from "../lib/orchestration/ipc";
import { handoffSettlements, type HandoffSettlement } from "../lib/orchestration/handoffSettlement";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

export interface HandoffSettlements {
  generation: string;
  subscriptionId: string;
  records: ReadonlyMap<string, HandoffSettlement>;
}

function feed(state: State) {
  return state.page === "feed" && !state.settingsOpen && !state.newRunOpen;
}

function accessible(state: State) {
  const user = vault.getState();
  return user.state === "unlocked" && !user.requiresUnlock && !user.transitionPending &&
    feed(state) && (typeof document === "undefined" || !document.hidden);
}

function current(index: HandoffSettlements, state: State) {
  return accessible(state) && state.connected && !state.error && state.windowLabel === "main" &&
    index.generation === state.generation && index.subscriptionId === state.subscriptionId;
}

export function visibleSettlement(state: State, source: Task) {
  const index = state.handoffSettlements;
  if (!index || state.loading || !current(index, state) || state.selectedTaskId !== source.id ||
    !state.tasks.includes(source)) return null;
  return index.records.get(source.id) ?? null;
}

// Publish once, together with the task and run snapshot we checked. A transient
// loss of ownership also invalidates an in-flight read and previously seen maps.
export function watchHandoffSettlements(store: StoreApi<State>) {
  let revision = 0;
  const fresh = new WeakMap<HandoffSettlements, number>();
  function clear() {
    revision++;
    if (store.getState().handoffSettlements) store.setState({ handoffSettlements: null });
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
      next.subscriptionId !== prior.subscriptionId || next.generation !== prior.generation || feed(next) !== feed(prior) ||
      next.runs !== prior.runs || next.tasks !== prior.tasks || (!!next.error && next.error !== prior.error);
    const index = next.handoffSettlements;
    const before = revision;
    if (changed) revision++;
    if (!index) return;
    const replaced = index !== prior.handoffSettlements;
    const published = replaced && fresh.get(index) === before;
    if (replaced) fresh.delete(index);
    if (!current(index, next) || (!published && (changed || replaced))) clear();
  });
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", clear);
  return {
    begin() {
      const { subscriptionId } = store.getState();
      const started = accessible(store.getState()) ? revision : null;
      return (snap: Snapshot): HandoffSettlements | null => {
        if (snap.windowLabel !== "main" || !snap.generation || typeof snap.subscriptionId !== "string" ||
          !/^sub-[a-f0-9]{32}$/.test(snap.subscriptionId) || snap.subscriptionId === subscriptionId ||
          started !== revision || !accessible(store.getState()) ||
          !snap.tasks.some((task) => "handoffSettlement" in task)) return null;
        const records = handoffSettlements(snap, Date.now());
        if (!records.size) return null;
        const index = { subscriptionId: snap.subscriptionId, generation: snap.generation, records };
        fresh.set(index, revision);
        return index;
      };
    },
    dispose() {
      offStore();
      offVault();
      offWorkspace();
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", clear);
    },
  };
}
