import { useState } from "react";
import { createSelectionReceipts, type CatalogTarget } from "../../lib/orchestration/catalogSelection";
import { databaseTask, selectedDatabase, type DatabaseRecord } from "../../lib/orchestration/databaseSession";
import type { RemoteStart } from "../../lib/orchestration/remoteSession";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { useCatalogSelection, useSelectionOwner, type Authority, type SelectionProps } from "./useCatalogSelection";
import { security, type DisclosureTask } from "./useDisclosureOwner";
import { useObservedOwner } from "./useObservedOwner";

// The existing selector decides who may use the panel. Its final snapshot
// alone cannot tell whether the owner disappeared and returned in one batch.
function historyOwner(s: OrchestrationUiState, id: string) {
  const vault = useVaultStore.getState();
  const matches = s.tasks.filter((row) => row.id === id);
  const row = matches[0];
  if (!row || matches.length !== 1 || row.planOnly || !s.connected || s.loading || s.error || s.windowLabel !== "main"
    || !s.subscriptionId || s.selectedTaskId !== id || !security(vault, vault.securityEpoch)
    || document.hidden || !databaseTask(row, s.capabilities)) return null;
  const runs = s.runs.filter((run) => run.id === row.runId);
  return JSON.stringify([s.generation, s.subscriptionId, vault.securityEpoch, selectedDatabase(row.requestedScope),
    row.runId, row.agentId, row.revision, row.activeDispatchId, row.operationId, row.slotHeld, row.state, row.dispatchState,
    runs.length, runs[0]?.state, !!row.activeDispatchId && s.tasks.some((t) => t.id !== id && t.activeDispatchId === row.activeDispatchId)]);
}

export function useDatabaseOwner(props: DisclosureTask, action: Parameters<typeof useSelectionOwner>[1]) {
  const { owner, runnable } = useSelectionOwner(props, action);
  const { task, generation, epoch, readOnly } = props;
  const session = useObservedOwner(task.id, historyOwner);
  const key = JSON.stringify([session.revision, owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return { owner: session.binding ? owner : null, runnable, key };
}

export type DatabaseAuthority<T extends CatalogTarget> = Omit<Authority<T>, "start" | "history" | "cancel"> & {
  startReceipt(...args: [...Parameters<Authority<T>["start"]>, previous: DatabaseRecord[]]): Promise<RemoteStart>;
};

export function useDatabaseSelection<T extends CatalogTarget>(props: SelectionProps, api: DatabaseAuthority<T>) {
  const [receipts] = useState(createSelectionReceipts);
  return useCatalogSelection<T>(props, {
    ...api,
    history: receipts.history,
    cancel: receipts.cancel,
    start(scope, ticket, checks) {
      return receipts.start((rows) => api.startReceipt(scope, ticket, checks, rows));
    },
  });
}
