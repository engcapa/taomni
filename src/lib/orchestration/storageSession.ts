import {
  databaseStates, hostname, objectFieldsAction, objectPathsAction, objectListAction, objectSizeAction, objectVerifyAction, readDatabaseHistory, validDatabaseRoute,
  type DatabaseAction, type DatabaseRecord, type DatabaseRoute,
} from "./databaseSession";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

import { validFieldName, validJsonKey, validPaths, type ObjectPathSelection } from "./objectPathPolicy";

export interface ObjectField {
  name: string;
  kind: "integer" | "boolean";
}

type ObjectPin = {
  provider: "aws" | "minio" | "azure";
  bucket: string;
  prefix: string;
  fields?: ObjectField[];
  paths?: ObjectPathSelection;
  region?: string;
  expectedOwner?: string;
  rootSha256?: string;
} & (
  | { key: string; verify?: { bytes: number; sha256: string }; list?: never }
  | { list: { maxKeys: number; maxPages: number }; key?: never; verify?: never }
);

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

function validFieldSelection(o: ObjectPin) {
  const columns = o.fields;
  return validJsonKey(o.key)
    && Array.isArray(columns) && columns.length >= 1 && columns.length <= 16
    && columns.every((col, i) => fields(col, 2) && validFieldName(col.name)
      && (col.kind === "integer" || col.kind === "boolean") && (!i || columns[i - 1].name < col.name));
}

function validProjection(o: ObjectPin, action: DatabaseAction) {
  if ((action === objectPathsAction) !== Object.hasOwn(o, "paths")) return false;
  if ((action === objectFieldsAction) !== Object.hasOwn(o, "fields")) return false;
  if (typeof o.prefix !== "string" || !o.prefix.endsWith("/")) return false;
  if (action === objectListAction) {
    return !!o.list && fields(o.list, 2) && o.key === undefined && o.verify === undefined
      && Number.isSafeInteger(o.list.maxPages) && o.list.maxPages >= 1 && o.list.maxPages <= 4
      && Number.isSafeInteger(o.list.maxKeys) && o.list.maxKeys >= 1 && o.list.maxKeys <= o.list.maxPages * 8
      && o.prefix.length <= 384 && o.prefix.slice(0, -1).split("/").every((s) =>
        /^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,127}$/.test(s)
        && !/^(id_rsa|id_ecdsa|id_ed25519|credentials|authorized_keys|secrets\.json|kubeconfig|netrc|credentials\.json|passwd|shadow)$/i.test(s)
        && !/\.(pem|p12|pfx|key|jks|kdbx|env|keystore)$/i.test(s));
  }
  if (o.list !== undefined || typeof o.key !== "string" || !o.key.startsWith(o.prefix) || o.key.length > 512
    || !o.key.split("/").every((s) => s !== "." && s !== ".." && /^[a-zA-Z0-9_.-]{1,128}$/.test(s))) return false;
  if (action === objectPathsAction) {
    return !!o.verify && fields(o.verify, 2) && digest(o.verify.sha256) && !/^0+$/.test(o.verify.sha256)
      && Number.isSafeInteger(o.verify.bytes) && o.verify.bytes >= 1 && o.verify.bytes <= 16 * 1024
      && validJsonKey(o.key) && validPaths(o.provider, o.paths);
  }
  if (action === objectFieldsAction) {
    return !!o.verify && fields(o.verify, 2) && digest(o.verify.sha256) && Number.isSafeInteger(o.verify.bytes)
      && o.verify.bytes >= 1 && o.verify.bytes <= 16 * 1024 && validFieldSelection(o);
  }
  if (action === objectVerifyAction) {
    return !!o.verify && fields(o.verify, 2) && digest(o.verify.sha256) && Number.isSafeInteger(o.verify.bytes)
      && o.verify.bytes >= 0 && o.verify.bytes <= 16 * 1024 * 1024;
  }
  return action === objectSizeAction && o.verify === undefined;
}

function validTarget(t: ObjectTarget, action: DatabaseAction) {
  if (!fields(t, 7) || !digest(t.targetRef) || (t.environment !== "development" && t.environment !== "test")
    || typeof t.id !== "string" || !/^[a-z][a-z0-9_]{0,62}$/.test(t.id)
    || !hostname(t.host) || t.host.includes(":") || !Number.isSafeInteger(t.port) || t.port < 1 || t.port > 65535) return false;
  const o = t.object;
  if (!o || !label(o.bucket) || o.bucket.length < 3 || o.bucket.length > 63 || !validProjection(o, action)) return false;
  const base = o.fields || o.paths ? 6 : o.verify ? 5 : 4;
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

export type ObjectPathsTarget = ObjectTarget & {
  object: {
    key: string;
    verify: { bytes: number; sha256: string };
    paths: ObjectPathSelection;
  };
};

export function validObjectPaths(target: ObjectTarget): target is ObjectPathsTarget {
  return validTarget(target, objectPathsAction);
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
  if (action === objectPathsAction || !validTarget(selected, action) || !validDatabaseRoute(route)) throw new Error();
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
const listingStatuses = {
  ...statuses,
  reading: "orchestration.objectListReading",
  failed: "orchestration.objectListFailed",
  permissions: "orchestration.objectListPermissions",
} as const;

const fieldStatuses = {
  ...statuses,
  reading: "orchestration.objectFieldsReading",
  failed: "orchestration.objectFieldsFailed",
} as const;

export const storageStatus = (state: DatabaseRecord["state"], listing = false, readingFields = false) =>
  (readingFields ? fieldStatuses : listing ? listingStatuses : statuses)[state];
