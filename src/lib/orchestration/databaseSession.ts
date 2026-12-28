import { invoke } from "@tauri-apps/api/core";
import type { OrchestrationTask } from "./ipc";

export const databaseAction = "db.postgres.describe";

export const mysqlAction = "db.mysql.describe";
export const redisKeysAction = "redis.list_keys";
export const redisFlagAction = "redis.get";
export const databaseOptions = {
  [databaseAction]: {
    setting: "postgresMetadata", capability: "db.postgres", id: "postgres",
    plan: "orchestration.dbPlan", approve: "orchestration.dbPlanApprove", title: "orchestration.dbTitle",
  },
  [mysqlAction]: {
    setting: "mysqlMetadata", capability: "db.mysql", id: "mysql",
    plan: "orchestration.mysqlPlan", approve: "orchestration.mysqlPlanApprove", title: "orchestration.mysqlTitle",
  },
  [redisKeysAction]: {
    setting: "redisKeys", capability: "redis.keys", id: "redis-keys",
    plan: "orchestration.redisKeysPlan", approve: "orchestration.redisKeysApprove", title: "orchestration.redisKeysTitle",
  },
  [redisFlagAction]: {
    setting: "redisFlag", capability: "redis.flag", id: "redis-flag",
    plan: "orchestration.redisFlagPlan", approve: "orchestration.redisFlagApprove", title: "orchestration.redisFlagTitle",
  },
} as const;
export type DatabaseAction = keyof typeof databaseOptions;
export const databaseActions = Object.keys(databaseOptions) as DatabaseAction[];
export const redisAction = (v: DatabaseAction | undefined) => v === redisKeysAction || v === redisFlagAction;

export function selectedDatabase(scope?: string[]): DatabaseAction | undefined {
  return scope?.find((s): s is DatabaseAction => Object.hasOwn(databaseOptions, s));
}

export function databaseCapabilities(capabilities: string[], window: string | undefined, settings: {
  postgresMetadata?: boolean;
  mysqlMetadata?: boolean;
  redisKeys?: boolean;
  redisFlag?: boolean;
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

export interface DatabaseBinding {
  generation: string;
  taskId: string;
  dispatchId: string | null;
}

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
  mysql?: never;
  redis: {
    runId: string;
    serverVersion: string;
    projection: "boolean" | "keys";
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
}

export type DatabaseTarget = SqlTarget | RedisTarget;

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
  startedAtMs: number;
  updatedAtMs: number;
  expiresAtMs: number;
}

const identifier = (raw: unknown) => typeof raw === "string" && /^[a-z][a-z0-9_]{0,62}$/.test(raw);
const uuid = (raw: unknown) => typeof raw === "string"
  && /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(raw);
const fields = (value: unknown, size: number) => !!value && typeof value === "object"
  && !Array.isArray(value) && Object.keys(value).length === size;
const time = (raw: number) => Number.isSafeInteger(raw) && raw > 0 && raw < 8.64e15;
const port = (p: number) => Number.isInteger(p) && p > 0 && p < 65536;

function hostname(value: string) {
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

function engineValid(t: SqlTarget) {
  if (fields(t, 12) && t.engine === "postgresql" && !("mysql" in t)) return t.serverMajor >= 14 && t.serverMajor <= 18;
  if (!fields(t, 13) || t.engine !== "mysql" || t.serverMajor !== 8 || t.database !== t.schema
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

function redisValid(t: RedisTarget) {
  const r = t.redis;
  return fields(t, 9) && !!r && fields(r, r.rootSha256 === undefined ? 5 : 6)
    && (t.serverMajor === 7 || t.serverMajor === 8) && t.principal !== "default" && r.databaseIndex === 0
    && typeof r.runId === "string" && /^[a-f0-9]{40}$/.test(r.runId)
    && typeof r.serverVersion === "string" && /^[78]\.[0-9]{1,3}\.[0-9]{1,3}$/.test(r.serverVersion)
    && r.serverVersion.startsWith(String(t.serverMajor) + ".")
    && (r.rootSha256 === undefined || (typeof r.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(r.rootSha256)))
    && Array.isArray(r.keys) && r.keys.length > 0 && r.keys.length <= 16
    && (r.projection === "keys" || (r.projection === "boolean" && r.keys.length === 1))
    && new Set(r.keys).size === r.keys.length
    && r.keys.every((key) => typeof key === "string" && key.length <= 128 && key.split(":").every(identifier));
}

function actionOf(t: DatabaseTarget) {
  if (t.engine === "redis") return t.redis.projection === "keys" ? redisKeysAction : redisFlagAction;
  return t.engine === "mysql" ? mysqlAction : databaseAction;
}

function targetValid(t: DatabaseTarget) {
  if (!t || (t.environment !== "development" && t.environment !== "test")
    || typeof t.targetRef !== "string" || !/^[a-f0-9]{64}$/.test(t.targetRef)
    || !hostname(t.host) || !port(t.port) || !Number.isInteger(t.serverMajor)
    || !identifier(t.id) || !identifier(t.principal) || t.principal.startsWith("pg_") || t.principal === "postgres") return false;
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

async function request<T>(binding: DatabaseBinding, command: { type: string; [k: string]: unknown }, size: number) {
  const result = await invoke<T & DatabaseBinding>("orchestration_database_session", { request: { ...binding, command } });
  if (!fields(result, size + 3) || result.generation !== binding.generation || result.taskId !== binding.taskId
    || result.dispatchId !== binding.dispatchId) throw new Error();
  return result;
}

export async function readDatabaseHistory(binding: DatabaseBinding) {
  const reply = await request<{ status: string; items: DatabaseRecord[] }>(binding, { type: "history" }, 2);
  const items = reply.items;
  if (reply.status !== "history" || !Array.isArray(items) || items.length > 20 || !items.every(recordValid)
    || new Set(items.map((r) => r.operationId)).size !== items.length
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
  return { targets, route };
}

export async function reviewDatabase(binding: DatabaseBinding, selected: DatabaseTarget, route: DatabaseRoute) {
  if (!targetValid(selected) || !validDatabaseRoute(route)) throw new Error();
  const reply = await request<{ status: string; review: string; expiresAtMs: number; target: DatabaseTarget; route: DatabaseRoute }>(
    binding, { type: "review", targetRef: selected.targetRef, route }, 5);
  const { target, review, expiresAtMs } = reply;
  if (reply.status !== "review" || !uuid(review) || !time(expiresAtMs)
    || expiresAtMs <= Date.now() || expiresAtMs > Date.now() + 60000
    || !validDatabaseRoute(reply.route) || reply.route.mode !== route.mode
    || (route.mode === "custom" && (reply.route.mode !== "custom" || route.url !== reply.route.url))
    || !targetValid(target) || (Object.keys(selected) as (keyof DatabaseTarget)[]).some(
      (key) => JSON.stringify(target[key]) !== JSON.stringify(selected[key]))) throw new Error();
  return { review, expiresAtMs };
}

export async function decideDatabase(binding: DatabaseBinding, review: string, allow: boolean) {
  if (!uuid(review)) throw new Error();
  if (!allow) {
    const reply = await request<{ status: string; review: string }>(binding, { type: "dismiss", review }, 2);
    if (reply.status !== "dismissed" || reply.review !== review) throw new Error();
    return;
  }
  const reply = await request<{ status: string; review: string; operationId: string; expiresAtMs: number }>(
    binding, { type: "start", review, confirmed: true }, 4);
  if (reply.status !== "started" || reply.review !== review || !uuid(reply.operationId)
    || !time(reply.expiresAtMs) || reply.expiresAtMs > Date.now() + 90000 || reply.expiresAtMs <= Date.now()) throw new Error();
  return reply.operationId;
}

export async function cancelDatabase(binding: DatabaseBinding, operationId: string) {
  if (!uuid(operationId)) throw new Error();
  const reply = await request<{ status: string; operationId: string }>(binding, { type: "cancel", operationId }, 2);
  if (reply.operationId !== operationId || (reply.status !== "cancelling" && reply.status !== "revoked")) throw new Error();
}
