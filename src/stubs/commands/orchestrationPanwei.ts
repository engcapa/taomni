// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, PanweiTarget } from "../../lib/orchestration/databaseSession";

export const panweiExample: PanweiTarget = {
  id: "panwei_geometry", targetRef: "d".repeat(64), engine: "panweidb", environment: "test",
  host: "catalog.invalid", port: 5432, serverMajor: 3, database: "geometry", principal: "pw_reader",
  schema: "approved", table: "shapes", columns: ["shape_id", "name"],
  panwei: {
    release: "V3.0-S3.5.0_B02", versionFunction: "pw_version",
    versionSha256: "a".repeat(64), rootSha256: "b".repeat(64), certificateSha256: "c".repeat(64),
    roleOid: 17000, databaseOid: 17001, namespaceOid: 17002, relationOid: 17003, fileNode: 17004,
    attributeNumbers: [2, 1],
  },
};

type Decision = Pick<PanweiTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "panwei"> & {
  panweiOwner: string;
  confirmed: true;
  metadataOnly: true;
};
interface Command {
  type: string;
  targetRef?: string;
  panweiOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgePanwei?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { panweiOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("panweiHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("panweiConsumed") ? "consumed" : flags.has("panweiReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: PanweiTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.panweiOwner === owner
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.panwei) === JSON.stringify(target.panwei);
}

export async function panweiFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("panweiCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(panweiExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.panweiOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), panweiOwner: command.panweiOwner,
      expiresAtMs: now + (flags.has("panweiShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("panweiChanged")) target.panwei.certificateSha256 = "e".repeat(64);
    if (flags.has("panweiOrder")) target.panwei.attributeNumbers.reverse();
    if (flags.has("panweiNames")) target.columns.reverse();
    if (flags.has("panweiDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.panweiOwner, command.acknowledgePanwei)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("panweiLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("panweiLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, panweiTarget: target.targetRef, operationId, expiresAtMs };
}
