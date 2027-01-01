import { useLayoutEffect, useState } from "react";
import type { HistoryContext } from "../../lib/orchestration/historySearch";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

export type HistoryTarget = HistoryContext & { taskId: string; epoch: number };

// Core permits metadata search on active and settled runs. Keep the
// selected task and its enclosing subscription local to this window.
function owner({ generation, runId, taskId, epoch }: HistoryTarget) {
  const app = fleet.getState();
  const security = vault.getState();
  if (!generation || app.generation !== generation || !app.connected || !app.subscriptionId
    || app.windowLabel !== "main" || document.hidden || app.page !== "feed" || app.newRunOpen || app.settingsOpen
    || app.selectedTaskId !== taskId || !app.capabilities.includes("run.tools")
    || security.securityEpoch !== epoch || security.state === "locked" || security.requiresUnlock
    || security.transitionPending) return;
  const runs = app.runs.filter((row) => row.id === runId);
  const tasks = app.tasks.filter((row) => row.id === taskId);
  const run = runs[0];
  const task = tasks[0];
  if (runs.length !== 1 || tasks.length !== 1 || !run || !task || task.runId !== runId
    || (run.state !== "active" && run.state !== "settled")) return;
  return JSON.stringify([generation, app.subscriptionId, epoch, security.state,
    runId, run.createdAtMs, run.projectId, run.state, taskId, task.createdAtMs, task.attemptCount, task.activeDispatchId]);
}

interface Access {
  owner: string;
  revision: number;
  controller: AbortController;
}

export function useHistoryIndexAccess(target: HistoryTarget) {
  const { generation, runId, taskId, epoch } = target;
  const [access, setAccess] = useState<Access>();
  useLayoutEffect(() => {
    let current: Access | undefined;
    let revision = 0;
    const observe = () => {
      const next = owner({ generation, runId, taskId, epoch });
      if (current?.owner === next) return;
      // React may batch a loss and return. Abort before a queued answer
      // or the next index page can use the old owner's consent.
      current?.controller.abort();
      current = next ? { owner: next, revision: ++revision, controller: new AbortController() } : undefined;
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
  }, [generation, runId, taskId, epoch]);
  return access && !access.controller.signal.aborted && access.owner === owner(target) ? access : undefined;
}
