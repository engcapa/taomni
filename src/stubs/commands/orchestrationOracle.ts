// Browser rendering scenarios only. No service, credential, SQL or Worker payload.
import type { DatabaseRecord, DatabaseRoute, OracleTarget } from "../../lib/orchestration/databaseSession";

export const oracleExample: OracleTarget = {
  id: "or_geometry", targetRef: "f".repeat(64), engine: "oracle", environment: "test",
  host: "oracle.invalid", port: 9443, serverMajor: 19, database: "sandbox", principal: "or_reader",
  schema: "geometry", table: "shapes", columns: ["shape_id", "name"],
  oracle: {
    release: "19.26.0.0.0", serviceId: "0a1519b0-f3d3-489b-adc9-de71744bdeda", sessionPort: 2484,
    rootSha256: "b".repeat(64), certificateSha256: "c".repeat(64), databaseRootSha256: "d".repeat(64),
    tokenSha256: "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb", dbUniqueName: "vaultdb", instanceName: "qa1",
    pdbName: "pdbdemo", userId: 122, ownerId: 123, objectId: 41679046, dataObjectId: 41679047,
    createdAt: "2026-01-02 03:04:05", lastDdlAt: "2026-01-02 03:05:06",
    columns: [{ dataType: "number", maxBytes: 22, precision: 9, nullable: false },
      { dataType: "varchar2", maxBytes: 48, precision: 0, nullable: true }],
  },
};

type Decision = Pick<OracleTarget, "targetRef" | "database" | "schema" | "table" | "columns" | "oracle"> & {
  oracleOwner: string;
  confirmed: true;
  metadataOnly: true;
  useVaultServiceToken: true;
  publicReadGrant: true;
  readOnlyTransaction: true;
  serviceSideLogin: true;
};
interface Command {
  type: string;
  targetRef?: string;
  oracleOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeOracle?: Decision;
  decision?: {
    review: string;
    targetRef: string;
    oracleOwner: string;
    serviceId: string;
    tokenSha256: string;
    token: string;
    serviceOnly: boolean;
    confirmed: boolean;
  };
}
interface Lifecycle {
  bound: boolean;
  items: DatabaseRecord[];
  refuseHistory: boolean;
  pending?: { oracleOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { bound: !flags.has("oracleSetup"), items: [], refuseHistory: flags.has("oracleHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("oracleConsumed") ? "consumed" : flags.has("oracleReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: OracleTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.metadataOnly === true && ack.useVaultServiceToken === true
    && ack.serviceSideLogin === true
    && ack.oracleOwner === owner && ack.publicReadGrant === true && ack.readOnlyTransaction === true
    && ack.targetRef === target.targetRef && ack.schema === target.schema
    && ack.database === target.database && ack.table === target.table
    && JSON.stringify(ack.columns) === JSON.stringify(target.columns)
    && JSON.stringify(ack.oracle) === JSON.stringify(target.oracle);
}

export async function oracleFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("oracleCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(oracleExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.oracleOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), oracleOwner: command.oracleOwner,
      expiresAtMs: now + (flags.has("oracleShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("oracleChanged")) target.oracle.certificateSha256 = "e".repeat(64);
    if (flags.has("oracleRoot")) target.oracle.rootSha256 = "a".repeat(64);
    if (flags.has("oracleDatabaseId")) target.oracle.ownerId += 1;
    if (flags.has("oracleVersion")) target.oracle.release = "19.25.0.0.0";
    if (flags.has("oracleOrder")) target.oracle.columns.reverse();
    if (flags.has("oraclePort")) target.port = 9440;
    if (flags.has("oracleReplaced")) target.table = "replacement";
    if (flags.has("oracleDatabase")) target.database = "other";
    if (flags.has("oracleBroker")) target.oracle.serviceId = "da7f5056-11d9-41d3-bc96-65d9d56879d1";
    if (flags.has("oracleInstance")) target.oracle.instanceName = "replacement";
    if (flags.has("oracleObject")) target.oracle.objectId += 1;
    if (flags.has("oracleModified")) target.oracle.lastDdlAt = "2026-01-03 03:04:05";
    if (flags.has("oracleBytes")) target.oracle.columns[1].maxBytes = 49;
    if (flags.has("oracleNull")) target.oracle.columns[0].nullable = true;
    if (flags.has("oracleNames")) target.columns.reverse();
    if (flags.has("oracleDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    if (flags.has("oracleToken")) target.oracle.tokenSha256 = "e".repeat(64);
    if (flags.has("oracleTcps")) target.oracle.databaseRootSha256 = "e".repeat(64);
    if (flags.has("oraclePdb")) target.oracle.pdbName = "other";
    if (flags.has("oracleData")) target.oracle.dataObjectId += 1;
    if (flags.has("oraclePrecision")) target.oracle.columns[0].precision += 1;
    return { ...binding, ...pending, status: state.bound ? "review" : "readerTokenRequired", route: command.route, target };
  }
  const pending = state.pending;
  if (command.type === "bindOracleReader" && pending && !state.bound) {
    const grant = command.decision;
    delete state.pending;
    if (!grant || grant.review !== pending.review || grant.oracleOwner !== pending.oracleOwner
      || pending.expiresAtMs <= now || grant.targetRef !== target.targetRef || grant.serviceId !== target.oracle.serviceId
      || grant.tokenSha256 !== target.oracle.tokenSha256 || grant.token !== "a".repeat(64)
      || grant.confirmed !== true || grant.serviceOnly !== true) throw new Error();
    state.bound = true;
    if (flags.has("oracleBindLost")) throw new Error();
    return { ...binding, status: "readerBound", review: pending.review, targetRef: target.targetRef, oracleOwner: pending.oracleOwner };
  }
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (!state.bound || command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.oracleOwner, command.acknowledgeOracle)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("oracleLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("oracleLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, oracleTarget: target.targetRef, operationId, expiresAtMs };
}
