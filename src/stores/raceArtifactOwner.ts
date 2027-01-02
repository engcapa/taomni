import type { StoreApi } from "zustand";
import type { OrchestrationSubscriptionSnapshot as Snapshot, OrchestrationTask as Task } from "../lib/orchestration/ipc";
import { raceArtifacts, type RaceArtifacts } from "../lib/orchestration/raceArtifact";
import type { OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { useWorkspacePlatformStore as workspace } from "./workspacePlatformStore";

function accessible() {
  const owner = vault.getState();
  return (owner.state === "empty" || owner.state === "unlocked") && !owner.requiresUnlock && !owner.transitionPending
    && (typeof document === "undefined" || !document.hidden);
}

function feed(state: State) {
  return state.page === "feed" && !state.settingsOpen && !state.newRunOpen;
}

function granted(state: State) {
  return state.connected && !state.error && state.windowLabel === "main" && state.capabilities.includes("race.select")
    && state.capabilities.includes("run.tools");
}

// A local review may mark a task viewed. Only the original historical
// receipt, task and attempt may keep their registration through that edit.
function sameLedger(next: Task[], prior: Task[]) {
  return next === prior || (next.length === prior.length && next.every((task, i) => {
    const old = prior[i];
    return task === old || (task.id === old.id && task.runId === old.runId && task.revision === old.revision
      && task.state === old.state && task.attemptCount === old.attemptCount && task.createdAtMs === old.createdAtMs
      && task.activeDispatchId === old.activeDispatchId && task.agentId === old.agentId
      && task.raceSelection === old.raceSelection && task.openRaceId === old.openRaceId
      && task.raceDispatchId === old.raceDispatchId);
  }));
}

export function watchRaceArtifacts(store: StoreApi<State>) {
  let version = 0;
  const fresh = new WeakMap<RaceArtifacts, number>();
  function invalidate() {
    version++;
    if (store.getState().raceArtifacts) store.setState({ raceArtifacts: null });
  }
  const offVault = vault.subscribe((next, prior) => {
    if (next.securityEpoch !== prior.securityEpoch || next.state !== prior.state ||
      next.transitionPending !== prior.transitionPending || next.requiresUnlock !== prior.requiresUnlock) invalidate();
  });
  const offWorkspace = workspace.subscribe((next, prior) => {
    if (next.activeWorkspaceId !== prior.activeWorkspaceId) invalidate();
  });
  const offStore = store.subscribe((next, prior) => {
    const changed = next.connected !== prior.connected || next.windowLabel !== prior.windowLabel ||
      next.subscriptionId !== prior.subscriptionId || next.generation !== prior.generation ||
      next.watermarkSeq !== prior.watermarkSeq || feed(next) !== feed(prior) || granted(next) !== granted(prior) ||
      next.runs !== prior.runs || !sameLedger(next.tasks, prior.tasks);
    const index = next.raceArtifacts;
    const published = index && index !== prior.raceArtifacts && fresh.get(index) === version;
    if (changed) version++;
    if (!index) return;
    // Usage observers can publish their own state synchronously during
    // renewal. Only consume the stamp on the actual index replacement.
    if (index !== prior.raceArtifacts) fresh.delete(index);
    if (!granted(next) || !feed(next) || !accessible() || index.subscriptionId !== next.subscriptionId ||
      index.generation !== next.generation || index.watermark !== next.watermarkSeq ||
      (!published && (changed || index !== prior.raceArtifacts))) invalidate();
  });
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", invalidate);
  return {
    begin() {
      const started = accessible() && feed(store.getState()) ? version : null;
      return (snap: Snapshot) => {
        if (started !== version || !accessible() || !feed(store.getState())) return null;
        const index = raceArtifacts(snap);
        if (index) fresh.set(index, version);
        return index;
      };
    },
    dispose() {
      offStore();
      offVault();
      offWorkspace();
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", invalidate);
    },
  };
}
