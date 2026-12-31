// A different read decision from the appointment list. Only a frozen
// window and a one-time review reference can confirm a summary.
import { dateLabel, offsetLabel, parseOffset, parseStart } from "./deviceCalendar";
import {
  availabilityVersion, personalDeadline, privatePersonalMarker, safePersonalLine, sendPersonal,
  type AccountList, type AvailabilityWindow, type LocalAccount, type MailBinding,
} from "./personalMail";
import { fields, uuid } from "./workerOperation";

const day = 86400000;
const minute = 60000;
const first = 1577836800000;
const end = 7258118400000;
const unavailable = () => new Error("orch.error.personalMailUnavailable");

export interface AvailabilityInput {
  date: string;
  offset: string;
  from: string;
  until: string;
  days: string;
}
export interface CalendarSource {
  binding: MailBinding;
  accounts: AccountList;
  account: LocalAccount;
}
interface Bound {
  context: string;
  accountRef: string;
  review: string;
  expiresAtMs: number;
  action: "calendar.list";
}
export interface AvailabilityOffer extends Bound {
  version: string;
  name: string;
  calendar: { mode: "availability"; window: AvailabilityWindow };
}
interface DeviceDay {
  dayMs: number;
  busyMinutes: number;
  freeMinutes: number;
}
export interface AvailabilityReport extends Bound {
  mode: "availability";
  summary: { window: AvailabilityWindow; rows: DeviceDay[] };
}

export function localDate(ms: number, offset: number) {
  return dateLabel(ms, offset).slice(0, 10);
}

export function newAvailability(now = Date.now()): AvailabilityInput {
  const offset = -new Date(now).getTimezoneOffset();
  return { date: localDate(now, offset), offset: offsetLabel(offset), from: "09:00", until: "17:00", days: "1" };
}

function minutes(raw: string, endPoint: boolean) {
  if (endPoint && raw === "24:00") return 1440;
  if (!/^(?:[01]\d|2[0-3]):[0-5]\d$/.test(raw)) return undefined;
  return Number(raw.slice(0, 2)) * 60 + Number(raw.slice(-2));
}

function bounded(n: number, min: number, max: number) {
  return Number.isSafeInteger(n) && n >= min && n <= max;
}

export function validWindow(w: AvailabilityWindow, now = Date.now()) {
  if (!fields(w, 5) || !bounded(w.firstDayMs, first, end - day) || !bounded(now, first, end - 1)
    || !bounded(w.days, 1, 7) || !bounded(w.offsetMinutes, -720, 840) || w.offsetMinutes % 15 !== 0
    || !bounded(w.fromMinute, 0, 1439) || !bounded(w.untilMinute, w.fromMinute + 1, 1440)) return false;
  const shift = w.offsetMinutes * minute;
  const midnight = w.firstDayMs + shift;
  const today = Math.floor((now + shift) / day);
  return midnight % day === 0 && midnight / day >= today - 30
    && midnight / day + w.days - 1 <= today + 365 && w.firstDayMs + w.days * day <= end;
}

export function parseAvailability(input: AvailabilityInput, now = Date.now()):
  { problem: keyof AvailabilityInput } | { window: AvailabilityWindow } {
  const offsetMinutes = parseOffset(input.offset);
  if (offsetMinutes === undefined) return { problem: "offset" };
  const firstDayMs = parseStart(input.date + " 00:00", offsetMinutes);
  if (firstDayMs === undefined) return { problem: "date" };
  if (!/^[1-7]$/.test(input.days)) return { problem: "days" };
  const days = Number(input.days);
  const fromMinute = minutes(input.from, false);
  if (fromMinute === undefined) return { problem: "from" };
  const untilMinute = minutes(input.until, true);
  if (untilMinute === undefined || untilMinute <= fromMinute) return { problem: "until" };
  const window = { firstDayMs, offsetMinutes, days, fromMinute, untilMinute };
  return validWindow(window, now) ? { window } : { problem: "date" };
}

function clock(minutes: number) {
  return String(Math.floor(minutes / 60)).padStart(2, "0") + ":" + String(minutes % 60).padStart(2, "0");
}

export function rangeLabels(w: AvailabilityWindow) {
  return {
    first: localDate(w.firstDayMs, w.offsetMinutes),
    last: localDate(w.firstDayMs + day * (w.days - 1), w.offsetMinutes),
    from: clock(w.fromMinute), until: clock(w.untilMinute), offset: offsetLabel(w.offsetMinutes),
  };
}

export function sameWindow(value: AvailabilityWindow, original: AvailabilityWindow) {
  return validWindow(value) && validWindow(original)
    && value.firstDayMs === original.firstDayMs && value.offsetMinutes === original.offsetMinutes
    && value.days === original.days && value.fromMinute === original.fromMinute && value.untilMinute === original.untilMinute;
}

function selected({ binding, account, accounts }: CalendarSource) {
  const name = account.name;
  if (accounts.version !== availabilityVersion || accounts.context !== binding.context || !uuid(account.accountRef)
    || !personalDeadline(accounts.expiresAtMs, 180000) || !safePersonalLine(name, 192) || privatePersonalMarker(name)
    || accounts.accounts.filter((entry) => entry.accountRef === account.accountRef).length !== 1
    || !accounts.accounts.some((entry) => entry.accountRef === account.accountRef && entry.name === name
      && entry.calendar === account.calendar)) throw unavailable();
}

function inspect(source: CalendarSource, w: AvailabilityWindow, offer: AvailabilityOffer) {
  selected(source);
  if (!fields(offer, 8) || !uuid(offer.review) || !personalDeadline(offer.expiresAtMs, 60000)
    || offer.expiresAtMs > source.accounts.expiresAtMs || offer.action !== "calendar.list"
    || offer.context !== source.binding.context || offer.name !== source.account.name
    || offer.accountRef !== source.account.accountRef || offer.version !== availabilityVersion
    || !fields(offer.calendar, 2) || offer.calendar.mode !== "availability"
    || !sameWindow(offer.calendar.window, w)) throw unavailable();
}

export async function reviewAvailability(source: CalendarSource, approved: AvailabilityWindow) {
  selected(source);
  if (!validWindow(approved)) throw unavailable();
  const window = { ...approved };
  const offer = await sendPersonal<AvailabilityOffer>(source.binding, { type: "deviceCalendar", request: {
    type: "review", accountRef: source.account.accountRef, input: { mode: "availability", window },
  } }, 8);
  inspect(source, approved, offer);
  const calendar = Object.freeze({ ...offer.calendar, window: Object.freeze({ ...approved }) });
  return Object.freeze({ ...offer, calendar });
}

export async function confirmAvailability(source: CalendarSource, approved: AvailabilityWindow, offer: AvailabilityOffer) {
  inspect(source, approved, offer);
  const reply = await sendPersonal<AvailabilityReport>(source.binding, { type: "deviceCalendar", request: {
    type: "confirmAvailability", review: offer.review, confirmed: true, window: { ...approved },
  } }, 7);
  inspect(source, approved, offer);
  if (reply.mode !== "availability" || reply.action !== offer.action || reply.review !== offer.review
    || reply.expiresAtMs !== offer.expiresAtMs || reply.accountRef !== offer.accountRef
    || !fields(reply.summary, 2) || !sameWindow(reply.summary.window, approved)) throw unavailable();
  const rows = reply.summary.rows;
  const span = approved.untilMinute - approved.fromMinute;
  if (!Array.isArray(rows) || rows.length !== approved.days) throw unavailable();
  for (let i = 0; i < approved.days; i++) {
    const row = rows[i];
    if (!fields(row, 3) || row.dayMs !== approved.firstDayMs + i * day
      || !bounded(row.freeMinutes, 0, span) || !bounded(row.busyMinutes, 0, span)
      || row.freeMinutes + row.busyMinutes !== span) throw unavailable();
  }
  return reply;
}
