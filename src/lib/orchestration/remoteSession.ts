import {
  databaseStates, hostname, liveRecord, readDatabaseHistory, sshTreeAction, sshRevisionAction, sftpVerifyAction, sftpReleaseAction, sftpTextAction, validDatabaseRoute,
  type DatabaseAction, type DatabaseRecord, type DatabaseRoute,
} from "./databaseSession";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

interface Endpoint {
  id: string;
  targetRef: string;
  environment: "test" | "development";
  host: string;
  port: number;
  principal: string;
  redis?: never;
  mysql?: never;
}

export interface Project extends Endpoint {
  engine: "ssh";
  ssh: { root: string; hostKeySha256: string; expectedRevision: string; authenticator?: "totp-v1" };
}
export interface TreeTarget extends Endpoint {
  engine: "ssh";
  ssh: { root: string; hostKeySha256: string; expectedTree: string; treeDirectory?: string; authenticator?: never };
}
interface File extends Endpoint {
  engine: "sftp";
  ssh: { root: "/"; hostKeySha256: string; fileName: string; bytes: number; fileSha256: string };
}
interface Publication extends File {
  classification: "public";
  ssh: File["ssh"] & {
    publicRelease: { format: "release-v1"; rootModifiedSeconds: number; fileModifiedSeconds: number };
  };
}
export interface PublicTextTarget extends File {
  classification: "public";
  ssh: File["ssh"] & {
    publicText: { format: "public-text-v1"; rootModifiedSeconds: number; fileModifiedSeconds: number };
  };
}
export type RemoteTarget = Project | TreeTarget | File | Publication | PublicTextTarget;

export function isPublicText(target: RemoteTarget): target is PublicTextTarget {
  return target.engine === "sftp" && "classification" in target && target.classification === "public"
    && "publicText" in target.ssh;
}

export function validPublicText(target: RemoteTarget): target is PublicTextTarget {
  return validTarget(target, sftpTextAction);
}

export function isPublicRelease(target: RemoteTarget): target is Publication {
  return target.engine === "sftp" && "classification" in target && target.classification === "public"
    && "publicRelease" in target.ssh;
}

const api = operationApi("orchestration_remote_session");
export const cancelRemote = api.cancel;
export const decideRemote = api.decide;
export const readRevisionHistory = (binding: OperationBinding) => readDatabaseHistory(binding, api.request, "authentication");
export const readPublicTextHistory = (binding: OperationBinding) => readDatabaseHistory(binding, api.request, true);
export const readRemoteHistory = (binding: OperationBinding) => readDatabaseHistory(binding, api.request);

function validComponent(s: string) {
  return typeof s === "string" && /^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$/.test(s) && !s.includes("..") && !s.endsWith(".");
}
function validDigest(value: string, git = false) {
  return typeof value === "string" && (value.length === 64 || (git && value.length === 40))
    && /^[0-9a-f]+$/.test(value) && /[1-9a-f]/.test(value);
}
function validTarget(t: RemoteTarget, action: DatabaseAction) {
  if (!fields(t, action === sftpReleaseAction || action === sftpTextAction ? 9 : 8) || (t.environment !== "development" && t.environment !== "test")
    || !validDigest(t.targetRef) || !hostname(t.host) || !Number.isInteger(t.port) || t.port < 1 || t.port > 65535
    || typeof t.id !== "string" || !/^[a-z][a-z0-9_]{0,62}$/.test(t.id)
    || typeof t.principal !== "string" || !/^[a-z][a-z0-9_]{0,31}$/.test(t.principal)
    || ["root", "postgres", "admin", "administrator"].includes(t.principal) || t.principal.startsWith("pg_")
    || !t.ssh || typeof t.ssh.hostKeySha256 !== "string"
    || !/^SHA256:[a-zA-Z0-9+/]{42}[AEIMQUYcgkosw048]$/.test(t.ssh.hostKeySha256)
    || t.ssh.hostKeySha256 === "SHA256:" + "A".repeat(43)) return false;
  if (t.engine === "ssh") {
    const { root } = t.ssh;
    if (typeof root !== "string" || root.length > 512 || !root.startsWith("/srv/taomni/")) return false;
    const parts = root.slice("/srv/taomni/".length).split("/");
    if (parts.length > 8 || !parts.every(validComponent)) return false;
    if ("expectedTree" in t.ssh) {
      const subtree = Object.hasOwn(t.ssh, "treeDirectory");
      const directory = t.ssh.treeDirectory;
      if (subtree && (typeof directory !== "string" || directory.length > 255
        || directory.split("/").length > 8 || !directory.split("/").every(validComponent))) return false;
      return action === sshTreeAction && fields(t.ssh, subtree ? 4 : 3) && validDigest(t.ssh.expectedTree, true);
    }
    const enrolled = Object.hasOwn(t.ssh, "authenticator");
    return action === sshRevisionAction && (!enrolled || t.ssh.authenticator === "totp-v1")
      && fields(t.ssh, enrolled ? 4 : 3) && validDigest(t.ssh.expectedRevision, true);
  }
  if (action === sftpTextAction) {
    if (!isPublicText(t) || !fields(t.ssh, 6) || t.ssh.root !== "/" || t.ssh.fileName !== "public.txt"
      || !Number.isInteger(t.ssh.bytes) || t.ssh.bytes < 1 || t.ssh.bytes > 4096 || !validDigest(t.ssh.fileSha256)) return false;
    const pin = t.ssh.publicText;
    return fields(pin, 3) && pin.format === "public-text-v1"
      && [pin.fileModifiedSeconds, pin.rootModifiedSeconds].every((time) => Number.isInteger(time)
        && time > 0 && time <= 4294967295 && time * 1000 <= Date.now());
  }
  if (action === sftpReleaseAction) {
    if (!isPublicRelease(t) || !fields(t.ssh, 6) || t.ssh.root !== "/" || t.ssh.fileName !== "release.txt"
      || !Number.isInteger(t.ssh.bytes) || t.ssh.bytes < 40 || t.ssh.bytes > 54 || !validDigest(t.ssh.fileSha256)) return false;
    const pin = t.ssh.publicRelease;
    return fields(pin, 3) && pin.format === "release-v1"
      && [pin.fileModifiedSeconds, pin.rootModifiedSeconds].every((time) => Number.isInteger(time)
        && time > 0 && time <= 4294967295 && time * 1000 <= Date.now());
  }
  return t.engine === "sftp" && action === sftpVerifyAction && fields(t.ssh, 5) && t.ssh.root === "/"
    && validComponent(t.ssh.fileName) && validDigest(t.ssh.fileSha256)
    && Number.isInteger(t.ssh.bytes) && t.ssh.bytes >= 1 && t.ssh.bytes <= 8 * 1024 * 1024;
}

export function enrolledTarget(t: RemoteTarget): t is Project {
  return validTarget(t, sshRevisionAction) && t.engine === "ssh" && t.ssh.authenticator === "totp-v1";
}

export async function readRemoteCatalog(binding: OperationBinding, action: DatabaseAction) {
  const data = await api.request<{ status: string; targets: RemoteTarget[]; route: DatabaseRoute }>(binding, { type: "list" }, 3);
  const { targets, route } = data;
  if (data.status !== "catalog" || !Array.isArray(targets) || targets.length < 1 || targets.length > 32
    || !targets.every((target) => validTarget(target, action))
    || targets.some((item) => (action === sshTreeAction || enrolledTarget(item)) && targets.some((other) => item !== other
      && item.host.toLowerCase() === other.host.toLowerCase() && item.port === other.port && item.principal === other.principal))
    || ((action === sftpReleaseAction || action === sftpTextAction)
      && new Set(targets.map((row) => JSON.stringify([row.host, row.port, row.principal]))).size !== targets.length)
    || new Set(targets.map((row) => row.targetRef)).size !== targets.length
    || new Set(targets.map((row) => row.id)).size !== targets.length || !validDatabaseRoute(route)) throw new Error();
  return { targets, route };
}

function validTreeOwner(owner: unknown): owner is string {
  return typeof owner === "string" && owner.length > 0 && owner.length <= 128;
}

export async function reviewRemote(binding: OperationBinding, selected: RemoteTarget, route: DatabaseRoute,
  action: DatabaseAction, treeOwner?: string) {
  const tree = action === sshTreeAction;
  if (!validTarget(selected, action) || !validDatabaseRoute(route)
    || (tree ? !validTreeOwner(treeOwner) : treeOwner !== undefined)) throw new Error();
  const reply = await api.request<{
    status: string; review: string; target: RemoteTarget; route: DatabaseRoute; expiresAtMs: number; hostChanged: boolean;
    treeOwner?: string;
  }>(binding, { type: "review", targetRef: selected.targetRef, route, ...(tree ? { treeOwner } : {}) }, tree ? 7 : 6);
  if (reply.treeOwner !== treeOwner) throw new Error();
  const { review, expiresAtMs, hostChanged, target } = reply;
  if (reply.status !== "review" || !uuid(review) || !time(expiresAtMs) || expiresAtMs <= Date.now()
    || expiresAtMs > Date.now() + 60000 || typeof hostChanged !== "boolean" || !validTarget(target, action)
    || !validDatabaseRoute(reply.route) || reply.route.mode !== route.mode
    || (route.mode === "custom" && (reply.route.mode !== "custom" || reply.route.url !== route.url))
    || Object.keys(selected).some((key) => JSON.stringify(target[key as keyof RemoteTarget])
      !== JSON.stringify(selected[key as keyof RemoteTarget]))) throw new Error();
  return { review, expiresAtMs, hostChanged };
}

export interface RemoteStart {
  operationId: string;
  dispatchId: string;
  notBeforeMs: number;
  expiresAtMs: number;
  observed?: DatabaseRecord;
}

interface StartReply {
  status: string;
  operationId: string;
  expiresAtMs: number;
  review: string;
}

export function checkedRemoteStart(binding: OperationBinding, review: string, previous: DatabaseRecord[],
  notBeforeMs: number, receipt: StartReply): RemoteStart {
  const { operationId, expiresAtMs } = receipt;
  const now = Date.now();
  if (!binding.dispatchId || receipt.status !== "started" || receipt.review !== review
    || !uuid(operationId) || operationId === review || previous.some((row) => row.operationId === operationId)
    || !time(expiresAtMs) || expiresAtMs > now + 90000 || expiresAtMs <= now) throw new Error();
  return { operationId, dispatchId: binding.dispatchId, expiresAtMs, notBeforeMs };
}

// Core writes the operation deadline to the receipt at creation. A later
// read may advance its state, but cannot move the original time window.
export function checkedRemoteHistory(start: RemoteStart, rows: DatabaseRecord[]): RemoteStart {
  const item = rows.find((row) => row.operationId === start.operationId);
  const previous = start.observed;
  if (!item || item.dispatchId !== start.dispatchId || item.expiresAtMs !== start.expiresAtMs
    || item.startedAtMs < start.notBeforeMs || item.updatedAtMs < item.startedAtMs || item.updatedAtMs > Date.now()
    || ((item.state === "ready" || item.state === "consumed") && item.updatedAtMs >= item.expiresAtMs)
    || (previous && (previous.startedAtMs !== item.startedAtMs || previous.updatedAtMs > item.updatedAtMs
      || (!liveRecord(previous) && (previous.state !== item.state || previous.updatedAtMs !== item.updatedAtMs))))) throw new Error();
  return { ...start, observed: { ...item } };
}

export async function startTree(binding: OperationBinding, review: string, target: RemoteTarget,
  treeOwner: string, changed: boolean, previous: DatabaseRecord[]): Promise<RemoteStart> {
  if (!binding.dispatchId || !uuid(review) || !validTarget(target, sshTreeAction) || !validTreeOwner(treeOwner)
    || !("expectedTree" in target.ssh) || typeof changed !== "boolean") throw new Error();
  const { root, hostKeySha256, expectedTree, treeDirectory } = target.ssh;
  const notBeforeMs = Date.now();
  const reply = await api.request<StartReply & { treeTarget: string }>(binding, {
    type: "start", review, confirmed: true, ...(changed ? { acknowledgeHostChange: true } : {}),
    acknowledgeTree: {
      confirmed: true, treeOwner, targetRef: target.targetRef, root, hostKeySha256, expectedTree,
      ...(treeDirectory === undefined ? {} : { treeDirectory }),
    },
  }, 5);
  if (reply.treeTarget !== target.targetRef) throw new Error();
  return checkedRemoteStart(binding, review, previous, notBeforeMs, reply);
}

// Only a reviewed public release uses this extra disclosure. Never attach
// the target or turn a legacy equality review into permission to read.
export async function startRelease(binding: OperationBinding, review: string, target: RemoteTarget,
  changed: boolean, previous: DatabaseRecord[]) {
  if (!binding.dispatchId || !uuid(review) || !validTarget(target, sftpReleaseAction) || typeof changed !== "boolean") throw new Error();
  const notBeforeMs = Date.now();
  const reply = await api.request<StartReply & { publicReleaseTarget: string }>(binding, {
    type: "start", review, confirmed: true, ...(changed ? { acknowledgeHostChange: true } : {}),
    acknowledgePublicRelease: { confirmed: true, targetRef: target.targetRef },
  }, 5);
  if (reply.publicReleaseTarget !== target.targetRef) throw new Error();
  return checkedRemoteStart(binding, review, previous, notBeforeMs, reply);
}

const statuses = {
  ...databaseStates,
  reading: "orchestration.remoteReading",
  cancelling: "orchestration.remoteCancelling",
  cancelled: "orchestration.remoteCancelled",
  failed: "orchestration.remoteFailed",
  permissions: "orchestration.remotePermissions",
  unconfirmed: "orchestration.remoteUnconfirmed",
  interrupted: "orchestration.remoteInterrupted",
} as const;
export const remoteStatus = (state: DatabaseRecord["state"], publication = false) =>
  publication && state === "failed" ? "orchestration.sftpReleaseFailed"
    : publication && state === "ready" ? "orchestration.sftpReleaseReady" : statuses[state];
