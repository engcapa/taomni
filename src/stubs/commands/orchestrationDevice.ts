// Browser-only personal session fixture. Never use local storage, access
// accounts, run a Mail host or send an invitation.
import type { CalendarEffect, CalendarEntry, DeviceList, DeviceOffer } from "../../lib/orchestration/deviceCalendar";
import type { DeviceEvent, DeviceRequest } from "../../lib/orchestration/personalMail";
import { sameWindow, validWindow, type AvailabilityOffer } from "../../lib/orchestration/deviceAvailability";

interface Session {
  context: string;
  accountRef: string;
  version: string;
  expiresAtMs: number;
  spent?: boolean;
}
interface Device {
  rows: DeviceEvent[];
  pending?: { operation: CalendarEffect; startedAtMs: number };
  lost?: boolean;
}
interface Choice {
  totals?: AvailabilityOffer;
  offer?: DeviceOffer;
  book?: DeviceList;
}
const devices = new WeakMap<object, Device>();
const active = new WeakMap<object, Choice>();
const denied = () => new Error("Device calendar unavailable");

function details(row: CalendarEntry): DeviceEvent {
  const { title, startMs, endMs, offsetMinutes } = row;
  return { title, startMs, endMs, offsetMinutes };
}

export function deviceFixture(owner: object, session: Session, request: DeviceRequest) {
  const device: Device = devices.get(owner) ?? { rows: [] };
  if (!devices.has(owner) && new URLSearchParams(location.search).get("devicePage") === "1") {
    const start = Math.round(Date.now() / 60000) * 60000;
    device.rows = Array.from({ length: 9 }, (_, index) => ({
      title: "Sample " + (1 + index), offsetMinutes: 345,
      startMs: start + index * 3600000, endMs: start + index * 3600000 + 1800000,
    }));
  }
  devices.set(owner, device);
  const state: Choice = active.get(session) ?? {};
  active.set(session, state);
  const { context, accountRef, version } = session;
  if ((version !== "0.1.62" && version !== "0.1.63") || session.spent || session.expiresAtMs <= Date.now()) throw denied();
  const expiresAtMs = Math.min(Date.now() + 60000, session.expiresAtMs, state.book?.expiresAtMs ?? Infinity);
  if (expiresAtMs <= Date.now()) throw denied();
  if (state.totals) {
    const plan = state.totals;
    state.totals = undefined;
    if (!("review" in request) || request.review !== plan.review || plan.expiresAtMs <= Date.now()) throw denied();
    if (request.type === "dismiss") return { context, review: plan.review, dismissed: true };
    if (request.type !== "confirmAvailability" || request.confirmed !== true || version !== "0.1.63"
      || device.pending || !sameWindow(request.window, plan.calendar.window)) throw denied();
    session.spent = true;
    session.expiresAtMs = plan.expiresAtMs;
    const window = plan.calendar.window;
    const span = window.untilMinute - window.fromMinute;
    const rows = Array.from({ length: window.days }, (_, day) => {
      const busyMinutes = Math.min(span, [90, 0, 15][day] ?? 0);
      return { dayMs: window.firstDayMs + 86400000 * day, busyMinutes, freeMinutes: span - busyMinutes };
    });
    if (new URLSearchParams(location.search).get("availability") === "drift") rows[rows.length - 1].freeMinutes++;
    return { context, accountRef, action: plan.action, review: plan.review, expiresAtMs: plan.expiresAtMs,
      mode: "availability", summary: { window, rows } };
  }
  if (request.type === "review" && request.input.mode === "availability") {
    if (request.accountRef !== accountRef || version !== "0.1.63" || device.pending || state.book || state.offer
      || !validWindow(request.input.window)) throw denied();
    state.totals = {
      context, accountRef, version, expiresAtMs, action: "calendar.list", name: "Local sample", review: crypto.randomUUID(),
      calendar: { mode: "availability", window: { ...request.input.window } },
    };
    return structuredClone(state.totals);
  }
  if (request.type === "status" && request.accountRef === accountRef && !state.offer && !state.book) {
    return { context, accountRef, pending: device.pending?.operation ?? null };
  }
  if (request.type === "review" || request.type === "reviewRemoval") {
    if (state.offer) throw denied();
    let calendar: DeviceOffer["calendar"];
    if (request.type === "reviewRemoval") {
      const source = state.book;
      if (!source || source.review !== request.sourceReview || device.pending) throw denied();
      const row = source.rows.find((r) => r.eventRef === request.eventRef);
      if (!row) throw denied();
      calendar = { mode: "remove", eventRef: row.eventRef, sourceReview: source.review, event: details(row) };
    } else {
      if (request.accountRef !== accountRef || state.book) throw denied();
      const input = request.input;
      if ((input.mode === "recover") !== !!device.pending) throw denied();
      if (input.mode === "create") {
        const { startMs, endMs, offsetMinutes, title } = input;
        calendar = { mode: "create", event: { startMs, endMs, offsetMinutes, title } };
      } else if (input.mode === "recover" && device.pending) {
        calendar = { mode: "recover", ...device.pending };
      } else if (input.mode === "list") {
        calendar = { mode: "list" };
      } else throw denied();
    }
    const action = calendar.mode === "create" ? "calendar.create"
      : calendar.mode === "remove" ? "calendar.local.remove" : "calendar.list";
    state.offer = { context, accountRef, expiresAtMs, version, action, calendar, name: "Local sample", review: crypto.randomUUID() };
    return structuredClone(state.offer);
  }
  const plan = state.offer;
  if (!plan || !("review" in request) || plan.review !== request.review || plan.expiresAtMs <= Date.now()) throw denied();
  state.offer = undefined;
  if (request.type === "dismiss") return { context, review: plan.review, dismissed: true };
  const selection = plan.calendar;
  if (request.type !== "confirm" || !request.confirmed || request.mode !== selection.mode) throw denied();
  const base = { context, accountRef, expiresAtMs: plan.expiresAtMs, action: plan.action, review: plan.review };
  if (selection.mode === "list") {
    state.book = {
      ...base, mode: "list", rows: device.rows.map((row) => ({ ...row, eventRef: crypto.randomUUID() })),
    };
    return structuredClone(state.book);
  }
  session.spent = true;
  if (selection.mode === "recover") {
    if (device.pending?.operation !== selection.operation) throw denied();
    device.pending = undefined;
    return { ...base, mode: "recover", operation: selection.operation, status: selection.operation === "create" ? "present" : "missing" };
  }
  if (selection.mode === "create") {
    if (device.rows.length >= 64) throw denied();
    device.rows.push(structuredClone(selection.event));
    device.rows.sort((a, b) => a.startMs - b.startMs);
  } else {
    const index = state.book?.rows.findIndex((item) => item.eventRef === selection.eventRef);
    if (index === undefined || index < 0) throw denied();
    device.rows.splice(index, 1);
  }
  if (!device.lost && new URLSearchParams(location.search).get("deviceLoss") === selection.mode) {
    device.lost = true;
    device.pending = { operation: selection.mode, startedAtMs: Date.now() };
    throw denied();
  }
  return { ...base, mode: selection.mode, operation: selection.mode, status: selection.mode === "create" ? "created" : "removed" };
}
