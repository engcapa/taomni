// Browser rendering only. There is no native login, service or Worker response.
import type { DatabaseRecord, DatabaseRoute, HbaseFlagsTarget } from "../../lib/orchestration/databaseSession";

export const hbaseFlagsExample: HbaseFlagsTarget = {
  id: "hb_demo", engine: "hbase", environment: "test", classification: "public",
  host: "flags.invalid", principal: "hb_watch", port: 9443, targetRef: "f".repeat(64),
  scopeSha256: "6d05ba33f374c9707de2b6413a613fd45b25b18be9462b6ceb2dde2655e66e63",
  hbaseFlags: {
    serviceId: "25b6d9671f6c460d9d1f921bdf8051db",
    clusterId: "1d85eaa6-a721-4d08-b497-9896982434ea",
    certificateSha256: "c".repeat(64), rootSha256: "b".repeat(64),
    principalSha256: "a077fd1d532b1662d5830c045548d9e14b8dcfcd623b6095ea1b8bfc491d38b3",
    tokenSha256: "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
    namespace: "public_qa", table: "flags_demo", family: "pub", qualifier: "enabled",
    cells: [{ name: "status_build", row: "flag_alpha" }, { name: "status_tests", row: "flag_beta" }],
  },
};
type Decision = Pick<HbaseFlagsTarget, "targetRef" | "scopeSha256" | "hbaseFlags"> & {
  flagsOwner: string;
  confirmed: true;
  publicFlagsOnly: true;
  useVaultServiceToken: true;
  independentReads: true;
  serviceSideLogin: true;
};
interface Command {
  type: string;
  targetRef?: string;
  flagsOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgeFlags?: Decision;
  decision?: {
    review: string;
    targetRef: string;
    flagsOwner: string;
    serviceId: string;
    scopeSha256: string;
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
  pending?: { flagsOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { bound: !flags.has("hbSetSetup"), items: [], refuseHistory: flags.has("hbSetHistory") };
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("hbSetConsumed") ? "consumed" : flags.has("hbSetReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
  }
  sessions.set(key, state);
  return state;
}

function matches(target: HbaseFlagsTarget, owner: string, ack?: Decision) {
  return ack?.confirmed === true && ack.publicFlagsOnly === true && ack.useVaultServiceToken === true
    && ack.serviceSideLogin === true && ack.independentReads === true && ack.flagsOwner === owner
    && ack.targetRef === target.targetRef && ack.scopeSha256 === target.scopeSha256
    && JSON.stringify(ack.hbaseFlags) === JSON.stringify(target.hbaseFlags);
}

export async function hbaseFlagsFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    if (flags.has("hbSetCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(hbaseFlagsExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.flagsOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), flagsOwner: command.flagsOwner,
      expiresAtMs: now + (flags.has("hbSetShort") ? 2000 : 60000) };
    state.pending = pending;
    const pin = target.hbaseFlags;
    if (flags.has("hbSetChanged")) pin.certificateSha256 = "e".repeat(64);
    if (flags.has("hbSetRoot")) pin.rootSha256 = "e".repeat(64);
    if (flags.has("hbSetPrincipal")) pin.principalSha256 = "e".repeat(64);
    if (flags.has("hbSetToken")) pin.tokenSha256 = "e".repeat(64);
    if (flags.has("hbSetService")) pin.serviceId = "e".repeat(32);
    if (flags.has("hbSetCluster")) pin.clusterId = "73147966-8832-4bbd-971f-3155fb16ac17";
    if (flags.has("hbSetKey")) pin.cells[1].row = "flag_other";
    if (flags.has("hbSetName")) pin.cells[0].name = "status_other";
    if (flags.has("hbSetOrder")) pin.cells.reverse();
    if (flags.has("hbSetTable")) pin.table = "flags_other";
    if (flags.has("hbSetNamespace")) pin.namespace = "public_other";
    if (flags.has("hbSetCount")) pin.cells.pop();
    if (flags.has("hbSetScope")) target.scopeSha256 = "e".repeat(64);
    if (flags.has("hbSetHost")) target.host = "other.invalid";
    if (flags.has("hbSetDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 1800));
    return { ...binding, ...pending, status: state.bound ? "review" : "readerTokenRequired", route: command.route, target };
  }
  const pending = state.pending;
  if (command.type === "bindHbaseFlagsReader" && pending && !state.bound) {
    const grant = command.decision;
    delete state.pending;
    if (!grant || grant.review !== pending.review || grant.flagsOwner !== pending.flagsOwner
      || pending.expiresAtMs <= now || grant.targetRef !== target.targetRef || grant.serviceId !== target.hbaseFlags.serviceId
      || grant.scopeSha256 !== target.scopeSha256 || grant.tokenSha256 !== target.hbaseFlags.tokenSha256 || grant.token !== "a".repeat(64)
      || grant.confirmed !== true || grant.serviceOnly !== true) throw new Error();
    state.bound = true;
    if (flags.has("hbSetBindLost")) throw new Error();
    return { ...binding, status: "readerBound", review: pending.review, targetRef: target.targetRef, flagsOwner: pending.flagsOwner };
  }
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (!state.bound || command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.flagsOwner, command.acknowledgeFlags)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("hbSetLost") ? "unconfirmed" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("hbSetLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, flagsTarget: target.targetRef, operationId, expiresAtMs };
}
