// The single and grouped routes share wire validation and status shape.
// A fixed route is bound before handling any caller data or display name.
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
export const ownKeys = (object: unknown, names: string[]): object is Record<string, unknown> =>
  !!object && typeof object === "object" && !Array.isArray(object) && Object.keys(object).length === names.length
  && names.every((key) => Object.hasOwn(object, key));
const validName = (s: unknown): s is string => typeof s === "string" && s.startsWith("Dev · ") && validDevLabel(s.slice(6));
export const key = (s: unknown): s is string => typeof s === "string" && uuid(s);
const instant = (n: unknown): n is number => typeof n === "number" && time(n);
export const current = (n: unknown): n is number => instant(n) && n > Date.now() && n <= Date.now() + 90000;
export const reject = (): never => { throw new Error("Unverified public profile reply"); };

export function candidate(obj: unknown): obj is ProfileCandidate {
  const names = ["operationId", "action", "authorizedAtMs", "status"];
  const status = (obj as { status?: unknown } | null)?.status;
  return ownKeys(obj, status === "matches" ? [...names, "name"] : names)
    && key(obj.operationId) && (obj.action === "session.create" || obj.action === "session.duplicate")
    && instant(obj.authorizedAtMs) && obj.authorizedAtMs <= Date.now()
    && (status === "matches" ? validName(obj.name) : status === "missing" || status === "unavailable");
}

function receipt(row: unknown): row is ProfileReceipt {
  return ownKeys(row, ["operationId", "dispatchId", "state", "startedAtMs", "updatedAtMs", "expiresAtMs"])
    && key(row.operationId) && typeof row.dispatchId === "string" && row.dispatchId.length > 0 && row.dispatchId.length <= 128
    && typeof row.state === "string" && Object.hasOwn(profileStates, row.state)
    && instant(row.startedAtMs) && instant(row.updatedAtMs) && instant(row.expiresAtMs)
    && row.updatedAtMs >= row.startedAtMs && row.expiresAtMs > row.startedAtMs
    && row.expiresAtMs - row.startedAtMs <= 90000;
}

export function profileGateway(route: "share" | "shareNames") {
  async function request(b: ProfileAudience, command: Record<string, unknown>, expected: string[]) {
    const { generation, subscriptionId, taskId, dispatchId, context } = b;
    if (!generation || !subscriptionId || !taskId || !b.runId || !b.agentId || !key(context)) return reject();
    const body = { context, taskId, dispatchId, command };
    const reply = await invoke<unknown>("orchestration_browser_session", {
      request: { generation, subscriptionId, profile: { type: route, request: body } },
    });
    if (!ownKeys(reply, ["generation", "subscriptionId", "context", "taskId", "dispatchId", "status", ...expected])
      || reply.generation !== generation || reply.subscriptionId !== subscriptionId || reply.context !== context
      || reply.taskId !== taskId || reply.dispatchId !== dispatchId) return reject();
    return reply;
  }

  async function list(b: ProfileAudience, after: string | null = null): Promise<Catalog> {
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

  async function dismiss(b: ProfileAudience, review?: string) {
    if (review !== undefined && !key(review)) return reject();
    const data = await request(b, { type: "dismiss", review: review ?? null }, ["review"]);
    if (data.status !== "dismissed" || data.review !== (review ?? null)) reject();
  }

  async function revoke(b: ProfileAudience, id: string) {
    if (!key(id) || !b.dispatchId) return reject();
    const data = await request(b, { type: "cancel", operationId: id }, ["operationId"]);
    if (data.operationId !== id || (data.status !== "revoked" && data.status !== "cancelling")) reject();
  }

  async function history(b: ProfileAudience): Promise<ProfileReceipt[]> {
    const data = await request(b, { type: "history" }, ["items"]);
    const items = data.items;
    if (data.status !== "history" || !Array.isArray(items) || items.length > 20 || !items.every(receipt)
      || new Set(items.map((r) => r.operationId)).size !== items.length
      || items.filter((r) => r.dispatchId === b.dispatchId && liveName(r)).length > 1) return reject();
    return items;
  }

  return { request, list, history, dismiss, revoke };
}
