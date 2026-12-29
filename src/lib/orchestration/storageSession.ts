import {
  databaseStates, hostname, objectSizeAction, objectVerifyAction, readDatabaseHistory, validDatabaseRoute,
  type DatabaseAction, type DatabaseRecord, type DatabaseRoute,
} from "./databaseSession";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

type ObjectPin = {
  provider: "aws" | "minio" | "azure";
  bucket: string;
  prefix: string;
  key: string;
  region?: string;
  expectedOwner?: string;
  rootSha256?: string;
  verify?: { bytes: number; sha256: string };
};

export type ObjectTarget = {
  engine: "s3" | "azure";
  environment: "test" | "development";
  id: string;
  targetRef: string;
  host: string;
  port: number;
  object: ObjectPin;
  redis?: never;
};

const api = operationApi("orchestration_storage_session");
export const cancelStorage = api.cancel;
export const decideStorage = api.decide;
export const readStorageHistory = (binding: OperationBinding) => readDatabaseHistory(binding, api.request);
const digest = (value: unknown) => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
const label = (value: string) => typeof value === "string" && /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(value);

function validTarget(t: ObjectTarget, action: DatabaseAction) {
  if (!fields(t, 7) || !digest(t.targetRef) || (t.environment !== "development" && t.environment !== "test")
    || typeof t.id !== "string" || !/^[a-z][a-z0-9_]{0,62}$/.test(t.id)
    || !hostname(t.host) || t.host.includes(":") || !Number.isSafeInteger(t.port) || t.port < 1 || t.port > 65535) return false;
  const o = t.object;
  if (!o || !label(o.bucket) || o.bucket.length < 3 || o.bucket.length > 63 || typeof o.prefix !== "string"
    || !o.prefix.endsWith("/") || typeof o.key !== "string" || !o.key.startsWith(o.prefix) || o.key.length > 512
    || !o.key.split("/").every((s) => s !== "." && s !== ".." && /^[a-zA-Z0-9_.-]{1,128}$/.test(s))) return false;
  if (action === objectVerifyAction) {
    if (!o.verify || !fields(o.verify, 2) || !digest(o.verify.sha256) || !Number.isSafeInteger(o.verify.bytes)
      || o.verify.bytes < 0 || o.verify.bytes > 16 * 1024 * 1024) return false;
  } else if (action !== objectSizeAction || o.verify !== undefined) return false;
  const base = o.verify ? 5 : 4;
  if (o.provider === "azure") {
    return fields(o, base) && t.port === 443 && t.engine === "azure"
      && /^[a-z0-9]{3,24}\.blob\.core\.windows\.net$/.test(t.host);
  }
  if (!fields(o, base + 2) || t.engine !== "s3" || !o.region || !label(o.region) || o.region.length > 32) return false;
  if (o.provider === "aws") {
    return typeof o.expectedOwner === "string" && /^\d{12}$/.test(o.expectedOwner) && t.port === 443
      && t.host === o.bucket + ".s3." + o.region + ".amazonaws.com";
  }
  return o.provider === "minio" && digest(o.rootSha256)
    && !t.host.endsWith(".amazonaws.com") && !t.host.endsWith(".windows.net");
}

export async function readStorageCatalog(binding: OperationBinding, action: DatabaseAction) {
  const data = await api.request<{ status: string; targets: ObjectTarget[]; route: DatabaseRoute }>(binding, { type: "list" }, 3);
  const { targets, route } = data;
  if (data.status !== "catalog" || !Array.isArray(targets) || targets.length < 1 || targets.length > 32
    || !targets.every((target) => validTarget(target, action))
    || new Set(targets.map((row) => row.targetRef)).size !== targets.length
    || new Set(targets.map((row) => row.id)).size !== targets.length || !validDatabaseRoute(route)) throw new Error();
  return { targets, route };
}

export async function reviewStorage(binding: OperationBinding, selected: ObjectTarget, route: DatabaseRoute, action: DatabaseAction) {
  if (!validTarget(selected, action) || !validDatabaseRoute(route)) throw new Error();
  const reply = await api.request<{
    status: string; review: string; target: ObjectTarget; route: DatabaseRoute; expiresAtMs: number;
  }>(binding, { type: "review", targetRef: selected.targetRef, route }, 5);
  const { review, expiresAtMs, target } = reply;
  if (reply.status !== "review" || !uuid(review) || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || !validTarget(target, action)
    || !validDatabaseRoute(reply.route) || reply.route.mode !== route.mode
    || (route.mode === "custom" && (reply.route.mode !== "custom" || reply.route.url !== route.url))
    || Object.keys(selected).some((key) => JSON.stringify(target[key as keyof ObjectTarget])
      !== JSON.stringify(selected[key as keyof ObjectTarget]))) throw new Error();
  return { review, expiresAtMs, hostChanged: false };
}

const statuses = {
  ...databaseStates,
  reading: "orchestration.objectReading",
  cancelling: "orchestration.remoteCancelling",
  cancelled: "orchestration.remoteCancelled",
  failed: "orchestration.objectFailed",
  permissions: "orchestration.objectPermissions",
  unconfirmed: "orchestration.remoteUnconfirmed",
  interrupted: "orchestration.remoteInterrupted",
} as const;
export const storageStatus = (state: DatabaseRecord["state"]) => statuses[state];
