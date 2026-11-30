import { workbookCalendars, workbookDate, cell, hourTicks } from "./projectWorkbookCalendar.js";
import { columnName, formula, headings, styled, STYLE, writeWorkbook } from "./projectWorkbookFile.js";
import { scheduleSheet } from "./projectWorkbookFormulas.js";
import { workbookPlan } from "./projectWorkbookPlan.js";
import { calendarDay, DAY } from "./scheduleTime.js";

export const WORKBOOK_ID = "TaOffice Project XLSX 1";
export const BASELINE_CHUNK_BYTES = 18_000;
const TIMELINE_COLUMNS = 84;
const editable = (value) => styled(value, STYLE.input);
const hours = (value) => styled(value / hourTicks, STYLE.hours);

function calculatedDates(task, { start, finish, affected }) {
  if (!task.summary) {
    return [`Schedule!${cell(start, task.row)}`, `Schedule!${cell(finish, task.row)}`];
  }
  if (!task.descendants.length) return [`${workbookDate(task.start)}*${DAY}`, `${workbookDate(task.finish)}*${DAY}`];
  const range = (column) => task.descendants.map(({ row }) => `Schedule!${cell(column, row)}`).join(",");
  const aggregate = (method, column, date) => `IF(MAX(${range(affected)})=0,${workbookDate(date)}*${DAY},IF(COUNT(${range(column)})=${task.descendants.length},${method}(${range(column)}),""))`;
  return [aggregate("MIN", start, task.start), aggregate("MAX", finish, task.finish)];
}

function taskSheet(plan, finalStage) {
  return {
    name: "Tasks", freeze: [1, 2], widths: [10, 35, 18, 23, 23, 23, 23, 17, 31],
    rows: [headings(["UID", "Task name", "Duration input (h)", "Start input", "Finish input",
      "Scheduled start", "Scheduled finish", "Scheduled hours", "Schedule status"]), ...plan.tasks.map((task) => {
      const { row } = task;
      const [start, finish] = calculatedDates(task, finalStage);
      const progress = task.summary ? undefined : formula(`IFERROR(Schedule!A${row}/${hourTicks},"")`, task.duration / hourTicks);
      const viewDate = (expression, date) => formula(`IFERROR(IF(ISNUMBER(${expression}),(${expression})/${DAY},""),"")`, workbookDate(date), STYLE.date);
      return [Number(task.uid), editable(task.name), task.summary ? undefined : hours(task.duration),
        task.summary ? undefined : styled(null, STYLE.dateInput), task.summary ? undefined : styled(null, STYLE.dateInput),
        viewDate(start, task.start), viewDate(finish, task.finish), progress,
        formula(`IF(AND(ISNUMBER(F${row}),ISNUMBER(G${row})),"","Check dates or dependencies")`, "")];
    })],
  };
}

function dependenciesSheet(plan) {
  return {
    name: "Dependencies", freeze: [1, 1], widths: [17, 18, 12, 14, 18, 33],
    rows: [headings(["Successor UID", "Predecessor UID", "Link type", "Lag", "Lag unit", "Successor"]),
      ...plan.links.map(({ task, original }) => [
        Number(task.uid), editable(original ? Number(original.uid) : null), editable(original?.type ?? "FS"),
        styled(original?.inputLag ?? 0, STYLE.hours), editable(original?.unit ?? "Work hours"),
        formula(`Tasks!B${task.row}`, task.name),
      ])],
  };
}

function ganttSheet(plan) {
  const first = workbookDate(calendarDay(Math.min(...plan.tasks.map((task) => task.start))));
  const last = workbookDate(calendarDay(Math.max(...plan.tasks.map((task) => task.finish))));
  const step = Math.max(1, Math.ceil((last - first + 1) / TIMELINE_COLUMNS));
  const bottom = plan.tasks.length + 2;
  const columns = Array.from({ length: TIMELINE_COLUMNS }, (_, index) => columnName(index + 3));
  const rows = [
    [styled("Days per column", STYLE.header), formula(`MAX(1,ROUNDUP((INT(MAX(Tasks!G2:G${bottom - 1}))-INT(MIN(Tasks!F2:F${bottom - 1}))+1)/${TIMELINE_COLUMNS},0))`, step)],
    [...headings(["Task name", "Start", "Finish"]), ...columns.map((column, index) => formula(
      index === 0 ? `INT(MIN(Tasks!F2:F${bottom - 1}))` : `${columns[index - 1]}2+$B$1`, first + index * step, STYLE.day))],
    ...plan.tasks.map((task) => [formula(`Tasks!B${task.row}`, task.name),
      ...["F", "G"].map((column, index) => formula(`IF(Tasks!${column}${task.row}="","",Tasks!${column}${task.row})`,
        workbookDate(index === 0 ? task.start : task.finish), STYLE.date))]),
  ];
  const range = `D3:${columns.at(-1)}${bottom}`;
  return {
    name: "Gantt", rows, widths: [35, 22, 22, ...columns.map(() => 6)], freeze: [2, 3], landscape: true,
    conditional: [
      { range, test: 'AND(ISNUMBER($B3),$B3=$C3,$B3>=D$2,$B3<D$2+$B$1)', style: 1 },
      { range, test: 'AND(ISNUMBER($B3),ISNUMBER($C3),$B3<$C3,$B3<D$2+$B$1,$C3>D$2)', style: 0 },
    ],
  };
}

function baselineSheet(project) {
  const bytes = new TextEncoder().encode(project.xml);
  const rows = [[WORKBOOK_ID]];
  for (let offset = 0; offset < bytes.length; offset += BASELINE_CHUNK_BYTES) {
    const parts = [];
    const end = Math.min(bytes.length, offset + BASELINE_CHUNK_BYTES);
    for (let index = offset; index < end; index += 8192) {
      parts.push(String.fromCharCode(...bytes.subarray(index, Math.min(end, index + 8192))));
    }
    rows.push([btoa(parts.join(""))]);
  }
  return { name: "Project data", hidden: true, rows };
}

export function exportProjectWorkbook(project) {
  const plan = workbookPlan(project);
  const bounds = workbookCalendars(plan.model);
  const { sheet, finalStage } = scheduleSheet(plan, bounds);
  const date = (value) => new Date(value).toISOString().slice(0, 10);
  const guide = {
    name: "Instructions", widths: [28, 108],
    rows: [headings(["TaOffice Project", "Edit a schedule in Excel and import it back into Project"]),
      ["Tasks", "Edit the blue name and duration cells. Enter a start or finish date to move that task."],
      ["Start and finish", "A date without a time uses the first or last working time. Setting both dates calculates working hours between them."],
      ["Dependencies", "Set the predecessor UID, link type (FS, SS, FF, SF), lag and lag unit in a row for the successor. Clear the predecessor UID to remove a link."],
      ["Lag units", "Work hours, Elapsed hours, Work %, or Elapsed %. Positive and negative values adjust by the named unit."],
      ["Gantt", "The timeline adjusts to the scheduled dates. Teal cells show duration. Blue cells show milestones."],
      ["Calendar range", `${date(bounds.first)} to ${date(bounds.last)}. Schedules use task and resource hours and project exceptions.`],
      ["Import", "Save the XLSX and choose Import Excel in TaOffice Project. Keep the task IDs, worksheet names and dependency rows in place."],
      ["Calculation", "Use Excel 2021 or later with automatic calculation enabled. Check the Tasks status column for inconsistent dates and links."]],
  };
  return writeWorkbook([
    taskSheet(plan, finalStage), ganttSheet(plan), dependenciesSheet(plan), guide,
    baselineSheet(project), { name: "Work intervals", hidden: true, rows: bounds.rows }, sheet,
  ]);
}
