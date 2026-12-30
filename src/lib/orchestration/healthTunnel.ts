import { hostname, liveRecord, readDatabaseHistory, validDatabaseRoute, type DatabaseRoute } from "./databaseSession";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_remote_session");
const bindAddr = "127.0.0.1";
const service = { protocol: "http-ready-v1", address: bindAddr, port: 48117, ttlSecs: 30 } as const;
const digest = (v: unknown) => typeof v === "string" && /^[0-9a-f]{64}$/.test(v);
const port = (v: number) => Number.isInteger(v) && v > 0 && v <= 65535;
const future = (v: number, duration: number) => time(v) && v > Date.now() && v <= Date.now() + duration;
const exactService = (v: typeof service) => fields(v, 4) && v.protocol === service.protocol
  && v.address === bindAddr && v.port === service.port && v.ttlSecs === service.ttlSecs;

export type Binding = OperationBinding & { subscriber: string };
export interface HealthTarget {
  id: string;
  targetRef: string;
  engine: "ssh";
  host: string;
  port: number;
  environment: "development" | "test";
  principal: "taomni_preview";
  classification: "public";
  ssh: { hostKeySha256: string; root: "/"; health: typeof service };
}
interface Approval {
  status: "review";
  review: string;
  route: DatabaseRoute;
  target: HealthTarget;
  hostChanged: boolean;
  tunnelOwner: string;
  expiresAtMs: number;
}
export type HealthLease = {
  targetRef: string;
  operationId: string;
  state: "starting" | "listening" | "reading" | "closed";
  bindAddr: string;
  port: number | null;
  expiresAtMs: number;
};

function valid(t: HealthTarget) {
  return fields(t, 9) && t.engine === "ssh" && t.principal === "taomni_preview" && hostname(t.host) && port(t.port)
    && (t.environment === "development" || t.environment === "test") && t.classification === "public"
    && typeof t.id === "string" && /^[a-z][a-z0-9_]{0,62}$/.test(t.id) && digest(t.targetRef)
    && fields(t.ssh, 3) && t.ssh.root === "/" && exactService(t.ssh.health)
    && typeof t.ssh.hostKeySha256 === "string"
    && /^SHA256:[a-zA-Z0-9+/]{42}[AEIMQUYcgkosw048]$/.test(t.ssh.hostKeySha256)
    && t.ssh.hostKeySha256 !== "SHA256:" + "A".repeat(43);
}

function endpoint({ generation, taskId, dispatchId, subscriber }: Binding) {
  if (!generation || !taskId || !subscriber || subscriber.length > 128 || !dispatchId) throw new Error();
  return { generation, taskId, dispatchId };
}

function call<T>(b: Binding, action: { type: string; [key: string]: unknown }, count: number) {
  return api.request<T>(endpoint(b), { type: "tunnel", action: { ...action, subscriber: b.subscriber } }, count);
}

export async function discoverHealth(b: Binding) {
  const r = await api.request<{ status: string; targets: HealthTarget[]; route: DatabaseRoute }>(endpoint(b), { type: "list" }, 3);
  if (r.status !== "catalog" || !Array.isArray(r.targets) || !validDatabaseRoute(r.route) || r.targets.length > 64
    || !r.targets.every(valid) || new Set(r.targets.map((t) => t.targetRef)).size !== r.targets.length
    || new Set(r.targets.map((t) => t.id)).size !== r.targets.length) throw new Error();
  return { targets: r.targets, route: r.route };
}

export async function reviewHealth(b: Binding, target: HealthTarget, route: DatabaseRoute) {
  if (!valid(target) || !validDatabaseRoute(route)) throw new Error();
  const r = await call<Approval>(b, { type: "tunnel.review", targetRef: target.targetRef, route }, 7);
  const t = r.target;
  if (r.status !== "review" || !uuid(r.review) || !future(r.expiresAtMs, 60_000)
    || !validDatabaseRoute(r.route) || r.route.mode !== route.mode
    || (route.mode === "custom" && (r.route.mode !== "custom" || r.route.url !== route.url))
    || typeof r.hostChanged !== "boolean" || r.tunnelOwner !== b.subscriber
    || !valid(t) || t.targetRef !== target.targetRef || t.id !== target.id || t.host !== target.host
    || t.port !== target.port || t.environment !== target.environment || t.ssh.hostKeySha256 !== target.ssh.hostKeySha256) {
    throw new Error();
  }
  return r;
}

export const dismissHealth = (b: Binding, review: string) => api.decide(endpoint(b), review, false);

export async function startHealth(b: Binding, approval: Approval) {
  const { target, review, hostChanged, expiresAtMs, tunnelOwner } = approval;
  if (!valid(target) || approval.status !== "review" || !validDatabaseRoute(approval.route)
    || !uuid(review) || typeof hostChanged !== "boolean" || tunnelOwner !== b.subscriber || !future(expiresAtMs, 60_000)) throw new Error();
  const r = await call<{ status: string; operationId: string; review: string; expiresAtMs: number;
    subscriber: string; targetRef: string; service: typeof service; bindAddr: string }>(
    b, { type: "tunnel.start", review, confirmed: true, bindAddr, service, hostChanged, targetRef: target.targetRef }, 8);
  if (r.status !== "started" || r.review !== review || !uuid(r.operationId) || r.operationId === review
    || !future(r.expiresAtMs, 30_000) || !exactService(r.service) || r.bindAddr !== bindAddr
    || r.targetRef !== target.targetRef || r.subscriber !== b.subscriber) throw new Error();
  return { operationId: r.operationId, targetRef: r.targetRef, expiresAtMs: r.expiresAtMs };
}

function leaseValid(lease: HealthLease) {
  return fields(lease, 6) && lease.bindAddr === bindAddr && uuid(lease.operationId) && digest(lease.targetRef)
    && future(lease.expiresAtMs, 30_000) && (lease.state === "listening"
      ? lease.port !== null && port(lease.port) : ["starting", "reading", "closed"].includes(lease.state) && lease.port === null);
}

export async function healthStatus(b: Binding) {
  const history = await readDatabaseHistory(endpoint(b), api.request);
  const current = history.filter((row) => row.dispatchId === b.dispatchId && liveRecord(row));
  if (current.length > 1 || history.some((row) => row.expiresAtMs - row.startedAtMs > 30_000)) throw new Error();
  const row = current[0];
  if (!row || row.state === "cancelling" || row.expiresAtMs <= Date.now()) return { history, row };
  const r = await call<{ status: string; subscriber: string; items: HealthLease[] }>(b, { type: "tunnel.list" }, 3);
  if (r.status !== "tunnels" || r.subscriber !== b.subscriber || !Array.isArray(r.items) || r.items.length !== 1) throw new Error();
  const [lease] = r.items;
  if (!leaseValid(lease) || lease.operationId !== row.operationId || lease.expiresAtMs !== row.expiresAtMs
    || (row.state === "ready" && lease.state !== "closed")) throw new Error();
  return { history, row, lease };
}

export async function readHealth(b: Binding, lease: HealthLease) {
  if (!leaseValid(lease) || lease.state !== "listening") throw new Error();
  const r = await call<{ subscriber: string; port: number; operationId: string; status: string }>(
    b, { type: "tunnel.read", port: lease.port, operationId: lease.operationId }, 4);
  if (r.status !== "requested" || r.subscriber !== b.subscriber || r.port !== lease.port || r.operationId !== lease.operationId) throw new Error();
}

export async function stopHealth(b: Binding, operationId: string) {
  if (!uuid(operationId)) throw new Error();
  const r = await call<{ subscriber: string; operationId: string; status: string }>(b, { type: "tunnel.stop", operationId }, 3);
  if ((r.status !== "cancelling" && r.status !== "revoked") || r.subscriber !== b.subscriber || r.operationId !== operationId) throw new Error();
}
