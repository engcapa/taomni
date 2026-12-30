// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, ClickhouseTarget } from "../../lib/orchestration/databaseSession";

export const clickhouseExample: ClickhouseTarget = {
  id: "ch_geometry", targetRef: "d".repeat(64), engine: "clickhouse", environment: "test",
  host: "catalog.invalid", port: 8443, serverMajor: 26, database: "geometry", principal: "ch_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  clickhouse: {
    release: "26.3.1.5", sessionPort: 9000,
    rootSha256: "b".repeat(64), certificateSha256: "c".repeat(64),
    serverUuid: "84040078-3b27-408d-96b5-09fb4e05801c",
    databaseUuid: "554255bb-abd2-44a1-bf26-19631f40af7e",
    tableUuid: "90148039-ec9c-42be-a02d-83439d909d39",
    metadataVersion: 1775433600, readerProfile: "taomni_ro_" + "d".repeat(32),
    columnTypes: ["UInt64", "Nullable(String)"],
  },
};

type Decision = Pick<ClickhouseTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "clickhouse"> & {
  clickhouseOwner: string;
  confirmed: true;
  metadataOnly: true;
};
interface Command {
  type: string;
  targetRef?: string;
  clickhouseOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeClickhouse?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { clickhouseOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("clickhouseHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("clickhouseConsumed") ? "consumed" : flags.has("clickhouseReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: ClickhouseTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.clickhouseOwner === owner
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.clickhouse) === JSON.stringify(target.clickhouse);
}

export async function clickhouseFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("clickhouseCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(clickhouseExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.clickhouseOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), clickhouseOwner: command.clickhouseOwner,
      expiresAtMs: now + (flags.has("clickhouseShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("clickhouseChanged")) target.clickhouse.certificateSha256 = "e".repeat(64);
    if (flags.has("clickhouseOrder")) target.clickhouse.columnTypes.reverse();
    if (flags.has("clickhousePort")) target.clickhouse.sessionPort = 9440;
    if (flags.has("clickhouseReplaced")) target.clickhouse.tableUuid = crypto.randomUUID();
    if (flags.has("clickhouseNames")) target.columns.reverse();
    if (flags.has("clickhouseDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: "review", route: command.route, target };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.clickhouseOwner, command.acknowledgeClickhouse)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("clickhouseLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("clickhouseLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, clickhouseTarget: target.targetRef, operationId, expiresAtMs };
}
