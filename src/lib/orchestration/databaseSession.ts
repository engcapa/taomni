import { checkAssignment, validFlagAssignment, type HbaseFlagsTarget } from "./hbaseFlagsTarget";
export type { HbaseFlagsTarget };
import { engineValid, type ForeignKeyTarget, type MariaTarget, type ClickhouseTarget, type StarrocksTarget, type TrinoTarget, type PrestoTarget, type SqlserverTarget, type OracleTarget, type PanweiTarget, type PgStatsTarget, type SqlTarget } from "./sqlTargets";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import type { OrchestrationTask } from "./ipc";
import {
  identifier, isPublicHash, isPublicSet, isPublicScores, redisValid,
  type DatabaseEndpoint, type PublicHashTarget, type PublicSetTarget, type PublicScoresTarget, type RedisTarget,
} from "./redisTargets";
export { type ForeignKeyTarget, type MariaTarget, type ClickhouseTarget, type StarrocksTarget, type TrinoTarget, type PrestoTarget, type SqlserverTarget, type OracleTarget, type PanweiTarget, type PgStatsTarget, isPublicHash, type PublicHashTarget, type PublicSetTarget, type PublicScoresTarget };

import {
  databaseAction, pgStatsAction, pgForeignKeyAction, pgIndexesAction, mysqlIndexesAction,
  mariaAction, panweiAction, clickhouseAction, starrocksAction, trinoAction, prestoAction, sqlserverAction, oracleAction, mysqlAction,
  hbaseAction, hbaseFlagsAction, redisKeysAction, redisFlagAction, redisCountersAction, redisHashAction,
  redisSetAction, redisScoresAction, type DatabaseAction, selectedDatabase, canPlanDatabase,
} from "./databaseActions";
export {
  databaseAction, pgStatsAction, pgForeignKeyAction, pgIndexesAction, mysqlIndexesAction,
  mariaAction, panweiAction, clickhouseAction, starrocksAction, trinoAction, prestoAction, sqlserverAction, oracleAction, mysqlAction,
  hbaseAction, hbaseFlagsAction, redisKeysAction, redisFlagAction, redisCountersAction, redisHashAction,
  redisSetAction, redisScoresAction, healthAction, sshTreeAction, sshRevisionAction, sftpTextAction, sftpReleaseAction,
  sftpVerifyAction, objectListAction, objectSizeAction, objectFieldsAction, objectPathsAction, objectVerifyAction,
  databaseOptions, type DatabaseAction, databaseActions, objectAction, remoteAction, remoteSessionAction,
  redisAction, selectedDatabase, databaseCapabilities, canPlanDatabase,
} from "./databaseActions";

export function databaseTask(task: OrchestrationTask | undefined, capabilities: string[]) {
  const action = selectedDatabase(task?.requestedScope);
  return !!task && !!action && !task.parentTaskId && canPlanDatabase(task.agentId, capabilities, action)
    && task.requestedScope?.length === 2
    && task.requestedScope.includes("worktree:read");
}

export type DatabaseBinding = OperationBinding;

export type DatabaseRoute = { mode: "settings" } | { mode: "direct" } | { mode: "custom"; url: string };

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

export type DatabaseTarget = SqlTarget | RedisTarget | HbaseTarget | HbaseFlagsTarget;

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
  if ("hbaseFlags" in target) throw new Error();
  const pin = target.hbase;
  const scope = ["taomni.hbase.flag.v1", pin.serviceId, target.environment, target.principal, pin.namespace,
    pin.table, pin.row, pin.family, pin.qualifier].join("\0");
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(scope)));
  if (Array.from(hash, (v) => v.toString(16).padStart(2, "0")).join("") !== target.scopeSha256) throw new Error();
}

function actionOf(t: DatabaseTarget) {
  if (t.engine === "hbase") return "hbaseFlags" in t ? hbaseFlagsAction : hbaseAction;
  if (t.engine === "redis") {
    if (t.redis.projection === "setMembers") return redisSetAction;
    if (t.redis.projection === "publicScores") return redisScoresAction;
    if (t.redis.projection === "hashFlags") return redisHashAction;
    if (t.redis.projection === "counters") return redisCountersAction;
    return t.redis.projection === "keys" ? redisKeysAction : redisFlagAction;
  }
  if (t.engine === "mariadb") return mariaAction;
  if (t.engine === "panweidb") return panweiAction;
  if (t.engine === "clickhouse") return clickhouseAction;
  if (t.engine === "starrocks") return starrocksAction;
  if (t.engine === "trino") return trinoAction;
  if (t.engine === "presto") return prestoAction;
  if (t.engine === "sqlserver") return sqlserverAction;
  if (t.engine === "oracle") return oracleAction;
  if (t.engine === "mysql") return t.mysqlIndexes ? mysqlIndexesAction : mysqlAction;
  if (t.relationStats) return pgStatsAction;
  return t.foreignKey ? pgForeignKeyAction : t.indexes ? pgIndexesAction : databaseAction;
}

function targetValid(t: DatabaseTarget) {
  if (!t || (t.environment !== "development" && t.environment !== "test")
    || typeof t.targetRef !== "string" || !/^[a-f0-9]{64}$/.test(t.targetRef)
    || !hostname(t.host) || !port(t.port)
    || !identifier(t.id) || !identifier(t.principal) || t.principal.startsWith("pg_") || t.principal === "postgres") return false;
  if (t.engine === "hbase") return "hbaseFlags" in t ? validFlagAssignment(t) : hbaseValid(t);
  if (!Number.isInteger(t.serverMajor)) return false;
  if (t.engine === "redis") return redisValid(t);
  return engineValid(t, hostname) && [t.database, t.schema, t.table].every(identifier)
    && !t.schema.startsWith("pg_") && t.schema !== "information_schema"
    && Array.isArray(t.columns) && (!!t.relationStats || t.columns.length > 0) && t.columns.length <= 128
    && t.columns.every(identifier) && new Set(t.columns).size === t.columns.length;
}

export function validHbaseFlags(t: DatabaseTarget): t is HbaseFlagsTarget {
  return targetValid(t) && t.engine === "hbase" && "hbaseFlags" in t;
}

export function validPanwei(target: DatabaseTarget): target is PanweiTarget {
  return targetValid(target) && target.engine === "panweidb" && !!target.panwei;
}

export function validClickhouse(target: DatabaseTarget): target is ClickhouseTarget {
  return targetValid(target) && target.engine === "clickhouse" && !!target.clickhouse;
}
export function validStarrocks(target: DatabaseTarget): target is StarrocksTarget {
  return targetValid(target) && target.engine === "starrocks" && !!target.starrocks;
}
export function validTrino(target: DatabaseTarget): target is TrinoTarget {
  return targetValid(target) && target.engine === "trino" && !!target.trino;
}
export function validPresto(target: DatabaseTarget): target is PrestoTarget {
  return targetValid(target) && target.engine === "presto" && !!target.presto;
}
export function validSqlserver(target: DatabaseTarget): target is SqlserverTarget {
  return targetValid(target) && target.engine === "sqlserver" && !!target.sqlserver;
}
export function validOracle(target: DatabaseTarget): target is OracleTarget {
  return targetValid(target) && target.engine === "oracle" && !!target.oracle;
}

export function validMaria(target: DatabaseTarget): target is MariaTarget {
  return targetValid(target) && target.engine === "mariadb" && !!target.mariadb;
}

export function validPgStats(target: DatabaseTarget): target is PgStatsTarget {
  return targetValid(target) && target.engine === "postgresql" && !!target.relationStats;
}

export function validForeignKey(target: DatabaseTarget): target is ForeignKeyTarget {
  return targetValid(target) && target.engine === "postgresql" && !!target.foreignKey;
}

export function validPublicScores(target: DatabaseTarget): target is PublicScoresTarget {
  return targetValid(target) && target.engine === "redis" && isPublicScores(target);
}

export function validSetTarget(target: DatabaseTarget): target is PublicSetTarget {
  return targetValid(target) && target.engine === "redis" && isPublicSet(target);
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
  if (action === pgForeignKeyAction || action === pgStatsAction) {
    const readers = new Set<string>();
    for (const target of targets) {
      const reader = JSON.stringify([target.principal, target.host.toLowerCase(), target.port]);
      const verified = action === pgStatsAction ? validPgStats(target) : validForeignKey(target);
      if (!verified || readers.has(reader)) throw new Error();
      readers.add(reader);
    }
  }
  if (action === starrocksAction) {
    const endpoints = new Set<string>();
    const leaves = new Set<string>();
    for (const target of targets) {
      if (!validStarrocks(target) || endpoints.has(target.host) || leaves.has(target.starrocks.certificateSha256)) throw new Error();
      endpoints.add(target.host);
      leaves.add(target.starrocks.certificateSha256);
    }
  }
  if (action === trinoAction) {
    const endpoints = new Set<string>();
    const leaves = new Set<string>();
    for (const target of targets) {
      if (!validTrino(target) || endpoints.has(target.host) || leaves.has(target.trino.certificateSha256)) throw new Error();
      endpoints.add(target.host);
      leaves.add(target.trino.certificateSha256);
    }
  }
  if (action === prestoAction) {
    const endpoints = new Set<string>();
    const nodes = new Set<string>();
    const leaves = new Set<string>();
    for (const target of targets) {
      if (!validPresto(target) || endpoints.has(target.host) || nodes.has(target.presto.nodeId)
        || leaves.has(target.presto.certificateSha256)) throw new Error();
      endpoints.add(target.host);
      nodes.add(target.presto.nodeId);
      leaves.add(target.presto.certificateSha256);
    }
  }
  if (action === sqlserverAction) {
    const used = new Set<string>();
    for (const target of targets) {
      if (!validSqlserver(target)) throw new Error();
      const p = target.sqlserver;
      const keys = [target.host, p.serverName.toLowerCase(), p.rootSha256, p.loginSidSha256, p.brokerGuid];
      keys.forEach((key, index) => {
        const identity = JSON.stringify([index, key]);
        if (used.has(identity)) throw new Error();
        used.add(identity);
      });
    }
  }
  if (action === oracleAction) {
    const used = new Set<string>();
    for (const target of targets) {
      if (!validOracle(target)) throw new Error();
      const p = target.oracle;
      const keys = [target.host, p.serviceId, p.dbUniqueName, p.databaseRootSha256, p.certificateSha256, p.tokenSha256];
      keys.forEach((key, index) => {
        const identity = JSON.stringify([index, key]);
        if (used.has(identity)) throw new Error();
        used.add(identity);
      });
    }
  }
  if (action === clickhouseAction) {
    const used = new Set<string>();
    for (const target of targets) {
      if (!validClickhouse(target)) throw new Error();
      const { clickhouse, host, principal } = target;
      const keys = [
        ["profile", clickhouse.readerProfile], ["host", principal.toLowerCase(), host.toLowerCase()],
        ["instance", principal, clickhouse.serverUuid], ["certificate", principal, clickhouse.certificateSha256],
      ];
      for (const key of keys) {
        const identity = JSON.stringify(key);
        if (used.has(identity)) throw new Error();
        used.add(identity);
      }
    }
  }
  if (action === redisScoresAction || action === redisSetAction || action === mariaAction || action === panweiAction) {
    const endpoints = new Set<string>();
    const instances = new Set<string>();
    for (const target of targets) {
      const identity = action === mariaAction
        ? validMaria(target) && target.mariadb.serverUidSha256
        : action === panweiAction ? validPanwei(target) && target.panwei.certificateSha256
          : action === redisScoresAction ? validPublicScores(target) && target.redis.runId
            : validSetTarget(target) && target.redis.runId;
      if (!identity) throw new Error();
      const host = action === redisSetAction ? target.host : target.host.toLowerCase();
      const reader = JSON.stringify([target.principal, host, target.port]);
      const instance = JSON.stringify([target.principal, identity]);
      if (endpoints.has(reader) || instances.has(instance)) throw new Error();
      endpoints.add(reader);
      instances.add(instance);
    }
  }
  if (action === hbaseAction) await Promise.all(targets.map(checkStatusCell));
  if (action === hbaseFlagsAction) {
    const unique = new Set<string>();
    await Promise.all(targets.map(async (target) => {
      if (!validHbaseFlags(target)) throw new Error();
      const p = target.hbaseFlags;
      [target.host, target.principal, p.serviceId, p.clusterId, p.certificateSha256, p.principalSha256, p.tokenSha256]
        .forEach((key, i) => {
          const item = JSON.stringify([i, key]);
          if (unique.has(item)) throw new Error();
          unique.add(item);
        });
      await checkAssignment(target);
    }));
  }
  return { targets, route };
}

export async function reviewDatabase(binding: DatabaseBinding, selected: DatabaseTarget, route: DatabaseRoute, hashOwner?: string) {
  if (!targetValid(selected) || !validDatabaseRoute(route)) throw new Error();
  const action = actionOf(selected);
  if (action === hbaseFlagsAction || action === oracleAction || action === sqlserverAction || action === prestoAction || action === trinoAction || action === starrocksAction || action === clickhouseAction || action === panweiAction || action === mariaAction || action === pgStatsAction
    || action === redisScoresAction || action === redisSetAction || action === pgForeignKeyAction) throw new Error();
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
