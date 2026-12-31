import { beforeEach, expect, it, vi } from "vitest";
import {
  confirmDevice, deviceStatus, eventRange, inCreationWindow, newDeviceTime, parseOffset, parseStart,
  reviewDevice, reviewDeviceRemoval, validBook, validDeviceEvent, type DeviceList, type DeviceOffer,
} from "./deviceCalendar";
import { deviceVersion, supportsMail, type AccountList } from "./personalMail";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { context: crypto.randomUUID(), generation: "original" };
const accountRef = crypto.randomUUID();
const review = crypto.randomUUID();
const name = "Local mailbox";
const now = Date.now();
const startMs = Math.ceil(now / 60000) * 60000 + 3600000;
const item = { title: "Follow up", startMs, endMs: startMs + 1800000, offsetMinutes: 345 };
const eventRef = crypto.randomUUID();
const context = binding.context;
const version = deviceVersion;
const expiresAtMs = now + 55000;
const list: AccountList = { context, accounts: [{ name, accountRef, calendar: false }], version, expiresAtMs: now + 120000 };
const plan: DeviceOffer = { context, accountRef, name, version, review, expiresAtMs, action: "calendar.create",
  calendar: { mode: "create", event: item } };
const book: DeviceList = { context, accountRef, review, expiresAtMs, action: "calendar.list", mode: "list",
  rows: [{ ...item, eventRef }] };

beforeEach(() => { invoke.mockReset(); });

it("accepts only exact old and new Mail versions and never infers the device calendar from CalDAV", async () => {
  expect(supportsMail("0.1.61")).toBe(true);
  expect(supportsMail("0.1.62")).toBe(true);
  expect(supportsMail("0.1.63")).toBe(true);
  for (const v of ["0.1.60", "0.1.62-rc", "0.1.63-rc", "0.1.64", "0.1.620"]) expect(supportsMail(v)).toBe(false);
  await expect(deviceStatus(binding, { ...list, version: "0.1.61" }, accountRef)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce({ context, accountRef, pending: null });
  expect(await deviceStatus(binding, list, accountRef)).toBeNull();
  invoke.mockResolvedValueOnce({ context, accountRef, pending: false });
  await expect(deviceStatus(binding, list, accountRef)).rejects.toThrow();
});

it("uses explicit UTC offsets across midnight and rejects ambiguity, invalid dates and malformed durations", () => {
  expect(parseOffset("+05:45")).toBe(345);
  expect(parseOffset("-12:00")).toBe(-720);
  expect(parseOffset("+14:00")).toBe(840);
  for (const s of ["Z", "UTC", "-00:00", "+14:15", "-12:15", "+0:00", "+09:06", "+01:60"]) {
    expect(parseOffset(s)).toBeUndefined();
  }
  for (const s of ["2029-02-29 13:00", "2030-02-30 12:00", "2029-07-01 24:00", "2029-07-01T12:30Z", "2029-07-01"]) {
    expect(parseStart(s, 0)).toBeUndefined();
  }
  const first = parseStart("2032-02-29 23:45", 345)!;
  expect(first).toBe(Date.UTC(2032, 1, 29, 18, 0));
  expect(eventRange({ ...item, startMs: first, endMs: first + 1800000 })).toBe("2032-02-29 23:45 – 2032-03-01 00:15 UTC+05:45");
  const defaults = newDeviceTime();
  expect(inCreationWindow(parseStart(defaults.date, parseOffset(defaults.offset)!)!)).toBe(true);
  expect(inCreationWindow(now + 60000, now)).toBe(true);
  expect(inCreationWindow(now + 59999, now)).toBe(false);
  expect(inCreationWindow(now + 366 * 86400000, now)).toBe(false);
  for (let marker = 0x2028; marker <= 0x202e; marker++) {
    expect(validDeviceEvent({ ...item, title: "check" + String.fromCodePoint(marker) + "in" })).toBe(false);
  }
  for (const bad of [{ title: "token=data" }, { title: "ghp_abcdefghijklm" }, { title: " leading" }, { endMs: item.endMs + 1 }, { offsetMinutes: -730 }]) {
    expect(validDeviceEvent({ ...item, ...bad })).toBe(false);
  }
});

it("refuses an expanded or mismatched review before allowing confirmation", async () => {
  const input = { mode: "create" as const, ...item };
  for (const wrong of [
    { version: "0.1.61" }, { version: "0.1.63" }, { accountRef: crypto.randomUUID() }, { context: crypto.randomUUID() },
    { action: "calendar.list" }, { name: "Other" }, { expiresAtMs: now - 1000 }, { extra: true },
    { calendar: { mode: "create", event: { ...item, offsetMinutes: 330 } } },
    { calendar: { mode: "create", event: { ...item, startMs: item.startMs - 900000 } } },
    { calendar: { mode: "create", event: { ...item, attendees: [] } } },
    { calendar: { mode: "list" } },
  ]) {
    invoke.mockResolvedValueOnce({ ...plan, ...wrong });
    await expect(reviewDevice(binding, list, accountRef, input, null)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(plan);
  expect(await reviewDevice(binding, list, accountRef, input, null)).toEqual(plan);
  await expect(reviewDevice(binding, list, accountRef, input, "create")).rejects.toThrow();
  expect(invoke.mock.calls.every(([, args]) => args.request.command.request.type === "review")).toBe(true);
});

it("accepts only bounded rows with new references, then binds removal to one approved row and its original reader", async () => {
  const other = { ...book.rows[0], eventRef: crypto.randomUUID() };
  const earlier = { ...other, title: "Prior", startMs: startMs - 60000, endMs: item.endMs - 60000 };
  expect(validBook(book, binding)).toBe(true);
  for (const rows of [[book.rows[0], other], [book.rows[0], earlier], [book.rows[0], { ...other, eventRef }],
    [{ ...other, id: "actual-id" }], [{ ...other, title: "https://invalid" }], Array(65).fill(other)]) {
    expect(validBook({ ...book, rows }, binding)).toBe(false);
  }
  await expect(reviewDeviceRemoval(binding, list, accountRef, book, crypto.randomUUID())).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const remove = { ...plan, action: "calendar.local.remove", review: crypto.randomUUID(),
    calendar: { mode: "remove", event: item, sourceReview: review, eventRef } };
  for (const wrong of [{ eventRef: other.eventRef }, { sourceReview: crypto.randomUUID() }, { event: { ...item, title: "Other" } }]) {
    invoke.mockResolvedValueOnce({ ...remove, calendar: { ...remove.calendar, ...wrong } });
    await expect(reviewDeviceRemoval(binding, list, accountRef, book, eventRef)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(remove);
  expect(await reviewDeviceRemoval(binding, list, accountRef, book, eventRef)).toEqual(remove);
  expect(invoke.mock.calls.at(-1)?.[1].request.command.request).toEqual({ type: "reviewRemoval", sourceReview: review, eventRef });
});

it("does not interpret malformed, stale or cross-operation receipts as successful writes", async () => {
  const receipt = { review, context, accountRef, expiresAtMs, mode: "create", action: "calendar.create",
    operation: "create", status: "created" };
  for (const wrong of [{ mode: "remove" }, { status: "removed" }, { operation: "remove" },
    { extra: true }, { accountRef: eventRef }, { expiresAtMs: now - 1 }, { review: eventRef }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...wrong });
    await expect(confirmDevice(binding, plan)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(receipt);
  expect(await confirmDevice(binding, plan)).toEqual(receipt);
  expect(invoke.mock.calls.at(-1)?.[1].request.command.request).toEqual({ type: "confirm", review, mode: "create", confirmed: true });
  const recovery: DeviceOffer = { ...plan, action: "calendar.list", calendar: { mode: "recover", operation: "remove", startedAtMs: now } };
  invoke.mockResolvedValueOnce({ ...receipt, action: recovery.action, mode: "recover", status: "missing" });
  await expect(confirmDevice(binding, recovery)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...receipt, action: recovery.action, mode: "recover", operation: "remove", status: "missing" });
  expect(await confirmDevice(binding, recovery)).toMatchObject({ status: "missing", operation: "remove" });
});
