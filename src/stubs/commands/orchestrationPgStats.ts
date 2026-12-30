// Synthetic UI lifecycles only. There is no server, estimate or Worker delivery here.
import type { DatabaseRecord, DatabaseRoute, PgStatsTarget } from "../../lib/orchestration/databaseSession";

export const pgStatsExample: PgStatsTarget = {
  id: "shape_stats", targetRef: "c".repeat(64), engine: "postgresql", environment: "test",
  host: "planner.invalid", port: 5432, serverMajor: 16, database: "geometry", principal: "stats_reader",
  schema: "public", table: "shapes", columns: [],
  relationStats: { databaseOid: 19184, namespaceOid: 2200, relationOid: 19008, fileNode: 19008 },
};

interface Command {
  type: string;
  targetRef?: string;
  statsOwner?: string;
  route?: DatabaseRoute;
  operationId?: string;
  review?: string;
  confirmed?: boolean;
  acknowledgeRelationStats?: {
    targetRef?: string;
    confirmed?: boolean;
    acceptApproximation?: boolean;
    noBusinessAccess?: boolean;
    statsOwner?: string;
    schema?: string;
    database?: string;
    table?: string;
    relationStats?: PgStatsTarget["relationStats"];
  };
}
interface Ledger {
  rows: DatabaseRecord[];
  pending?: { review: string; statsOwner: string; expiresAtMs: number };
  unavailable?: boolean;
}

const ledgers = new WeakMap<object, Map<string, Ledger>>();

function ledger(scope: object, generation: string, dispatchId: string, query: URLSearchParams) {
  let all = ledgers.get(scope);
  if (!all) {
    all = new Map<string, Ledger>();
    ledgers.set(scope, all);
  }
  const key = generation + "/" + dispatchId;
  const current = all.get(key);
  if (current) return current;
  const state: Ledger = { rows: [], unavailable: query.has("statsHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.rows.push({
      operationId: "a90b3e73-76cf-48e1-89a8-45fff2f80698", dispatchId,
      state: query.has("statsReading") ? "reading" : query.has("statsConsumed") ? "consumed" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  all.set(key, state);
  return state;
}

export async function statsFixture(args: Record<string, unknown>, generation: string, scope: object) {
  const request = args.request as { generation: string; taskId: string; dispatchId: string; command: Command };
  const { taskId, dispatchId, command } = request;
  if (generation !== request.generation || !["T-141", "T-142"].includes(taskId)
    || dispatchId !== "disp-" + taskId.slice(2)) throw new Error();
  const query = new URLSearchParams(window.location.search);
  const state = ledger(scope, generation, dispatchId, query);
  const binding = { generation, taskId, dispatchId };
  const now = Date.now();
  const item = state.rows[0];
  if (item && ["reading", "ready"].includes(item.state) && item.expiresAtMs <= now) {
    item.state = "expired";
    item.updatedAtMs = now;
  }
  if (command.type === "history") {
    if (state.unavailable) {
      state.unavailable = false;
      throw new Error();
    }
    return { ...binding, status: "history", items: structuredClone(state.rows) };
  }
  if (item && (item.state === "reading" || item.state === "ready")) {
    if (command.type !== "cancel" || !item.operationId || item.operationId !== command.operationId) throw new Error();
    item.state = item.state === "ready" ? "revoked" : "unconfirmed";
    item.updatedAtMs = now;
    if (query.has("statsCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(pgStatsExample);
  if (command.type === "list") {
    return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  }
  if (command.type === "review" && command.statsOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), statsOwner: command.statsOwner,
      expiresAtMs: now + (query.has("statsShort") ? 2000 : 60000) };
    state.pending = pending;
    if (query.has("statsChanged")) target.relationStats.fileNode++;
    if (query.has("statsDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  const ack = command.acknowledgeRelationStats;
  if (command.type !== "start" || !command.confirmed || !ack?.confirmed || !ack.noBusinessAccess
    || !ack.acceptApproximation || pending.expiresAtMs <= now || ack.statsOwner !== pending.statsOwner
    || ack.targetRef !== target.targetRef || ack.database !== target.database || ack.schema !== target.schema
    || ack.table !== target.table || JSON.stringify(ack.relationStats) !== JSON.stringify(target.relationStats)) {
    throw new Error();
  }
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.rows.unshift({
    operationId, dispatchId, state: query.has("statsLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.rows.length = Math.min(state.rows.length, 20);
  if (query.has("statsLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, statsTarget: target.targetRef, operationId, expiresAtMs };
}
