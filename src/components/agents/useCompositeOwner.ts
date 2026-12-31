import { useCallback, useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

function owner(generation: string, runId: string, taskId: string) {
  const state = fleet.getState();
  const user = vault.getState();
  if (!generation || state.generation !== generation || !state.connected || state.windowLabel !== "main"
    || !state.subscriptionId || !state.capabilities.includes("run.tools") || state.newRunOpen || state.settingsOpen
    || state.selectedTaskId !== taskId || document.hidden || user.state !== "unlocked"
    || user.requiresUnlock || user.transitionPending) return null;
  const runs = state.runs.filter((run) => run.id === runId);
  const tasks = state.tasks.filter((task) => task.id === taskId);
  if (runs.length !== 1 || runs[0].state !== "active" || tasks.length !== 1 || tasks[0].runId !== runId) return null;
  return JSON.stringify([generation, state.subscriptionId, user.securityEpoch, state.page, runId, taskId, runs[0].projectId]);
}

// A policy page is scoped to the active run. Losing it also invalidates
// an inherited balance and consent, even when React combines two updates.
export function useCompositeOwner(generation: string, runId: string, taskId: string, onLoss: () => void) {
  const lost = useRef(onLoss);
  useLayoutEffect(() => { lost.current = onLoss; }, [onLoss]);
  const serial = useRef(0);
  const attached = useRef(false);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const subscription = owner(generation, runId, taskId);
  const revision = serial.current;
  useLayoutEffect(() => {
    attached.current = true;
    let previous = owner(generation, runId, taskId);
    const check = () => {
      const next = owner(generation, runId, taskId);
      if (previous === next) return;
      const changed = !!previous;
      previous = next;
      serial.current++;
      if (changed) lost.current();
      redraw();
    };
    const stopFleet = fleet.subscribe(check);
    const stopVault = vault.subscribe(check);
    document.addEventListener("visibilitychange", check);
    check();
    return () => {
      attached.current = false;
      stopVault();
      stopFleet();
      document.removeEventListener("visibilitychange", check);
    };
  }, [generation, runId, taskId]);
  return {
    allowed: !!subscription,
    revision,
    current: useCallback(() => attached.current && !!subscription && revision === serial.current
      && owner(generation, runId, taskId) === subscription, [generation, runId, taskId, subscription, revision]),
  };
}
