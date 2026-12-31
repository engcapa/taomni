import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

export type MailAction = "mail.search" | "contacts.search";
export interface MailBinding {
  generation: string;
  context: string;
}
export interface LocalAccount {
  accountRef: string;
  name: string;
  calendar: boolean;
}
export interface AccountList {
  context: string;
  accounts: LocalAccount[];
  version: string;
  expiresAtMs: number;
}
export interface LocalLookup {
  action: MailAction;
  accountRef: string;
  query: string;
  folder: string | null;
  prepareBody: boolean;
}
export interface MailReview extends LocalLookup {
  context: string;
  review: string;
  name: string;
  version: string;
  expiresAtMs: number;
}

interface LocalContact {
  email: string;
  name: string | null;
}
interface Subject {
  subject: string;
  messageRef?: string;
}
export interface MailResults {
  context: string;
  action: MailAction;
  review: string;
  page: {
    items: (LocalContact | Subject)[];
    limited: boolean;
  };
  expiresAtMs: number;
}

export type DraftInput = { mode: "save"; to: string; subject: string; text: string } | { mode: "inspect" };
export interface DeviceEvent {
  title: string;
  startMs: number;
  endMs: number;
  offsetMinutes: number;
}
export type DeviceInput = ({ mode: "create" } & DeviceEvent) | { mode: "recover" } | { mode: "list" };
export type DeviceMode = DeviceInput["mode"] | "remove";
export interface AvailabilityWindow {
  firstDayMs: number;
  days: number;
  offsetMinutes: number;
  fromMinute: number;
  untilMinute: number;
}
export type DeviceRequest =
  | { type: "status"; accountRef: string }
  | { type: "review"; accountRef: string; input: DeviceInput | { mode: "availability"; window: AvailabilityWindow } }
  | { type: "confirmAvailability"; review: string; confirmed: true; window: AvailabilityWindow }
  | { type: "reviewRemoval"; sourceReview: string; eventRef: string }
  | { type: "dismiss"; review: string }
  | { type: "confirm"; review: string; confirmed: true; mode: DeviceMode };
export type MailCommand =
  | { type: "attachmentInfo"; request: import("./mailAttachments").AttachmentRequest }
  | { type: "textSearch"; request: import("./personalTextSearch").TextRequest }
  | { type: "deviceCalendar"; request: DeviceRequest }
  | { type: "draftStatus"; accountRef: string }
  | { type: "reviewDraft"; accountRef: string; draft: DraftInput }
  | { type: "dismissDraft"; review: string }
  | { type: "saveDraft" | "inspectDraft"; review: string; confirmed: true }
  | { type: "accounts" | "clear" | "check" }
  | ({ type: "review" } & LocalLookup)
  | { type: "reviewAgenda"; accountRef: string; days: number }
  | { type: "read"; sourceReview: string; messageRef: string; confirmed: true }
  | { type: "run"; review: string; confirmed: true };

const issue = () => new Error("orch.error.personalMailUnavailable");
export const localVersion = "0.1.61";
export const deviceVersion = "0.1.62";
export const availabilityVersion = "0.1.63";
export const supportsDevice = (version?: string) => version === deviceVersion || version === availabilityVersion;
export const supportsMail = (version: string) => version === localVersion || supportsDevice(version);
const encoder = new TextEncoder();
export function safePersonalLine(value: unknown, bytes: number): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= bytes
    && value.trim() === value && encoder.encode(value).length <= bytes
    && !/[\p{Cc}\p{Cs}<>\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(value)
    && !value.includes("://")
    && !/\b(?:password|secret|token|api[_-]?key|authorization|cookie)\s*[:=]\s*\S/i.test(value);
}

export function privatePersonalMarker(value: string) {
  return /-----BEGIN [A-Z0-9 ]*(PRIVATE KEY|CERTIFICATE|PGP MESSAGE)-----/i.test(value)
    || /(?:^|[^a-z0-9])(?:gh[pousr]_|github_pat_|sk-(?:proj-|ant-)?|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}/i.test(value)
    || /\b(?:bearer|basic)\s+[a-z0-9+/_.~=-]{6,}/i.test(value)
    || /(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(value)
    || /(?:vault:|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=)/i.test(value)
    || /\beyJ[a-zA-Z0-9_-]{6,}\.[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9_-]{8,}/.test(value);
}

export function validLookup({ accountRef, action, query, folder, prepareBody }: LocalLookup) {
  if (typeof prepareBody !== "boolean" || (prepareBody && action !== "mail.search")) return false;
  if (!uuid(accountRef) || !safePersonalLine(query, 256) || Array.from(query).length < 2
    || Array.from(query).length > 64 || /[%_*?\\]/.test(query)) return false;
  if (action === "contacts.search") return folder === null;
  return action === "mail.search" && safePersonalLine(folder, 128) && !/[*%\\]/.test(folder)
    && folder.split("/").every((s) => s !== "" && s !== "." && s !== "..");
}

export async function sendPersonal<T extends { context: string }>(binding: MailBinding, command: MailCommand, count: number) {
  if (!binding.generation || !uuid(binding.context)) throw issue();
  const reply = await invoke<T>("orchestration_personal_mail", { request: { ...binding, command } });
  if (!fields(reply, count) || binding.context !== reply.context) throw issue();
  return reply;
}

export function personalDeadline(value: number, duration: number) {
  return time(value) && value > Date.now() && value <= Date.now() + duration;
}

export async function localAccounts(binding: MailBinding) {
  const reply = await sendPersonal<AccountList>(binding, { type: "accounts" }, 4);
  if (!personalDeadline(reply.expiresAtMs, 180000) || !supportsMail(reply.version)
    || !Array.isArray(reply.accounts) || reply.accounts.length > 64
    || reply.accounts.some((a) => !fields(a, 3) || typeof a.calendar !== "boolean" || !uuid(a.accountRef) || !safePersonalLine(a.name, 192))
    || new Set(reply.accounts.map((a) => a.accountRef)).size !== reply.accounts.length
    || new Set(reply.accounts.map((a) => a.name.toLowerCase())).size !== reply.accounts.length) throw issue();
  return reply;
}

export async function reviewLocal(binding: MailBinding, accounts: AccountList, lookup: LocalLookup) {
  const selected = accounts.accounts.find((a) => a.accountRef === lookup.accountRef);
  if (!selected || accounts.context !== binding.context || !personalDeadline(accounts.expiresAtMs, 180000)
    || !validLookup(lookup)) throw issue();
  const reply = await sendPersonal<MailReview>(binding, { type: "review", ...lookup }, 10);
  if (!uuid(reply.review) || reply.name !== selected.name || reply.accountRef !== selected.accountRef
    || !personalDeadline(reply.expiresAtMs, 60000) || reply.expiresAtMs > accounts.expiresAtMs
    || reply.version !== accounts.version || !supportsMail(reply.version) || reply.action !== lookup.action
    || reply.prepareBody !== lookup.prepareBody || reply.query !== lookup.query || reply.folder !== lookup.folder) throw issue();
  return reply;
}

export function matchesResults(reply: MailResults, plan: MailReview) {
  const contacts = plan.action === "contacts.search";
  if (!fields(reply, 5) || !uuid(plan.review) || reply.context !== plan.context || reply.review !== plan.review
    || reply.action !== plan.action || reply.expiresAtMs !== plan.expiresAtMs || !personalDeadline(reply.expiresAtMs, 60000)
    || !fields(reply.page, 2) || typeof reply.page.limited !== "boolean" || !Array.isArray(reply.page.items)
    || reply.page.items.length > (contacts ? 8 : 32)) return false;
  const needle = plan.query.toLowerCase();
  const seen = new Set<string>();
  for (const row of reply.page.items) {
    if (!contacts) {
      if (!(fields(row, 1) || fields(row, 2)) || !("subject" in row) || !safePersonalLine(row.subject, 512)
        || !row.subject.toLowerCase().includes(needle)) return false;
      if ("messageRef" in row) {
        if (!plan.prepareBody || !uuid(row.messageRef) || typeof row.messageRef !== "string" || seen.has(row.messageRef)
          || reply.page.items.filter((other) => !!other && typeof other === "object"
            && "subject" in other && other.subject === row.subject).length !== 1) return false;
        seen.add(row.messageRef);
      } else if (!fields(row, 1)) return false;
      continue;
    }
    if (!fields(row, 2) || !("email" in row) || !safePersonalLine(row.email, 254)
      || !/^[a-z0-9_.+-]{1,64}@[a-z0-9.-]+\.[a-z0-9-]+$/i.test(row.email)
      || (row.name !== null && !safePersonalLine(row.name, 192))) return false;
    const email = row.email.toLowerCase();
    if (seen.has(email) || !(email.includes(needle) || row.name?.toLowerCase().includes(needle))) return false;
    seen.add(email);
  }
  return true;
}

export async function runLocal(binding: MailBinding, plan: MailReview) {
  if (binding.context !== plan.context || !uuid(plan.review) || !personalDeadline(plan.expiresAtMs, 60000)
    || !validLookup(plan) || !supportsMail(plan.version)) throw issue();
  const reply = await sendPersonal<MailResults>(binding, { type: "run", review: plan.review, confirmed: true }, 5);
  if (!matchesResults(reply, plan)) throw issue();
  return reply;
}

export async function checkPersonal(binding: MailBinding) {
  const reply = await sendPersonal<{ context: string; current: true }>(binding, { type: "check" }, 2);
  if (reply.current !== true) throw issue();
}

export async function clearPersonal(binding: MailBinding) {
  const reply = await sendPersonal<{ context: string; cleared: true }>(binding, { type: "clear" }, 2);
  if (reply.cleared !== true) throw issue();
}

export interface MessageChoice {
  messageRef: string;
  subject: string;
}
export interface LocalBody extends MessageChoice {
  context: string;
  sourceReview: string;
  text: string;
  expiresAtMs: number;
}

export function availableMessages(results: MailResults) {
  return results.page.items.filter((row): row is MessageChoice =>
    "subject" in row && "messageRef" in row && uuid(row.messageRef));
}

export function safeBody(text: string) {
  return typeof text === "string" && text.trim().length > 0 && text.length <= 16384
    && encoder.encode(text).length <= 16384 && !text.includes("://")
    && !/[\p{Cc}\p{Cs}<>\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(text.replace(/[\n\r\t]/g, ""))
    && !/\b(?:password|secret|token|api[_-]?key|authorization|cookie)\s*[:=]\s*\S/i.test(text);
}

export async function readLocalMessage(binding: MailBinding, review: MailReview, results: MailResults, messageRef: string) {
  if (binding.context !== review.context || review.action !== "mail.search" || !review.prepareBody
    || !validLookup(review) || !matchesResults(results, review) || !supportsMail(review.version)) throw issue();
  const message = availableMessages(results).find((row) => row.messageRef === messageRef);
  if (!message) throw issue();
  const body = await sendPersonal<LocalBody>(binding, {
    type: "read", sourceReview: review.review, messageRef, confirmed: true,
  }, 6);
  if (body.sourceReview !== review.review || body.messageRef !== messageRef || body.subject !== message.subject
    || !safeBody(body.text) || body.expiresAtMs !== results.expiresAtMs || !personalDeadline(body.expiresAtMs, 60000)) throw issue();
  return body;
}
