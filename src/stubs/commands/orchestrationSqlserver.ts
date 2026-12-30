// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, SqlserverTarget } from "../../lib/orchestration/databaseSession";

export const sqlserverExample: SqlserverTarget = {
  id: "sq_geometry", targetRef: "d".repeat(64), engine: "sqlserver", environment: "test",
  host: "sql.invalid", port: 1433, serverMajor: 16, database: "sandbox", principal: "sq_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  sqlserver: {
    release: "16.0.4245.2", serverName: "QA-SQL", rootSha256: "b".repeat(64), loginSidSha256: "c".repeat(64),
    brokerGuid: "da7f5056-11d9-41d3-bc96-65d9d56879d0", databaseId: 5, objectId: 41679046,
    createdAt: "2026-01-02 03:04:05.000", modifiedAt: "2026-01-02 03:05:06.003",
    columns: [{ dataType: "int", maxBytes: 4, nullable: false }, { dataType: "nvarchar", maxBytes: 96, nullable: true }],
  },
};

type Decision = Pick<SqlserverTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "sqlserver"> & {
  sqlserverOwner: string;
  confirmed: true;
  metadataOnly: true;
  useTlsWithVault: true;
  viewDefinitionOnly: true;
  readOnlyDatabase: true;
  dedicatedRoot: true;
};
interface Command {
  type: string;
  targetRef?: string;
  sqlserverOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeSqlserver?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { sqlserverOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("sqlserverHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("sqlserverConsumed") ? "consumed" : flags.has("sqlserverReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: SqlserverTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.useTlsWithVault === true
    && ack.dedicatedRoot === true
    && ack.sqlserverOwner === owner && ack.viewDefinitionOnly === true && ack.readOnlyDatabase === true
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.sqlserver) === JSON.stringify(target.sqlserver);
}

export async function sqlserverFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("sqlserverCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(sqlserverExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.sqlserverOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), sqlserverOwner: command.sqlserverOwner,
      expiresAtMs: now + (flags.has("sqlserverShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("sqlserverChanged")) target.sqlserver.loginSidSha256 = "e".repeat(64);
    if (flags.has("sqlserverRoot")) target.sqlserver.rootSha256 = "a".repeat(64);
    if (flags.has("sqlserverDatabaseId")) target.sqlserver.databaseId += 1;
    if (flags.has("sqlserverVersion")) target.sqlserver.release = "16.0.4245.3";
    if (flags.has("sqlserverOrder")) target.sqlserver.columns.reverse();
    if (flags.has("sqlserverPort")) target.port = 9440;
    if (flags.has("sqlserverReplaced")) target.table = "replacement";
    if (flags.has("sqlserverDatabase")) target.database = "other";
    if (flags.has("sqlserverBroker")) target.sqlserver.brokerGuid = "da7f5056-11d9-41d3-bc96-65d9d56879d1";
    if (flags.has("sqlserverInstance")) target.sqlserver.serverName = "replacement";
    if (flags.has("sqlserverObject")) target.sqlserver.objectId += 1;
    if (flags.has("sqlserverModified")) target.sqlserver.modifiedAt = "2026-01-03 03:04:05.000";
    if (flags.has("sqlserverBytes")) target.sqlserver.columns[1].maxBytes = 48;
    if (flags.has("sqlserverNull")) target.sqlserver.columns[0].nullable = true;
    if (flags.has("sqlserverNames")) target.columns.reverse();
    if (flags.has("sqlserverDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.sqlserverOwner, command.acknowledgeSqlserver)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("sqlserverLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("sqlserverLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, sqlserverTarget: target.targetRef, operationId, expiresAtMs };
}
