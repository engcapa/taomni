import {
  personalDeadline, privatePersonalMarker, safePersonalLine, sendPersonal, supportsMail,
  type AccountList, type LocalAccount, type MailBinding,
} from "./personalMail";
import { fields, uuid } from "./workerOperation";

export interface TextChoice {
  messageRef: string;
  subject: string;
}

export interface TextReview {
  context: string;
  action: "mail.search";
  accountRef: string;
  review: string;
  name: string;
  version: string;
  folder: string;
  scope: "recentText";
  maxCandidates: 8;
  expiresAtMs: number;
}

export interface TextList {
  context: string;
  review: string;
  scope: "recentText";
  page: { items: TextChoice[]; limited: boolean };
  expiresAtMs: number;
}

type TextMatch = { messageRef: string; matched: boolean };

interface Receipt {
  context: string;
  requestId: string;
  sourceReview: string;
  expiresAtMs: number;
  matches: TextMatch[];
}

export type TextRequest =
  | { type: "review"; accountRef: string; folder: string }
  | { type: "list"; review: string; confirmed: true }
  | { type: "find"; decision: {
    accountRef: string; sourceReview: string; requestId: string; folder: string;
    messageRefs: string[]; query: string; confirmed: true;
  } };

export interface TextSource {
  binding: MailBinding;
  accounts: AccountList;
  account: LocalAccount;
}

const denied = () => new Error("orch.error.personalMailUnavailable");

export function textFolder(folder: string) {
  return safePersonalLine(folder, 128) && !privatePersonalMarker(folder) && !/[*%\\]/.test(folder)
    && folder.split("/").every((v) => v !== "" && v !== "." && v !== "..");
}

export function textQuery(value: string) {
  return safePersonalLine(value, 256) && !privatePersonalMarker(value)
    && Array.from(value).length >= 2 && Array.from(value).length <= 64;
}

function original({ binding, account, accounts }: TextSource) {
  return accounts.context === binding.context && uuid(account.accountRef) && supportsMail(accounts.version)
    && personalDeadline(accounts.expiresAtMs, 180000) && accounts.accounts.some((row) =>
      row.accountRef === account.accountRef && row.name === account.name);
}

function reviewed(source: TextSource, offer: TextReview, folder: string) {
  return original(source) && fields(offer, 10) && uuid(offer.review) && offer.context === source.binding.context
    && offer.action === "mail.search" && offer.scope === "recentText" && offer.maxCandidates === 8
    && offer.name === source.account.name && offer.accountRef === source.account.accountRef
    && offer.version === source.accounts.version && personalDeadline(offer.expiresAtMs, 60000)
    && offer.expiresAtMs <= source.accounts.expiresAtMs && textFolder(folder) && offer.folder === folder;
}

export async function reviewText(source: TextSource, folder: string) {
  if (!original(source) || !textFolder(folder)) throw denied();
  const reply = await sendPersonal<TextReview>(source.binding, { type: "textSearch",
    request: { type: "review", accountRef: source.account.accountRef, folder } }, 10);
  if (!reviewed(source, reply, folder)) throw denied();
  return reply;
}

function inventory(offer: TextReview, list: TextList) {
  if (!fields(list, 5) || list.context !== offer.context || list.review !== offer.review || list.scope !== offer.scope
    || list.expiresAtMs !== offer.expiresAtMs || !fields(list.page, 2) || typeof list.page.limited !== "boolean"
    || !Array.isArray(list.page.items) || list.page.items.length > offer.maxCandidates) return false;
  const ids = new Set<string>();
  const subjects = new Set<string>();
  for (const row of list.page.items) {
    if (!fields(row, 2) || !uuid(row.messageRef) || ids.has(row.messageRef)
      || !safePersonalLine(row.subject, 512) || privatePersonalMarker(row.subject) || subjects.has(row.subject)) return false;
    ids.add(row.messageRef);
    subjects.add(row.subject);
  }
  return true;
}

export async function listText(source: TextSource, offer: TextReview) {
  if (!reviewed(source, offer, offer.folder)) throw denied();
  const list = await sendPersonal<TextList>(source.binding, { type: "textSearch",
    request: { type: "list", review: offer.review, confirmed: true } }, 5);
  if (!reviewed(source, offer, offer.folder) || !inventory(offer, list)) throw denied();
  return list;
}

export async function findText(
  source: TextSource, offer: TextReview, list: TextList, query: string, selected: TextChoice[],
) {
  if (!reviewed(source, offer, offer.folder) || !inventory(offer, list) || !textQuery(query)
    || !selected.length || selected.length > offer.maxCandidates) throw denied();
  const messageRefs = selected.map((item) => item.messageRef);
  const authorized = list.page.items.filter((item) => messageRefs.includes(item.messageRef));
  if (authorized.length !== selected.length || authorized.some((row, i) =>
    row.messageRef !== messageRefs[i] || row.subject !== selected[i].subject)) throw denied();
  const requestId = crypto.randomUUID();
  const reply = await sendPersonal<Receipt>(source.binding, { type: "textSearch", request: {
    type: "find", decision: {
      accountRef: offer.accountRef, sourceReview: offer.review, folder: offer.folder, requestId, messageRefs,
      query, confirmed: true,
    },
  } }, 5);
  if (!reviewed(source, offer, offer.folder) || reply.sourceReview !== offer.review || reply.requestId !== requestId
    || reply.expiresAtMs !== offer.expiresAtMs || !Array.isArray(reply.matches) || reply.matches.length !== selected.length
    || reply.matches.some((row, i) => !fields(row, 2) || row.messageRef !== messageRefs[i] || typeof row.matched !== "boolean")) {
    throw denied();
  }
  return authorized.map((item, i) => ({ subject: item.subject, matched: reply.matches[i].matched }));
}
