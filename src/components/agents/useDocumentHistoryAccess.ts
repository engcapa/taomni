import { useLayoutEffect, useState } from "react";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

export interface DocumentTarget {
  generation: string;
  taskId: string;
}

// Looking at a prior edit doesn't require a currently running worker. Core
// checks the worker, worktree and backup again before issuing a repair token.
function documentOwner(generation: string, taskId: string) {
  const app = fleet.getState();
  const security = vault.getState();
  if (document.hidden || app.page !== "feed" || !app.connected || app.generation !== generation || !app.subscriptionId
    || app.windowLabel !== "main" || app.selectedTaskId !== taskId
    || !app.capabilities.includes("document.proposals")
    || security.requiresUnlock || security.transitionPending || security.state === "locked") return;
  const tasks = app.tasks.filter((row) => row.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || task.planOnly || !task.requestedScope?.includes("document.edit")) return;
  const runs = app.runs.filter((row) => row.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run || run.state === "frozen") return;
  return { editable: run.state === "active", id: JSON.stringify([generation, app.subscriptionId, security.securityEpoch, security.state,
    run.id, run.createdAtMs, run.state, taskId, task.createdAtMs, task.attemptCount, task.activeDispatchId]) };
}

interface Access {
  owner: string;
  editable: boolean;
  revision: number;
  controller: AbortController;
}

export function useDocumentHistoryAccess({ generation, taskId }: DocumentTarget) {
  const [access, setAccess] = useState<Access>();
  useLayoutEffect(() => {
    let current: Access | undefined;
    let revision = 0;
    const observe = () => {
      const owner = documentOwner(generation, taskId);
      if (owner?.id === current?.owner) return;
      // Invalidate the promise and withdraw even a queued confirmation now.
      // Rendering can batch a loss and return of the same subscription.
      current?.controller.abort();
      current = owner ? {
        owner: owner.id, editable: owner.editable, revision: ++revision, controller: new AbortController(),
      } : undefined;
      setAccess(current);
    };
    const unsubscribe = fleet.subscribe(observe);
    const unwatch = vault.subscribe(observe);
    document.addEventListener("visibilitychange", observe);
    observe();
    return () => {
      unsubscribe();
      unwatch();
      document.removeEventListener("visibilitychange", observe);
      current?.controller.abort();
    };
  }, [generation, taskId]);
  return access && !access.controller.signal.aborted && access.owner === documentOwner(generation, taskId)?.id
    ? access : undefined;
}
