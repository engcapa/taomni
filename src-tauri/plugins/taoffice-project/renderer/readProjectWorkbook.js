import { BASELINE_CHUNK_BYTES, WORKBOOK_ID } from "./projectWorkbook.js";
import { projectDate, workbookCalendars } from "./projectWorkbookCalendar.js";
import { readWorkbookSheets } from "./projectWorkbookFile.js";
import { editedLink, inputDate, inputDuration, LINK_TYPES, MAX_WORKBOOK_LINKS, MAX_WORKBOOK_TASKS,
  solveWorkbook, workbookPlan } from "./projectWorkbookPlan.js";
import { children, field, fieldPatches, insertLink, writePatches } from "./projectRecords.js";
import { taskRecords } from "./projectOperations.js";
import { MAX_PROJECT_BYTES, MAX_TASK_NAME, parseProject } from "./projectXml.js";
import { DAY, durationText, scheduleDateText } from "./scheduleTime.js";

const encoder = new TextEncoder();
const BASELINE_ROWS = Math.ceil(MAX_PROJECT_BYTES / BASELINE_CHUNK_BYTES) + 1;
const columns = {
  Tasks: [["A", "B", "C", "D", "E"], MAX_WORKBOOK_TASKS + 1],
  Dependencies: [["A", "B", "C", "D", "E"], MAX_WORKBOOK_LINKS + 1],
  "Project data": [["A"], BASELINE_ROWS],
};

function literal(row, column) {
  const cell = row?.get(column);
  if (cell?.formula || cell?.type === "e" || cell?.type === "b") {
    throw new Error("Enter values in the editable workbook cells.");
  }
  return cell?.value === "" ? undefined : cell?.value;
}

function baseline(rows) {
  if (literal(rows.get(1), "A") !== WORKBOOK_ID) throw new Error("Choose an XLSX workbook exported from TaOffice Project.");
  const chunks = [];
  let size = 0;
  for (let row = 2; row <= rows.size; row++) {
    const encoded = literal(rows.get(row), "A");
    if (typeof encoded !== "string" || encoded.length > BASELINE_CHUNK_BYTES / 3 * 4) {
      throw new Error("The workbook is missing part of its Project data.");
    }
    const chunk = atob(encoded);
    size += chunk.length;
    if (size > MAX_PROJECT_BYTES) throw new Error("The workbook Project data exceeds 512 MiB.");
    chunks.push(chunk);
  }
  return parseProject(Uint8Array.from(chunks.join(""), (value) => value.charCodeAt(0)));
}

function uidCell(value) {
  if (!/^\d+$/u.test(String(value))) throw new Error("The workbook contains an invalid task UID.");
  // Excel may store whole numeric IDs as numbers or as text.
  return String(value);
}

function dateField(row, column, task, dates, date1904) {
  const value = literal(row, column);
  if (value === undefined) return undefined;
  const date = typeof value === "number" ? projectDate(value + (date1904 ? 1462 : 0)) : inputDate(value, task.uid);
  if (!Number.isFinite(date) || date < dates.first || date >= dates.last) {
    throw new Error(`The date for task ${task.uid} is outside the workbook calendar range.`);
  }
  return date;
}

function readTasks(rows, plan, date1904, bounds) {
  const edits = new Map();
  for (const task of plan.tasks) {
    const row = rows.get(task.row);
    if (uidCell(literal(row, "A")) !== task.uid) throw new Error("Keep the task UIDs and rows in their original positions.");
    const name = literal(row, "B") ?? "";
    if (name !== task.name && (typeof name !== "string" || !name.trim() || name.length > MAX_TASK_NAME
      || /[\u0000-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(name))) {
      throw new Error(`Enter a name of 1–255 characters for task ${task.uid}.`);
    }
    const edit = { name };
    if (!task.summary) {
      edit.duration = inputDuration(literal(row, "C"), task.uid);
      edit.start = dateField(row, "D", task, bounds, date1904);
      edit.finish = dateField(row, "E", task, bounds, date1904);
    }
    edits.set(task.uid, edit);
  }
  for (const [index, row] of rows) {
    if (index > plan.tasks.length + 1 && literal(row, "A") !== undefined) throw new Error("Add new tasks within Project.");
  }
  return edits;
}

function readLinks(rows, plan) {
  const replacements = new Map();
  for (const task of plan.leafTasks) {
    const links = task.slots.flatMap(({ row: index, original }) => {
      const row = rows.get(index);
      if (uidCell(literal(row, "A")) !== task.uid) throw new Error("Keep dependency rows with their original successor.");
      const uid = literal(row, "B");
      return uid === undefined ? [] : [
        editedLink(uidCell(uid), String(literal(row, "C") ?? "FS").toUpperCase(),
          literal(row, "D") ?? 0, literal(row, "E") ?? "Work hours", original),
      ];
    });
    if (links.length !== task.links.length || links.some((item, index) => item !== task.links[index])) replacements.set(task.uid, links);
  }
  for (const [index, row] of rows) {
    if (index > plan.links.length + 1 && literal(row, "B") !== undefined) {
      throw new Error("Use the available dependency rows for each successor.");
    }
  }
  return replacements;
}

function linkPatches(record, links) {
  const old = new Map(children(record, "PredecessorLink").map((entry) => [field(entry, "PredecessorUID"), entry]));
  const patches = [];
  for (const link of links) {
    const values = { PredecessorUID: link.uid, Type: LINK_TYPES.indexOf(link.type), LinkLag: link.lag, LagFormat: link.format };
    const existing = old.get(link.uid);
    if (existing) {
      old.delete(link.uid);
      const changes = Object.fromEntries(Object.entries(values).filter(([name, value]) => name !== "PredecessorUID"
        && Number(field(existing, name) ?? (name === "Type" ? 1 : name === "LagFormat" ? 5 : 0)) !== value));
      patches.push(...fieldPatches(existing, changes));
    } else {
      patches.push(insertLink(record, values));
    }
  }
  for (const entry of old.values()) patches.push({ start: entry.start, end: entry.end, value: "" });
  return patches;
}

function scheduleFields(task, edit, result) {
  if (!result.affected) return {};
  const values = { Start: scheduleDateText(result.start), Finish: scheduleDateText(result.finish) };
  if (result.duration !== undefined) {
    values.Duration = durationText(result.duration);
    values.Milestone = result.duration === 0 ? 1 : 0;
  }
  if (task.fixed) return values;
  if (edit.start !== undefined || edit.finish !== undefined) {
    const useStart = edit.start !== undefined;
    values.ConstraintType = useStart ? 2 : 3;
    values.ConstraintDate = useStart ? values.Start : values.Finish;
  }
  return values;
}

export function importProjectWorkbook(bytes) {
  const { sheets, date1904 } = readWorkbookSheets(bytes, columns);
  const project = baseline(sheets["Project data"]);
  const plan = workbookPlan(project);
  const bounds = workbookCalendars(plan.model);
  const edits = readTasks(sheets.Tasks, plan, date1904, bounds);
  const links = readLinks(sheets.Dependencies, plan);
  const dates = solveWorkbook(plan, edits, links);
  const records = taskRecords(project.xml);
  const patches = [];
  for (const task of plan.tasks) {
    const edit = edits.get(task.uid);
    const result = dates.get(task.uid);
    if (result.start < bounds.first || result.finish > bounds.last) throw new Error(`Task ${task.uid} exceeds the workbook calendar range.`);
    const record = records.tasks.get(task.uid);
    const fields = scheduleFields(task, edit, result);
    if (edit.name !== task.name) fields.Name = edit.name;
    if (result.affected && ["1", "true"].includes(field(record, "Manual"))) {
      Object.assign(fields, { ManualStart: fields.Start, ManualFinish: fields.Finish, ManualDuration: fields.Duration });
    }
    patches.push(...fieldPatches(record, fields));
    if (links.has(task.uid)) patches.push(...linkPatches(record, links.get(task.uid)));
  }
  if ([...dates.values()].some((date) => date.affected)) {
    const finish = scheduleDateText(Math.max(...[...dates.values()].map((date) => date.finish)));
    const finishField = children(records.root, "FinishDate")[0];
    if (finishField) patches.push({ start: finishField.start, end: finishField.end,
      value: `<${finishField.prefix}FinishDate>${finish}</${finishField.prefix}FinishDate>` });
    if (records.tasks.has("0")) patches.push(...fieldPatches(records.tasks.get("0"), { Finish: finish }));
  }
  return patches.length ? parseProject(encoder.encode(writePatches(project.xml, patches))) : project;
}
