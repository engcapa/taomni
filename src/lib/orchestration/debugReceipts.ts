import { checkCancellation, checkedCatalogHistory, type CatalogCancellation } from "./catalogReceipts";
import { liveRecord } from "./databaseSession";
import type { Accepted, Audience, Page, RecordRow } from "./debugStep";
import type { RemoteStart } from "./remoteSession";

// Keep only retired IDs in the task panel across a transient loss of access.
// Never carry a grant, sample, target, or source into a restored subscription.
export function retiredDebugIds() {
  const retired = new Set<string>();
  return {
    has: (id: string) => retired.has(id),
    close(id: string) {
      retired.delete(id);
      retired.add(id);
      // Core exposes at most twenty rows, newest first.
      if (retired.size > 20) retired.delete(retired.values().next().value!);
    },
  };
}

type Retired = ReturnType<typeof retiredDebugIds>;
type Origin = RemoteStart & Pick<Accepted, "targetDigest" | "stepCount">;

// Only the owning panel calls these methods, after its sequence and current
// access have been checked. A failed read must not replace the last proof.
export function debugReceipts(owner: Audience, retired: Retired) {
  let previous: RecordRow[] = [];
  let origin: Origin | undefined;
  let cancellation: { id: string; status: CatalogCancellation } | undefined;
  let stopPermitted = false;

  function started(review: string, receipt: Accepted, notBeforeMs: number) {
    const { operationId } = receipt;
    if (!owner.dispatchId || operationId === review || retired.has(operationId)
      || previous.some(row => row.operationId === operationId)) throw new Error();
    origin = { ...receipt, dispatchId: owner.dispatchId, notBeforeMs };
    stopPermitted = true;
  }

  function status({ current, items }: Page) {
    const active = items.filter(row => row.dispatchId === owner.dispatchId && liveRecord(row));
    if (active.length > 1) throw new Error();
    if (cancellation) {
      const { id, status } = cancellation;
      const row = items.find(item => item.operationId === id && item.dispatchId === owner.dispatchId);
      // An acknowledged stop is already final for disclosure. Its row may
      // roll out of the window without blocking an unrelated new operation.
      if (row) checkCancellation(row, status);
    }
    const prior = previous.filter(row => !retired.has(row.operationId)
      || items.some(item => item.operationId === row.operationId));
    const checked = checkedCatalogHistory(owner, items, prior, origin);
    let next: Origin | undefined;
    if (current) {
      const { operationId, expiresAtMs, targetDigest, stepCount } = current;
      const row = active[0];
      if (!row || row.operationId !== operationId || row.expiresAtMs !== expiresAtMs
        || row.state !== current.state || retired.has(operationId)
        || (origin && (origin.operationId !== operationId || origin.targetDigest !== targetDigest
          || origin.stepCount !== stepCount || !checked?.observed))) throw new Error();
      next = { operationId, targetDigest, stepCount, expiresAtMs, dispatchId: row.dispatchId,
        notBeforeMs: row.startedAtMs, observed: { ...row } };
    }
    // A current=null response can still carry other sessions' live history.
    // Their receipt IDs never confer permission to stop or collect.
    if (!next && origin) retired.close(origin.operationId);
    for (const row of [...items].reverse()) {
      if (row.dispatchId === owner.dispatchId && (!liveRecord(row) || row.state === "cancelling")) {
        retired.close(row.operationId);
      }
    }
    cancellation = undefined;
    previous = items.map(row => ({ ...row }));
    origin = next;
    stopPermitted = !!next;
  }

  function stoppable() {
    if (!origin || !stopPermitted || retired.has(origin.operationId)) return;
    return { operationId: origin.operationId, expiresAtMs: origin.expiresAtMs };
  }

  function beginStop(id: string) {
    if (stoppable()?.operationId !== id || !origin || origin.expiresAtMs <= Date.now()) throw new Error();
    // An uncertain stop requires a new verified status before another stop.
    stopPermitted = false;
  }

  function stopped(id: string, status: CatalogCancellation) {
    if (origin?.operationId !== id) throw new Error();
    retired.close(id);
    cancellation = { id, status };
    origin = undefined;
    stopPermitted = false;
  }

  function release() {
    if (origin) retired.close(origin.operationId);
    stopPermitted = false;
    origin = undefined;
  }

  return { started, status, stoppable, beginStop, stopped, release };
}
