import { mariaFixture } from "./orchestrationMaria";
import { panweiFixture } from "./orchestrationPanwei";
import { clickhouseFixture } from "./orchestrationClickhouse";
import { starrocksFixture } from "./orchestrationStarrocks";
import { trinoFixture } from "./orchestrationTrino";
import { prestoFixture } from "./orchestrationPresto";
import { sqlserverFixture } from "./orchestrationSqlserver";
import { oracleFixture } from "./orchestrationOracle";
import { objectPathsFixture } from "./orchestrationObjectPaths";
import { hbaseFlagsFixture } from "./orchestrationHbaseFlags";
import { statsFixture } from "./orchestrationPgStats";
import { foreignKeyFixture } from "./orchestrationForeignKey";
import { healthFixture } from "./orchestrationHealth";
import { redisSetFixture } from "./orchestrationRedisSet";
import { redisScoresFixture } from "./orchestrationRedisScores";
import { redisHashFixture } from "./orchestrationRedisHash";

// Renderer-only example. Never open a socket or return a successful read.
export const databaseFixtureTarget = {
  id: "geometry", targetRef: "d".repeat(64), engine: "postgresql", environment: "test",
  host: "metadata.invalid", port: 5432, serverMajor: 16, database: "geometry", principal: "shape_reader",
  schema: "public", table: "shapes", columns: ["shape_id", "name"],
} as const;

export const pgIndexesFixtureTarget = {
  ...databaseFixtureTarget, targetRef: "e".repeat(64), indexes: ["by_name", "shapes_pkey"],
} as const;

export const mysqlFixtureTarget = {
  ...databaseFixtureTarget, targetRef: "a".repeat(64), engine: "mysql", schema: "geometry",
  serverMajor: 8, port: 3306, mysql: { accountHost: "127.0.0.1", serverVersion: "8.4.2",
    serverUuid: "291bff18-0c46-45cc-b85e-807550d3560f", rootSha256: "f".repeat(64) },
} as const;

export const mysqlIndexesFixtureTarget = {
  ...mysqlFixtureTarget, targetRef: "f".repeat(64),
  mysqlIndexes: [{ name: "by_name", keyParts: 2 }, { name: "PRIMARY", keyParts: 1 }],
} as const;

export const redisFixtureTarget = (flag: boolean) => ({
  id: flag ? "flag" : "keys", targetRef: (flag ? "b" : "c").repeat(64), engine: "redis",
  environment: "test", host: "flags.invalid", port: 6379, serverMajor: 7, principal: "flag_reader",
  redis: { projection: flag ? "boolean" : "keys", databaseIndex: 0, runId: "a".repeat(40),
    serverVersion: "7.0.15", keys: flag ? ["qa_flags:review"] : ["qa_flags:review", "qa_flags:unused"] },
});

export const hbaseFixture = {
  id: "feature_status", environment: "test", engine: "hbase", host: "reader.example.test", port: 8443,
  targetRef: "9".repeat(64), principal: "worker_ro",
  hbase: { serviceId: "a".repeat(32), namespace: "qa", table: "rollout", row: "builds", family: "config",
    qualifier: "active", certificateSha256: "b".repeat(64), rootSha256: "c".repeat(64) },
  scopeSha256: "f2d29a5bd0c0bdff1fff58d978a112183517fa277bbdd30a153cc9bcc1107b57",
} as const;

export const redisCountersFixture = {
  id: "counters", targetRef: "8".repeat(64), engine: "redis", environment: "test",
  host: "metrics.invalid", port: 6379, serverMajor: 7, principal: "counter_reader",
  redis: { projection: "counters", databaseIndex: 0, runId: "a".repeat(40), serverVersion: "7.0.15",
    rootSha256: "d".repeat(64), keys: ["qa_counts:debt", "qa_counts:total"] },
};

export function databaseFixture(args: Record<string, unknown>, generation: string,
  lifecycle: { dbCancelRequested?: boolean; readerBound?: boolean } = {}) {
  const request = args.request as { taskId: string; dispatchId: string; generation: string;
    command: { type: string; operationId?: string; review?: string; route?: unknown; targetRef?: string; confirmed?: boolean } };
  const { taskId, dispatchId, command } = request;
  const fixture = new URLSearchParams(window.location.search).get("fleetFixture");
  if (fixture === "mariadb-session") return mariaFixture(args, generation, lifecycle);
  if (fixture === "panweidb-session") return panweiFixture(args, generation, lifecycle);
  if (fixture === "clickhouse-session") return clickhouseFixture(args, generation, lifecycle);
  if (fixture === "starrocks-session") return starrocksFixture(args, generation, lifecycle);
  if (fixture === "trino-session") return trinoFixture(args, generation, lifecycle);
  if (fixture === "presto-session") return prestoFixture(args, generation, lifecycle);
  if (fixture === "sqlserver-session") return sqlserverFixture(args, generation, lifecycle);
  if (fixture === "oracle-session") return oracleFixture(args, generation, lifecycle);
  if (fixture === "hbase-flags") return hbaseFlagsFixture(args, generation, lifecycle);
  if (fixture === "postgres-stats") return statsFixture(args, generation, lifecycle);
  if (fixture === "postgres-foreign-key") return foreignKeyFixture(args, generation, lifecycle);
  if (fixture === "redis-set-members") return redisSetFixture(args, generation, lifecycle);
  if (fixture === "redis-public-scores") return redisScoresFixture(args, generation, lifecycle);
  if (fixture === "redis-hash-flags") return redisHashFixture(args, generation, lifecycle);
  const redis = fixture === "redis-session";
  const hbase = fixture === "hbase-flag";
  const counters = fixture === "redis-counters";
  const pgIndexes = fixture === "postgres-indexes";
  const mysqlIndexes = fixture === "mysql-indexes";
  if ((!hbase && !redis && !counters && !pgIndexes && !mysqlIndexes && fixture !== "postgres-session" && fixture !== "mysql-session")
    || generation !== request.generation) throw new Error();
  const target = hbase ? hbaseFixture : counters ? redisCountersFixture : redis ? redisFixtureTarget(taskId === "T-142")
    : mysqlIndexes ? mysqlIndexesFixtureTarget : fixture === "mysql-session" ? mysqlFixtureTarget
    : pgIndexes ? pgIndexesFixtureTarget : databaseFixtureTarget;
  const binding = { generation, taskId, dispatchId };
  if (!redis && taskId === "T-142" && dispatchId === "disp-142") {
    const operationId = "56c313b9-99ba-4266-80ad-421c341c8cee";
    if (command.type === "history") {
      const now = Date.now();
      return { ...binding, status: "history", items: [{ operationId, dispatchId,
        state: lifecycle.dbCancelRequested ? "unconfirmed" : "reading",
        startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: now + 70000 }] };
    }
    if (command.type === "cancel" && operationId === command.operationId && !lifecycle.dbCancelRequested) {
      lifecycle.dbCancelRequested = true;
      return { ...binding, status: "cancelling", operationId };
    }
  }
  if (!(redis && taskId === "T-142" && dispatchId === "disp-142") && (taskId !== "T-141" || dispatchId !== "disp-141")) throw new Error();
  const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
  if (command.type === "history") {
    const time = Date.now() - 300000;
    const items = ["permissions", "route"].map((state, i) => ({
      state, dispatchId, operationId: i ? "c8bfb4fd-daac-4857-977d-0ebc77db7491" : "b2c277ba-76f2-4d51-ae62-af6649794ab7",
      startedAtMs: time - 5000 - i * 120000, updatedAtMs: time - i * 120000, expiresAtMs: time + 85000 - i * 120000,
    }));
    return { ...binding, status: "history", items };
  }
  if (command.type === "list") {
    return { ...binding, status: "catalog", targets: [structuredClone(target)], route: { mode: "settings" } };
  }
  if (command.type === "review" && command.targetRef === target.targetRef) {
    const pending = hbase && new URLSearchParams(window.location.search).has("bindReader") && !lifecycle.readerBound;
    return { ...binding, status: pending ? "readerTokenRequired" : "review", review, target: structuredClone(target),
      expiresAtMs: Date.now() + 60000, route: command.route };
  }
  if (hbase && command.type === "bindHbaseReader" && command.review === review
    && command.targetRef === target.targetRef && command.confirmed === true && !lifecycle.readerBound) {
    lifecycle.readerBound = true;
    return { ...binding, status: "readerBound", review, targetRef: command.targetRef };
  }
  if (command.type === "dismiss" && command.review === review) return { ...binding, status: "dismissed", review };
  throw new Error("orch.error.sessionReadUnavailable");
}

export function treeTarget(subtree = new URLSearchParams(window.location.search).get("sshTree") === "subtree") {
  const { ssh, ...project } = remoteTarget(false);
  return {
    ...project, targetRef: "e".repeat(64), engine: "ssh", environment: "test",
    ssh: {
      root: ssh.root, hostKeySha256: ssh.hostKeySha256, expectedTree: "d".repeat(64),
      ...(subtree ? { treeDirectory: "docs/guide" } : {}),
    },
  } as const;
}

export function remoteTarget(sftp: boolean) {
  const hostKeySha256 = "SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
  return {
    id: sftp ? "release" : "project", engine: sftp ? "sftp" : "ssh", host: "release.invalid", port: 22,
    principal: "release_reader", environment: "test", targetRef: (sftp ? "c" : "a").repeat(64),
    ssh: sftp ? { root: "/", hostKeySha256, fileName: "release.bin", bytes: 1024, fileSha256: "b".repeat(64) }
      : { root: "/srv/taomni/example", hostKeySha256, expectedRevision: "a".repeat(40) },
  };
}

// An explicit browser-only catalog example. No successful connection or
// release data is synthesized. Successful delivery requires a native receipt.
export function publicReleaseTarget() {
  return {
    id: "release", engine: "sftp", host: "release.invalid", port: 22, principal: "release_reader",
    environment: "test", targetRef: "d".repeat(64), classification: "public",
    ssh: {
      root: "/", fileName: "release.txt", hostKeySha256: "SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
      bytes: 43, fileSha256: "169ea2b401c4164170b79ef85d15dfb84faf721db9e1049912fe01bea392b027",
      publicRelease: { format: "release-v1", rootModifiedSeconds: 1704067200, fileModifiedSeconds: 1704153600 },
    },
  };
}

// An inert owner-only display sample. This renderer fixture never starts a
// connection, acknowledges a handoff or supplies any worker result.
export const sampleText = "Bulletin for QA <b>read only</b>\n公开说明一\n";
export function publicTextTarget() {
  return {
    id: "bulletin", engine: "sftp", host: "bulletin.invalid", port: 22, principal: "bulletin_reader",
    environment: "test", classification: "public", targetRef: "f".repeat(64),
    ssh: {
      root: "/", fileName: "public.txt", hostKeySha256: "SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
      bytes: 49, fileSha256: "29c5072e2b8a6763906bfc72e410b8cad8abf4831130fe62a1a8c2c857b5892d",
      publicText: { format: "public-text-v1", rootModifiedSeconds: 1704067200, fileModifiedSeconds: 1704153600 },
    },
  } as const;
}

let sampleDeadline = 0;
let textScenario = "";
function publicTextExample(mode: string, binding: { generation: string; taskId: string; dispatchId: string },
  command: { type: string; operationId?: string }) {
  if (mode !== textScenario || sampleDeadline < Date.now()) {
    textScenario = mode;
    sampleDeadline = Date.now() + 85000;
  }
  const operationId = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
  const target = publicTextTarget();
  if (command.type === "history") return { ...binding, status: "history", items: [{
    operationId, dispatchId: binding.dispatchId, state: mode === "checking" ? "checkingText" : "awaitingText",
    startedAtMs: sampleDeadline - 90000, updatedAtMs: sampleDeadline - 85000, expiresAtMs: sampleDeadline,
  }] };
  if (mode !== "checking" && command.type === "previewPublicText" && command.operationId === operationId) {
    return {
      ...binding, status: "publicTextReview", operationId, agentId: "Codex", target, route: { mode: "direct" },
      expiresAtMs: sampleDeadline, view: crypto.randomUUID(), bytes: target.ssh.bytes, sha256: target.ssh.fileSha256,
      text: mode === "mismatch" ? sampleText.replace("一", "二") : sampleText,
    };
  }
  throw new Error("Use the original native owner session");
}

// Browser-only decision surfaces. Never imitate a successful login, a
// server response, an accepted factor or a worker result.
export function authenticationTarget() {
  const base = remoteTarget(false);
  return { ...base, engine: "ssh", ssh: { ...base.ssh, authenticator: "totp-v1" } } as const;
}

let authenticationDeadline = 0;
let authenticationMode = "";
function authenticationExample(mode: string, binding: { generation: string; taskId: string; dispatchId: string },
  command: { type: string; operationId?: string }, subscriptionId?: string) {
  if (mode !== authenticationMode || authenticationDeadline <= Date.now()) {
    authenticationDeadline = Date.now() + 85000;
    authenticationMode = mode;
  }
  const operationId = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
  const roundId = "ac101fea-569e-4724-9c9b-0183a2ae4c62";
  if (command.type === "history") return { ...binding, status: "history", items: [{
    operationId, dispatchId: binding.dispatchId, state: mode === "submitted" ? "authenticating" : "awaitingAuthentication",
    startedAtMs: authenticationDeadline - 90000, updatedAtMs: authenticationDeadline - 85000, expiresAtMs: authenticationDeadline,
  }] };
  if (mode !== "submitted" && command.type === "reviewAuthentication" && command.operationId === operationId && subscriptionId) {
    const target = authenticationTarget();
    return {
      ...binding, subscriptionId, status: "authenticationReview", operationId, roundId,
      target: mode === "changed" ? { ...target, principal: "other_account" } : target,
      agentId: "Claude Code", route: { mode: "direct" }, view: crypto.randomUUID(),
      method: "keyboard-interactive", moduleVersion: "0.1.6",
      expiresAtMs: Math.min(authenticationDeadline, Date.now() + 27000),
    };
  }
  throw new Error("A real SSH authentication challenge is required");
}

// Re-reading the same SSH tree receipt must preserve its original time window.
const treeExampleStart = Date.now() - 300000;
let treeWithdrawalStart: number | undefined;
let treeUnknownStart: number | undefined;

export function remoteFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as { taskId: string; dispatchId: string; generation: string;
    command: { type: string; review?: string; route?: unknown; targetRef?: string; operationId?: string } };
  const { taskId, dispatchId, command } = request;
  const sftp = taskId === "T-142" && dispatchId === "disp-142";
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "ssh-session"
    || (!sftp && (taskId !== "T-141" || dispatchId !== "disp-141")) || generation !== request.generation) throw new Error();
  const selection = new URLSearchParams(window.location.search).get("publicRelease");
  const text = sftp && selection === null ? new URLSearchParams(window.location.search).get("publicText") : null;
  if (!sftp && new URLSearchParams(location.search).has("publicHealth")) {
    return healthFixture({ generation, taskId, dispatchId }, command);
  }
  const auth = !sftp ? new URLSearchParams(window.location.search).get("sshAuth") : null;
  const tree = !sftp && new URLSearchParams(location.search).has("sshTree");
  const target = tree ? treeTarget() : auth ? authenticationTarget() : text !== null ? publicTextTarget() : sftp && selection !== null ? publicReleaseTarget() : remoteTarget(sftp);
  const binding = { generation, taskId, dispatchId };
  if (auth && ["challenge", "changed", "submitted"].includes(auth) && command.type !== "list") {
    return authenticationExample(auth, binding, command, (request as { subscriptionId?: string }).subscriptionId);
  }
  if (text && ["sample", "mismatch", "checking"].includes(text) && command.type !== "list") {
    return publicTextExample(text, binding, command);
  }
  const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
  const treeMode = tree ? new URLSearchParams(location.search).get("sshTree") : null;
  if (treeMode === "historyOnly" || treeMode === "withdrawConflict" || treeMode === "withdrawUnknown") {
    const operationId = "08e531c2-53ef-49d2-a628-26cf8a2e5313";
    const startedAtMs = treeMode === "withdrawUnknown" ? (treeUnknownStart ??= Date.now() - 1000)
      : (treeWithdrawalStart ??= Date.now() - 1000);
    // A contradictory snapshot after an acknowledged withdrawal must not
    // permit another attempt. This example never contacts a remote server.
    if (command.type === "history") return { ...binding, status: "history", items: [{
      operationId, dispatchId, state: "ready", startedAtMs, updatedAtMs: startedAtMs + 500, expiresAtMs: startedAtMs + 90000,
    }] };
    if (treeMode === "historyOnly") throw new Error("Only the simulated tree history is available");
    if (command.type === "cancel" && command.operationId === operationId) {
      // The unrelated response cannot confirm this operation. Its original
      // receipt stays visible for a manual read, never a second withdrawal.
      const replyId = treeMode === "withdrawUnknown" ? "56c313b9-99ba-4266-80ad-421c341c8cee" : operationId;
      return { ...binding, status: "revoked", operationId: replyId };
    }
    throw new Error("Only the simulated withdrawal is available");
  }
  const time = tree ? treeExampleStart : Date.now() - 300000;
  if (command.type === "history") return { ...binding, status: "history", items: [{
    operationId: "56c313b9-99ba-4266-80ad-421c341c8cee", dispatchId, state: sftp ? "unconfirmed" : "permissions",
    startedAtMs: time, updatedAtMs: time + 4000, expiresAtMs: time + 90000,
  }] };
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.targetRef === target.targetRef) return {
    ...(tree ? { treeOwner: (command as { treeOwner?: string }).treeOwner } : {}),
    ...binding, status: "review", target, review, route: command.route, hostChanged: !sftp || selection === "host" || text === "host", expiresAtMs: Date.now() + 60000,
  };
  if (command.type === "dismiss" && command.review === review) return { ...binding, status: "dismissed", review };
  if (sftp && command.type === "start" && command.review === review && (selection || text)
    && new URLSearchParams(location.search).get("sftpStart") === "stale") {
    return { ...binding, status: "started", review,
      ...(text ? { publicTextTarget: target.targetRef } : { publicReleaseTarget: target.targetRef }),
      operationId: "56c313b9-99ba-4266-80ad-421c341c8cee", expiresAtMs: Date.now() + 45_000 };
  }
  if (tree && command.type === "start" && command.review === review
    && new URLSearchParams(location.search).get("sshTree") === "stale") {
    // The operation is already in the visible history. No connection is opened.
    return { ...binding, status: "started", review, treeTarget: target.targetRef,
      operationId: "56c313b9-99ba-4266-80ad-421c341c8cee", expiresAtMs: Date.now() + 45_000 };
  }
  throw new Error("A real SSH session is required");
}

export function storageFixture(args: Record<string, unknown>, generation: string, lifecycle?: object) {
  if (lifecycle && new URLSearchParams(window.location.search).get("fleetFixture") === "object-paths") {
    return objectPathsFixture(args, generation, lifecycle);
  }
  const request = args.request as { taskId: string; dispatchId: string; generation: string;
    command: { type: string; review?: string; route?: unknown; targetRef?: string } };
  const { taskId, dispatchId, command } = request;
  const verify = taskId === "T-142" && dispatchId === "disp-142";
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "storage-session"
    || (!verify && (taskId !== "T-141" || dispatchId !== "disp-141")) || generation !== request.generation) throw new Error();
  const object = { bucket: "reports", prefix: "approved/", key: "approved/Q1.json" };
  const listing = !verify && new URLSearchParams(window.location.search).get("prefixList") === "1";
  const selected = !verify && new URLSearchParams(window.location.search).get("objectFields") === "1";
  const target = selected
    ? { id: "inventory", engine: "s3", environment: "test", host: "reports.s3.us-east-1.amazonaws.com", port: 443,
      targetRef: "b".repeat(64), object: { ...object, provider: "aws", expectedOwner: "123456789012", region: "us-east-1",
        verify: { bytes: 116, sha256: "a".repeat(64) },
        fields: [{ name: "available_units", kind: "integer" }, { name: "ready", kind: "boolean" }] } }
    : listing
    ? { id: "daily", engine: "s3", environment: "test", host: "objects.invalid", port: 9000,
      targetRef: "e".repeat(64), object: { bucket: "reports", prefix: "public/", provider: "minio",
        region: "us-east-1", rootSha256: "a".repeat(64), list: { maxKeys: 10, maxPages: 2 } } }
    : verify
    ? { id: "release", engine: "azure", environment: "development", host: "quarter.blob.core.windows.net", port: 443,
      targetRef: "d".repeat(64), object: { ...object, provider: "azure", verify: { bytes: 125, sha256: "f".repeat(64) } } }
    : { id: "financials", engine: "s3", environment: "test", host: "reports.s3.us-east-1.amazonaws.com", port: 443,
      targetRef: "c".repeat(64), object: { ...object, provider: "aws", expectedOwner: "123456789012", region: "us-east-1" } };
  const binding = { generation, taskId, dispatchId };
  const review = "ab77d7a4-3bde-4a96-877f-24daee60eaef";
  const time = Date.now() - 300000;
  if (command.type === "history") return { ...binding, status: "history", items: [{
    operationId: "6dd5bf76-33be-4dab-ba4a-718b80214367", dispatchId, state: verify ? "unconfirmed" : "permissions",
    startedAtMs: time, updatedAtMs: time + 4000, expiresAtMs: time + 90000,
  }] };
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.targetRef === target.targetRef) return {
    ...binding, status: "review", target, review, route: command.route, expiresAtMs: Date.now() + 60000,
  };
  if (command.type === "dismiss" && command.review === review) return { ...binding, status: "dismissed", review };
  throw new Error("A real storage session is required");
}
