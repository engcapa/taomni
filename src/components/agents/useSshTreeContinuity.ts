import { useMemo } from "react";
import { checkCancellation, checkedCatalogHistory, type CatalogCancellation } from "../../lib/orchestration/catalogReceipts";
import { sshTreeAction, type DatabaseBinding, type DatabaseRecord } from "../../lib/orchestration/databaseSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { useObservedOwner } from "./useObservedOwner";

type Seen = {
  revision: number;
  row?: DatabaseRecord;
  expired?: boolean;
  cancelled?: CatalogCancellation;
};

// A refresh or disconnect may unmount the whole remote panel. Keep only
// the current dispatch's public receipts and a local subscriber counter in
// the selected task. No subscription ID, target, grant or comparison data.
function treeHistory() {
  let recent = new Map<string, Seen>();

  function observe(revision: number, items: { operationId: string; row?: DatabaseRecord }[]) {
    const next = new Map<string, Seen>();
    for (const { operationId, row } of items) {
      const prior = recent.get(operationId);
      next.set(operationId, { revision: prior?.revision ?? revision, expired: prior?.expired, row });
    }
    for (const [id, previous] of recent) {
      if (next.size >= 20) break;
      if (!next.has(id)) next.set(id, previous);
    }
    recent = next;
  }

  function verify(binding: DatabaseBinding, rows: DatabaseRecord[]) {
    const earlier: DatabaseRecord[] = [];
    // The refreshed bounded history may omit a previous operation entirely.
    // A returning ID still has to match all immutable and terminal fields.
    for (const row of rows) {
      const prior = recent.get(row.operationId);
      if (prior?.row) earlier.push(prior.row);
      if (prior?.cancelled) checkCancellation(row, prior.cancelled);
    }
    if (earlier.length) checkedCatalogHistory(binding, rows, earlier);
  }

  return {
    verify,
    known: (id: string) => recent.get(id),
    opened: (revision: number, operationId: string) => observe(revision, [{ operationId }]),
    confirmed(revision: number, binding: DatabaseBinding, rows: DatabaseRecord[]) {
      observe(revision, rows.filter((row) => row.dispatchId === binding.dispatchId).map(
        ({ operationId, dispatchId, state, startedAtMs, updatedAtMs, expiresAtMs }) => ({
          operationId, row: { operationId, dispatchId, state, startedAtMs, updatedAtMs, expiresAtMs },
        })));
    },
  };
}

const subscriber = (s: OrchestrationUiState) => s.subscriptionId;

export function useSshTreeContinuity(task: OrchestrationTask | undefined, generation: string, epoch: number) {
  const selected = task?.requestedScope?.includes(sshTreeAction) ? task : undefined;
  const { revision } = useObservedOwner(selected?.id, subscriber);
  const history = useMemo(() => selected ? treeHistory() : undefined, [
    generation, epoch, selected?.id, selected?.runId, selected?.agentId, selected?.createdAtMs, selected?.activeDispatchId,
  ]);
  return history && { history, revision };
}

export type SshTreeContinuity = NonNullable<ReturnType<typeof useSshTreeContinuity>>;
