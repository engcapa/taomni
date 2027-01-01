import mail from "../../../src-tauri/plugins/mail/module.json";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  confirmAvailability, localDate, newAvailability, parseAvailability, rangeLabels, reviewAvailability, sameWindow,
  validWindow, type AvailabilityOffer, type AvailabilityReport, type CalendarSource,
} from "./deviceAvailability";
import { confirmDevice, deviceStatus, dismissDevice, reviewDevice } from "./deviceCalendar";
import { availabilityVersion, type AvailabilityWindow } from "./personalMail";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const minute = 60000;
const day = 86400000;
const noon = Date.UTC(2032, 1, 29, 12);
const context = crypto.randomUUID();
const accountRef = crypto.randomUUID();
const binding = { context, generation: "original" };
const account = { accountRef, name: "Personal example", calendar: false };
const version = availabilityVersion;
const accounts = { context, version, accounts: [account], expiresAtMs: noon + 120000 };
const source: CalendarSource = { binding, account, accounts };
const window: AvailabilityWindow = {
  firstDayMs: Date.UTC(2032, 1, 29) - 345 * minute, offsetMinutes: 345, fromMinute: 480, untilMinute: 1020, days: 3,
};
const review = crypto.randomUUID();
const expiresAtMs = noon + 57000;
const plan: AvailabilityOffer = {
  context, review, action: "calendar.list", version, name: account.name, accountRef, expiresAtMs,
  calendar: { mode: "availability", window },
};
const rows = [30, 0, 540].map((busyMinutes, n) => ({
  dayMs: window.firstDayMs + n * day, busyMinutes, freeMinutes: 540 - busyMinutes,
}));
const report: AvailabilityReport = {
  context, review, action: "calendar.list", accountRef, expiresAtMs, mode: "availability", summary: { window, rows },
};
const valid = { date: "2032-02-29", offset: "+05:45", from: "08:00", until: "17:00", days: "3" };
const wire = (n: number) => invoke.mock.calls[n][1].request.command;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(noon);
  invoke.mockReset();
});
afterEach(() => { vi.useRealTimers(); });

it("relates both inclusive dates to the chosen offset without browser timezone normalization", () => {
  expect(version).toBe("0.1.63");
  expect(mail.version).toBe(version);
  expect(parseAvailability(valid)).toEqual({ window });
  expect(parseAvailability(newAvailability())).toHaveProperty("window");
  expect(rangeLabels(window)).toEqual({
    first: "2032-02-29", last: "2032-03-02", offset: "+05:45", from: "08:00", until: "17:00",
  });
  expect(localDate(noon, 840)).toBe("2032-03-01");
  expect(localDate(noon - minute, -720)).toBe("2032-02-28");
  for (const offsetMinutes of [-720, -210, 0, 345, 840]) {
    const firstDayMs = Date.UTC(2032, 1, 29) - offsetMinutes * minute;
    const w = { ...window, firstDayMs, offsetMinutes, days: 7 };
    expect(validWindow(w, firstDayMs + 31 * day - 1)).toBe(true);
    expect(validWindow(w, firstDayMs + 31 * day)).toBe(false);
    expect(validWindow(w, firstDayMs - 359 * day)).toBe(true);
    expect(validWindow(w, firstDayMs - 359 * day - 1)).toBe(false);
  }
});

it("validates real dates, minute endpoints, a strict quarter-hour offset and the full date horizon", () => {
  for (const date of ["2031-02-29", "2032-02-30", "2032-2-29", "2032-02-29 ", "2032-01-01", "2033-02-28"]) {
    expect(parseAvailability({ ...valid, date })).toEqual({ problem: "date" });
  }
  for (const offset of ["-00:00", "UTC", "+14:15", "-12:15", "-00:01", "+1:00", "05:30"]) {
    expect(parseAvailability({ ...valid, offset })).toEqual({ problem: "offset" });
  }
  for (const from of ["", "8:00", "08:60", "08:00:00", "24:00", "00:00 "]) {
    expect(parseAvailability({ ...valid, from })).toEqual({ problem: "from" });
  }
  for (const until of ["08:00", "07:59", "23:60", "24:01", "23:00:30", "00:00"]) {
    expect(parseAvailability({ ...valid, until })).toEqual({ problem: "until" });
  }
  for (const days of ["0", "8", "01", "2.0", "1 "]) {
    expect(parseAvailability({ ...valid, days })).toEqual({ problem: "days" });
  }
  expect(parseAvailability({ ...valid, from: "23:59", until: "24:00" }))
    .toEqual({ window: { ...window, fromMinute: 1439, untilMinute: 1440 } });
});

it("never grants daily minutes to earlier Mail versions or an expired or ambiguous account list", async () => {
  for (const change of [
    { version: "0.1.61" }, { version: "0.1.62" }, { version: "0.1.63-beta" }, { version: "0.1.64" },
    { context: crypto.randomUUID() }, { accounts: [] }, { accounts: [account, account] }, { expiresAtMs: noon },
    { accounts: [{ ...account, calendar: true }] }, { accounts: [{ ...account, name: "Different" }] },
  ]) {
    await expect(reviewAvailability({ ...source, accounts: { ...accounts, ...change } }, window)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("retains the ordinary device status, list and dismiss paths on the newer verified version", async () => {
  invoke.mockResolvedValueOnce({ accountRef, context, pending: null })
    .mockResolvedValueOnce({ ...plan, calendar: { mode: "list" } })
    .mockResolvedValueOnce({ context, review, action: "calendar.list", accountRef, expiresAtMs, mode: "list", rows: [] })
    .mockResolvedValueOnce({ review, dismissed: true, context });
  expect(await deviceStatus(binding, accounts, accountRef)).toBeNull();
  const approved = await reviewDevice(binding, accounts, accountRef, { mode: "list" }, null);
  await expect(confirmDevice(binding, approved)).resolves.toMatchObject({ mode: "list", rows: [] });
  await dismissDevice(binding, plan);
  expect(wire(3)).toEqual({ type: "deviceCalendar", request: { type: "dismiss", review } });
});

it("sends no title, event identifier, CalDAV setting or list request when only totals are approved", async () => {
  invoke.mockResolvedValueOnce(plan).mockResolvedValueOnce(report);
  const offered = await reviewAvailability(source, window);
  expect(Object.isFrozen(offered.calendar.window)).toBe(true);
  expect(await confirmAvailability(source, window, offered)).toEqual(report);
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(invoke.mock.calls[0]).toEqual(["orchestration_personal_mail", { request: {
    ...binding, command: { type: "deviceCalendar", request: {
      type: "review", accountRef, input: { mode: "availability", window },
    } },
  } }]);
  expect(wire(1)).toEqual({ type: "deviceCalendar", request: {
    type: "confirmAvailability", confirmed: true, review, window,
  } });
});

it("rejects expanded offers, version drift and calendar list approvals before issuing a read", async () => {
  for (const mismatch of [
    { context: crypto.randomUUID() }, { review: "approval" }, { version: "0.1.62" },
    { accountRef: crypto.randomUUID() }, { name: "other" }, { expiresAtMs: noon }, { action: "calendar.create" },
    { calendar: { mode: "list" } }, { calendar: { mode: "availability", window, title: "private" } },
    { calendar: { mode: "availability", window: { ...window, offsetMinutes: 330 } } }, { secret: true },
  ]) {
    invoke.mockResolvedValueOnce({ ...plan, ...mismatch });
    await expect(reviewAvailability(source, window)).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([, args]) => args.request.command.request.type === "review")).toBe(true);
});

it("does not let equivalent durations, another offset or hidden input fields borrow a review", async () => {
  for (const altered of [
    { days: 2 }, { days: 3.5 }, { fromMinute: 481, untilMinute: 1021 }, { offsetMinutes: 360, firstDayMs: window.firstDayMs - 15 * minute },
    { firstDayMs: window.firstDayMs + day }, { firstDayMs: window.firstDayMs - 1 },
    { untilMinute: 1441 }, { accountRef }, { count: true }, { id: "other" },
  ]) {
    const wrong = { ...window, ...altered };
    expect(sameWindow(wrong, window)).toBe(false);
    await expect(confirmAvailability(source, wrong, plan)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("rejects the entire snapshot on a malformed final day, gaps, duplicates or disclosed details", async () => {
  const last = rows[2];
  for (const corrupted of [
    [...rows, last], rows.slice(0, 2), rows.slice().reverse(), [rows[0], rows[1], rows[1]],
    ...[{ title: "private" }, { count: 1 }, { busyMinutes: 0 }, { busyMinutes: -1, freeMinutes: 541 },
      { busyMinutes: 30.5, freeMinutes: 509.5 }, { dayMs: last.dayMs + 1 }]
      .map((change) => [rows[0], rows[1], { ...last, ...change }]),
  ]) {
    invoke.mockResolvedValueOnce({ ...report, summary: { window, rows: corrupted } });
    await expect(confirmAvailability(source, window, plan)).rejects.toThrow();
  }
});

it("rejects a result with any other grant, context, window, time limit or action", async () => {
  for (const patch of [
    { mode: "list" }, { review: crypto.randomUUID() }, { accountRef: crypto.randomUUID() },
    { action: "calendar.local.remove" }, { context: crypto.randomUUID() }, { expiresAtMs: expiresAtMs + 1 },
    { summary: { rows, window: { ...window, days: 2 } } }, { summary: { rows, window, event: "private" } },
  ]) {
    invoke.mockResolvedValueOnce({ ...report, ...patch });
    await expect(confirmAvailability(source, window, plan)).rejects.toThrow();
  }
});

it("drops an otherwise valid report that crossed the consent deadline in flight", async () => {
  invoke.mockImplementationOnce(async () => {
    vi.setSystemTime(expiresAtMs);
    return report;
  });
  await expect(confirmAvailability(source, window, plan)).rejects.toThrow();
  await expect(confirmAvailability(source, window, plan)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});
