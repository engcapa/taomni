// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, TrinoTarget } from "../../lib/orchestration/databaseSession";

export const trinoExample: TrinoTarget = {
  id: "tr_geometry", targetRef: "d".repeat(64), engine: "trino", environment: "test",
  host: "catalog.invalid", port: 8443, serverMajor: 484, database: "sandbox", principal: "tr_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  trino: {
    release: "484", connector: "hive", accessControl: "read-only+sql-standard",
    rootSha256: "b".repeat(64), certificateSha256: "c".repeat(64),
    columns: [{ dataType: "bigint", nullable: true }, { dataType: "varchar", nullable: true }],
  },
};

type Decision = Pick<TrinoTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "trino"> & {
  trinoOwner: string;
  confirmed: true;
  metadataOnly: true;
  useHttpsWithVault: true;
  acknowledgeSelectGrant: true;
  readOnlyTransaction: true;
};
interface Command {
  type: string;
  targetRef?: string;
  trinoOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeTrino?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { trinoOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("trinoHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("trinoConsumed") ? "consumed" : flags.has("trinoReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: TrinoTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.useHttpsWithVault === true
    && ack.trinoOwner === owner && ack.acknowledgeSelectGrant === true && ack.readOnlyTransaction === true
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.trino) === JSON.stringify(target.trino);
}

export async function trinoFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("trinoCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(trinoExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.trinoOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), trinoOwner: command.trinoOwner,
      expiresAtMs: now + (flags.has("trinoShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("trinoChanged")) target.trino.certificateSha256 = "e".repeat(64);
    if (flags.has("trinoOrder")) target.trino.columns.reverse();
    if (flags.has("trinoPort")) target.port = 9440;
    if (flags.has("trinoReplaced")) target.table = "replacement";
    if (flags.has("trinoCatalog")) target.database = "other";
    if (flags.has("trinoConnector")) target.trino.connector = "iceberg";
    if (flags.has("trinoAccess")) target.trino.accessControl = "allow-all";
    if (flags.has("trinoNull")) target.trino.columns[0].nullable = false;
    if (flags.has("trinoNames")) target.columns.reverse();
    if (flags.has("trinoDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.trinoOwner, command.acknowledgeTrino)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("trinoLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("trinoLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, trinoTarget: target.targetRef, operationId, expiresAtMs };
}
