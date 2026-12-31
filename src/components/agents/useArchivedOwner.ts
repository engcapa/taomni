import { useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

export interface ArchiveOwner {
  runId: string;
  generation: string;
}

function identity({ runId, generation }: ArchiveOwner) {
  const state = fleet.getState();
  const user = vault.getState();
  if (document.hidden || user.state !== "unlocked" || user.transitionPending || user.requiresUnlock
    || !generation || generation !== state.generation || !state.connected || !state.subscriptionId
    || state.page !== "feed" || state.windowLabel !== "main" || !state.selectedTaskId) return null;
  const runs = state.runs.filter((row) => row.id === runId);
  const tasks = state.tasks.filter((row) => row.id === state.selectedTaskId);
  const run = runs[0];
  const task = tasks[0];
  if (runs.length !== 1 || !run || run.state !== "archived" || tasks.length !== 1 || task?.runId !== runId) return null;
  return JSON.stringify([generation, user.securityEpoch, runId, run.createdAtMs, run.projectId, run.baseRef,
    run.policyVersion, task.id, task.createdAtMs, task.revision]);
}

export function useArchivedOwner(target: ArchiveOwner) {
  const serial = useRef(0);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const binding = identity(target);
  const revision = serial.current;
  useLayoutEffect(() => {
    let previous = binding;
    function check() {
      const next = identity(target);
      if (next === previous) return;
      previous = next;
      serial.current++;
      redraw();
    }
    const offFleet = fleet.subscribe(check);
    const offVault = vault.subscribe(check);
    document.addEventListener("visibilitychange", check);
    check();
    return () => {
      offFleet();
      offVault();
      document.removeEventListener("visibilitychange", check);
    };
  }, [target.runId, target.generation]);
  return {
    key: binding && JSON.stringify([target.generation, target.runId, revision]),
    current: () => !!binding && revision === serial.current && binding === identity(target),
  };
}
