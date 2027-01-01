// The single, grouped and directory routes share wire validation and status shape.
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

export function receipt(row: unknown): row is ProfileReceipt {
  return ownKeys(row, ["operationId", "dispatchId", "state", "startedAtMs", "updatedAtMs", "expiresAtMs"])
    && key(row.operationId) && typeof row.dispatchId === "string" && row.dispatchId.length > 0 && row.dispatchId.length <= 128
    && typeof row.state === "string" && Object.hasOwn(profileStates, row.state)
    && instant(row.startedAtMs) && instant(row.updatedAtMs) && instant(row.expiresAtMs)
    && row.updatedAtMs >= row.startedAtMs && row.expiresAtMs > row.startedAtMs
    && row.expiresAtMs - row.startedAtMs <= 90000;
}

export type ProfileGrant = Pick<ProfileReceipt, "operationId" | "expiresAtMs">;
export type Withdrawal = "revoked" | "cancelling";

// An acknowledged mutation must agree with the exact durable record.
// Withdrawal may finish between the reply and the owner's history read.
export function verifyProfileChange(
  binding: ProfileAudience, history: ProfileReceipt[] | undefined, rows: ProfileReceipt[],
  change: { grant: ProfileGrant } | { withdrawal: Withdrawal; original: ProfileReceipt },
) {
  if ("grant" in change) {
    const { operationId, expiresAtMs } = change.grant;
    const row = rows.find((item) => item.operationId === operationId);
    if (!row || row.dispatchId !== binding.dispatchId || row.expiresAtMs !== expiresAtMs
      || !history || history.some((item) => item.operationId === operationId)) reject();
    return;
  }
  const { original, withdrawal } = change;
  const row = rows.find((item) => item.operationId === original.operationId);
  if (!row || row.dispatchId !== binding.dispatchId || row.dispatchId !== original.dispatchId
    || row.startedAtMs !== original.startedAtMs || row.expiresAtMs !== original.expiresAtMs
    || row.updatedAtMs < original.updatedAtMs || (withdrawal === "revoked" ? row.state !== "revoked"
      : !["cancelling", "cancelled", "revoked"].includes(row.state))) reject();
}

export function profileGateway(route: "share" | "shareNames" | "shareDirectory") {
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

  async function revoke(b: ProfileAudience, id: string): Promise<Withdrawal> {
    if (!key(id) || !b.dispatchId) return reject();
    const data = await request(b, { type: "cancel", operationId: id }, ["operationId"]);
    if (data.operationId !== id || (data.status !== "revoked" && data.status !== "cancelling")) return reject();
    return data.status;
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

export const maxProfiles = 8;

export function validRows(rows: readonly Available[], low: number, high: number) {
  return rows.length >= low && rows.length <= high
    && rows.every((row) => candidate(row) && row.status === "matches" && !/lease-/i.test(row.name))
    && new Set(rows.map((row) => row.operationId)).size === rows.length
    && new Set(rows.map((row) => row.name.toLowerCase())).size === rows.length;
}

export async function selectedPage(
  gateway: Pick<ReturnType<typeof profileGateway>, "list">, b: ProfileAudience, selected: readonly Available[], after?: ProfileCandidate,
): Promise<Catalog> {
  if (!validRows(selected, 0, maxProfiles) || (after !== undefined && !candidate(after))) return reject();
  const page = await gateway.list(b, after?.operationId ?? null);
  const offered = page.items.filter((row): row is Available => row.status === "matches");
  if (!validRows(offered, 0, 10)) return reject();
  for (const row of page.items) {
    if (after && (row.authorizedAtMs > after.authorizedAtMs || (row.authorizedAtMs === after.authorizedAtMs
      && row.operationId >= after.operationId))) return reject();
    const prior = selected.find((item) => item.operationId === row.operationId);
    if (prior && (row.status !== "matches" || prior.name !== row.name
      || prior.authorizedAtMs !== row.authorizedAtMs || prior.action !== row.action)) return reject();
    if (!prior && row.status === "matches" && selected.some((item) => item.name.toLowerCase() === row.name.toLowerCase())) {
      return reject();
    }
  }
  return page;
}
