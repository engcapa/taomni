// This protocol has no live calendar, invitation or notification fields.
// Only ephemeral selection references cross the UI boundary.
import {
  supportsDevice, personalDeadline, privatePersonalMarker, safePersonalLine, sendPersonal,
  type AccountList, type DeviceEvent, type DeviceInput, type DeviceMode, type DeviceRequest, type MailBinding,
} from "./personalMail";
import { fields, time, uuid } from "./workerOperation";

export type CalendarEffect = "create" | "remove";
export type CalendarStatus = "created" | "removed" | "present" | "missing" | "changed";
export type CalendarEntry = DeviceEvent & { eventRef: string };
interface Binding {
  context: string;
  accountRef: string;
  review: string;
  action: string;
  expiresAtMs: number;
}
export interface DeviceList extends Binding {
  mode: "list";
  rows: CalendarEntry[];
}
interface Report extends Binding {
  status: CalendarStatus;
  operation: CalendarEffect;
  mode: Exclude<DeviceMode, "list">;
}
type Decision =
  | { mode: "list" }
  | { mode: "create"; event: DeviceEvent }
  | { mode: "remove"; sourceReview: string; eventRef: string; event: DeviceEvent }
  | { mode: "recover"; operation: CalendarEffect; startedAtMs: number };
export interface DeviceOffer extends Binding {
  name: string;
  version: string;
  calendar: Decision;
}
export const durations = [15, 30, 45, 60, 90, 120];
const minute = 60000;
const failed = () => new Error("orch.error.personalMailUnavailable");
const validEffect = (value: unknown) => value === "create" || value === "remove";
function action(mode: DeviceMode) {
  return mode === "create" ? "calendar.create" : mode === "remove" ? "calendar.local.remove" : "calendar.list";
}

export function deviceTitle(value: string) {
  return safePersonalLine(value, 192) && !privatePersonalMarker(value);
}

export function validDeviceEvent(event: DeviceEvent) {
  return !!event && deviceTitle(event.title) && time(event.startMs) && time(event.endMs)
    && event.startMs >= 1577836800000 && event.startMs < 7258118400000
    && event.startMs % minute === 0 && durations.includes((event.endMs - event.startMs) / minute)
    && Number.isSafeInteger(event.offsetMinutes) && event.offsetMinutes % 15 === 0
    && event.offsetMinutes >= -720 && event.offsetMinutes <= 840;
}

export function inCreationWindow(startMs: number, now = Date.now()) {
  return startMs - now >= minute && startMs - now <= 365 * 86400000;
}

function same(left: DeviceEvent, right: DeviceEvent) {
  return fields(left, 4) && validDeviceEvent(left) && left.title === right.title
    && left.startMs === right.startMs && left.endMs === right.endMs && left.offsetMinutes === right.offsetMinutes;
}

function padded(value: number) {
  return String(value).padStart(2, "0");
}

export function offsetLabel(offset: number) {
  const amount = Math.abs(offset);
  return (offset < 0 ? "-" : "+") + padded(Math.floor(amount / 60)) + ":" + padded(amount % 60);
}

export function dateLabel(ms: number, offset: number) {
  // Fixed numeric offset. Never resolve an ambiguous wall clock through
  // the browser's current time zone or normalize a non-existent date.
  return new Date(ms + offset * minute).toISOString().slice(0, 16).replace("T", " ");
}

export function eventRange(event: DeviceEvent) {
  const offset = event.offsetMinutes;
  return dateLabel(event.startMs, offset) + " – " + dateLabel(event.endMs, offset) + " UTC" + offsetLabel(offset);
}

export function newDeviceTime(now = Date.now()) {
  const start = Math.ceil((now + 2 * 3600000) / (15 * minute)) * 15 * minute;
  const offset = -new Date(start).getTimezoneOffset();
  return { date: dateLabel(start, offset), offset: offsetLabel(offset), duration: 30 };
}

export function parseOffset(raw: string) {
  if (!/^[+-]\d\d:[0-5]\d$/.test(raw) || raw === "-00:00") return undefined;
  const total = Number(raw.slice(1, 3)) * 60 + Number(raw.slice(4, 6));
  const offset = raw[0] === "-" ? -total : total;
  return offset >= -720 && offset <= 840 && offset % 15 === 0 ? offset : undefined;
}

export function parseStart(date: string, offset: number) {
  if (!/^\d{4}-\d\d-\d\d \d\d:\d\d$/.test(date)) return undefined;
  const ms = Date.parse(date.replace(" ", "T") + ":00Z") - offset * minute;
  return time(ms) && dateLabel(ms, offset) === date ? ms : undefined;
}

function send<T extends { context: string }>(binding: MailBinding, request: DeviceRequest, count: number) {
  return sendPersonal<T>(binding, { type: "deviceCalendar", request }, count);
}

function account(binding: MailBinding, list: AccountList, key: string) {
  const result = list.accounts.find((item) => item.accountRef === key);
  if (!result || !supportsDevice(list.version) || !uuid(key) || !safePersonalLine(result.name, 192)
    || list.context !== binding.context || !personalDeadline(list.expiresAtMs, 180000)) throw failed();
  return result;
}

export async function deviceStatus(binding: MailBinding, accounts: AccountList, accountRef: string) {
  account(binding, accounts, accountRef);
  const reply = await send<{ context: string; accountRef: string; pending: CalendarEffect | null }>(
    binding, { type: "status", accountRef }, 3,
  );
  if (reply.accountRef !== accountRef || (reply.pending !== null && !validEffect(reply.pending))) throw failed();
  return reply.pending;
}

function validOffer(plan: DeviceOffer, context: string) {
  if (!fields(plan, 8) || plan.context !== context || !uuid(plan.review) || !uuid(plan.accountRef)
    || !supportsDevice(plan.version) || !personalDeadline(plan.expiresAtMs, 60000)
    || !safePersonalLine(plan.name, 192) || !plan.calendar || plan.action !== action(plan.calendar.mode)) return false;
  const details = plan.calendar;
  switch (details.mode) {
    case "list": return fields(details, 1);
    case "create": return fields(details, 2) && fields(details.event, 4)
      && validDeviceEvent(details.event) && inCreationWindow(details.event.startMs);
    case "remove": return fields(details, 4) && uuid(details.eventRef) && uuid(details.sourceReview)
      && fields(details.event, 4) && validDeviceEvent(details.event);
    case "recover": return fields(details, 3) && time(details.startedAtMs) && details.startedAtMs <= Date.now()
      && validEffect(details.operation);
    default: return false;
  }
}

function checkOffer(plan: DeviceOffer, binding: MailBinding, accounts: AccountList, accountRef: string) {
  const target = account(binding, accounts, accountRef);
  if (!validOffer(plan, binding.context) || plan.name !== target.name || plan.version !== accounts.version
    || plan.accountRef !== accountRef || plan.expiresAtMs > accounts.expiresAtMs) throw failed();
}

export async function reviewDevice(
  binding: MailBinding, accounts: AccountList, accountRef: string, input: DeviceInput, pending: CalendarEffect | null,
) {
  account(binding, accounts, accountRef);
  if ((input.mode === "recover") !== !!pending || (input.mode === "create"
    ? !fields(input, 5) || !validDeviceEvent(input) || !inCreationWindow(input.startMs)
    : !fields(input, 1) || !["list", "recover"].includes(input.mode))) throw failed();
  const plan = await send<DeviceOffer>(binding, { type: "review", accountRef, input }, 8);
  checkOffer(plan, binding, accounts, accountRef);
  const details = plan.calendar;
  if (details.mode !== input.mode
    || (details.mode === "create" && (input.mode !== "create" || !same(details.event, input)))
    || (details.mode === "recover" && details.operation !== pending)) throw failed();
  return plan;
}

export function validBook(book: DeviceList, binding: MailBinding) {
  if (!fields(book, 7) || book.context !== binding.context || !uuid(book.review) || !uuid(book.accountRef)
    || book.action !== action("list") || book.mode !== "list" || !personalDeadline(book.expiresAtMs, 60000)
    || !Array.isArray(book.rows) || book.rows.length > 64) return false;
  const ids = new Set<string>();
  const contents = new Set<string>();
  for (const [index, row] of book.rows.entries()) {
    if (!fields(row, 5) || !validDeviceEvent(row) || !uuid(row.eventRef) || ids.has(row.eventRef)
      || (index > 0 && book.rows[index - 1].startMs > row.startMs)) return false;
    const key = JSON.stringify([row.startMs, row.endMs, row.title]);
    if (contents.has(key)) return false;
    contents.add(key);
    ids.add(row.eventRef);
  }
  return true;
}

export async function reviewDeviceRemoval(
  binding: MailBinding, accounts: AccountList, accountRef: string, book: DeviceList, eventRef: string,
) {
  account(binding, accounts, accountRef);
  if (!validBook(book, binding) || book.accountRef !== accountRef || book.expiresAtMs > accounts.expiresAtMs) throw failed();
  const original = book.rows.find((item) => item.eventRef === eventRef);
  if (!original) throw failed();
  const plan = await send<DeviceOffer>(binding, { type: "reviewRemoval", sourceReview: book.review, eventRef }, 8);
  checkOffer(plan, binding, accounts, accountRef);
  const details = plan.calendar;
  if (details.mode !== "remove" || plan.expiresAtMs > book.expiresAtMs || plan.review === book.review
    || details.sourceReview !== book.review || details.eventRef !== eventRef || !same(details.event, original)) throw failed();
  return plan;
}

export async function dismissDevice(binding: MailBinding, plan: Pick<DeviceOffer, "context" | "review">) {
  if (binding.context !== plan.context || !uuid(plan.review)) throw failed();
  const reply = await send<{ context: string; review: string; dismissed: boolean }>(
    binding, { type: "dismiss", review: plan.review }, 3,
  );
  if (reply.review !== plan.review || reply.dismissed !== true) throw failed();
}

export async function confirmDevice(binding: MailBinding, plan: DeviceOffer) {
  if (!validOffer(plan, binding.context)) throw failed();
  const details = plan.calendar;
  const mode = details.mode;
  const reply = await send<DeviceList | Report>(
    binding, { type: "confirm", review: plan.review, mode, confirmed: true }, mode === "list" ? 7 : 8,
  );
  if (reply.mode !== mode || reply.review !== plan.review || reply.action !== plan.action
    || reply.expiresAtMs !== plan.expiresAtMs || reply.accountRef !== plan.accountRef
    || !personalDeadline(reply.expiresAtMs, 60000)) throw failed();
  if (reply.mode === "list") {
    if (!validBook(reply, binding)) throw failed();
    return reply;
  }
  if (details.mode === "list" || reply.operation !== (details.mode === "recover" ? details.operation : details.mode)
    || (reply.mode === "create" && reply.status !== "created")
    || (reply.mode === "remove" && reply.status !== "removed")
    || (reply.mode === "recover" && !["present", "missing", "changed"].includes(reply.status))) throw failed();
  return reply;
}
