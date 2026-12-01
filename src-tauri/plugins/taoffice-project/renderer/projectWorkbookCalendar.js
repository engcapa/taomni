import { calendarDay, DAY } from "./scheduleTime.js";
import { columnName } from "./projectWorkbookFile.js";

export const EXCEL_EPOCH = 25_569 * DAY;
export const workbookDate = (time) => (time + EXCEL_EPOCH) / DAY;
export const projectDate = (serial) => Math.round(serial * DAY) - EXCEL_EPOCH;
const MILLIS_PER_HOUR = DAY / 24;
const CALENDAR_PADDING = 366;
const MAX_INTERVALS = 150_000;

export function workbookCalendars(model) {
  const dates = [model.start, model.finish, ...model.tasks.flatMap((task) => [
    task.start, task.finish, task.constraintDate,
  ])].filter(Number.isFinite);
  const first = Math.max(-EXCEL_EPOCH + 61 * DAY, calendarDay(Math.min(...dates)) - CALENDAR_PADDING * DAY);
  const last = Math.min(Date.UTC(9999, 11, 31), calendarDay(Math.max(...dates)) + (CALENDAR_PADDING + 1) * DAY);
  const calendars = new Map();
  const rows = [["Calendar", "Work starts (ms)", "Work ends (ms)", "Cumulative start (ms)"]];
  for (const task of model.tasks) {
    if (task.summary || !task.calendar || calendars.has(task.calendar)) continue;
    const identifier = calendars.size + 1;
    const from = rows.length + 1;
    let cumulative = 0;
    for (let day = first; day < last; day += DAY) {
      for (const [start, end] of task.calendar(day)) {
        rows.push([identifier, day + start + EXCEL_EPOCH, day + end + EXCEL_EPOCH, cumulative]);
        cumulative += end - start;
        if (rows.length > MAX_INTERVALS) throw new Error("This project's work calendars exceed the workbook limit.");
      }
    }
    if (rows.length < from) throw new Error(`Task ${task.uid} has no working time in the workbook calendar.`);
    const range = (column) => `'Work intervals'!$${column}$${from}:$${column}$${rows.length}`;
    calendars.set(task.calendar, { starts: range("B"), ends: range("C"), totals: range("D"), cumulative });
  }
  return { calendars, rows, first, last };
}

export function letFormula(variables, expression) {
  return `_xlfn.LET(${Object.entries(variables).flat().join(",")},${expression})`;
}

const atWork = (start, end, total, time) => `${total}+MAX(0,MIN(${time},${end})-${start})`;

function clockVariables(calendar, time) {
  const { starts, ends, totals } = calendar;
  return {
    clock: time,
    slot: `IFERROR(MATCH(clock,${starts},1),1)`,
    opening: `INDEX(${starts},slot)`,
    closing: `INDEX(${ends},slot)`,
    tally: atWork("opening", "closing", `INDEX(${totals},slot)`, "clock"),
  };
}

// Cumulative working time lets MATCH skip weekends, exceptions and split shifts
// without a formula per date and task. Boundary direction matches shiftWork.
export function shiftBindings(calendar, time, amount, direction, prefix) {
  if (!calendar) return { variables: {}, result: `(${time}+${amount})` };
  const { starts, totals, cumulative } = calendar;
  const name = (value) => prefix + value;
  const [clock, slot, open, end, work, delta, back, wanted, lookup, target] =
    ["Clock", "Slot", "Open", "End", "Work", "Delta", "Back", "Wanted", "Lookup", "Target"].map(name);
  const variables = {
    [clock]: time,
    [slot]: `IFERROR(MATCH(${clock},${starts},1),1)`,
    [open]: `INDEX(${starts},${slot})`,
    [end]: `INDEX(${calendar.ends},${slot})`,
    [work]: atWork(open, end, `INDEX(${totals},${slot})`, clock),
    [delta]: amount,
    [back]: direction === undefined ? `${delta}<0` : direction < 0 ? "TRUE" : "FALSE",
    [wanted]: `${work}+${delta}`,
    [lookup]: `${wanted}-IF(IF(${delta}=0,${back},NOT(${back})),1,0)`,
    [target]: `MATCH(${lookup},${totals},1)`,
  };
  return { variables, result: `IF(OR(${wanted}<0,${wanted}>${cumulative},AND(${wanted}=${cumulative},${delta}=0,NOT(${back}))),NA(),INDEX(${starts},${target})+${wanted}-INDEX(${totals},${target}))` };
}

export function shiftFormula(calendar, time, amount, direction) {
  const { variables, result } = shiftBindings(calendar, time, amount, direction, "shift");
  return calendar ? letFormula(variables, result) : result;
}

export function workFormula(calendar, start, end) {
  if (!calendar) return `(${end}-${start})`;
  const point = (source) => letFormula(clockVariables(calendar, source), "tally");
  return `(${point(end)}-${point(start)})`;
}

export const toTicks = (date) => date + EXCEL_EPOCH;
export const hourTicks = MILLIS_PER_HOUR;
export const cell = (column, row) => `${columnName(column)}${row}`;
