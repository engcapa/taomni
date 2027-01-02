import { liveRecord, type DatabaseBinding, type DatabaseRecord } from "./databaseSession";
import { checkedRemoteHistory, type RemoteStart } from "./remoteSession";
import type { operationApi } from "./workerOperation";

function advance(start: RemoteStart, rows: DatabaseRecord[]) {
  const next = checkedRemoteHistory(start, rows);
  const from = start.observed?.state;
  const to = next.observed?.state;
  if ((from === "ready" && to === "reading")
    || (from === "cancelling" && (to === "reading" || to === "ready" || to === "consumed"))) throw new Error();
  return next;
}

// readDatabaseHistory has checked the wire fields, unique IDs and live count.
// The task history can include older dispatches and is bounded to twenty rows.
// Pin a current live operation even if its start response was lost.
export function checkedCatalogHistory(binding: DatabaseBinding, rows: DatabaseRecord[],
  previous: DatabaseRecord[], start?: RemoteStart): RemoteStart | undefined {
  const now = Date.now();
  if (rows.some((row, index) => row.updatedAtMs > now || row.updatedAtMs < row.startedAtMs
    || (index > 0 && rows[index - 1].updatedAtMs < row.updatedAtMs)
    || ((row.state === "ready" || row.state === "consumed") && row.updatedAtMs >= row.expiresAtMs))) throw new Error();
  for (const observed of previous) {
    const { operationId, dispatchId, startedAtMs, expiresAtMs } = observed;
    const next = rows.find((item) => item.operationId === operationId);
    if (!next) {
      if (dispatchId === binding.dispatchId && liveRecord(observed)) throw new Error();
      continue;
    }
    advance({ operationId, dispatchId, notBeforeMs: startedAtMs, expiresAtMs, observed }, [next]);
  }
  if (!start) return;
  if (start.dispatchId !== binding.dispatchId) throw new Error();
  return advance(start, rows);
}

export type CatalogCancellation = "revoked" | "cancelling";
type Cancellation = { operationId: string; status: CatalogCancellation };

// A tree cancellation may be in flight while the owner checks history.
// Keep the same transport, binding and response checks as the serial panels.
export async function requestCatalogCancellation(binding: DatabaseBinding, operationId: string,
  request: ReturnType<typeof operationApi>["request"]): Promise<CatalogCancellation> {
  const reply = await request<Cancellation>(binding, { type: "cancel", operationId }, 2);
  if (reply.operationId !== operationId || (reply.status !== "revoked" && reply.status !== "cancelling")) {
    throw new Error();
  }
  return reply.status;
}

export function checkCancellation(row: DatabaseRecord | undefined, status: CatalogCancellation) {
  if (!row || row.state === "ready" || row.state === "reading" || row.state === "consumed"
    || (status === "revoked" && row.state !== "revoked")) throw new Error();
}

// Core can return a shorter history, including no rows. An absent terminal
// receipt is still final if it reappears. Keep only the current dispatch's
// latest twenty, preferring Core's latest row order on timestamp ties.
function completedHistory(binding: DatabaseBinding, rows: DatabaseRecord[], earlier: DatabaseRecord[]) {
  const completed = new Map<string, DatabaseRecord>();
  for (const row of [...rows, ...earlier]) {
    if (row.dispatchId === binding.dispatchId && !liveRecord(row)) completed.set(row.operationId, row);
  }
  return [...completed.values()].sort((a, b) => b.updatedAtMs - a.updatedAtMs).slice(0, 20);
}

// Construct once for the mounted task, original subscription and endpoint.
// Keep the last verified metadata through failures. A late poll must never
// change the baseline of a newer refresh, start or cancellation.
export function createCatalogReceipts(read: (binding: DatabaseBinding) => Promise<DatabaseRecord[]>,
  request: ReturnType<typeof operationApi>["request"]) {
  let serial = 0;
  let owner: DatabaseBinding | undefined;
  let previous: DatabaseRecord[] = [];
  let completed: DatabaseRecord[] = [];
  let opened: RemoteStart | undefined;
  let cancellation: Cancellation | undefined;

  function matches(binding: DatabaseBinding) {
    return !!owner && owner.generation === binding.generation && owner.taskId === binding.taskId
      && owner.dispatchId === binding.dispatchId;
  }

  async function history(binding: DatabaseBinding) {
    if (owner && !matches(binding)) throw new Error();
    const id = ++serial;
    const rows = await read(binding);
    if (id !== serial) throw new Error();
    const missing = completed.filter((row) => !previous.some((item) => item.operationId === row.operationId));
    const verified = checkedCatalogHistory(binding, rows, [...previous, ...missing], opened);
    if (cancellation) {
      const { operationId, status } = cancellation;
      const row = rows.find((item) => item.operationId === operationId && item.dispatchId === binding.dispatchId);
      checkCancellation(row, status);
    }
    owner = { ...binding };
    opened = verified?.observed && liveRecord(verified.observed) ? verified : undefined;
    cancellation = undefined;
    previous = rows.map((row) => ({ ...row }));
    completed = completedHistory(binding, previous, completed);
    return rows;
  }

  async function start(send: (rows: DatabaseRecord[]) => Promise<RemoteStart>) {
    const id = ++serial;
    const receipt = await send(previous.map((row) => ({ ...row })));
    if (id !== serial || completed.some((row) => row.operationId === receipt.operationId)) throw new Error();
    opened = receipt;
    return receipt.operationId;
  }

  async function cancel(binding: DatabaseBinding, operationId: string, accepted?: (status: CatalogCancellation) => void) {
    const row = previous.find((item) => item.operationId === operationId && item.dispatchId === binding.dispatchId);
    if (cancellation || !matches(binding) || !row || (row.state !== "reading" && row.state !== "ready")
      || (row.state === "ready" && row.expiresAtMs <= Date.now())) throw new Error();
    const id = ++serial;
    const status = await requestCatalogCancellation(binding, operationId, request);
    if (id !== serial) throw new Error();
    cancellation = { operationId, status };
    accepted?.(status);
  }

  return { history, start, cancel };
}
