// Renderer examples only. Fixtures never contact storage or return JSON values.
import type { DatabaseRecord, DatabaseRoute } from "../../lib/orchestration/databaseSession";
import type { ObjectPathsTarget } from "../../lib/orchestration/storageSession";
import { catalogHistoryExample } from "./orchestrationCatalogHistory";

export const objectPathsExample: ObjectPathsTarget = {
  id: "public_release", engine: "s3", environment: "test", targetRef: "f".repeat(64),
  host: "reports.s3.us-east-1.amazonaws.com", port: 443,
  object: {
    provider: "aws", expectedOwner: "123456789012", region: "us-east-1",
    bucket: "reports", prefix: "public/", key: "public/releases.json",
    verify: { bytes: 95, sha256: "a".repeat(64) },
    paths: {
      versionId: "version_qa_824", etag: '"8d1f69fa6cc8743728f378766ee9ebaf"',
      select: [
        { name: "available_units", segments: ["release", "inventory", "units"], kind: "integer" },
        { name: "build_ready", segments: ["release", "ready"], kind: "boolean" },
      ],
    },
  },
};
interface Decision {
  pathsOwner: string;
  targetRef: string;
  confirmed: boolean;
  publicScalarsOnly: boolean;
  fixedVersion: boolean;
  verify: ObjectPathsTarget["object"]["verify"];
  paths: ObjectPathsTarget["object"]["paths"];
  approvedNames: string[];
}
interface Command {
  type: string;
  targetRef?: string;
  pathsOwner?: string;
  route?: DatabaseRoute;
  review?: string;
  operationId?: string;
  confirmed?: boolean;
  acknowledgePaths?: Decision;
}
interface Lifecycle {
  items: DatabaseRecord[];
  refuseHistory: boolean;
  changedReads?: number;
  pending?: { pathsOwner: string; review: string; expiresAtMs: number };
}
const views = new WeakMap<object, Map<string, Lifecycle>>();

function stateFor(scope: object, generation: string, dispatchId: string, flags: URLSearchParams) {
  const key = JSON.stringify([generation, dispatchId]);
  const sessions = views.get(scope) ?? new Map<string, Lifecycle>();
  views.set(scope, sessions);
  const known = sessions.get(key);
  if (known) return known;
  const state: Lifecycle = { items: [], refuseHistory: flags.has("pathsHistory") };
  if (dispatchId === "disp-141" && flags.has("pathsReused")) {
    const now = Date.now();
    state.items.push({
      operationId: "a3a4556c-08ef-4648-972c-6d08054c056e", dispatchId, state: "expired",
      startedAtMs: now - 95000, updatedAtMs: now - 5000, expiresAtMs: now - 5000,
    });
  }
  if (dispatchId === "disp-142") {
    const now = Date.now();
    state.items.push({
      operationId: "190f421d-58e1-4f80-8d5c-c8e15ece5922", dispatchId,
      state: flags.has("pathsConsumed") ? "consumed" : flags.has("pathsReading") ? "reading" : "ready",
      startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 88000,
    });
    if (flags.has("pathsPrior")) {
      state.items.push({
        operationId: "26a11e95-33bd-4db9-8ea1-d43621832f96", dispatchId: "prior-142", state: "ready",
        startedAtMs: now - 7000, updatedAtMs: now - 6000, expiresAtMs: now + 83000,
      }, {
        operationId: "267fb973-5c65-42df-b159-a6a1366f9d75", dispatchId: "prior-142", state: "consumed",
        startedAtMs: now - 9000, updatedAtMs: now - 8000, expiresAtMs: now + 81000,
      });
    }
  }
  sessions.set(key, state);
  return state;
}

function matches(target: ObjectPathsTarget, owner: string, ack?: Decision) {
  const { paths, verify } = target.object;
  return ack?.confirmed === true && ack.publicScalarsOnly === true && ack.fixedVersion === true
    && ack.pathsOwner === owner && ack.targetRef === target.targetRef
    && JSON.stringify(ack.paths) === JSON.stringify(paths) && JSON.stringify(ack.verify) === JSON.stringify(verify)
    && JSON.stringify(ack.approvedNames) === JSON.stringify(paths.select.map((row) => row.name));
}

export async function objectPathsFixture(args: Record<string, unknown>, generation: string, scope: object) {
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
    const items = structuredClone(state.items);
    // Change only the copy in transit. A manual refresh can still recover
    // the original operation without another start or cancellation.
    if (items.length && state.changedReads) {
      state.changedReads--;
      if (items[0].state === "revoked") items[0].state = "consumed";
      else items[0].expiresAtMs--;
    }
    return { ...binding, status: "history", items: catalogHistoryExample(state, items, flags) };
  }
  if (item && (item.state === "reading" || item.state === "ready")) {
    if (command.type !== "cancel" || item.operationId !== command.operationId) throw new Error();
    item.state = item.state === "ready" ? "revoked" : "unconfirmed";
    item.updatedAtMs = now;
    if (flags.has("pathsWithdrawal") && item.state === "revoked") state.changedReads = 1;
    if (flags.has("pathsCancelLost")) throw new Error();
    return { ...binding, status: item.state === "revoked" ? "revoked" : "cancelling", operationId: item.operationId };
  }
  const target = structuredClone(objectPathsExample);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.pathsOwner && command.targetRef === target.targetRef) {
    const pending = { review: crypto.randomUUID(), pathsOwner: command.pathsOwner,
      expiresAtMs: now + (flags.has("pathsShort") ? 2000 : 60000) };
    state.pending = pending;
    if (flags.has("pathsDelay")) await new Promise<void>((resume) => window.setTimeout(resume, 1500));
    const { paths, verify } = target.object;
    if (flags.has("pathsVersion")) paths.versionId = "version_other";
    if (flags.has("pathsTag")) paths.etag = '"' + "2".repeat(32) + '"';
    if (flags.has("pathsDigest")) verify.sha256 = "e".repeat(64);
    if (flags.has("pathsBytes")) verify.bytes += 1;
    if (flags.has("pathsKey")) target.object.key = "public/other.json";
    if (flags.has("pathsOwner")) target.object.expectedOwner = "123456789013";
    if (flags.has("pathsName")) paths.select[1].name = "other";
    if (flags.has("pathsSegments")) paths.select[1].segments = ["release", "other"];
    if (flags.has("pathsKind")) paths.select[1].kind = "integer";
    if (flags.has("pathsOrder")) paths.select.reverse();
    if (flags.has("pathsCount")) paths.select.pop();
    if (flags.has("pathsRef")) target.targetRef = "e".repeat(64);
    return {
      ...binding, status: "review", ...pending, target,
      route: flags.has("pathsRoute") ? { mode: "direct" } : command.route,
      pathsOwner: flags.has("pathsSubscriber") ? "another" : pending.pathsOwner,
    };
  }
  const pending = state.pending;
  if (!pending || pending.review !== command.review) throw new Error();
  delete state.pending;
  if (command.type === "dismiss") return { ...binding, status: "dismissed", review: command.review };
  if (command.type !== "start" || command.confirmed !== true || pending.expiresAtMs <= now
    || !matches(target, pending.pathsOwner, command.acknowledgePaths)) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = now + 90000;
  if (flags.has("pathsDeadline")) state.changedReads = 2;
  state.items.unshift({
    operationId, dispatchId, state: flags.has("pathsLost") ? "unconfirmed" : flags.has("pathsDeadline") ? "ready" : "permissions",
    startedAtMs: now, updatedAtMs: now, expiresAtMs,
  });
  state.items.length = Math.min(state.items.length, 20);
  if (flags.has("pathsLost")) throw new Error();
  return { ...binding, status: "started", review: pending.review, pathsTarget: target.targetRef,
    operationId: flags.has("pathsReused") && item ? item.operationId : operationId, expiresAtMs };
}
