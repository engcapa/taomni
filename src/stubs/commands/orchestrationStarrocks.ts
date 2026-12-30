// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, StarrocksTarget } from "../../lib/orchestration/databaseSession";

export const starrocksExample: StarrocksTarget = {
  id: "sr_geometry", targetRef: "d".repeat(64), engine: "starrocks", environment: "test",
  host: "catalog.invalid", port: 8443, serverMajor: 4, database: "geometry", principal: "sr_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  starrocks: {
    release: "4.1.0 0782ad7", sessionPort: 9030,
    rootSha256: "b".repeat(64), certificateSha256: "c".repeat(64),
    readerHost: "192.0.2.84", tableId: "50342",
    columns: [{ dataType: "bigint", nullable: false }, { dataType: "varchar", nullable: true }],
  },
};

type Decision = Pick<StarrocksTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "starrocks"> & {
  starrocksOwner: string;
  confirmed: true;
  metadataOnly: true;
  useHttpsWithVault: true;
};
interface Command {
  type: string;
  targetRef?: string;
  starrocksOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeStarrocks?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { starrocksOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("starrocksHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("starrocksConsumed") ? "consumed" : flags.has("starrocksReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: StarrocksTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.useHttpsWithVault === true && ack.starrocksOwner === owner
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.starrocks) === JSON.stringify(target.starrocks);
}

export async function starrocksFixture(args: Record<string, unknown>, generation: string, scope: object) {
  const request = args.request as { generation: string; taskId: string; dispatchId: string; command: Command };
  const { taskId, dispatchId, command } = request;
  if (generation !== request.generation || !["T-141", "T-142"].includes(taskId)
    || dispatchId !== "disp-" + taskId.slice(2)) throw new Error();
  const flags = new URLSearchParams(window.location.search);
  const binding = { generation, dispatchId, taskId };
  const state = stateFor(scope, generation, dispatchId, flags);
  const item = state.items[0];
  const now = Date.now();
  if (item && (item.state === "ready" || item.state === "reading") && item.expiresAtMs <= now) {
    item.state = "expired";
    item.updatedAtMs = now;
  }
  if (command.type === "history") {
    if (state.refuseHistory) {
      state.refuseHistory = false;
      throw new Error();
    }
    return { ...binding, status: "history", items: structuredClone(state.items) };
  }
  if (item && (item.state === "reading" || item.state === "ready")) {
    if (command.type !== "cancel" || item.operationId !== command.operationId) throw new Error();
    item.state = item.state === "ready" ? "revoked" : "unconfirmed";
    item.updatedAtMs = now;
    if (flags.has("starrocksCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(starrocksExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.starrocksOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), starrocksOwner: command.starrocksOwner,
      expiresAtMs: now + (flags.has("starrocksShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("starrocksChanged")) target.starrocks.certificateSha256 = "e".repeat(64);
    if (flags.has("starrocksOrder")) target.starrocks.columns.reverse();
    if (flags.has("starrocksPort")) target.starrocks.sessionPort = 9440;
    if (flags.has("starrocksReplaced")) target.starrocks.tableId = "50343";
    if (flags.has("starrocksAddress")) target.starrocks.readerHost = "192.0.2.8";
    if (flags.has("starrocksNull")) target.starrocks.columns[0].nullable = true;
    if (flags.has("starrocksNames")) target.columns.reverse();
    if (flags.has("starrocksDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.starrocksOwner, command.acknowledgeStarrocks)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("starrocksLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("starrocksLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, starrocksTarget: target.targetRef, operationId, expiresAtMs };
}
