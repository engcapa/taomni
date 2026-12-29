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
}
interface AccountList {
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

export type MailCommand =
  | { type: "accounts" | "clear" | "check" }
  | ({ type: "review" } & LocalLookup)
  | { type: "run"; review: string; confirmed: true };

const issue = () => new Error("orch.error.personalMailUnavailable");
const localVersion = "0.1.61";
const encoder = new TextEncoder();
function line(value: unknown, bytes: number): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= bytes
    && value.trim() === value && encoder.encode(value).length <= bytes
    && !/[\p{Cc}\p{Cs}<>\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(value)
    && !value.includes("://")
    && !/\b(?:password|secret|token|api[_-]?key|authorization|cookie)\s*[:=]\s*\S/i.test(value);
}

export function validLookup({ accountRef, action, query, folder }: LocalLookup) {
  if (!uuid(accountRef) || !line(query, 256) || Array.from(query).length < 2
    || Array.from(query).length > 64 || /[%_*?\\]/.test(query)) return false;
  if (action === "contacts.search") return folder === null;
  return action === "mail.search" && line(folder, 128) && !/[*%\\]/.test(folder)
    && folder.split("/").every((s) => s !== "" && s !== "." && s !== "..");
}

async function send<T extends { context: string }>(binding: MailBinding, command: MailCommand, count: number) {
  if (!binding.generation || !uuid(binding.context)) throw issue();
  const reply = await invoke<T>("orchestration_personal_mail", { request: { ...binding, command } });
  if (!fields(reply, count) || binding.context !== reply.context) throw issue();
  return reply;
}

function live(value: number, duration: number) {
  return time(value) && value > Date.now() && value <= Date.now() + duration;
}

export async function localAccounts(binding: MailBinding) {
  const reply = await send<AccountList>(binding, { type: "accounts" }, 4);
  if (!live(reply.expiresAtMs, 180000) || reply.version !== localVersion
    || !Array.isArray(reply.accounts) || reply.accounts.length > 64
    || reply.accounts.some((a) => !fields(a, 2) || !uuid(a.accountRef) || !line(a.name, 192))
    || new Set(reply.accounts.map((a) => a.accountRef)).size !== reply.accounts.length
    || new Set(reply.accounts.map((a) => a.name.toLowerCase())).size !== reply.accounts.length) throw issue();
  return reply;
}

export async function reviewLocal(binding: MailBinding, accounts: AccountList, lookup: LocalLookup) {
  const selected = accounts.accounts.find((a) => a.accountRef === lookup.accountRef);
  if (!selected || accounts.context !== binding.context || !live(accounts.expiresAtMs, 180000)
    || !validLookup(lookup)) throw issue();
  const reply = await send<MailReview>(binding, { type: "review", ...lookup }, 9);
  if (!uuid(reply.review) || reply.name !== selected.name || reply.accountRef !== selected.accountRef
    || !live(reply.expiresAtMs, 60000) || reply.expiresAtMs > accounts.expiresAtMs
    || reply.version !== accounts.version || reply.version !== localVersion || reply.action !== lookup.action
    || reply.query !== lookup.query || reply.folder !== lookup.folder) throw issue();
  return reply;
}

export function matchesResults(reply: MailResults, plan: MailReview) {
  const contacts = plan.action === "contacts.search";
  if (!fields(reply, 5) || !uuid(plan.review) || reply.context !== plan.context || reply.review !== plan.review
    || reply.action !== plan.action || reply.expiresAtMs !== plan.expiresAtMs || !live(reply.expiresAtMs, 60000)
    || !fields(reply.page, 2) || typeof reply.page.limited !== "boolean" || !Array.isArray(reply.page.items)
    || reply.page.items.length > (contacts ? 8 : 32)) return false;
  const needle = plan.query.toLowerCase();
  const seen = new Set<string>();
  for (const row of reply.page.items) {
    if (!contacts) {
      if (!fields(row, 1) || !("subject" in row) || !line(row.subject, 512)
        || !row.subject.toLowerCase().includes(needle)) return false;
      continue;
    }
    if (!fields(row, 2) || !("email" in row) || !line(row.email, 254)
      || !/^[a-z0-9_.+-]{1,64}@[a-z0-9.-]+\.[a-z0-9-]+$/i.test(row.email)
      || (row.name !== null && !line(row.name, 192))) return false;
    const email = row.email.toLowerCase();
    if (seen.has(email) || !(email.includes(needle) || row.name?.toLowerCase().includes(needle))) return false;
    seen.add(email);
  }
  return true;
}

export async function runLocal(binding: MailBinding, plan: MailReview) {
  if (binding.context !== plan.context || !uuid(plan.review) || !live(plan.expiresAtMs, 60000)
    || !validLookup(plan) || plan.version !== localVersion) throw issue();
  const reply = await send<MailResults>(binding, { type: "run", review: plan.review, confirmed: true }, 5);
  if (!matchesResults(reply, plan)) throw issue();
  return reply;
}

export async function checkPersonal(binding: MailBinding) {
  const reply = await send<{ context: string; current: true }>(binding, { type: "check" }, 2);
  if (reply.current !== true) throw issue();
}

export async function clearPersonal(binding: MailBinding) {
  const reply = await send<{ context: string; cleared: true }>(binding, { type: "clear" }, 2);
  if (reply.cleared !== true) throw issue();
}
