// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, PrestoTarget } from "../../lib/orchestration/databaseSession";

export const prestoExample: PrestoTarget = {
  id: "ps_geometry", targetRef: "d".repeat(64), engine: "presto", environment: "test",
  host: "presto.invalid", port: 8443, serverMajor: 300, database: "sandbox", principal: "ps_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  presto: {
    release: "0.300", nodeId: "qa-coordinator", connector: "hive-hadoop2", accessControl: "read-only+sql-standard",
    rootSha256: "b".repeat(64), certificateSha256: "c".repeat(64),
    columns: [{ dataType: "bigint", nullable: true }, { dataType: "varchar", nullable: true }],
  },
};

type Decision = Pick<PrestoTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "presto"> & {
  prestoOwner: string;
  confirmed: true;
  metadataOnly: true;
  useHttpsWithVault: true;
  acknowledgeSelectGrant: true;
  readOnlyTransaction: true;
  singleCoordinator: true;
};
interface Command {
  type: string;
  targetRef?: string;
  prestoOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgePresto?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { prestoOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("prestoHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("prestoConsumed") ? "consumed" : flags.has("prestoReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: PrestoTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.useHttpsWithVault === true
    && ack.singleCoordinator === true
    && ack.prestoOwner === owner && ack.acknowledgeSelectGrant === true && ack.readOnlyTransaction === true
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.presto) === JSON.stringify(target.presto);
}

export async function prestoFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("prestoCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(prestoExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.prestoOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), prestoOwner: command.prestoOwner,
      expiresAtMs: now + (flags.has("prestoShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("prestoChanged")) target.presto.certificateSha256 = "e".repeat(64);
    if (flags.has("prestoOrder")) target.presto.columns.reverse();
    if (flags.has("prestoPort")) target.port = 9440;
    if (flags.has("prestoReplaced")) target.table = "replacement";
    if (flags.has("prestoCatalog")) target.database = "other";
    if (flags.has("prestoConnector")) target.presto.connector = "iceberg";
    if (flags.has("prestoNode")) target.presto.nodeId = "replacement";
    if (flags.has("prestoAccess")) target.presto.accessControl = "allow-all";
    if (flags.has("prestoNull")) target.presto.columns[0].nullable = false;
    if (flags.has("prestoNames")) target.columns.reverse();
    if (flags.has("prestoDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.prestoOwner, command.acknowledgePresto)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("prestoLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("prestoLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, prestoTarget: target.targetRef, operationId, expiresAtMs };
}
