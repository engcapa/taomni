// Browser-only lifecycle. It never opens a connection, creates real grants
// or produces a Worker response. The hosted fixture covers those boundaries.
import type { DatabaseRecord, DatabaseRoute, MariaTarget } from "../../lib/orchestration/databaseSession";
import { catalogHistoryExample } from "./orchestrationCatalogHistory";

export const mariaExample: MariaTarget = {
  id: "maria_geometry", targetRef: "a".repeat(64), engine: "mariadb", environment: "development",
  host: "columns.invalid", port: 3306, serverMajor: 10, database: "geometry", principal: "shape_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  mariadb: {
    serverVersion: "10.11.11-MariaDB-0ubuntu0.24.04.2", accountHost: "127.0.0.1", serverId: 1717,
    serverUidSha256: "b".repeat(64), rootSha256: "c".repeat(64), tableTagSha256: "d".repeat(64),
    createdUnix: 1770000000,
  },
};

interface Command {
  type: string;
  targetRef?: string;
  mariadbOwner?: string;
  route?: DatabaseRoute;
  operationId?: string;
  review?: string;
  confirmed?: boolean;
  acknowledgeMariadb?: {
    targetRef: string;
    confirmed: boolean;
    columnsOnly: boolean;
    mariadbOwner: string;
    database: string;
    table: string;
    columns: string[];
    mariadb: MariaTarget["mariadb"];
  };
}
interface Ledger {
  rows: DatabaseRecord[];
  pending?: { review: string; mariadbOwner: string; expiresAtMs: number };
  unavailable: boolean;
  shifted?: boolean;
}

const ledgers = new WeakMap<object, Map<string, Ledger>>();

function ledger(scope: object, generation: string, dispatch: string, query: URLSearchParams) {
  const all = ledgers.get(scope) ?? new Map<string, Ledger>();
  ledgers.set(scope, all);
  const key = JSON.stringify([generation, dispatch]);
  const current = all.get(key);
  if (current) return current;
  const state: Ledger = { rows: [], unavailable: query.has("mariaHistory") };
  if (dispatch === "disp-142") {
    const now = Date.now();
    state.rows.push({
      operationId: "a90b3e73-76cf-48e1-89a8-45fff2f80698", dispatchId: dispatch,
      state: query.has("mariaReading") ? "reading" : query.has("mariaConsumed") ? "consumed" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  all.set(key, state);
  return state;
}

export async function mariaFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    const items = structuredClone(state.rows);
    if (items[0]?.state === "permissions" && query.has("mariaReceiptDrift") && !state.shifted) {
      state.shifted = true;
      items[0].expiresAtMs--;
    }
    return { ...binding, status: "history", items: catalogHistoryExample(state, items, query) };
  }
  if (item && (item.state === "reading" || item.state === "ready")) {
    if (command.type !== "cancel" || item.operationId !== command.operationId) throw new Error();
    item.state = item.state === "ready" ? "revoked" : "unconfirmed";
    item.updatedAtMs = now;
    if (query.has("mariaCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(mariaExample);
  if (command.type === "list") {
    return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  }
  if (command.type === "review" && command.mariadbOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), mariadbOwner: command.mariadbOwner,
      expiresAtMs: now + (query.has("mariaShort") ? 2000 : 60000) };
    state.pending = pending;
    if (query.has("mariaChanged")) target.mariadb.tableTagSha256 = "e".repeat(64);
    if (query.has("mariaOrder")) target.columns.reverse();
    if (query.has("mariaDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  const ack = command.acknowledgeMariadb;
  if (command.type !== "start" || !command.confirmed || !ack?.confirmed || !ack.columnsOnly
    || pending.expiresAtMs <= now || ack.mariadbOwner !== pending.mariadbOwner
    || ack.targetRef !== target.targetRef || ack.database !== target.database || ack.table !== target.table
    || JSON.stringify(ack.columns) !== JSON.stringify(target.columns)
    || JSON.stringify(ack.mariadb) !== JSON.stringify(target.mariadb)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.rows.unshift({
    operationId, dispatchId, state: query.has("mariaLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.rows.length = Math.min(state.rows.length, 20);
  if (query.has("mariaLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, mariadbTarget: target.targetRef, operationId, expiresAtMs };
}
