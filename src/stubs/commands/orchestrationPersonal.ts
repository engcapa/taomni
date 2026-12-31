import { textExample, type TextExample } from "./orchestrationPersonalText";
import { attachmentExample, type AttachmentSample } from "./orchestrationAttachments";
import { deviceFixture } from "./orchestrationDevice";
import { draftFixture } from "./orchestrationDraft";
import type { DraftOffer } from "../../lib/orchestration/personalDraft";
import type { AgendaDays, AgendaReview } from "../../lib/orchestration/personalAgenda";
import type { MailBinding, MailCommand, MailReview } from "../../lib/orchestration/personalMail";

interface Fixture {
  version: string;
  device?: boolean;
  text?: TextExample;
  attachments?: AttachmentSample;
  context: string;
  accountRef: string;
  expiresAtMs: number;
  review?: MailReview;
  agenda?: AgendaReview;
  draft?: DraftOffer;
  spent?: boolean;
  selected?: string;
}

const sessions = new WeakMap<object, Fixture>();

export function personalFixture(args: Record<string, unknown>, owner: { generation: string }) {
  const { context, generation, command } = args.request as MailBinding & { command: MailCommand };
  if (generation !== owner.generation || new URLSearchParams(location.search).get("fleetFixture") !== "personal-mail") {
    throw new Error("Unavailable");
  }
  const name = "Local sample";
  const local = new URLSearchParams(location.search).get("deviceCalendar") === "1";
  const sample = new URLSearchParams(location.search).get("availability");
  const version = local ? (sample ? "0.1.63" : "0.1.62") : "0.1.61";
  const current = sessions.get(owner);
  if (command.type === "clear") {
    if (current?.context === context) sessions.delete(owner);
    return { context, cleared: true };
  }
  if (command.type === "accounts") {
    const accountRef = crypto.randomUUID();
    const expiresAtMs = Date.now() + 180000;
    sessions.set(owner, { context, accountRef, expiresAtMs, version });
    return { context, version, accounts: [{ name, accountRef, calendar: !local }], expiresAtMs };
  }
  if (!current || context !== current.context || current.expiresAtMs <= Date.now()) throw new Error("Expired");
  if (command.type === "check") {
    if (current.device && current.spent && sample === "lost") throw new Error("Unavailable");
    if (current.attachments && (current.attachments.offer.expiresAtMs <= Date.now()
      || (current.attachments.used && new URLSearchParams(location.search).get("attachmentInfo") === "lost"))) {
      throw new Error("Unavailable");
    }
    return { context, current: true };
  }
  if (command.type === "attachmentInfo") {
    if (current.device || current.draft || current.review || current.agenda || current.text) throw new Error("Unavailable");
    return attachmentExample(current, name, command.request);
  }
  if (current.attachments) throw new Error("Unavailable");
  if (command.type === "textSearch" && !current.device && !current.draft && !current.review && !current.agenda) {
    return textExample(current, name, command.request);
  }
  if (current.text) throw new Error("Read-only text sample");
  if (command.type === "deviceCalendar" && local && current.version === version
    && !current.draft && !current.review && !current.agenda && !current.spent) {
    current.device = true;
    return deviceFixture(owner, current, command.request);
  }
  if (current.device) throw new Error("Unavailable");
  if ((current.draft || command.type === "draftStatus" || command.type === "reviewDraft") && !current.review && !current.agenda) {
    return draftFixture(owner, current, command);
  }
  if (command.type === "reviewAgenda" && !local && !current.review && !current.agenda && command.accountRef === current.accountRef) {
    if (![1, 3, 7].includes(command.days)) throw new Error("Unavailable");
    const fromMs = Math.floor(Date.now() / 1000) * 1000;
    current.expiresAtMs = Math.min(current.expiresAtMs, Date.now() + 60000);
    current.agenda = { context, review: crypto.randomUUID(), name, version, action: "calendar.list",
      accountRef: command.accountRef, expiresAtMs: current.expiresAtMs, range: {
        days: command.days as AgendaDays, fromMs, untilMs: fromMs + command.days * 86400000,
      } };
    return current.agenda;
  }
  if (command.type === "run" && current.agenda && !current.spent && command.confirmed && command.review === current.agenda.review) {
    current.spent = true;
    const { range, action, review, expiresAtMs } = current.agenda;
    return { context, action, review, expiresAtMs, page: {
      range, limited: true, lastSyncMs: range.fromMs - 1800000,
      items: [{ title: "Sample event", startMs: range.fromMs + 3600000 }],
    } };
  }
  if (command.type === "review" && !current.agenda && !current.review && command.accountRef === current.accountRef) {
    const { accountRef, action, query, folder, prepareBody } = command;
    if (folder && folder !== "INBOX") throw new Error("Unavailable");
    current.expiresAtMs = Math.min(current.expiresAtMs, Date.now() + 60000);
    current.review = { context, review: crypto.randomUUID(), version, name, accountRef, action, query, folder, prepareBody,
      expiresAtMs: current.expiresAtMs };
    return current.review;
  }
  if (command.type === "run" && current.review && command.confirmed && command.review === current.review.review && !current.spent) {
    current.spent = true;
    const { action, review, query, expiresAtMs } = current.review;
    const sample = action === "contacts.search"
      ? { name: "River Sample", email: "river@example.org" }
      : { subject: "River research notes" };
    const items = Object.values(sample).some((s) => s?.toLowerCase().includes(query.toLowerCase())) ? [sample] : [];
    if (current.review.prepareBody && items.length && action === "mail.search") {
      current.selected = crypto.randomUUID();
      Object.assign(items[0], { messageRef: current.selected });
    }
    return { context, action, review, page: { items, limited: action === "mail.search" }, expiresAtMs };
  }
  if (command.type === "read" && current.review?.prepareBody && current.spent && command.confirmed
    && command.sourceReview === current.review.review && command.messageRef === current.selected && current.selected) {
    const messageRef = current.selected;
    current.selected = undefined;
    return { context, sourceReview: command.sourceReview, messageRef, expiresAtMs: current.expiresAtMs,
      subject: "River research notes", text: "The team will meet at the river station." };
  }
  throw new Error("Unavailable");
}
