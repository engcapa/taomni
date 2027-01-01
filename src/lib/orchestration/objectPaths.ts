// This API uses the storage endpoint. A flat field review or database ticket
// cannot authorize the release of values from a versioned JSON tree.
import type { Selection, SelectionTicket } from "./catalogSelection";
import { checkedCatalogHistory, createCatalogReceipts } from "./catalogReceipts";
import { objectPathsAction, validDatabaseRoute, type DatabaseBinding, type DatabaseRecord, type DatabaseRoute } from "./databaseSession";
import { checkedRemoteStart } from "./remoteSession";
import {
  cancelStorage, decideStorage, readStorageCatalog, readStorageHistory,
  validObjectPaths, type ObjectPathsTarget, type ObjectTarget,
} from "./storageSession";
import { fields, operationApi, time, uuid } from "./workerOperation";

const { request } = operationApi("orchestration_storage_session");
const issued = new WeakMap<SelectionTicket, { snapshot: string; binding: DatabaseBinding }>();
type Scope = Selection<ObjectPathsTarget>;
type Consent = { exactAuthority: boolean; exactProjection: boolean; approvedNames?: readonly string[] };

function snapshot({ owner, binding, target, route }: Scope) {
  const id = (v: unknown) => typeof v === "string" && v.length > 0 && v.length <= 128;
  if (!fields(binding, 3) || !id(binding.generation) || !id(binding.taskId) || !id(binding.dispatchId)
    || !id(owner) || !validDatabaseRoute(route) || !validObjectPaths(target)) throw new Error();
  const o = target.object;
  return JSON.stringify([
    owner, binding.generation, binding.taskId, binding.dispatchId,
    route.mode, route.mode === "custom" ? route.url : null,
    target.id, target.targetRef, target.environment, target.engine, target.host, target.port,
    o.provider, o.bucket, o.prefix, o.key, o.region, o.expectedOwner, o.rootSha256,
    o.verify.bytes, o.verify.sha256, o.paths.versionId, o.paths.etag,
    o.paths.select.map(({ name, kind, segments }) => [name, kind, segments]),
  ]);
}

async function list(binding: DatabaseBinding) {
  const { targets, route } = await readStorageCatalog(binding, objectPathsAction);
  if (!targets.every(validObjectPaths)) throw new Error();
  return { targets, route };
}

async function prepare(scope: Scope): Promise<SelectionTicket> {
  const original = snapshot(scope);
  const binding = { ...scope.binding };
  const reply = await request<{
    status: string; review: string; target: ObjectTarget; route: DatabaseRoute; pathsOwner: string; expiresAtMs: number;
  }>(binding, {
    type: "review", targetRef: scope.target.targetRef, route: { ...scope.route }, pathsOwner: scope.owner,
  }, 6);
  const { review, expiresAtMs, pathsOwner, route, target } = reply;
  if (reply.status !== "review" || !uuid(review) || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || !validObjectPaths(target) || snapshot(scope) !== original
    || snapshot({ binding, target, route, owner: pathsOwner }) !== original) throw new Error();
  const ticket = Object.freeze({ review, expiresAtMs });
  issued.set(ticket, { snapshot: original, binding });
  return ticket;
}

async function discard(ticket: SelectionTicket) {
  const stored = issued.get(ticket);
  if (!stored) return;
  issued.delete(ticket);
  await decideStorage(stored.binding, ticket.review, false);
}

const members = (target: ObjectPathsTarget) => target.object.paths.select.map((item) => item.name);

async function open(scope: Scope, ticket: SelectionTicket, checks: Consent, previous: DatabaseRecord[]) {
  const grant = issued.get(ticket);
  if (!grant) throw new Error();
  issued.delete(ticket);
  if (grant.snapshot !== snapshot(scope) || ticket.expiresAtMs <= Date.now()
    || checks.exactAuthority !== true || checks.exactProjection !== true) throw new Error();
  const names = members(scope.target);
  const approved = checks.approvedNames;
  if (!Array.isArray(approved) || approved.length !== names.length || !names.every((name, i) => name === approved[i])) {
    throw new Error();
  }
  const { object: { verify, paths }, targetRef } = scope.target;
  const notBeforeMs = Date.now();
  const reply = await request<{
    status: string; review: string; operationId: string; pathsTarget: string; expiresAtMs: number;
  }>(grant.binding, {
    type: "start", review: ticket.review, confirmed: true,
    acknowledgePaths: {
      confirmed: true, publicScalarsOnly: true, fixedVersion: true, pathsOwner: scope.owner, targetRef,
      verify: { ...verify }, paths: { ...paths, select: paths.select.map((row) => ({ ...row, segments: [...row.segments] })) },
      approvedNames: names,
    },
  }, 5);
  if (grant.snapshot !== snapshot(scope) || reply.pathsTarget !== targetRef) throw new Error();
  return checkedRemoteStart(grant.binding, ticket.review, previous, notBeforeMs, reply);
}

async function history(binding: DatabaseBinding) {
  const rows = await readStorageHistory(binding);
  checkedCatalogHistory(binding, rows, []);
  return rows;
}

export const objectPaths = {
  action: objectPathsAction, list, prepare, discard, members, history, cancel: cancelStorage,
  async start(scope: Scope, ticket: SelectionTicket, checks: Consent) {
    return (await open(scope, ticket, checks, [])).operationId;
  },
} as const;

export function createObjectPathSession() {
  const receipts = createCatalogReceipts(readStorageHistory, request);
  return {
    ...objectPaths, history: receipts.history, cancel: receipts.cancel,
    start(scope: Scope, ticket: SelectionTicket, checks: Consent) {
      return receipts.start((previous) => open(scope, ticket, checks, previous));
    },
  };
}
