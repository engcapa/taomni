import { detailsFor, LAG_FORMATS, taskRecords } from "./projectOperations.js";
import { lagged, PERCENT_FORMATS, scheduleModel, startForFinish } from "./projectSchedule.js";
import { calendarDay, DAY, scheduleDate, shiftWork, workBetween } from "./scheduleTime.js";
import { hourTicks } from "./projectWorkbookCalendar.js";

export const MAX_WORKBOOK_TASKS = 192;
export const MAX_WORKBOOK_LINKS = 768;
export const LINK_TYPES = ["FF", "FS", "SF", "SS"];
export const LINK_UNITS = { workingHours: "Work hours", elapsedHours: "Elapsed hours",
  durationPercent: "Work %", elapsedPercent: "Elapsed %" };
const UNIT_KEYS = Object.fromEntries(Object.entries(LINK_UNITS).map(([key, value]) => [value, key]));

export function workbookPlan(project) {
  const model = scheduleModel(project.xml);
  if (model.backward || model.tasks.some((task) => task.constraint === 1)) {
    throw new Error("Excel scheduling requires a project scheduled from its start and without As Late As Possible tasks.");
  }
  const records = taskRecords(project.xml);
  const names = new Map(project.tasks.map(({ uid, name }) => [uid, name]));
  const tasks = model.tasks.map((task, index) => ({
    ...task,
    row: index + 2,
    name: names.get(task.uid) ?? "",
    links: detailsFor(records, task.uid).links.map(({ uid, type, lag, lagUnit }, index) => ({
      ...task.links[index], uid, type: LINK_TYPES[Number(type)], inputLag: lag, unit: LINK_UNITS[lagUnit],
    })),
  }));
  const byUid = new Map(tasks.map((task) => [task.uid, task]));
  const leafTasks = tasks.filter((task) => !task.summary);
  if (!leafTasks.length || tasks.length > MAX_WORKBOOK_TASKS) {
    throw new Error(`An Excel schedule must contain between 1 and ${MAX_WORKBOOK_TASKS} tasks.`);
  }
  const groups = [];
  const links = [];
  for (const task of tasks) {
    if (!Number.isFinite(task.start) || !Number.isFinite(task.finish) || task.start > task.finish) {
      throw new Error(`Task ${task.uid} needs valid planned dates before Excel export.`);
    }
    while (groups.length && groups.at(-1).outline >= task.outline) groups.pop();
    if (task.summary) {
      if (task.links.length) throw new Error(`Summary task ${task.uid} has dependencies.`);
      task.descendants = [];
      groups.push(task);
      continue;
    }
    for (const group of groups) group.descendants.push(task);
    for (const link of task.links) {
      const predecessor = byUid.get(link.uid);
      if (!predecessor || predecessor.summary) throw new Error(`Task ${task.uid} has an invalid predecessor.`);
    }
    task.slots = [...task.links, null, null].map((original) => {
      const slot = { task, original, row: links.length + 2, scheduleRow: tasks.length + links.length + 2 };
      links.push(slot);
      return slot;
    });
  }
  if (links.length > MAX_WORKBOOK_LINKS) throw new Error("The project has too many dependencies for one Excel workbook.");
  const plan = { model, tasks, byUid, leafTasks, links };
  solveWorkbook(plan, new Map(), new Map());
  return plan;
}

export function editedLink(uid, type = "FS", lag = 0, unit = "Work hours", original) {
  const typeIndex = LINK_TYPES.indexOf(type);
  const unitKey = UNIT_KEYS[unit];
  const format = LAG_FORMATS[unitKey];
  const percent = PERCENT_FORMATS.has(format);
  if (typeIndex === -1 || !format || !Number.isFinite(lag) || Math.abs(lag) > (percent ? 100 : 87_840)) {
    throw new Error("Use FS, SS, FF or SF and a valid lag in the dependencies sheet.");
  }
  if (uid === original?.uid && type === original.type && lag === original.inputLag && unit === original.unit) return original;
  return {
    uid, type, inputLag: lag, unit, format, lag: Math.floor(lag * (percent ? 1 : 600) + 0.5),
    events: [type[0] === "S" ? "start" : "finish", type[1] === "S" ? "start" : "finish"],
  };
}

function scheduleTask(plan, task, edit, links, dates, changedLinks) {
  let duration = edit.duration ?? task.duration;
  const startInput = edit.start;
  const finishInput = edit.finish;
  const affected = duration !== task.duration || startInput !== undefined || finishInput !== undefined
    || changedLinks || links.some((link) => dates.get(link.uid).affected);
  if (!affected) return { start: task.start, finish: task.finish, duration, affected };

  const calendar = task.calendar;
  const requestedStart = startInput === undefined ? undefined : shiftWork(calendar, startInput, 0);
  const finishLimit = finishInput === undefined ? undefined : finishInput === calendarDay(finishInput)
    ? finishInput + DAY : finishInput;
  const requestedFinish = finishLimit === undefined ? undefined : shiftWork(calendar, finishLimit, 0, -1);
  if (requestedStart !== undefined && requestedFinish !== undefined) {
    duration = workBetween(calendar, requestedStart, requestedFinish);
    if (duration < 0 || (duration === 0 && requestedStart !== requestedFinish)) throw new Error(`Task ${task.uid} has no working time between its dates.`);
  }
  let first = plan.model.start;
  let last = -Infinity;
  for (const link of links) {
    const predecessor = dates.get(link.uid);
    const bound = lagged(task, link, predecessor[link.events[0]], predecessor.duration, 1);
    if (link.events[1] === "start") first = Math.max(first, bound);
    else last = Math.max(last, bound);
  }
  const limit = task.constraintDate;
  if ([2, 4].includes(task.constraint)) first = Math.max(first, limit);
  if ([3, 6].includes(task.constraint)) last = Math.max(last, limit);
  if (last !== -Infinity) first = Math.max(first, startForFinish(task, last, duration));

  const start = requestedStart ?? (requestedFinish !== undefined ? duration ? shiftWork(calendar, requestedFinish, -duration) : requestedFinish
    : task.fixed ? task.start : duration ? shiftWork(calendar, first, 0) : first);
  const finish = requestedFinish ?? (task.fixed && requestedStart === undefined && duration === task.duration
    ? task.finish : duration ? shiftWork(calendar, start, duration) : start);
  if (start < first || finish < last || start > finish
    || ([2, 5].includes(task.constraint) && start > limit) || ([3, 7].includes(task.constraint) && finish > limit)) {
    throw new Error(`Task ${task.uid} cannot meet its dates, calendar and predecessor constraints.`);
  }
  return { start, finish, duration, affected };
}

export function solveWorkbook(plan, edits, replacements) {
  const dates = new Map();
  const visiting = new Set();
  const schedule = (task) => {
    if (dates.has(task.uid)) return dates.get(task.uid);
    if (visiting.has(task.uid)) throw new Error("Project dependencies contain a cycle.");
    visiting.add(task.uid);
    const links = replacements.get(task.uid) ?? task.links;
    const seen = new Set();
    for (const link of links) {
      const predecessor = plan.byUid.get(link.uid);
      if (!predecessor || predecessor.summary || seen.has(link.uid)) {
        throw new Error(`Task ${task.uid} has an unknown or duplicate predecessor.`);
      }
      seen.add(link.uid);
      schedule(predecessor);
    }
    const result = scheduleTask(plan, task, edits.get(task.uid) ?? {}, links, dates, replacements.has(task.uid));
    dates.set(task.uid, result);
    visiting.delete(task.uid);
    return result;
  };
  for (const task of plan.leafTasks) schedule(task);
  for (const task of plan.tasks.filter((task) => task.summary)) {
    const children = task.descendants.map((child) => dates.get(child.uid));
    const affected = children.some((child) => child.affected);
    dates.set(task.uid, { start: affected ? Math.min(...children.map(({ start }) => start)) : task.start,
      finish: affected ? Math.max(...children.map(({ finish }) => finish)) : task.finish, affected });
  }
  return dates;
}

export function inputDuration(value, uid) {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 3660 * 24) {
    throw new Error(`Enter a valid duration in hours for task ${uid}.`);
  }
  return Math.round(value * hourTicks);
}

export function inputDate(value, uid) {
  const date = scheduleDate(value);
  if (date === null) throw new Error(`Enter an Excel date for task ${uid}.`);
  return date;
}
