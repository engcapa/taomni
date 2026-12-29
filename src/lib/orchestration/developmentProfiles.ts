import { invoke } from "@tauri-apps/api/core";
import { safeModelText } from "./plainModelText";

export type ProfileTarget = { generation: string; subscriptionId: string };
export type DevEntry = {
  name: string; protocol: "Browser"; address: string; port: number; developmentOnly: true; hasCredentials: false;
};
type Operation = "session.create" | "session.duplicate";
export type ProfileInfo = {
  action: Operation;
  operationId: string;
  originalOperationId: string | null;
  authorizedAtMs: number;
  entry: DevEntry;
  source: string;
};
export type ProfileReview = ProfileTarget & {
  status: "review";
  operationId: string;
  action: Operation;
  entry: DevEntry;
  original: ProfileInfo | null;
  expiresAtMs: number;
  review: string;
};
type RecordSummary = {
  operationId: string; action: Operation; authorizedAtMs: number;
} & ({ status: "unavailable" } | { status: "matches"; name: string });
export type ProfilePage = ProfileTarget & {
  status: "profiles";
  items: RecordSummary[];
  more: boolean;
  after: string | null;
};

const command = "orchestration_browser_session";
const id = (value: unknown): value is string => typeof value === "string"
  && /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(value);
const date = (n: unknown): n is number => typeof n === "number" && Number.isSafeInteger(n) && n > 0 && n <= Date.now();
const operation = (s: unknown): s is Operation => s === "session.create" || s === "session.duplicate";
const fields = (data: unknown, keys: string[]): data is Record<string, unknown> =>
  !!data && typeof data === "object" && !Array.isArray(data)
  && Object.keys(data).length === keys.length && keys.every((k) => Object.hasOwn(data, k));
const reject = (): never => { throw new Error("Unverified development profile"); };

export const validDevLabel = (s: unknown): s is string => safeModelText(s, 96) && s === s.trim() && s.length <= 40
  && /^[A-Za-z0-9 _\u4e00-\u9fff-]+$/.test(s) && /[A-Za-z0-9\u4e00-\u9fff]/.test(s) && !s.includes("  ");

export const validDevPort = (s: string) => /^[1-9]\d{3,4}$/.test(s) && Number(s) >= 1024 && Number(s) <= 65535;
const name = (s: unknown): s is string => typeof s === "string" && s.startsWith("Dev · ") && validDevLabel(s.slice(6));

function entry(data: unknown): data is DevEntry {
  return fields(data, ["name", "protocol", "address", "port", "developmentOnly", "hasCredentials"])
    && name(data.name) && data.protocol === "Browser" && data.developmentOnly === true && data.hasCredentials === false
    && Number.isSafeInteger(data.port) && validDevPort(String(data.port))
    && data.address === `http://127.0.0.1:${data.port}/`;
}

function summary(data: unknown): data is RecordSummary {
  const keys = ["status", "operationId", "authorizedAtMs", "action"];
  if (fields(data, [...keys, "name"])) {
    return data.status === "matches" && name(data.name) && id(data.operationId)
      && date(data.authorizedAtMs) && operation(data.action);
  }
  return fields(data, keys) && data.status === "unavailable" && id(data.operationId)
    && date(data.authorizedAtMs) && operation(data.action);
}

function detail(data: unknown): data is ProfileInfo {
  return fields(data, ["operationId", "originalOperationId", "action", "authorizedAtMs", "entry", "source"])
    && id(data.operationId) && date(data.authorizedAtMs) && operation(data.action)
    && (data.action === "session.create" ? data.originalOperationId === null
      : id(data.originalOperationId) && data.originalOperationId !== data.operationId)
    && entry(data.entry) && typeof data.source === "string" && /^[a-f0-9]{64}$/.test(data.source);
}

function same(data: unknown, expected: ProfileInfo | null) {
  if (!expected) return data === null;
  return detail(data) && data.action === expected.action && data.operationId === expected.operationId
    && data.originalOperationId === expected.originalOperationId && data.authorizedAtMs === expected.authorizedAtMs
    && data.entry.name === expected.entry.name && data.entry.port === expected.entry.port && data.source === expected.source;
}

function validReply(data: unknown, target: ProfileTarget, status: string, keys: string[]): data is Record<string, unknown> {
  return fields(data, ["generation", "subscriptionId", "status", ...keys])
    && data.generation === target.generation && data.subscriptionId === target.subscriptionId && data.status === status;
}

async function send(target: ProfileTarget, profile: object) {
  const { generation, subscriptionId } = target;
  if (!generation || !subscriptionId) return reject();
  return invoke<unknown>(command, { request: { generation, subscriptionId, profile } });
}

export async function listDevProfiles(target: ProfileTarget, after: string | null = null): Promise<ProfilePage> {
  if (after !== null && !id(after)) return reject();
  const data = await send(target, { type: "session.list", after });
  if (!validReply(data, target, "profiles", ["items", "after", "more"]) || data.after !== after
    || typeof data.more !== "boolean" || !Array.isArray(data.items) || data.items.length > 10
    || (data.more && data.items.length !== 10)) return reject();
  const seen = new Set([after]);
  let previous: RecordSummary | null = null;
  for (const row of data.items) {
    if (!summary(row) || seen.has(row.operationId) || (previous && (row.authorizedAtMs > previous.authorizedAtMs
      || (row.authorizedAtMs === previous.authorizedAtMs && row.operationId >= previous.operationId)))) return reject();
    previous = row;
    seen.add(row.operationId);
  }
  return data as ProfilePage;
}

export async function getDevProfile(target: ProfileTarget, item: RecordSummary): Promise<ProfileInfo> {
  if (!summary(item) || item.status !== "matches") return reject();
  const data = await send(target, { type: "session.get", operationId: item.operationId });
  if (!validReply(data, target, "profile", ["profile"]) || !detail(data.profile)
    || data.profile.operationId !== item.operationId || data.profile.action !== item.action
    || data.profile.entry.name !== item.name || data.profile.authorizedAtMs !== item.authorizedAtMs) return reject();
  return data.profile;
}

function validReview(data: unknown, target: ProfileTarget): data is ProfileReview {
  return validReply(data, target, "review", ["action", "operationId", "review", "expiresAtMs", "original", "entry"])
    && id(data.review) && id(data.operationId) && data.review !== data.operationId && entry(data.entry)
    && typeof data.expiresAtMs === "number" && Number.isSafeInteger(data.expiresAtMs)
    && data.expiresAtMs > Date.now() && data.expiresAtMs <= Date.now() + 90_000
    && (data.action === "session.create" ? data.original === null
      : data.action === "session.duplicate" && detail(data.original) && data.original.operationId !== data.operationId
      && data.original.entry.port === data.entry.port && data.original.entry.name.toLowerCase() !== data.entry.name.toLowerCase());
}

export async function reviewDevProfile(target: ProfileTarget, label: string, port: string, original: ProfileInfo | null) {
  if (!validDevLabel(label) || !validDevPort(port)
    || (original && (!detail(original) || String(original.entry.port) !== port))) return reject();
  const request = original ? { type: "session.duplicate", label, operationId: original.operationId, source: original.source }
    : { type: "session.create", label, port: Number(port) };
  const data = await send(target, request);
  if (!validReview(data, target) || data.action !== request.type || data.entry.name !== "Dev · " + label
    || data.entry.port !== Number(port) || !same(data.original, original)) return reject();
  return data;
}

export async function dismissDevProfile(target: ProfileTarget, view: ProfileReview) {
  if (target.generation !== view.generation || target.subscriptionId !== view.subscriptionId || !id(view.review)) return reject();
  const data = await send(target, { type: "dismiss", review: view.review });
  if (!validReply(data, target, "dismissed", ["review"]) || data.review !== view.review) return reject();
}

export async function saveDevProfile(target: ProfileTarget, view: ProfileReview, developmentOnly: boolean) {
  if (!developmentOnly || !validReview(view, target)) return reject();
  const { operationId, action, review } = view;
  const data = await send(target, { type: "confirm", operationId, action, review, developmentOnly, confirmed: true });
  if (!validReply(data, target, "saved", ["review", "profile", "opened", "overwroteExisting"])
    || data.opened !== false || data.overwroteExisting !== false || data.review !== view.review
    || !detail(data.profile) || data.profile.action !== action || data.profile.operationId !== operationId
    || data.profile.originalOperationId !== (view.original?.operationId ?? null)
    || data.profile.entry.name !== view.entry.name || data.profile.entry.port !== view.entry.port) return reject();
  return data.profile;
}
