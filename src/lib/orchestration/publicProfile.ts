// Separate owner IPC for exactly one disclosure. The original personal
// create/get API and the Worker's one-use IPC are deliberately not reused.
import { invoke } from "@tauri-apps/api/core";
import { validDevLabel } from "./developmentProfiles";
import { uuid, time, type OperationBinding } from "./workerOperation";

export interface ProfileAudience extends OperationBinding {
  generation: string;
  subscriptionId: string;
  context: string;
  agentId: string;
  runId: string;
}

export type ProfileCandidate = {
  operationId: string;
  action: "session.create" | "session.duplicate";
  authorizedAtMs: number;
} & ({ status: "matches"; name: string } | { status: "missing" | "unavailable" });
export type Available = Extract<ProfileCandidate, { status: "matches" }>;
export type Catalog = { items: ProfileCandidate[]; after: string | null; more: boolean };
export interface NameProjection {
  name: string;
  protocol: "Browser";
  developmentOnly: true;
  hasCredentials: false;
}
export interface PublicNameOffer extends ProfileAudience {
  profileOperationId: string;
  projection: NameProjection;
  review: string;
  expiresAtMs: number;
  status: "review";
}

export const profileStates = {
  reading: "orchestration.publicProfileReading",
  ready: "orchestration.publicProfileReady",
  consumed: "orchestration.publicProfileClaimed",
  cancelling: "orchestration.publicProfileWithdrawing",
  cancelled: "orchestration.publicProfileCancelled",
  revoked: "orchestration.publicProfileRevoked",
  expired: "orchestration.publicProfileExpired",
  interrupted: "orchestration.publicProfileInterrupted",
  failed: "orchestration.publicProfileFailed",
  unconfirmed: "orchestration.publicProfileUnknown",
} as const;
export interface ProfileReceipt {
  operationId: string;
  dispatchId: string;
  state: keyof typeof profileStates;
  startedAtMs: number;
  updatedAtMs: number;
  expiresAtMs: number;
}
export const liveName = (item: ProfileReceipt) => ["reading", "ready", "cancelling"].includes(item.state);
const ownKeys = (object: unknown, names: string[]): object is Record<string, unknown> =>
  !!object && typeof object === "object" && !Array.isArray(object) && Object.keys(object).length === names.length
  && names.every((key) => Object.hasOwn(object, key));
const validName = (s: unknown): s is string => typeof s === "string" && s.startsWith("Dev · ") && validDevLabel(s.slice(6));
const key = (s: unknown): s is string => typeof s === "string" && uuid(s);
const instant = (n: unknown): n is number => typeof n === "number" && time(n);
const current = (n: unknown): n is number => instant(n) && n > Date.now() && n <= Date.now() + 90000;
const reject = (): never => { throw new Error("Unverified public profile reply"); };

async function request(b: ProfileAudience, command: Record<string, unknown>, expected: string[]) {
  const { generation, subscriptionId, taskId, dispatchId, context } = b;
  if (!generation || !subscriptionId || !taskId || !b.runId || !b.agentId || !key(context)) return reject();
  const body = { context, taskId, dispatchId, command };
  const reply = await invoke<unknown>("orchestration_browser_session", {
    request: { generation, subscriptionId, profile: { type: "share", request: body } },
  });
  if (!ownKeys(reply, ["generation", "subscriptionId", "context", "taskId", "dispatchId", "status", ...expected])
    || reply.generation !== generation || reply.subscriptionId !== subscriptionId || reply.context !== context
    || reply.taskId !== taskId || reply.dispatchId !== dispatchId) return reject();
  return reply;
}

function candidate(obj: unknown): obj is ProfileCandidate {
  const names = ["operationId", "action", "authorizedAtMs", "status"];
  const status = (obj as { status?: unknown } | null)?.status;
  return ownKeys(obj, status === "matches" ? [...names, "name"] : names)
    && key(obj.operationId) && (obj.action === "session.create" || obj.action === "session.duplicate")
    && instant(obj.authorizedAtMs) && obj.authorizedAtMs <= Date.now()
    && (status === "matches" ? validName(obj.name) : status === "missing" || status === "unavailable");
}

export async function listPublicProfiles(b: ProfileAudience, after: string | null = null): Promise<Catalog> {
  if (!b.dispatchId || (after !== null && !key(after))) return reject();
  const data = await request(b, { type: "list", after }, ["items", "after", "more"]);
  const { items, more } = data;
  if (data.status !== "profiles" || data.after !== after || typeof more !== "boolean" || !Array.isArray(items)
    || items.length > 10 || (more && items.length !== 10) || !items.every(candidate)
    || new Set(items.map((row) => row.operationId)).size !== items.length
    || items.some((row, index) => row.operationId === after || (index > 0 && (items[index - 1].authorizedAtMs < row.authorizedAtMs
      || (items[index - 1].authorizedAtMs === row.authorizedAtMs && items[index - 1].operationId <= row.operationId))))) return reject();
  return { items, more, after };
}

export function verifyName(b: ProfileAudience, row: Available, value: unknown): asserts value is PublicNameOffer {
  if (!candidate(row) || row.status !== "matches" || !b.dispatchId
    || !ownKeys(value, ["generation", "subscriptionId", "context", "taskId", "dispatchId", "status",
      "profileOperationId", "review", "expiresAtMs", "agentId", "runId", "projection"])
    || value.status !== "review" || value.generation !== b.generation || value.subscriptionId !== b.subscriptionId
    || value.context !== b.context || value.taskId !== b.taskId || value.dispatchId !== b.dispatchId
    || value.agentId !== b.agentId || value.runId !== b.runId || value.profileOperationId !== row.operationId
    || !key(value.review) || value.review === row.operationId || !current(value.expiresAtMs)
    || !ownKeys(value.projection, ["name", "protocol", "developmentOnly", "hasCredentials"])
    || value.projection.name !== row.name || value.projection.protocol !== "Browser"
    || value.projection.developmentOnly !== true || value.projection.hasCredentials !== false) reject();
}

export async function reviewPublicProfile(b: ProfileAudience, row: Available, previous?: PublicNameOffer) {
  if (!candidate(row) || row.status !== "matches" || !b.dispatchId) return reject();
  if (previous) verifyName(b, row, previous);
  const command = previous ? { type: "check", review: previous.review }
    : { type: "review", profileOperationId: row.operationId };
  const data = await request(b, command, ["profileOperationId", "review", "expiresAtMs", "agentId", "runId", "projection"]);
  verifyName(b, row, data);
  if (previous && (data.review !== previous.review || data.expiresAtMs !== previous.expiresAtMs)) return reject();
  return data;
}

export async function nameConsentDigest(view: PublicNameOffer) {
  const p = view.projection;
  const wire = JSON.stringify([
    "public-development-name-v1", view.generation, view.runId, view.taskId, view.dispatchId, view.agentId,
    view.context, view.review, view.profileOperationId, view.expiresAtMs, p.name, p.protocol, p.developmentOnly, p.hasCredentials,
  ]);
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(wire)));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function startPublicProfile(
  b: ProfileAudience, row: Available, view: PublicNameOffer, consent: boolean, active: () => boolean,
) {
  if (!consent || !active()) return reject();
  verifyName(b, row, view);
  const previewDigest = await nameConsentDigest(view);
  if (!active()) return reject();
  verifyName(b, row, view);
  const data = await request(b, {
    type: "start", review: view.review, profileOperationId: row.operationId,
    confirmed: true, publicNameOnly: true, previewDigest,
  }, ["review", "expiresAtMs", "operationId"]);
  if (data.status !== "started" || data.review !== view.review || !key(data.operationId)
    || data.operationId === row.operationId || data.operationId === view.review
    || !current(data.expiresAtMs) || data.expiresAtMs > view.expiresAtMs) return reject();
  return data.operationId;
}

export async function dismissPublicProfile(b: ProfileAudience, review?: string) {
  if (review !== undefined && !key(review)) return reject();
  const data = await request(b, { type: "dismiss", review: review ?? null }, ["review"]);
  if (data.status !== "dismissed" || data.review !== (review ?? null)) reject();
}

export async function revokePublicProfile(b: ProfileAudience, id: string) {
  if (!key(id) || !b.dispatchId) return reject();
  const data = await request(b, { type: "cancel", operationId: id }, ["operationId"]);
  if (data.operationId !== id || (data.status !== "revoked" && data.status !== "cancelling")) reject();
}

function receipt(row: unknown): row is ProfileReceipt {
  return ownKeys(row, ["operationId", "dispatchId", "state", "startedAtMs", "updatedAtMs", "expiresAtMs"])
    && key(row.operationId) && typeof row.dispatchId === "string" && row.dispatchId.length > 0 && row.dispatchId.length <= 128
    && typeof row.state === "string" && Object.hasOwn(profileStates, row.state)
    && instant(row.startedAtMs) && instant(row.updatedAtMs) && instant(row.expiresAtMs)
    && row.updatedAtMs >= row.startedAtMs && row.expiresAtMs > row.startedAtMs
    && row.expiresAtMs - row.startedAtMs <= 90000;
}

export async function profileHistory(b: ProfileAudience): Promise<ProfileReceipt[]> {
  const data = await request(b, { type: "history" }, ["items"]);
  const items = data.items;
  if (data.status !== "history" || !Array.isArray(items) || items.length > 20 || !items.every(receipt)
    || new Set(items.map((r) => r.operationId)).size !== items.length
    || items.filter((r) => r.dispatchId === b.dispatchId && liveName(r)).length > 1) return reject();
  return items;
}
