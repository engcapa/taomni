import {
  personalDeadline, privatePersonalMarker, safePersonalLine, sendPersonal, supportsMail,
  type AccountList, type LocalAccount, type MailBinding,
} from "./personalMail";
import { fields, uuid } from "./workerOperation";

export interface Mailbox {
  binding: MailBinding;
  accounts: AccountList;
  account: LocalAccount;
}

export interface AttachmentChoice {
  messageRef: string;
  position: number;
  sentAtMs: number;
  attachmentCount: number;
}

export interface AttachmentOffer {
  context: string;
  action: "mail.search";
  scope: "attachmentHeaders";
  review: string;
  accountRef: string;
  folder: string;
  name: string;
  version: string;
  expiresAtMs: number;
  maxCandidates: 8;
}

export interface AttachmentList {
  context: string;
  review: string;
  scope: "attachmentHeaders";
  page: { items: AttachmentChoice[]; limited: boolean };
  expiresAtMs: number;
}

const kinds = ["pdf", "text", "png", "jpeg", "docx", "xlsx", "pptx"] as const;
type FileKind = (typeof kinds)[number];
export interface AttachmentRow {
  choice: AttachmentChoice;
  parts: { position: number; kind: FileKind; bytes: number }[];
}

interface Receipt {
  context: string;
  sourceReview: string;
  requestId: string;
  scope: "attachmentMetadata";
  items: AttachmentRow[];
  expiresAtMs: number;
}

export type AttachmentRequest =
  | { type: "review"; accountRef: string; folder: string }
  | { type: "list"; review: string; confirmed: true }
  | { type: "inspect"; decision: {
    accountRef: string; sourceReview: string; requestId: string; folder: string;
    choices: AttachmentChoice[]; confirmed: true;
  } };

const denied = () => new Error("orch.error.personalMailUnavailable");
const reviews = new WeakMap<AttachmentOffer, string>();
const inventories = new WeakMap<AttachmentList, { offer: AttachmentOffer; proof: string }>();

export function attachmentLabel(value: unknown): value is string {
  return safePersonalLine(value, 192) && !privatePersonalMarker(value)
    && /^[\p{L}\p{N} _-]+$/u.test(value) && /[\p{L}\p{N}]/u.test(value);
}

export function attachmentFolder(value: string) {
  return safePersonalLine(value, 128) && value.split("/").every(attachmentLabel);
}

function owner({ binding, account, accounts }: Mailbox) {
  const selected = accounts.accounts.filter((row) => row.accountRef === account.accountRef);
  return !!binding.generation && uuid(binding.context) && binding.context === accounts.context
    && uuid(account.accountRef) && attachmentLabel(account.name) && supportsMail(accounts.version)
    && selected.length === 1 && selected[0].name === account.name
    && personalDeadline(accounts.expiresAtMs, 180_000);
}

function original(mailbox: Mailbox, offer: AttachmentOffer, folder: string) {
  return owner(mailbox) && fields(offer, 10) && uuid(offer.review) && offer.review !== mailbox.binding.context
    && offer.context === mailbox.binding.context && offer.accountRef === mailbox.account.accountRef
    && offer.action === "mail.search" && offer.scope === "attachmentHeaders" && offer.maxCandidates === 8
    && offer.name === mailbox.account.name && offer.folder === folder && attachmentFolder(folder)
    && offer.version === mailbox.accounts.version && personalDeadline(offer.expiresAtMs, 60_000)
    && offer.expiresAtMs <= mailbox.accounts.expiresAtMs;
}

function signature(mailbox: Mailbox, offer: AttachmentOffer, list?: AttachmentList) {
  return JSON.stringify([mailbox.binding.generation, mailbox.accounts.expiresAtMs, offer, list]);
}

export async function previewAttachments(mailbox: Mailbox, folder: string) {
  if (!owner(mailbox) || !attachmentFolder(folder)) throw denied();
  const offer = await sendPersonal<AttachmentOffer>(mailbox.binding, {
    type: "attachmentInfo", request: { type: "review", accountRef: mailbox.account.accountRef, folder },
  }, 10);
  if (!original(mailbox, offer, folder)) throw denied();
  reviews.set(offer, signature(mailbox, offer));
  return offer;
}

function choices(offer: AttachmentOffer, list: AttachmentList) {
  if (!fields(list, 5) || list.review !== offer.review || list.context !== offer.context
    || offer.scope !== list.scope || offer.expiresAtMs !== list.expiresAtMs || !fields(list.page, 2)
    || typeof list.page.limited !== "boolean" || !Array.isArray(list.page.items)
    || list.page.items.length > offer.maxCandidates) return false;
  const keys = new Set([offer.context, offer.review, offer.accountRef]);
  let position = 0;
  let time = Number.MAX_SAFE_INTEGER;
  for (const row of list.page.items) {
    if (!fields(row, 4) || !uuid(row.messageRef) || keys.has(row.messageRef)
      || !Number.isInteger(row.position) || row.position <= position || row.position > 32
      || !Number.isSafeInteger(row.sentAtMs) || row.sentAtMs < 1000 || row.sentAtMs > 4_102_444_799_000
      || row.sentAtMs > time || row.sentAtMs % 1000 !== 0
      || !Number.isInteger(row.attachmentCount) || row.attachmentCount < 1 || row.attachmentCount > 8) return false;
    keys.add(row.messageRef);
    position = row.position;
    time = row.sentAtMs;
  }
  return true;
}

export async function listAttachments(mailbox: Mailbox, offer: AttachmentOffer) {
  const proof = reviews.get(offer);
  reviews.delete(offer);
  if (!original(mailbox, offer, offer.folder) || proof !== signature(mailbox, offer)) throw denied();
  const list = await sendPersonal<AttachmentList>(mailbox.binding, {
    type: "attachmentInfo", request: { type: "list", review: offer.review, confirmed: true },
  }, 5);
  if (!original(mailbox, offer, offer.folder) || proof !== signature(mailbox, offer) || !choices(offer, list)) throw denied();
  inventories.set(list, { offer, proof: signature(mailbox, offer, list) });
  return list;
}

function same(a: AttachmentChoice, b: AttachmentChoice) {
  return fields(a, 4) && a.messageRef === b.messageRef && a.position === b.position
    && a.sentAtMs === b.sentAtMs && a.attachmentCount === b.attachmentCount;
}

function validRow(row: AttachmentRow, expected: AttachmentChoice) {
  if (!fields(row, 2) || !same(row.choice, expected) || !Array.isArray(row.parts)
    || row.parts.length !== expected.attachmentCount) return false;
  return row.parts.every((part, n) => fields(part, 3) && part.position === n + 1 && kinds.includes(part.kind)
    && Number.isSafeInteger(part.bytes) && part.bytes > 0 && part.bytes <= 64 * 1024 * 1024);
}

export async function inspectAttachments(
  mailbox: Mailbox, offer: AttachmentOffer, list: AttachmentList, selected: AttachmentChoice[],
) {
  const receipt = inventories.get(list);
  inventories.delete(list);
  if (!receipt || receipt.offer !== offer || receipt.proof !== signature(mailbox, offer, list)
    || !original(mailbox, offer, offer.folder) || !choices(offer, list)
    || !selected.length || selected.length > offer.maxCandidates) throw denied();
  const ordered = list.page.items.filter((row) => selected.some((candidate) => same(candidate, row)));
  if (ordered.length !== selected.length || ordered.some((row, i) => !same(selected[i], row))) throw denied();
  const requestId = crypto.randomUUID();
  if (!uuid(requestId) || [offer.context, offer.review, offer.accountRef].includes(requestId)
    || list.page.items.some((item) => item.messageRef === requestId)) throw denied();
  const reply = await sendPersonal<Receipt>(mailbox.binding, {
    type: "attachmentInfo", request: { type: "inspect", decision: {
      accountRef: offer.accountRef, sourceReview: offer.review, folder: offer.folder,
      requestId, choices: ordered.map((row) => ({ ...row })), confirmed: true,
    } },
  }, 6);
  if (receipt.proof !== signature(mailbox, offer, list) || !original(mailbox, offer, offer.folder)
    || reply.requestId !== requestId || reply.sourceReview !== offer.review || reply.scope !== "attachmentMetadata"
    || reply.expiresAtMs !== offer.expiresAtMs || !Array.isArray(reply.items) || reply.items.length !== ordered.length
    || !reply.items.every((item, n) => validRow(item, ordered[n]))) throw denied();
  return reply.items;
}
