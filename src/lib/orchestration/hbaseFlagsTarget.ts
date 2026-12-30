import { identifier, type DatabaseEndpoint } from "./redisTargets";
import { fields, uuid } from "./workerOperation";

// An HBase reader assignment has no database password and no SQL schema.
// The complete mapping is visible only in the original main window.
export interface HbaseFlagsTarget extends Omit<DatabaseEndpoint, "serverMajor"> {
  engine: "hbase";
  classification: "public";
  scopeSha256: string;
  redis?: never;
  mysql?: never;
  hbaseFlags: {
    serviceId: string;
    clusterId: string;
    rootSha256: string;
    certificateSha256: string;
    principalSha256: string;
    tokenSha256: string;
    namespace: string;
    table: string;
    family: "pub";
    qualifier: "enabled";
    cells: { name: string; row: string }[];
  };
}

const prefix = (raw: string, head: string) => typeof raw === "string" && raw.length <= 48
  && raw.startsWith(head) && identifier(raw.slice(head.length));

const digest = (raw: string) => typeof raw === "string" && /^[a-f0-9]{64}$/.test(raw) && raw !== "0".repeat(64);

export function validFlagAssignment(t: HbaseFlagsTarget) {
  const p = t.hbaseFlags;
  if (!fields(t, 10) || t.classification !== "public" || !fields(p, 11)
    || !digest(t.targetRef) || !digest(t.scopeSha256) || !prefix(t.principal, "hb_")
    || t.port !== 9443 || t.host.length > 63 || t.host.includes(":")
    || !/\.[^.]*[a-z][^.]*$/.test(t.host)
    || typeof p.serviceId !== "string" || !/^[a-f0-9]{32}$/.test(p.serviceId)
    || p.serviceId === "0".repeat(32) || !uuid(p.clusterId)
    || !prefix(p.namespace, "public_") || !prefix(p.table, "flags_") || p.family !== "pub" || p.qualifier !== "enabled"
    || !Array.isArray(p.cells) || p.cells.length < 2 || p.cells.length > 8) return false;
  const hashes = [p.principalSha256, p.tokenSha256, p.rootSha256, p.certificateSha256];
  return hashes.every(digest) && new Set(hashes).size === hashes.length
    && Array.from(p.cells).every((item) => fields(item, 2) && prefix(item.name, "status_")
      && item.name.length <= 32 && prefix(item.row, "flag_"))
    && new Set(p.cells.map((item) => item.row)).size === p.cells.length
    && new Set(p.cells.map((item) => item.name)).size === p.cells.length;
}

export function flagAssignment(t: HbaseFlagsTarget) {
  const p = t.hbaseFlags;
  return [
    "taomni.hbase.flags.v2", p.serviceId, t.host, t.port, t.environment, p.clusterId,
    t.principal, p.principalSha256, p.namespace, p.table, p.family, p.qualifier,
    p.rootSha256, p.certificateSha256, p.tokenSha256,
    ...p.cells.flatMap((item) => [item.name, item.row]),
  ];
}

export async function flagDigest(text: string) {
  const encoded = new TextEncoder().encode(text);
  try {
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", encoded));
    return Array.from(hash, (v) => v.toString(16).padStart(2, "0")).join("");
  } finally {
    encoded.fill(0);
  }
}

export async function checkAssignment(t: HbaseFlagsTarget) {
  const expected = t.scopeSha256;
  const inputs = flagAssignment(t).join("\0");
  const actual = await flagDigest(inputs);
  if (!validFlagAssignment(t) || actual !== expected || t.scopeSha256 !== expected
    || inputs !== flagAssignment(t).join("\0")) throw new Error();
}
