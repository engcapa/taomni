import { fields, time, uuid } from "./workerOperation";
import {
  localVersion, personalDeadline, safePersonalLine, sendPersonal,
  type AccountList, type MailBinding,
} from "./personalMail";

export const agendaDays = [1, 3, 7] as const;
export type AgendaDays = typeof agendaDays[number];
const day = 86400000;
interface Range {
  days: AgendaDays;
  fromMs: number;
  untilMs: number;
}
interface Selection {
  context: string;
  review: string;
  expiresAtMs: number;
  action: "calendar.list";
}
export interface AgendaReview extends Selection {
  accountRef: string;
  name: string;
  version: string;
  range: Range;
}
export interface AgendaPage {
  lastSyncMs: number;
  range: Range;
  limited: boolean;
  items: Array<{ title: string; startMs: number }>;
}
interface Receipt extends Selection {
  page: AgendaPage;
}

function invalid() {
  return new Error("orch.error.personalMailUnavailable");
}

function bounded(range: Range, days: AgendaDays) {
  return fields(range, 3) && range.days === days && agendaDays.includes(days)
    && time(range.fromMs) && range.fromMs % 1000 === 0 && time(range.untilMs)
    && range.fromMs <= Date.now() && Date.now() - range.fromMs <= 61000
    && range.untilMs === range.fromMs + days * day;
}

export async function reviewAgenda(binding: MailBinding, accounts: AccountList, accountRef: string, days: AgendaDays) {
  const account = accounts.accounts.find((a) => a.accountRef === accountRef);
  if (!account?.calendar || !uuid(accountRef) || accounts.context !== binding.context
    || !personalDeadline(accounts.expiresAtMs, 180000) || !agendaDays.includes(days)) throw invalid();
  const plan = await sendPersonal<AgendaReview>(binding, { type: "reviewAgenda", accountRef, days }, 8);
  if (plan.action !== "calendar.list" || !uuid(plan.review) || plan.name !== account.name
    || plan.version !== localVersion || plan.version !== accounts.version || plan.accountRef !== accountRef
    || !personalDeadline(plan.expiresAtMs, 60000) || plan.expiresAtMs > accounts.expiresAtMs
    || !bounded(plan.range, days)) throw invalid();
  return plan;
}

export function matchesAgenda(page: AgendaPage, range: Range) {
  if (!fields(page, 4) || !bounded(page.range, range.days)
    || page.range.fromMs !== range.fromMs || page.range.untilMs !== range.untilMs
    || !time(page.lastSyncMs) || page.lastSyncMs % 1000 !== 0 || page.lastSyncMs > Date.now()
    || page.lastSyncMs < range.fromMs - 60 * day || typeof page.limited !== "boolean"
    || !Array.isArray(page.items) || page.items.length > 32) return false;
  let previous = range.fromMs;
  for (const item of page.items) {
    if (!fields(item, 2) || !safePersonalLine(item.title, 512) || !time(item.startMs) || item.startMs % 1000 !== 0
      || item.startMs < previous || item.startMs >= range.untilMs) return false;
    previous = item.startMs;
  }
  return true;
}

export async function runAgenda(binding: MailBinding, plan: AgendaReview) {
  if (plan.context !== binding.context || !uuid(plan.review) || plan.version !== localVersion
    || plan.action !== "calendar.list" || !personalDeadline(plan.expiresAtMs, 60000)
    || !bounded(plan.range, plan.range.days)) throw invalid();
  const result = await sendPersonal<Receipt>(binding, { type: "run", review: plan.review, confirmed: true }, 5);
  if (result.action !== "calendar.list" || result.review !== plan.review
    || result.expiresAtMs !== plan.expiresAtMs || !personalDeadline(result.expiresAtMs, 60000)
    || !matchesAgenda(result.page, plan.range)) throw invalid();
  return result.page;
}
