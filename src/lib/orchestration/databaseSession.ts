import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import type { OrchestrationTask } from "./ipc";

export const databaseAction = "db.postgres.describe";

export const pgIndexesAction = "db.postgres.indexes";
export const mysqlIndexesAction = "db.mysql.indexes";
export const mysqlAction = "db.mysql.describe";
export const hbaseAction = "hbase.get";
export const redisKeysAction = "redis.list_keys";
export const redisFlagAction = "redis.get";
export const redisCountersAction = "redis.get_counters";
export const redisHashAction = "redis.get_hash_flags";
export const healthAction = "tunnel.read_health";
export const sshRevisionAction = "terminal.run";
export const sftpTextAction = "sftp.read_public_text";
export const sftpReleaseAction = "sftp.read_release";
export const sftpVerifyAction = "sftp.verify_file";
export const objectListAction = "storage.list_prefix";
export const objectSizeAction = "storage.object_size";
export const objectFieldsAction = "storage.read_fields";
export const objectVerifyAction = "storage.verify_object";
export const databaseOptions = {
  [objectListAction]: {
    setting: "objectList", capability: "storage.list", id: "object-list", plan: "orchestration.objectListPlan",
    approve: "orchestration.objectListApprove", title: "orchestration.objectListTitle",
  },
  [objectSizeAction]: {
    setting: "objectSize", capability: "storage.size", id: "object-size", plan: "orchestration.objectSizePlan",
    approve: "orchestration.objectSizeApprove", title: "orchestration.objectSizeTitle",
  },
  [objectFieldsAction]: {
    setting: "objectFields", capability: "storage.fields", id: "object-fields", plan: "orchestration.objectFieldsPlan",
    approve: "orchestration.objectFieldsApprove", title: "orchestration.objectFieldsTitle",
  },
  [objectVerifyAction]: {
    setting: "objectVerify", capability: "storage.verify", id: "object-verify", plan: "orchestration.objectVerifyPlan",
    approve: "orchestration.objectVerifyApprove", title: "orchestration.objectVerifyTitle",
  },
  [healthAction]: {
    setting: "sshHealth", capability: "ssh.health", id: "ssh-health", plan: "orchestration.healthPlan",
    approve: "orchestration.healthApprove", title: "orchestration.healthTitle",
  },
  [sshRevisionAction]: {
    setting: "sshRevision", capability: "ssh.revision", id: "ssh-revision", plan: "orchestration.sshRevisionPlan",
    approve: "orchestration.sshRevisionApprove", title: "orchestration.sshRevisionTitle",
  },
  [sftpTextAction]: {
    setting: "sftpText", capability: "sftp.publicText", id: "sftp-text", plan: "orchestration.sftpTextPlan",
    approve: "orchestration.sftpTextApprove", title: "orchestration.sftpTextTitle",
  },
  [sftpReleaseAction]: {
    setting: "sftpRelease", capability: "sftp.release", id: "sftp-release", plan: "orchestration.sftpReleasePlan",
    approve: "orchestration.sftpReleaseApprove", title: "orchestration.sftpReleaseTitle",
  },
  [sftpVerifyAction]: {
    setting: "sftpVerify", capability: "sftp.verify", id: "sftp-verify", plan: "orchestration.sftpVerifyPlan",
    approve: "orchestration.sftpVerifyApprove", title: "orchestration.sftpVerifyTitle",
  },
  [databaseAction]: {
    setting: "postgresMetadata", capability: "db.postgres", id: "postgres",
    plan: "orchestration.dbPlan", approve: "orchestration.dbPlanApprove", title: "orchestration.dbTitle",
  },
  [pgIndexesAction]: {
    setting: "postgresIndexes", capability: "db.postgres.indexes", id: "postgres-indexes",
    plan: "orchestration.pgIndexesPlan", approve: "orchestration.pgIndexesApprove", title: "orchestration.pgIndexesTitle",
  },
  [mysqlAction]: {
    setting: "mysqlMetadata", capability: "db.mysql", id: "mysql",
    plan: "orchestration.mysqlPlan", approve: "orchestration.mysqlPlanApprove", title: "orchestration.mysqlTitle",
  },
  [mysqlIndexesAction]: {
    setting: "mysqlIndexes", capability: "db.mysql.indexes", id: "mysql-indexes",
    plan: "orchestration.mysqlIndexesPlan", approve: "orchestration.mysqlIndexesApprove", title: "orchestration.mysqlIndexesTitle",
  },
  [hbaseAction]: {
    setting: "hbaseFlag", capability: "hbase.flag", id: "hbase-flag",
    plan: "orchestration.hbasePlan", approve: "orchestration.hbaseApprove", title: "orchestration.hbaseTitle",
  },
  [redisKeysAction]: {
    setting: "redisKeys", capability: "redis.keys", id: "redis-keys",
    plan: "orchestration.redisKeysPlan", approve: "orchestration.redisKeysApprove", title: "orchestration.redisKeysTitle",
  },
  [redisHashAction]: {
    setting: "redisHashFlags", capability: "redis.hashFlags", id: "redis-hash-flags",
    plan: "orchestration.redisHashPlan", approve: "orchestration.redisHashApprove", title: "orchestration.redisHashTitle",
  },
  [redisCountersAction]: {
    setting: "redisCounters", capability: "redis.counters", id: "redis-counters",
    plan: "orchestration.redisCountersPlan", approve: "orchestration.redisCountersApprove", title: "orchestration.redisCountersTitle",
  },
  [redisFlagAction]: {
    setting: "redisFlag", capability: "redis.flag", id: "redis-flag",
    plan: "orchestration.redisFlagPlan", approve: "orchestration.redisFlagApprove", title: "orchestration.redisFlagTitle",
  },
} as const;
export type DatabaseAction = keyof typeof databaseOptions;
export const databaseActions = Object.keys(databaseOptions) as DatabaseAction[];
export const objectAction = (v: DatabaseAction | undefined) => v === objectListAction || v === objectSizeAction || v === objectVerifyAction || v === objectFieldsAction;
export const remoteAction = (v: DatabaseAction | undefined) => v === healthAction || v === sshRevisionAction || v === sftpVerifyAction || v === sftpReleaseAction || v === sftpTextAction;
export const redisAction = (v: DatabaseAction | undefined) => v === redisKeysAction || v === redisFlagAction || v === redisCountersAction || v === redisHashAction;

export function selectedDatabase(scope?: string[]): DatabaseAction | undefined {
  return scope?.find((s): s is DatabaseAction => Object.hasOwn(databaseOptions, s));
}

export function databaseCapabilities(capabilities: string[], window: string | undefined, settings: {
  objectList?: boolean;
  objectSize?: boolean;
  objectFields?: boolean;
  objectVerify?: boolean;
  sshHealth?: boolean;
  sshRevision?: boolean;
  sftpVerify?: boolean;
  sftpText?: boolean;
  sftpRelease?: boolean;
  postgresMetadata?: boolean;
  postgresIndexes?: boolean;
  mysqlMetadata?: boolean;
  mysqlIndexes?: boolean;
  hbaseFlag?: boolean;
  redisKeys?: boolean;
  redisFlag?: boolean;
  redisCounters?: boolean;
  redisHashFlags?: boolean;
}) {
  const options = Object.values(databaseOptions);
  return [
    ...capabilities.filter((s) => !options.some((opt) => opt.capability === s)),
    ...options.filter((opt) => window === "main" && settings[opt.setting] === true).map((opt) => opt.capability),
  ];
}

export function canPlanDatabase(agent: string, capabilities: string[], action: DatabaseAction = databaseAction) {
  return capabilities.includes("run.plan") && capabilities.includes(databaseOptions[action].capability)
    && ["Claude Code", "Codex", "ACP · Gemini", "acp-v2"].includes(agent);
}

export function databaseTask(task: OrchestrationTask | undefined, capabilities: string[]) {
  const action = selectedDatabase(task?.requestedScope);
  return !!task && !!action && !task.parentTaskId && canPlanDatabase(task.agentId, capabilities, action)
    && task.requestedScope?.length === 2
    && task.requestedScope.includes("worktree:read");
}

export type DatabaseBinding = OperationBinding;

export type DatabaseRoute = { mode: "settings" } | { mode: "direct" } | { mode: "custom"; url: string };

interface DatabaseEndpoint {
  id: string;
  targetRef: string;
  environment: "test" | "development";
  host: string;
  port: number;
  serverMajor: number;
  principal: string;
}

interface RedisTarget extends DatabaseEndpoint {
  engine: "redis";
  classification?: "public";
  mysql?: never;
  redis: {
    runId: string;
    serverVersion: string;
    projection: "boolean" | "keys" | "counters" | "hashFlags";
    publicHash?: { allFieldsPublic: boolean; fields: string[] };
    databaseIndex: 0;
    keys: string[];
    rootSha256?: string;
  };
}

interface SqlTarget extends DatabaseEndpoint {
  engine: "postgresql" | "mysql";
  redis?: never;
  mysql?: {
    accountHost: string;
    serverUuid: string;
    serverVersion: string;
    rootSha256?: string;
  };
  database: string;
  schema: string;
  table: string;
  columns: string[];
  indexes?: string[];
  mysqlIndexes?: Array<{ name: string; keyParts: number }>;
}

interface HbaseTarget extends Omit<DatabaseEndpoint, "serverMajor"> {
  engine: "hbase";
  redis?: never;
  mysql?: never;
  scopeSha256: string;
  hbase: {
    serviceId: string;
    namespace: string;
    table: string;
    row: string;
    family: string;
    qualifier: string;
    certificateSha256: string;
    rootSha256?: string;
  };
}

export type DatabaseTarget = SqlTarget | RedisTarget | HbaseTarget;

export interface DatabaseCatalog {
  targets: DatabaseTarget[];
  route: DatabaseRoute;
}

export const databaseStates = {
  reading: "orchestration.dbReading",
  cancelling: "orchestration.dbCancelling",
  cancelled: "orchestration.dbCancelled",
  ready: "orchestration.dbReady",
  consumed: "orchestration.dbConsumed",
  failed: "orchestration.dbFailed",
  permissions: "orchestration.dbPermissions",
  route: "orchestration.dbRouteFailed",
  unconfirmed: "orchestration.dbUnconfirmed",
  interrupted: "orchestration.dbInterrupted",
  revoked: "orchestration.dbRevoked",
  expired: "orchestration.dbExpired",
} as const;

export interface DatabaseRecord {
  operationId: string;
  dispatchId: string;
  state: keyof typeof databaseStates;
  textPhase?: "awaitingText" | "checkingText";
  authentication?: "awaitingAuthentication" | "authenticating";
  startedAtMs: number;
  updatedAtMs: number;
  expiresAtMs: number;
}

const identifier = (raw: unknown) => typeof raw === "string" && /^[a-z][a-z0-9_]{0,62}$/.test(raw);
const port = (p: number) => Number.isInteger(p) && p > 0 && p < 65536;

export function hostname(value: string) {
  if (typeof value !== "string" || value.length > 253) return false;
  if (value.includes(":")) {
    try { return /^[0-9a-fA-F:.]+$/.test(value) && !!new URL("http://[" + value + "]").hostname; }
    catch { return false; }
  }
  return value.split(".").every((s) => /^[a-z0-9-]{1,63}$/.test(s) && !s.startsWith("-") && !s.endsWith("-"))
    && (/[a-z]/.test(value) || (value.split(".").length === 4 && value.split(".").every((s) => Number(s) <= 255)));
}

export function validDatabaseRoute(route: DatabaseRoute) {
  if (fields(route, 1) && (route.mode === "settings" || route.mode === "direct")) return true;
  if (!fields(route, 2) || route.mode !== "custom" || typeof route.url !== "string" || route.url.length > 512) return false;
  const parts = /^(http|socks5|socks5h):\/\/(\[[0-9a-fA-F:.]+\]|[a-z0-9.-]+)(?::([0-9]{1,5}))?\/?$/.exec(route.url);
  return !!parts && hostname(parts[2].replace(/^\[|\]$/g, ""))
    && (parts[3] ? port(Number(parts[3])) : parts[1] === "http");
}

function mysqlIndexSelection(t: SqlTarget) {
  if (!("mysqlIndexes" in t)) return true;
  const selected = t.mysqlIndexes;
  const version = typeof t.mysql?.serverVersion === "string" && /^8\.([04])\.(\d+)(?:[-+_]|$)/.exec(t.mysql.serverVersion);
  if (!version || Number(version[2]) > 65535 || (version[1] === "0" && Number(version[2]) < 13)
    || !Array.isArray(selected) || !selected.length || selected.length > 16 || !Array.isArray(t.columns)) return false;
  return selected.every((row) => fields(row, 2)
    && (row.name === "PRIMARY" || (identifier(row.name) && row.name !== "primary"))
    && Number.isInteger(row.keyParts) && row.keyParts > 0 && row.keyParts <= Math.min(16, t.columns.length))
    && new Set(selected.map((row) => row.name)).size === selected.length;
}

function engineValid(t: SqlTarget) {
  if (t.engine === "postgresql") {
    if ("mysql" in t || "mysqlIndexes" in t || t.serverMajor < 14 || t.serverMajor > 18) return false;
    if (!("indexes" in t)) return fields(t, 12);
    return fields(t, 13) && Array.isArray(t.indexes) && t.indexes.length > 0 && t.indexes.length <= 16
      && t.indexes.every(identifier) && new Set(t.indexes).size === t.indexes.length;
  }
  if (!fields(t, "mysqlIndexes" in t ? 14 : 13) || "indexes" in t || !mysqlIndexSelection(t)
    || t.engine !== "mysql" || t.serverMajor !== 8 || t.database !== t.schema
    || ["mysql", "sys", "performance_schema"].includes(t.database) || t.principal === "root"
    || typeof t.principal !== "string" || t.principal.length > 32 || !t.mysql) return false;
  const pin = t.mysql;
  return fields(pin, pin.rootSha256 === undefined ? 3 : 4) && hostname(pin.accountHost)
    && typeof pin.serverVersion === "string" && /^8\.[04]\.[0-9][a-zA-Z0-9.+_-]{0,91}$/.test(pin.serverVersion)
    && !pin.serverVersion.toLowerCase().includes("mariadb")
    && typeof pin.serverUuid === "string" && /^[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(pin.serverUuid)
    && /[1-9a-f]/.test(pin.serverUuid)
    && (pin.rootSha256 === undefined || (typeof pin.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(pin.rootSha256)));
}

export type PublicHashTarget = RedisTarget & {
  classification: "public";
  redis: { projection: "hashFlags"; keys: [string]; publicHash: { allFieldsPublic: true; fields: string[] }; rootSha256: string };
};

function publicWord(s: unknown): s is string {
  return typeof s === "string" && s.length <= 32 && /^[a-z]+(?:_[a-z]+){0,3}$/.test(s)
    && !s.split("_").some((v) => ["id", "key", "otp", "pin", "card", "user", "auth", "mfa", "mail", "pat", "ghp"].includes(v))
    && !/password|secret|token|credential|account|private|address|session|payment|customer|email|phone|login|bearer|github/.test(s);
}

export function isPublicHash(t: RedisTarget): t is PublicHashTarget {
  const r = t.redis;
  const config = r?.publicHash;
  return t.classification === "public" && r?.projection === "hashFlags" && !!config && fields(config, 2)
    && config.allFieldsPublic === true && Array.isArray(config.fields) && config.fields.length > 0 && config.fields.length <= 8
    && config.fields.every(publicWord) && new Set(config.fields).size === config.fields.length
    && !config.fields.includes(t.principal) && !["default", "root", "admin", "administrator", "superuser"].includes(t.principal)
    && Array.isArray(r.keys) && r.keys.length === 1 && typeof r.keys[0] === "string" && r.keys[0].startsWith("public_flags:")
    && publicWord(r.keys[0].slice("public_flags:".length))
    && typeof r.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(r.rootSha256) && !/^0+$/.test(r.rootSha256)
    && !/^0+$/.test(r.runId) && !/^0+$/.test(t.targetRef);
}

function redisValid(t: RedisTarget) {
  const r = t.redis;
  const hash = r?.projection === "hashFlags";
  return fields(t, hash ? 10 : 9) && !!r && fields(r, hash ? 7 : r.rootSha256 === undefined ? 5 : 6)
    && (hash ? isPublicHash(t) : !("publicHash" in r) && !("classification" in t))
    && (t.serverMajor === 7 || t.serverMajor === 8) && t.principal !== "default" && r.databaseIndex === 0
    && typeof r.runId === "string" && /^[a-f0-9]{40}$/.test(r.runId)
    && typeof r.serverVersion === "string" && /^[78]\.[0-9]{1,3}\.[0-9]{1,3}$/.test(r.serverVersion)
    && r.serverVersion.startsWith(String(t.serverMajor) + ".")
    && (r.rootSha256 === undefined || (typeof r.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(r.rootSha256)))
    && Array.isArray(r.keys) && r.keys.length > 0 && r.keys.length <= 16
    && (hash || r.projection === "keys" || r.projection === "counters" || (r.projection === "boolean" && r.keys.length === 1))
    && new Set(r.keys).size === r.keys.length
    && r.keys.every((key) => typeof key === "string" && key.length <= 128 && key.split(":").every(identifier));
}

function hbaseValid(t: HbaseTarget) {
  const p = t.hbase;
  const digest = (s: unknown) => typeof s === "string" && /^[a-f0-9]{64}$/.test(s) && s !== "0".repeat(64);
  return fields(t, 9) && !!p && fields(p, p.rootSha256 === undefined ? 7 : 8)
    && !t.host.includes(":") && !["root", "admin", "hbase", "administrator"].includes(t.principal)
    && !["default", "hbase", "system"].includes(p.namespace)
    && [p.namespace, p.table, p.row, p.family, p.qualifier].every(identifier)
    && typeof p.serviceId === "string" && /^[0-9a-f]{32}$/.test(p.serviceId) && p.serviceId !== "0".repeat(32)
    && digest(t.scopeSha256) && digest(p.certificateSha256)
    && (p.rootSha256 === undefined || digest(p.rootSha256));
}

async function checkStatusCell(target: DatabaseTarget) {
  if (target.engine !== "hbase") return;
  const pin = target.hbase;
  const scope = ["taomni.hbase.flag.v1", pin.serviceId, target.environment, target.principal, pin.namespace,
    pin.table, pin.row, pin.family, pin.qualifier].join("\0");
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(scope)));
  if (Array.from(hash, (v) => v.toString(16).padStart(2, "0")).join("") !== target.scopeSha256) throw new Error();
}

function actionOf(t: DatabaseTarget) {
  if (t.engine === "hbase") return hbaseAction;
  if (t.engine === "redis") {
    if (t.redis.projection === "hashFlags") return redisHashAction;
    if (t.redis.projection === "counters") return redisCountersAction;
    return t.redis.projection === "keys" ? redisKeysAction : redisFlagAction;
  }
  if (t.engine === "mysql") return t.mysqlIndexes ? mysqlIndexesAction : mysqlAction;
  return t.indexes ? pgIndexesAction : databaseAction;
}

function targetValid(t: DatabaseTarget) {
  if (!t || (t.environment !== "development" && t.environment !== "test")
    || typeof t.targetRef !== "string" || !/^[a-f0-9]{64}$/.test(t.targetRef)
    || !hostname(t.host) || !port(t.port)
    || !identifier(t.id) || !identifier(t.principal) || t.principal.startsWith("pg_") || t.principal === "postgres") return false;
  if (t.engine === "hbase") return hbaseValid(t);
  if (!Number.isInteger(t.serverMajor)) return false;
  if (t.engine === "redis") return redisValid(t);
  return engineValid(t) && [t.database, t.schema, t.table].every(identifier)
    && !t.schema.startsWith("pg_") && t.schema !== "information_schema"
    && Array.isArray(t.columns) && t.columns.length > 0 && t.columns.length <= 128
    && t.columns.every(identifier) && new Set(t.columns).size === t.columns.length;
}

function recordValid(r: DatabaseRecord) {
  return fields(r, 6) && uuid(r.operationId) && typeof r.dispatchId === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(r.dispatchId)
    && typeof r.state === "string" && Object.hasOwn(databaseStates, r.state)
    && time(r.startedAtMs) && time(r.updatedAtMs) && time(r.expiresAtMs)
    && r.expiresAtMs > r.startedAtMs && r.expiresAtMs - r.startedAtMs <= 90000;
}

const { request, decide: decideDatabase, cancel: cancelDatabase } = operationApi("orchestration_database_session");
export { decideDatabase, cancelDatabase };

type RawRecord = Omit<DatabaseRecord, "state" | "textPhase" | "authentication"> & {
  state: DatabaseRecord["state"] | NonNullable<DatabaseRecord["textPhase"] | DatabaseRecord["authentication"]>;
};

function parseRecord(row: RawRecord, extra: boolean | "authentication"): DatabaseRecord {
  if (!fields(row, 6)) throw new Error();
  const state = row.state;
  if (state === "awaitingAuthentication" || state === "authenticating") {
    const record: DatabaseRecord = { ...row, state: "reading" };
    if (extra !== "authentication" || !recordValid(record) || record.updatedAtMs < record.startedAtMs
      || record.updatedAtMs >= record.expiresAtMs) throw new Error();
    return { ...record, authentication: state };
  }
  if (state === "awaitingText" || state === "checkingText") {
    const record: DatabaseRecord = { ...row, state: "reading" };
    if (extra !== true || !recordValid(record)) throw new Error();
    return { ...record, textPhase: state };
  }
  const record = { ...row, state };
  if (!recordValid(record)) throw new Error();
  return record;
}

export async function readDatabaseHistory(binding: DatabaseBinding, endpoint = request, extra: boolean | "authentication" = false) {
  const reply = await endpoint<{ status: string; items: RawRecord[] }>(binding, { type: "history" }, 2);
  if (reply.status !== "history" || !Array.isArray(reply.items) || reply.items.length > 20) throw new Error();
  const items = reply.items.map((row) => parseRecord(row, extra));
  if (new Set(items.map((r) => r.operationId)).size !== items.length
    || items.filter((r) => r.dispatchId === binding.dispatchId && liveRecord(r)).length > 1) throw new Error();
  return items;
}

export const liveRecord = (item: DatabaseRecord) => ["reading", "cancelling", "ready"].includes(item.state);

export async function readDatabaseCatalog(binding: DatabaseBinding, action: DatabaseAction = databaseAction) {
  const reply = await request<DatabaseCatalog & { status: string }>(binding, { type: "list" }, 3);
  const { targets, route } = reply;
  if (reply.status !== "catalog" || !Array.isArray(targets) || !targets.length || targets.length > 32
    || !targets.every((item) => targetValid(item) && actionOf(item) === action)
    || new Set(targets.map((t) => t.targetRef)).size !== targets.length
    || new Set(targets.map((t) => t.id)).size !== targets.length || !validDatabaseRoute(route)) throw new Error();
  if (action === hbaseAction) await Promise.all(targets.map(checkStatusCell));
  return { targets, route };
}

export async function reviewDatabase(binding: DatabaseBinding, selected: DatabaseTarget, route: DatabaseRoute, hashOwner?: string) {
  if (!targetValid(selected) || !validDatabaseRoute(route)) throw new Error();
  const hash = actionOf(selected) === redisHashAction;
  if (hash ? (!hashOwner || hashOwner.length > 128 || !binding.dispatchId) : hashOwner !== undefined) throw new Error();
  if (selected.engine === "hbase") await checkStatusCell(selected);
  const reply = await request<{ status: string; review: string; expiresAtMs: number; target: DatabaseTarget; route: DatabaseRoute; hashOwner?: string }>(
    binding, { type: "review", targetRef: selected.targetRef, route, ...(hash ? { hashOwner } : {}) }, hash ? 6 : 5);
  if (reply.hashOwner !== hashOwner) throw new Error();
  const { target, review, expiresAtMs } = reply;
  const needsReader = reply.status === "readerTokenRequired" && selected.engine === "hbase";
  if ((!needsReader && reply.status !== "review") || !uuid(review) || !time(expiresAtMs)
    || expiresAtMs <= Date.now() || expiresAtMs > Date.now() + 60000
    || !validDatabaseRoute(reply.route) || reply.route.mode !== route.mode
    || (route.mode === "custom" && (reply.route.mode !== "custom" || route.url !== reply.route.url))
    || !targetValid(target) || actionOf(target) !== actionOf(selected)
    || (Object.keys(selected) as (keyof DatabaseTarget)[]).some(
      (key) => JSON.stringify(target[key]) !== JSON.stringify(selected[key]))) throw new Error();
  if (target.engine === "hbase") await checkStatusCell(target);
  return { review, expiresAtMs, ...(needsReader ? { needsReader: true } : {}) };
}

export async function startHashRead(binding: DatabaseBinding, review: string, hashOwner: string, target: PublicHashTarget) {
  if (!binding.dispatchId || !uuid(review) || !hashOwner || hashOwner.length > 128
    || !targetValid(target) || !isPublicHash(target)) throw new Error();
  const acknowledgePublicHash = { confirmed: true, hashOwner, targetRef: target.targetRef,
    key: target.redis.keys[0], fields: [...target.redis.publicHash.fields] };
  const reply = await request<{
    status: string; review: string; operationId: string; expiresAtMs: number; publicHashTarget: string;
  }>(binding, { type: "start", confirmed: true, review, acknowledgePublicHash }, 5);
  if (reply.status !== "started" || reply.review !== review || !uuid(reply.operationId)
    || reply.publicHashTarget !== target.targetRef || !time(reply.expiresAtMs)
    || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 90000) throw new Error();
  return reply.operationId;
}

export const validReaderToken = (value: string) => /^[A-Za-z0-9_-]{43,128}$/.test(value);

export async function bindHbaseReader(binding: DatabaseBinding, review: string, targetRef: string, token: string) {
  if (!uuid(review) || !/^[0-9a-f]{64}$/.test(targetRef) || !validReaderToken(token)) throw new Error();
  const reply = await request<{ status: string; review: string; targetRef: string }>(
    binding, { type: "bindHbaseReader", review, targetRef, token, confirmed: true }, 3);
  if (reply.status !== "readerBound" || reply.review !== review || reply.targetRef !== targetRef) throw new Error();
}
