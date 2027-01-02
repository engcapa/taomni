import { useLayoutEffect, useReducer, useRef } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

export interface ArchiveOwner {
  runId: string;
  generation: string;
}

type Permission = { epoch: number; capability: "artifact.retirement" | "document.expiry" | "worktree.recovery" };

function identity({ runId, generation }: ArchiveOwner, permission?: Permission) {
  const state = fleet.getState();
  const user = vault.getState();
  if (document.hidden || user.state !== "unlocked" || user.transitionPending || user.requiresUnlock
    || !generation || generation !== state.generation || !state.connected || !state.subscriptionId
    // Retire private evidence and consent on even transient owner interruption.
    || state.error || state.settingsOpen || state.newRunOpen
    || state.page !== "feed" || state.windowLabel !== "main" || !state.selectedTaskId) return null;
  if (permission && (user.securityEpoch !== permission.epoch || !state.capabilities.includes(permission.capability))) return null;
  if (permission?.capability === "worktree.recovery" && state.loading) return null;
  const runs = state.runs.filter((row) => row.id === runId);
  const tasks = state.tasks.filter((row) => row.id === state.selectedTaskId);
  const run = runs[0];
  const task = tasks[0];
  if (runs.length !== 1 || !run || run.state !== "archived" || tasks.length !== 1 || task?.runId !== runId) return null;
  // The checkout tools share one review slot. Several Core commands
  // additionally bind their tickets to the exact owner subscription.
  const checkout = permission?.capability === "worktree.recovery"
    ? [state.subscriptionId, state.capabilities.filter((name) =>
      name.startsWith("worktree.") && name !== "worktree.copyReconciliation").sort()]
    : null;
  return JSON.stringify([generation, user.securityEpoch, runId, run.createdAtMs, run.projectId, run.baseRef, checkout,
    run.policyVersion, task.id, task.createdAtMs, task.revision]);
}

export function useArchivedOwner(target: ArchiveOwner, permission?: Permission) {
  const serial = useRef(0);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const binding = identity(target, permission);
  const revision = serial.current;
  useLayoutEffect(() => {
    let previous = binding;
    function check() {
      const next = identity(target, permission);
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
  }, [target.runId, target.generation, permission?.epoch, permission?.capability]);
  return {
    key: binding && JSON.stringify([target.generation, target.runId, revision]),
    current: () => !!binding && revision === serial.current && binding === identity(target, permission),
  };
}
