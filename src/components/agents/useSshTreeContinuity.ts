import { useMemo } from "react";
import { checkCancellation, checkedCatalogHistory, type CatalogCancellation } from "../../lib/orchestration/catalogReceipts";
import { liveRecord, sshTreeAction, type DatabaseBinding, type DatabaseRecord } from "../../lib/orchestration/databaseSession";
import type { RemoteStart } from "../../lib/orchestration/remoteSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { useObservedOwner } from "./useObservedOwner";

type Start = Pick<RemoteStart, "operationId" | "dispatchId" | "notBeforeMs" | "expiresAtMs"> & {
  reviewExpiresAtMs: number;
};

type Stop = {
  operationId: string;
  phase: "pending" | "unknown";
  rejectedAtMs?: number;
};

type Seen = {
  revision: number;
  row?: DatabaseRecord;
  start?: Start;
  expired?: boolean;
  stopping?: Stop;
  cancelled?: CatalogCancellation;
};

type Opening = { revision: number; reviewExpiresAtMs: number };

// A refresh or disconnect may unmount the whole remote panel. Keep only
// the current dispatch's public receipts and a local subscriber counter in
// the selected task. No subscription ID, target, grant or comparison data.
function treeHistory() {
  let recent = new Map<string, Seen>();
  let stopVersion = 0;
  let latestLive: string | undefined;
  let opening: Opening | undefined;
  let lost: Opening | undefined;
  const listeners = new Set<() => void>();

  function observe(revision: number, items: { operationId: string; row?: DatabaseRecord; start?: Start }[]) {
    const next = new Map<string, Seen>();
    // A new independently authorized live row can displace the old one
    // from a bounded history. Only the current action requires a readback.
    latestLive = items.find((item) => item.start || (item.row && liveRecord(item.row)))?.operationId;
    for (const { operationId, row, start } of items) {
      const prior = recent.get(operationId);
      // A lost start response cannot prove that an unidentified operation
      // belongs to a replacement subscriber. A fresh exact start can.
      const owner = lost && row && row.startedAtMs < lost.reviewExpiresAtMs ? lost.revision : revision;
      // A read can finish while a stop is in flight. A new result may be
      // withdrawn separately only if it was published after a rejected stop.
      const stop = prior?.stopping;
      const stopping = row && (row.state === "reading" || row.state === "ready")
        && !(row.state === "ready" && stop?.rejectedAtMs !== undefined && row.updatedAtMs > stop.rejectedAtMs)
        ? stop : undefined;
      next.set(operationId, { revision: prior?.revision ?? owner, expired: prior?.expired, row, start, stopping });
    }
    for (const [id, previous] of recent) {
      if (next.size >= 20) break;
      if (!next.has(id)) next.set(id, previous);
    }
    recent = next;
  }

  function verify(binding: DatabaseBinding, rows: DatabaseRecord[]) {
    const earlier: DatabaseRecord[] = [];
    // A verified start may still be waiting for its first history row
    // when the original panel unmounts. Do not substitute another ID.
    for (const prior of recent.values()) {
      const row = prior.row;
      if (row && row.operationId === latestLive && (prior.stopping || prior.cancelled) && row.expiresAtMs > Date.now()
        && !rows.some((item) => item.operationId === row.operationId
          || (item.dispatchId === binding.dispatchId && liveRecord(item)))) throw new Error();
      const start = prior.start;
      if (start && (start.expiresAtMs > Date.now() || rows.some((row) => row.operationId === start.operationId))) {
        const row = checkedCatalogHistory(binding, rows, [], start)?.observed;
        // Core rejects even equality with the review deadline at receipt creation.
        if (!row || row.startedAtMs >= start.reviewExpiresAtMs) throw new Error();
      }
    }
    // The refreshed bounded history may omit a previous operation entirely.
    // A returning ID still has to match all immutable and terminal fields.
    for (const row of rows) {
      const prior = recent.get(row.operationId);
      if (prior?.row) earlier.push(prior.row);
      if (prior?.cancelled) checkCancellation(row, prior.cancelled);
    }
    if (earlier.length) checkedCatalogHistory(binding, rows, earlier);
  }

  function settle(attempt: Opening, receipt?: RemoteStart) {
    if (opening !== attempt) return;
    if (receipt) {
      const { operationId, dispatchId, notBeforeMs, expiresAtMs } = receipt;
      observe(attempt.revision, [{ operationId, start: {
        operationId, dispatchId, notBeforeMs, expiresAtMs, reviewExpiresAtMs: attempt.reviewExpiresAtMs,
      } }]);
    } else {
      // Two failed acknowledgements cannot transfer the earlier approval.
      lost = lost && lost.reviewExpiresAtMs + 90_000 > Date.now()
        ? { revision: lost.revision, reviewExpiresAtMs: Math.max(lost.reviewExpiresAtMs, attempt.reviewExpiresAtMs) }
        : attempt;
    }
    opening = undefined;
    listeners.forEach((listener) => listener());
  }

  function notifyStop() {
    stopVersion++;
    listeners.forEach((listener) => listener());
  }

  // The original panel may be gone when the reply arrives. Match the
  // attempt itself, never just the operation ID or the current selection.
  function beginStop(revision: number, row: DatabaseRecord) {
    const seen = recent.get(row.operationId);
    const saved = seen?.row;
    if (!seen || !saved || latestLive !== row.operationId || seen.revision !== revision
      || seen.expired || seen.stopping || seen.cancelled
      || (row.state !== "reading" && row.state !== "ready") || saved.state !== row.state
      || saved.startedAtMs !== row.startedAtMs || saved.updatedAtMs !== row.updatedAtMs
      || saved.dispatchId !== row.dispatchId || saved.expiresAtMs !== row.expiresAtMs) return;
    const remaining = row.expiresAtMs - Date.now();
    if (remaining <= 0) {
      seen.expired = true;
      notifyStop();
      return;
    }
    const attempt: Stop = { operationId: row.operationId, phase: "pending" };
    seen.stopping = attempt;
    notifyStop();
    const timer = window.setTimeout(() => finish(undefined, false, true), Math.min(90_000, remaining));
    function finish(status?: CatalogCancellation, rejected = false, elapsed = false) {
      window.clearTimeout(timer);
      const current = recent.get(attempt.operationId);
      if (!current || current.stopping !== attempt || attempt.phase !== "pending") return;
      if (elapsed || Date.now() >= row.expiresAtMs) current.expired = true;
      if (status) {
        current.cancelled = status;
        current.stopping = undefined;
      } else {
        attempt.phase = "unknown";
        if (rejected && row.state === "reading" && current.row?.state === "reading") {
          attempt.rejectedAtMs = Date.now();
        }
      }
      if (latestLive === attempt.operationId) notifyStop();
    }
    return finish;
  }

  return {
    verify,
    beginStop,
    stopVersion: () => stopVersion,
    known: (id: string) => recent.get(id),
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    waiting: () => opening,
    begin(revision: number, reviewExpiresAtMs: number) {
      if (opening) throw new Error();
      opening = { revision, reviewExpiresAtMs };
      listeners.forEach((listener) => listener());
      return opening;
    },
    settle,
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
  const { revision, current } = useObservedOwner(selected?.id, subscriber);
  const history = useMemo(() => selected ? treeHistory() : undefined, [
    generation, epoch, selected?.id, selected?.runId, selected?.agentId, selected?.createdAtMs, selected?.activeDispatchId,
  ]);
  return history && { history, revision, current };
}

export type SshTreeContinuity = NonNullable<ReturnType<typeof useSshTreeContinuity>>;
