import type { OrchestrationRun, OrchestrationTask } from "../lib/orchestration/ipc";
import { raceSource } from "../lib/orchestration/raceStart";
import { currentRefreshVersion, useOrchestrationStore as fleet, type OrchestrationUiState as State } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";

export function sourceIdentity(run: OrchestrationRun, task: OrchestrationTask) {
  const source = raceSource(run, task);
  if (!source) return null;
  return JSON.stringify([
    source, run.createdAtMs, run.policyVersion, run.leadAgent, run.baseRef,
    task.createdAtMs, task.state, task.agentId, task.activeDispatchId, task.dispatchState, task.requestedScope,
  ]);
}

export function raceActor(state: State, taskId: string) {
  const user = vault.getState();
  if (typeof document === "undefined" || document.hidden || !state.connected || !state.generation || !state.subscriptionId
    || state.windowLabel !== "main" || state.error || state.page !== "feed" || state.settingsOpen || state.newRunOpen
    || state.selectedTaskId !== taskId || !state.capabilities.includes("race.create") || !state.capabilities.includes("run.tools")
    || user.requiresUnlock || user.transitionPending || (user.state !== "empty" && user.state !== "unlocked")) return null;
  const tasks = state.tasks.filter((row) => row.id === taskId);
  const task = tasks[0];
  if (!task || tasks.length !== 1) return null;
  const runs = state.runs.filter((row) => row.id === task.runId);
  const run = runs[0];
  if (!run || runs.length !== 1) return null;
  const source = sourceIdentity(run, task);
  return source && JSON.stringify([state.generation, user.state, user.securityEpoch, source]);
}

export function raceContext(state: State, taskId: string) {
  const actor = raceActor(state, taskId);
  return !state.loading && actor ? JSON.stringify([actor, state.subscriptionId]) : null;
}

// A create emits multiple events. A refresh can therefore precede the IPC
// response. Permit one observed refresh after submission, never an arbitrary
// replacement subscription or a second concurrent read.
export function observeRaceList() {
  const origin = fleet.getState();
  const version = currentRefreshVersion();
  let reading = false;
  let invalid = false;
  let published: State | undefined;
  let release!: () => void;
  const complete = new Promise<void>((resolve) => { release = resolve; });
  const off = fleet.subscribe((state) => {
    if (state.loading) {
      if (published) invalid = true;
      reading = true;
    } else if (reading && !published) {
      published = state;
      release();
    }
    const source = published ?? origin;
    if (state.subscriptionId !== source.subscriptionId || state.tasks !== source.tasks
      || currentRefreshVersion() !== version + Number(reading)) invalid = true;
  });
  const current = () => !invalid && currentRefreshVersion() === version + Number(reading);
  return {
    origin, current,
    settled: () => reading ? complete : undefined,
    async read() {
      if (!current()) return;
      if (reading) await complete;
      else await origin.refresh();
      if (current() && published && published.subscriptionId !== origin.subscriptionId
        && !published.error && published.connected) return published;
    },
    stop() { off(); release(); },
  };
}
