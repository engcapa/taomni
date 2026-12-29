import {
  localVersion, personalDeadline, safeBody, safePersonalLine, sendPersonal,
  type AccountList, type DraftInput, type MailBinding,
} from "./personalMail";
import { fields, time, uuid } from "./workerOperation";

export type PlainDraft = Extract<DraftInput, { mode: "save" }>;
export type DraftOutcome = "saved" | "matched" | "changed" | "missing";
export interface DraftOffer {
  context: string;
  review: string;
  action: "mail.draft";
  accountRef: string;
  name: string;
  version: string;
  expiresAtMs: number;
  draft: PlainDraft | { mode: "inspect"; startedAtMs: number };
}
type Receipt = Pick<DraftOffer, "context" | "review" | "action" | "accountRef" | "expiresAtMs"> & { status: DraftOutcome };
const refused = () => new Error("orch.error.personalMailUnavailable");
const bytes = new TextEncoder();

function privateMarker(value: string) {
  return /-----BEGIN [A-Z0-9 ]*(PRIVATE KEY|CERTIFICATE|PGP MESSAGE)-----/i.test(value)
    || /(?:^|[^a-z0-9])(?:gh[pousr]_|github_pat_|sk-(?:proj-|ant-)?|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}/i.test(value)
    || /\b(?:bearer|basic)\s+[a-z0-9+/_.~=-]{6,}/i.test(value)
    || /(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|authorization|cookie)["']?\s*[:=]\s*\S/i.test(value)
    || /(?:vault:|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=)/i.test(value)
    || /\beyJ[a-zA-Z0-9_-]{6,}\.[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9_-]{8,}/.test(value);
}

export function draftSubject(value: string) {
  return safePersonalLine(value, 256) && !privateMarker(value);
}

export function draftAddress(value: string) {
  if (!safePersonalLine(value, 254) || privateMarker(value) || !/^[a-z0-9_.+-]{1,64}@[a-z0-9.-]+$/i.test(value)) return false;
  const [user, host] = value.split("@");
  return !user.startsWith(".") && !user.endsWith(".") && !user.includes("..") && host.includes(".")
    && host.split(".").every((label) => label.length > 0 && label.length <= 63 && !label.startsWith("-") && !label.endsWith("-"));
}

export function draftText(value: string) {
  return safeBody(value) && !privateMarker(value) && !value.includes("\r") && bytes.encode(value).length <= 8192;
}

function selected(binding: MailBinding, accounts: AccountList, accountRef: string) {
  const account = accounts.accounts.find((row) => row.accountRef === accountRef);
  if (!account || !uuid(accountRef) || accounts.version !== localVersion || accounts.context !== binding.context
    || !personalDeadline(accounts.expiresAtMs, 180000)) throw refused();
  return account;
}

export async function draftStatus(binding: MailBinding, accounts: AccountList, accountRef: string) {
  selected(binding, accounts, accountRef);
  const output = await sendPersonal<{ context: string; accountRef: string; pending: boolean }>(
    binding, { type: "draftStatus", accountRef }, 3,
  );
  if (output.accountRef !== accountRef || typeof output.pending !== "boolean") throw refused();
  return output.pending;
}

function valid(input: DraftInput) {
  if (input.mode === "inspect") return fields(input, 1);
  return input.mode === "save" && fields(input, 4) && draftAddress(input.to) && draftSubject(input.subject)
    && draftText(input.text);
}

export async function reviewDraft(binding: MailBinding, accounts: AccountList, accountRef: string, draft: DraftInput) {
  const account = selected(binding, accounts, accountRef);
  if (!valid(draft)) throw refused();
  const reply = await sendPersonal<DraftOffer>(binding, { type: "reviewDraft", accountRef, draft }, 8);
  const data = reply.draft;
  if (!uuid(reply.review) || reply.action !== "mail.draft" || reply.version !== accounts.version
    || reply.accountRef !== accountRef || reply.name !== account.name || !personalDeadline(reply.expiresAtMs, 60000)
    || reply.expiresAtMs > accounts.expiresAtMs || !data || data.mode !== draft.mode) throw refused();
  if (data.mode === "save") {
    if (draft.mode !== "save" || !valid(data) || data.to !== draft.to || data.subject !== draft.subject || data.text !== draft.text) {
      throw refused();
    }
  } else if (!fields(data, 2) || !time(data.startedAtMs) || data.startedAtMs > Date.now()) throw refused();
  return reply;
}

export async function dismissDraft(binding: MailBinding, plan: DraftOffer) {
  if (binding.context !== plan.context || !uuid(plan.review)) throw refused();
  const result = await sendPersonal<{ context: string; review: string; dismissed: true }>(
    binding, { type: "dismissDraft", review: plan.review }, 3,
  );
  if (result.review !== plan.review || result.dismissed !== true) throw refused();
}

export async function applyDraft(binding: MailBinding, plan: DraftOffer) {
  const save = plan.draft.mode === "save";
  if (binding.context !== plan.context || !uuid(plan.review) || plan.action !== "mail.draft"
    || plan.version !== localVersion || !uuid(plan.accountRef) || !personalDeadline(plan.expiresAtMs, 60000)
    || (save ? !valid(plan.draft) : plan.draft.mode !== "inspect")) throw refused();
  const reply = await sendPersonal<Receipt>(binding, {
    type: save ? "saveDraft" : "inspectDraft", review: plan.review, confirmed: true,
  }, 6);
  if (reply.accountRef !== plan.accountRef || reply.action !== plan.action || reply.review !== plan.review
    || reply.expiresAtMs !== plan.expiresAtMs || !personalDeadline(reply.expiresAtMs, 60000)
    || (save ? reply.status !== "saved" : !["matched", "changed", "missing"].includes(reply.status))) throw refused();
  return reply.status;
}
