// SQL catalog shapes stay disjoint even when the same provider is used.
// The enclosing database session validates shared identity and route fields.
import { identifier, type DatabaseEndpoint } from "./redisTargets";
import { fields, uuid } from "./workerOperation";

export interface SqlTarget extends DatabaseEndpoint {
  engine: "postgresql" | "mysql" | "mariadb" | "panweidb" | "clickhouse" | "starrocks" | "trino" | "presto" | "sqlserver" | "oracle";
  trino?: {
    release: string;
    connector: string;
    accessControl: string;
    rootSha256: string;
    certificateSha256: string;
    columns: Array<{ dataType: string; nullable: boolean }>;
  };
  presto?: {
    release: string;
    nodeId: string;
    connector: string;
    accessControl: string;
    rootSha256: string;
    certificateSha256: string;
    columns: Array<{ dataType: string; nullable: boolean }>;
  };
  oracle?: {
    release: string;
    serviceId: string;
    sessionPort: number;
    rootSha256: string;
    certificateSha256: string;
    tokenSha256: string;
    databaseRootSha256: string;
    dbUniqueName: string;
    instanceName: string;
    pdbName: string;
    userId: number;
    ownerId: number;
    objectId: number;
    dataObjectId: number;
    createdAt: string;
    lastDdlAt: string;
    columns: Array<{ dataType: string; maxBytes: number; precision: number; nullable: boolean }>;
  };
  sqlserver?: {
    release: string;
    serverName: string;
    rootSha256: string;
    loginSidSha256: string;
    brokerGuid: string;
    databaseId: number;
    objectId: number;
    createdAt: string;
    modifiedAt: string;
    columns: Array<{ dataType: string; maxBytes: number; nullable: boolean }>;
  };
  starrocks?: {
    release: string;
    sessionPort: number;
    rootSha256: string;
    certificateSha256: string;
    readerHost: string;
    tableId: string;
    columns: Array<{ dataType: string; nullable: boolean }>;
  };
  clickhouse?: {
    release: string;
    sessionPort: number;
    rootSha256: string;
    certificateSha256: string;
    serverUuid: string;
    databaseUuid: string;
    tableUuid: string;
    metadataVersion: number;
    readerProfile: string;
    columnTypes: string[];
  };
  panwei?: {
    release: "V3.0-S3.5.0" | "V3.0-S3.5.0_B02";
    versionFunction: "pw_version" | "version";
    versionSha256: string;
    rootSha256: string;
    certificateSha256: string;
    roleOid: number;
    databaseOid: number;
    namespaceOid: number;
    relationOid: number;
    fileNode: number;
    attributeNumbers: number[];
  };
  mariadb?: {
    serverVersion: string;
    accountHost: string;
    serverUidSha256: string;
    serverId: number;
    rootSha256: string;
    createdUnix: number;
    tableTagSha256: string;
  };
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

export type TrinoTarget = SqlTarget & {
  engine: "trino";
  trino: NonNullable<SqlTarget["trino"]>;
};
export type PrestoTarget = SqlTarget & {
  engine: "presto";
  presto: NonNullable<SqlTarget["presto"]>;
};
export type OracleTarget = SqlTarget & {
  engine: "oracle";
  oracle: NonNullable<SqlTarget["oracle"]>;
};

function oracleName(value: string) {
  return identifier(value) && value.length <= 30 && !/^(?:sys|ora_|pg_|cdb_|pdb_|v_)/.test(value)
    && !["admin", "public", "outln", "xdb", "dbsnmp", "guest", "hr", "audsys", "ctsys", "anonymous"].includes(value);
}

function oracleField(column: OracleTarget["oracle"]["columns"][number]) {
  if (!fields(column, 4) || typeof column.nullable !== "boolean" || !Number.isInteger(column.maxBytes)
    || !Number.isInteger(column.precision)) return false;
  const { dataType, maxBytes, precision } = column;
  if (dataType === "number") return maxBytes === 22 && precision >= 1 && precision <= 18;
  if (precision !== 0) return false;
  if (dataType === "date") return maxBytes === 7;
  return (dataType === "char" || dataType === "varchar2") && maxBytes >= 1 && maxBytes <= (dataType === "char" ? 2000 : 4000);
}

function oracleTarget(t: SqlTarget) {
  const p = t.oracle;
  if (t.engine !== "oracle" || !fields(t, 13) || !p || !fields(p, 17)
    || t.targetRef === "0".repeat(64) || t.port !== 9443 || p.sessionPort !== 2484 || t.serverMajor !== 19 || t.host.length > 63 || !t.host.includes(".")
    || t.host.includes(":") || t.host !== t.host.toLowerCase() || !/[a-z]/.test(t.host.slice(t.host.lastIndexOf(".") + 1))
    || ![t.principal, t.database, t.schema, t.table, p.dbUniqueName, p.pdbName, p.instanceName].every(oracleName)
    || !t.principal.startsWith("or_") || t.principal.length < 4 || t.principal === t.schema || p.instanceName.length > 16
    || typeof p.release !== "string" || !/^19[.][2-9][0-9][.]0[.]0[.]0$/.test(p.release) || !uuid(p.serviceId)
    || ![p.userId, p.ownerId, p.objectId, p.dataObjectId].every((v) => Number.isInteger(v) && v > 0 && v <= 4294967295)
    || p.userId === p.ownerId || typeof p.createdAt !== "string" || typeof p.lastDdlAt !== "string"
    || !sqlTimestamp(p.createdAt + ".000") || !sqlTimestamp(p.lastDdlAt + ".000") || p.createdAt > p.lastDdlAt
    || !Array.isArray(t.columns) || !Array.isArray(p.columns) || !Array.from(t.columns).every(oracleName)
    || t.columns.length !== p.columns.length || t.columns.length < 1 || t.columns.length > 32) return false;
  const digests = [p.rootSha256, p.certificateSha256, p.tokenSha256, p.databaseRootSha256];
  return new Set(digests).size === 4 && digests.every((v) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v)
    && v !== "0".repeat(64)) && Array.from(p.columns).every(oracleField);
}

export type SqlserverTarget = SqlTarget & {
  engine: "sqlserver";
  sqlserver: NonNullable<SqlTarget["sqlserver"]>;
};

function sqlTimestamp(value: string) {
  if (typeof value !== "string" || !/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}$/.test(value)) return false;
  const raw = value.replace(" ", "T") + "Z";
  const date = new Date(raw);
  return Number.isFinite(date.valueOf()) && date.toISOString() === raw;
}

function sqlserverField(column: SqlserverTarget["sqlserver"]["columns"][number]) {
  if (!fields(column, 3) || typeof column.nullable !== "boolean" || !Number.isInteger(column.maxBytes)) return false;
  const { dataType, maxBytes } = column;
  switch (dataType) {
    case "tinyint": case "bit": return maxBytes === 1;
    case "smallint": return maxBytes === 2;
    case "date": return maxBytes === 3;
    case "int": return maxBytes === 4;
    case "bigint": return maxBytes === 8;
    case "varchar": return maxBytes >= 1 && maxBytes <= 8000;
    case "nvarchar": return maxBytes >= 2 && maxBytes <= 8000 && maxBytes % 2 === 0;
    default: return false;
  }
}

function sqlserverTarget(t: SqlTarget) {
  const p = t.sqlserver;
  const reserved = ["master", "tempdb", "msdb", "model", "information_schema", "dbo", "guest", "public", "sa"];
  if (t.engine !== "sqlserver" || !fields(t, 13) || !p || !fields(p, 10)
    || t.serverMajor !== 16 || t.port !== 1433 || t.targetRef === "0".repeat(64)
    || typeof t.host !== "string" || !t.host.includes(".") || t.host.includes(":")
    || t.host !== t.host.toLowerCase() || !/[a-z]/.test(t.host.slice(t.host.lastIndexOf(".") + 1))
    || ![t.principal, t.database, t.schema, t.table].every((value) => identifier(value)
      && !reserved.includes(value) && !value.startsWith("sys") && !value.startsWith("ms_") && !value.startsWith("pg_"))
    || !t.principal.startsWith("sq_") || t.principal.length < 4 || t.principal.length > 32
    || typeof p.release !== "string" || !/^16\.0\.[1-9]\d{3,4}\.(0|[1-9]\d{0,4})$/.test(p.release)
    || p.release.split(".").some((n) => Number(n) > 65535)
    || typeof p.serverName !== "string" || p.serverName.length > 63 || !/^[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$/.test(p.serverName)
    || ![p.rootSha256, p.loginSidSha256].every((v) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v) && v !== "0".repeat(64))
    || p.rootSha256 === p.loginSidSha256 || !Number.isInteger(p.databaseId) || p.databaseId < 5 || p.databaseId > 32767
    || typeof p.brokerGuid !== "string" || p.brokerGuid === "00000000-0000-0000-0000-000000000000"
    || !/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(p.brokerGuid)
    || !Number.isInteger(p.objectId) || p.objectId < 1 || p.objectId > 2147483647
    || !sqlTimestamp(p.createdAt) || !sqlTimestamp(p.modifiedAt) || p.createdAt > p.modifiedAt
    || !Array.isArray(t.columns) || !Array.isArray(p.columns) || !Array.from(t.columns).every(identifier)
    || t.columns.length !== p.columns.length || t.columns.length < 1 || t.columns.length > 32) return false;
  return Array.from(p.columns).every(sqlserverField);
}

function trinoTarget(t: SqlTarget) {
  const p = t.trino;
  return t.engine === "trino" && !("presto" in t) && !!p && fields(p, 6) && p.release === "484"
    && t.serverMajor === 484 && p.connector === "hive"
    && typeof t.principal === "string" && t.principal.startsWith("tr_") && hiveShape(t, p);
}

function prestoTarget(t: SqlTarget) {
  const p = t.presto;
  return t.engine === "presto" && !("trino" in t) && !!p && fields(p, 7) && p.release === "0.300"
    && t.serverMajor === 300 && p.connector === "hive-hadoop2"
    && typeof t.principal === "string" && t.principal.startsWith("ps_")
    && typeof p.nodeId === "string" && p.nodeId.length >= 3 && p.nodeId.length <= 63
    && /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(p.nodeId) && hiveShape(t, p);
}

function hiveShape(t: SqlTarget, p: TrinoTarget["trino"]) {
  const reserved = ["system", "sys", "mysql", "jmx", "default", "tpch", "tpcds", "information_schema"];
  if (!fields(t, 13)
    || "mysql" in t || "mariadb" in t || "panwei" in t || "clickhouse" in t || "starrocks" in t
    || "foreignKey" in t || "indexes" in t || "relationStats" in t || "redis" in t || "mysqlIndexes" in t
    || t.targetRef === "0".repeat(64) || t.port !== 8443
    || typeof t.host !== "string" || !t.host.includes(".") || t.host.includes(":") || t.host !== t.host.toLowerCase()
    || !/[a-z]/.test(t.host.slice(t.host.lastIndexOf(".") + 1))
    || ![t.principal, t.database, t.schema, t.table].every((v) => identifier(v) && !v.startsWith("pg_"))
    || t.principal.length < 4 || t.principal.length > 32
    || reserved.includes(t.database) || reserved.includes(t.schema)
    || !Array.isArray(t.columns) || !Array.isArray(p.columns) || !Array.from(t.columns).every(identifier)
    || t.columns.length !== p.columns.length || t.columns.length < 1 || t.columns.length > 32
    || p.accessControl !== "read-only+sql-standard") return false;
  const allowed = ["tinyint", "smallint", "integer", "bigint", "double", "real", "boolean", "date", "varchar"];
  return p.rootSha256 !== p.certificateSha256
    && [p.rootSha256, p.certificateSha256].every((v) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v) && v !== "0".repeat(64))
    && Array.from(p.columns).every((c) => fields(c, 2) && typeof c.nullable === "boolean" && allowed.includes(c.dataType));
}

export type StarrocksTarget = SqlTarget & {
  engine: "starrocks";
  starrocks: NonNullable<SqlTarget["starrocks"]>;
};

function starrocksAddress(value: string) {
  if (typeof value !== "string" || value.length > 15) return false;
  const parts = value.split(".");
  return parts.length === 4 && parts.every((v) => /^\d{1,3}$/.test(v) && String(+v) === v && +v <= 255)
    && +parts[0] > 0 && +parts[0] < 224 && !value.startsWith("169.254.");
}

function starrocksTarget(t: SqlTarget) {
  const p = t.starrocks;
  if (t.engine !== "starrocks" || !fields(t, 13) || !p || !fields(p, 7)
    || "mysql" in t || "mariadb" in t || "panwei" in t || "clickhouse" in t || "mysqlIndexes" in t
    || "foreignKey" in t || "indexes" in t || "relationStats" in t || "redis" in t
    || t.targetRef === "0".repeat(64) || t.serverMajor !== 4 || t.port !== 8443 || p.sessionPort !== 9030
    || typeof t.host !== "string" || !t.host.includes(".") || t.host.includes(":") || t.host !== t.host.toLowerCase()
    || !/[a-z]/.test(t.host.slice(t.host.lastIndexOf(".") + 1)) || !starrocksAddress(p.readerHost)
    || ![t.principal, t.database, t.table].every((v) => identifier(v) && !v.startsWith("pg_"))
    || !t.principal.startsWith("sr_") || t.principal.length < 4 || t.principal.length > 32
    || t.database !== t.schema || ["system", "sys", "mysql", "default", "default_catalog", "information_schema"].includes(t.database)
    || !Array.isArray(t.columns) || !Array.isArray(p.columns) || !Array.from(t.columns).every(identifier)
    || t.columns.length !== p.columns.length || t.columns.length < 1 || t.columns.length > 32
    || typeof p.release !== "string" || !/^4\.1\.0 [a-f0-9]{7,40}$/.test(p.release) || /^0+$/.test(p.release.slice(6))
    || typeof p.tableId !== "string" || !/^[1-9]\d{0,18}$/.test(p.tableId)
    || (p.tableId.length === 19 && p.tableId > "9223372036854775807")) return false;
  const allowed = ["tinyint", "smallint", "int", "bigint", "double", "float", "boolean", "date", "datetime", "char", "varchar"];
  return p.rootSha256 !== p.certificateSha256
    && [p.rootSha256, p.certificateSha256].every((v) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v) && v !== "0".repeat(64))
    && Array.from(p.columns).every((c) => fields(c, 2) && typeof c.nullable === "boolean" && allowed.includes(c.dataType));
}

export type ClickhouseTarget = SqlTarget & {
  engine: "clickhouse";
  clickhouse: NonNullable<SqlTarget["clickhouse"]>;
};

function columnType(value: string) {
  if (typeof value !== "string" || value.length > 24) return false;
  const raw = /^Nullable\(([a-zA-Z0-9]+)\)$/.exec(value)?.[1] ?? value;
  return /^(?:String|UUID|Bool|U?Int(?:8|16|32|64)|Float(?:32|64)|Date(?:32|Time)?)$/.test(raw);
}

function clickhouseTarget(t: SqlTarget) {
  const p = t.clickhouse;
  if (t.engine !== "clickhouse" || !fields(t, 13) || !p || !fields(p, 10)
    || "mysql" in t || "mariadb" in t || "panwei" in t || "mysqlIndexes" in t
    || "foreignKey" in t || "indexes" in t || "relationStats" in t || "redis" in t
    || t.targetRef === "0".repeat(64) || t.serverMajor !== 26
    || t.port < 1024 || [8123, 9000, 9440].includes(t.port) || ![9000, 9440].includes(p.sessionPort)
    || typeof t.host !== "string" || !t.host.includes(".") || t.host.includes(":") || t.host !== t.host.toLowerCase()
    || !/[a-z]/.test(t.host.slice(t.host.lastIndexOf(".") + 1))
    || ![t.principal, t.database, t.table].every((v) => identifier(v) && !v.startsWith("pg_"))
    || !t.principal.startsWith("ch_") || t.principal.length < 4 || t.principal.length > 32
    || t.database !== t.schema || ["system", "mysql", "default", "information_schema"].includes(t.database)
    || !Array.isArray(t.columns) || !Array.isArray(p.columnTypes) || !Array.from(t.columns).every(identifier)
    || t.columns.length !== p.columnTypes.length || t.columns.length < 1 || t.columns.length > 32
    || typeof p.release !== "string" || typeof p.readerProfile !== "string") return false;
  const release = /^26\.3\.([1-9]\d{0,4})\.([1-9]\d{0,4})$/.exec(p.release);
  const objects = [p.serverUuid, p.databaseUuid, p.tableUuid];
  return !!release && +release[1] <= 65535 && +release[2] <= 65535
    && objects.every(uuid) && new Set(objects).size === 3
    && /^taomni_ro_[a-f0-9]{32}$/.test(p.readerProfile) && !p.readerProfile.endsWith("0".repeat(32))
    && p.rootSha256 !== p.certificateSha256
    && [p.rootSha256, p.certificateSha256].every((v) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v) && v !== "0".repeat(64))
    && Number.isInteger(p.metadataVersion) && p.metadataVersion >= 1500000000 && p.metadataVersion <= 4102444800
    && Array.from(p.columnTypes).every(columnType);
}

export type PanweiTarget = SqlTarget & {
  engine: "panweidb";
  panwei: NonNullable<SqlTarget["panwei"]>;
};

function panweiTarget(t: SqlTarget) {
  const p = t.panwei;
  if (t.engine !== "panweidb" || !fields(t, 13) || !p || !fields(p, 11)
    || "mysql" in t || "mariadb" in t || "mysqlIndexes" in t || "foreignKey" in t || "indexes" in t
    || "relationStats" in t || t.targetRef === "0".repeat(64) || t.serverMajor !== 3
    || typeof t.host !== "string" || !t.host.includes(".") || t.host.includes(":")
    || !/[a-z]/.test(t.host.slice(t.host.lastIndexOf(".") + 1))
    || ![t.principal, t.database, t.schema, t.table].every((s) => identifier(s) && !/^(?:pg|gs)_/.test(s))
    || !t.principal.startsWith("pw_") || t.principal.length < 4 || t.principal.length > 32
    || ["public", "information_schema", "dbe_perf", "db4ai", "dbe_pldeveloper", "snapshot", "sys", "pkg_service"].includes(t.schema)
    || ["postgres", "template0", "template1", "gaussdb"].includes(t.database)
    || !Array.isArray(t.columns) || !Array.isArray(p.attributeNumbers) || !Array.from(t.columns).every(identifier)
    || t.columns.length !== p.attributeNumbers.length || t.columns.length < 1 || t.columns.length > 32) return false;
  const hashes = [p.rootSha256, p.certificateSha256, p.versionSha256];
  const objects = [p.roleOid, p.databaseOid, p.namespaceOid, p.relationOid, p.fileNode];
  return (p.release === "V3.0-S3.5.0" || p.release === "V3.0-S3.5.0_B02")
    && (p.versionFunction === "pw_version" || p.versionFunction === "version")
    && new Set(hashes).size === 3
    && hashes.every((v) => typeof v === "string" && /^[a-f0-9]{64}$/.test(v) && v !== "0".repeat(64))
    && objects.every((v) => Number.isInteger(v) && v >= 16384 && v <= 4294967295)
    && Array.from(p.attributeNumbers).every((v) => Number.isInteger(v) && v >= 1 && v <= 1600)
    && new Set(p.attributeNumbers).size === t.columns.length;
}

export type MariaTarget = SqlTarget & {
  engine: "mariadb";
  mariadb: NonNullable<SqlTarget["mariadb"]>;
};

function mariaTarget(t: SqlTarget) {
  const pin = t.mariadb;
  if (t.engine !== "mariadb" || !fields(t, 13) || !pin || !fields(pin, 7) || t.serverMajor !== 10
    || "mysql" in t || "mysqlIndexes" in t || "foreignKey" in t || "indexes" in t || "relationStats" in t
    || t.targetRef === "0".repeat(64) || t.database !== t.schema
    || ["mysql", "sys", "performance_schema", "information_schema"].includes(t.database)
    || typeof t.principal !== "string" || t.principal.length > 32
    || ["root", "admin", "mysql", "mariadb", "public"].includes(t.principal)
    || !Array.isArray(t.columns) || t.columns.length < 1 || t.columns.length > 32
    || !Array.from(t.columns).every(identifier) || typeof pin.accountHost !== "string"
    || typeof pin.serverVersion !== "string" || pin.serverVersion.length > 96) return false;
  const parts = pin.accountHost.split(".");
  if (parts.length !== 4 || parts.some((v) => !/^(?:0|[1-9]\d{0,2})$/.test(v) || +v > 255)
    || ["0.0.0.0", "255.255.255.255"].includes(pin.accountHost)
    || (+parts[0] >= 224 && +parts[0] < 240)) return false;
  const release = /^10\.11\.([1-9]\d{0,4})-MariaDB([-+][a-zA-Z0-9.+:_~-]*)?$/.exec(pin.serverVersion);
  const hashes = [pin.serverUidSha256, pin.tableTagSha256, pin.rootSha256];
  return !!release && Number(release[1]) >= 6 && Number(release[1]) <= 65535
    && !/mariadb/i.test(release[2] ?? "")
    && Number.isInteger(pin.serverId) && pin.serverId >= 2 && pin.serverId <= 4294967295
    && Number.isInteger(pin.createdUnix) && pin.createdUnix >= 1000000000 && pin.createdUnix <= 4102444799
    && new Set(hashes).size === 3
    && hashes.every((d) => typeof d === "string" && /^[0-9a-f]{64}$/.test(d) && d !== "0".repeat(64));
}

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
  if (t.engine === "sqlserver" || "sqlserver" in t) return sqlserverTarget(t);
  if (t.engine === "oracle" || "oracle" in t) return oracleTarget(t);
  if (t.engine === "trino" || "trino" in t) return trinoTarget(t);
  if (t.engine === "presto" || "presto" in t) return prestoTarget(t);
  if (t.engine === "starrocks" || "starrocks" in t) return starrocksTarget(t);
  if (t.engine === "clickhouse" || "clickhouse" in t) return clickhouseTarget(t);
  if (t.engine === "panweidb" || "panwei" in t) return panweiTarget(t);
  if (t.engine === "mariadb" || "mariadb" in t) return mariaTarget(t);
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
