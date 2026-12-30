// SQL catalog shapes stay disjoint even when the same provider is used.
// The enclosing database session validates shared identity and route fields.
import { identifier, type DatabaseEndpoint } from "./redisTargets";
import { fields } from "./workerOperation";

export interface SqlTarget extends DatabaseEndpoint {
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
  relationStats?: {
    databaseOid: number;
    namespaceOid: number;
    relationOid: number;
    fileNode: number;
  };
  foreignKey?: {
    name: string;
    table: string;
    columns: string[];
    sourceOid: number;
    targetOid: number;
    constraintOid: number;
  };
  mysqlIndexes?: Array<{ name: string; keyParts: number }>;
}

export type ForeignKeyTarget = SqlTarget & {
  engine: "postgresql";
  foreignKey: NonNullable<SqlTarget["foreignKey"]>;
};

export type PgStatsTarget = SqlTarget & {
  engine: "postgresql";
  relationStats: NonNullable<SqlTarget["relationStats"]>;
};

function plannerTarget(t: SqlTarget) {
  const pin = t.relationStats;
  if (!fields(t, 13) || !pin || !fields(pin, 4) || "foreignKey" in t || "indexes" in t
    || t.targetRef === "0".repeat(64) || t.serverMajor > 16 || !Array.isArray(t.columns) || t.columns.length
    || ["postgres", "template0", "template1"].includes(t.database)) return false;
  const objectId = (n: number) => Number.isInteger(n) && n >= 16384 && n <= 4294967295;
  // The catalog OID and initial file number may be identical.
  return objectId(pin.databaseOid) && objectId(pin.relationOid) && objectId(pin.fileNode)
    && (pin.namespaceOid === 2200 ? t.schema === "public" : objectId(pin.namespaceOid));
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

function relation(t: SqlTarget) {
  const pin = t.foreignKey;
  if (!fields(t, 13) || !pin || !fields(pin, 6) || "indexes" in t || t.serverMajor > 16
    || !identifier(pin.name) || !identifier(pin.table) || t.table === pin.table
    || !Array.isArray(pin.columns) || !Array.isArray(t.columns) || pin.columns.length !== t.columns.length
    || pin.columns.length < 1 || pin.columns.length > 16 || !Array.from(pin.columns).every(identifier)
    || !Array.from(t.columns).every(identifier) || new Set(pin.columns).size !== pin.columns.length
    || t.targetRef === "0".repeat(64)) return false;
  const oids = [pin.sourceOid, pin.targetOid, pin.constraintOid];
  return new Set(oids).size === oids.length && oids.every((v) => Number.isInteger(v) && v >= 16384 && v <= 4294967295);
}

export function engineValid(t: SqlTarget, hostname: (value: string) => boolean) {
  if (t.engine === "postgresql") {
    if ("mysql" in t || "mysqlIndexes" in t || t.serverMajor < 14 || t.serverMajor > 18) return false;
    if ("relationStats" in t) return plannerTarget(t);
    if ("foreignKey" in t) return relation(t);
    if (!("indexes" in t)) return fields(t, 12);
    return fields(t, 13) && Array.isArray(t.indexes) && t.indexes.length > 0 && t.indexes.length <= 16
      && t.indexes.every(identifier) && new Set(t.indexes).size === t.indexes.length;
  }
  if (!fields(t, "mysqlIndexes" in t ? 14 : 13) || "indexes" in t || "foreignKey" in t || "relationStats" in t || !mysqlIndexSelection(t)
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
