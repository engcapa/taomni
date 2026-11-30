import { cell, hourTicks, letFormula, shiftBindings, shiftFormula, toTicks, workFormula } from "./projectWorkbookCalendar.js";
import { columnName, formula } from "./projectWorkbookFile.js";
import { DAY } from "./scheduleTime.js";

const taskCell = (column, row) => `Tasks!${column}${row}`;
const linkCell = (column, row) => `Dependencies!${column}${row}`;
const taskRange = (column, last) => `${columnName(column)}$2:${columnName(column)}$${last}`;
const stage = (index, passes) => ({
  start: 4 + index,
  finish: 4 + (passes + 1) + index,
  affected: 4 + 2 * (passes + 1) + index,
});

function taskInputs(task, calendar) {
  const { row } = task;
  const start = taskCell("D", row);
  const finish = taskCell("E", row);
  const hours = taskCell("C", row);
  const first = task.slots[0].scheduleRow;
  const last = task.slots.at(-1).scheduleRow;
  const bothDates = `AND(ISNUMBER(B${row}),ISNUMBER(C${row}))`;
  const workingDuration = workFormula(calendar, `B${row}`, `C${row}`);
  const requestedFinish = `ROUND((${finish}+IF(MOD(${finish},1)=0,1,0))*${DAY},0)`;
  return [
    formula(`IF(${bothDates},${workingDuration},IF(ISNUMBER(${hours}),ROUND(${hours}*${hourTicks},0),NA()))`, task.duration),
    formula(`IF(${start}="","",${shiftFormula(calendar, `ROUND(${start}*${DAY},0)`, "0", 1)})`, ""),
    formula(`IF(${finish}="","",${shiftFormula(calendar, requestedFinish, "0", -1)})`, ""),
    formula(`--OR(A${row}<>${task.duration},${start}<>"",${finish}<>"",COUNTIF(D${first}:D${last},1)>0)`, 0),
  ];
}

function linkInputs({ row, scheduleRow, original, task }, plan) {
  const predecessor = linkCell("B", row);
  const type = linkCell("C", row);
  const lag = linkCell("D", row);
  const mode = linkCell("E", row);
  const idRange = `Tasks!$A$2:$A$${plan.tasks.length + 1}`;
  const validModes = `OR(${mode}="",${mode}="Work hours",${mode}="Elapsed hours",${mode}="Work %",${mode}="Elapsed %")`;
  const validTypes = `OR(B${scheduleRow}="FF",B${scheduleRow}="FS",B${scheduleRow}="SF",B${scheduleRow}="SS")`;
  const percent = `RIGHT(${mode},1)="%"`;
  const originalUid = original ? Number(original.uid) : '""';
  const originalType = original?.type ?? "FS";
  const originalLag = original?.inputLag ?? 0;
  const originalMode = original?.unit ?? "Work hours";
  const normalizedMode = `IF(${mode}="","Work hours",${mode})`;
  const predecessorRow = `IF(${predecessor}="",0,MATCH(${predecessor},${idRange},0))`;
  return [
    formula(predecessorRow, original ? plan.byUid.get(original.uid).row - 1 : 0),
    formula(`IF(${type}="","FS",UPPER(${type}))`, originalType),
    formula(`IF(A${scheduleRow}=0,0,IF(AND(${validModes},${validTypes},OR(${lag}="",ISNUMBER(${lag})),ABS(${lag})<=IF(${percent},100,87840)),IF(${percent},INT(INDEX($A$2:$A$${plan.tasks.length + 1},A${scheduleRow})*INT(${lag}+0.5)/100+0.5),INT(${lag}*600+0.5)*6000),NA()))`,
      original ? original.lag * 6000 : 0),
    formula(`--OR(${predecessor}<>${originalUid},AND(${predecessor}<>"",OR(B${scheduleRow}<>"${originalType}",N(${lag})<>${originalLag},${normalizedMode}<>"${originalMode}")),`
      + `AND(${predecessor}<>"",COUNTIF(Dependencies!B${task.slots[0].row}:B${task.slots.at(-1).row},${predecessor})>1))`, 0),
  ];
}

function linkStage({ row, scheduleRow: index, task }, plan, calendar, previous) {
  const predecessor = `$A${index}`;
  const range = (column) => taskRange(column, plan.tasks.length + 1);
  const predecessorStart = `INDEX(${range(previous.start)},${predecessor})`;
  const predecessorFinish = `INDEX(${range(previous.finish)},${predecessor})`;
  const lag = `$C${index}`;
  const type = `$B${index}`;
  const time = `IF(LEFT(${type},1)="S",${predecessorStart},${predecessorFinish})`;
  const valid = `AND(ISNUMBER(${predecessorStart}),ISNUMBER(${predecessorFinish}))`;
  const shift = shiftBindings(calendar, "anchor", lag, undefined, "lag");
  const bound = letFormula({ anchor: time, ...shift.variables },
    `IF(${lag}=0,anchor,IF(LEFT(Dependencies!$E${row},7)="Elapsed",anchor+${lag},${shift.result}))`);
  const duplicate = `COUNTIF(Dependencies!$B${task.slots[0].row}:$B${task.slots.at(-1).row},Dependencies!$B${row})>1`;
  const value = (side) => `IF(${predecessor}=0,0,IF(${duplicate},NA(),IF(${valid},IF(RIGHT(${type},1)="${side}",${bound},0),"")))`;
  return [
    formula(value("S"), 0), formula(value("F"), 0),
    formula(`IF(${predecessor}=0,0,INDEX(${range(previous.affected)},${predecessor}))`, 0),
  ];
}

function earliestFromFinish(calendar) {
  const back = shiftBindings(calendar, "floorfinish", "-duration", -1, "back");
  if (!calendar) return back;
  const forward = shiftBindings(calendar, "workBack", "duration", 1, "forward");
  const next = shiftBindings(calendar, "workBack", "1000", 1, "next");
  return {
    variables: { ...back.variables, workBack: back.result, ...forward.variables, ...next.variables },
    result: `IF(duration=0,floorfinish,IF(${forward.result}<floorfinish,${next.result},workBack))`,
  };
}

function taskStage(task, plan, calendar, bounds, current, previous) {
  const { row, slots, constraint, constraintDate } = task;
  const duration = `$A${row}`;
  const requestedStart = `$B${row}`;
  const requestedFinish = `$C${row}`;
  const originalStart = toTicks(task.start);
  const originalFinish = toTicks(task.finish);
  const affected = cell(current.affected, row);
  const previousStart = cell(previous.start, row);
  const previousFinish = cell(previous.finish, row);
  const previousAffected = cell(previous.affected, row);
  const currentStart = cell(current.start, row);
  const linkRange = (column) => `${cell(column, slots[0].scheduleRow)}:${cell(column, slots.at(-1).scheduleRow)}`;
  const linkStarts = linkRange(current.start);
  const linkFinishes = linkRange(current.finish);
  const startLower = [2, 4].includes(constraint) ? toTicks(constraintDate) : 0;
  const finishLower = [3, 6].includes(constraint) ? toTicks(constraintDate) : 0;
  const startUpper = [2, 5].includes(constraint) ? toTicks(constraintDate) : toTicks(bounds.last);
  const finishUpper = [3, 7].includes(constraint) ? toTicks(constraintDate) : toTicks(bounds.last);
  const minimum = toTicks(Math.max(plan.model.start, bounds.first));
  const fromFinish = earliestFromFinish(calendar);
  const firstWork = shiftBindings(calendar, "floorstart", "0", 1, "first");
  const reverse = shiftBindings(calendar, requestedFinish, "-duration", -1, "reverse");
  const forward = shiftBindings(calendar, "chosen", "duration", 1, "finish");
  const suggestedStart = task.fixed ? originalStart
    : `IF(duration=0,floorstart,${firstWork.result})`;
  const selectedStart = `IF(ISNUMBER(${requestedStart}),${requestedStart},IF(ISNUMBER(${requestedFinish}),`
    + `IF(duration=0,${requestedFinish},${reverse.result}),${suggestedStart}))`;
  const shiftedFinish = `IF(duration=0,chosen,${forward.result})`;
  const selectedFinish = `IF(ISNUMBER(${requestedFinish}),${requestedFinish},${task.fixed
    ? `IF(AND(${requestedStart}="",duration=${task.duration}),${originalFinish},${shiftedFinish})`
    : shiftedFinish})`;
  const calculated = letFormula({
    duration,
    floorfinish: `MAX(${finishLower},${linkFinishes})`,
    ...fromFinish.variables,
    floorstart: `MAX(${minimum},${startLower},${linkStarts},IF(floorfinish>0,${fromFinish.result},0))`,
    ...firstWork.variables,
    ...reverse.variables,
    chosen: selectedStart,
    ...forward.variables,
    ending: selectedFinish,
  }, `IF(OR(duration<0,duration>${3660 * DAY},AND(duration=0,ISNUMBER(${requestedStart}),ISNUMBER(${requestedFinish}),chosen<>ending),chosen<floorstart,chosen>${startUpper},ending<floorfinish,ending>${finishUpper},ending<chosen),NA(),chosen)`);
  const ready = `AND(COUNT(${linkStarts})=${slots.length},COUNT(${linkFinishes})=${slots.length})`;
  const end = letFormula({ duration, chosen: currentStart, ...forward.variables }, selectedFinish);
  return [
    formula(`IF(ISNUMBER(${previousStart}),${previousStart},IF(${ready},IF(${affected}=0,${originalStart},${calculated}),""))`, originalStart),
    formula(`IF(ISNUMBER(${previousFinish}),${previousFinish},IF(ISNUMBER(${currentStart}),IF(${affected}=0,${originalFinish},${end}),""))`, originalFinish),
    formula(`IF(ISNUMBER(${previousStart}),${previousAffected},MAX($D${row},${linkRange(current.affected)}))`, 0),
  ];
}

// Each pass reads only completed dates from the previous pass. A valid DAG
// settles in at most one pass per non-summary task, even after editing links.
// Contiguous columns let Excel reuse one relative formula per row and field.
export function scheduleSheet(plan, bounds) {
  const rows = [["Duration", "Requested start", "Requested finish", "Changed"]];
  for (const task of plan.tasks) rows.push(task.summary ? [] : taskInputs(task, bounds.calendars.get(task.calendar)));
  for (const link of plan.links) rows.push(linkInputs(link, plan));
  const passes = plan.leafTasks.length;
  const previous = stage(0, passes);
  const current = stage(1, passes);
  let id = 0;
  function addStages(row, formulas) {
    const cells = rows[row - 1];
    cells[previous.affected] = 0;
    Object.values(current).forEach((column, index) => {
      const first = formulas[index];
      const group = id++;
      const range = `${cell(column, row)}:${cell(column + passes - 1, row)}`;
      cells[column] = passes === 1 ? first : { ...first, shared: { id: group, range } };
      for (let offset = 1; offset < passes; offset++) {
        cells[column + offset] = { value: first.value, shared: { id: group } };
      }
    });
  }
  for (const task of plan.leafTasks) {
    addStages(task.row, taskStage(task, plan, bounds.calendars.get(task.calendar), bounds, current, previous));
  }
  for (const link of plan.links) {
    addStages(link.scheduleRow, linkStage(link, plan, bounds.calendars.get(link.task.calendar), previous));
  }
  return { sheet: { name: "Schedule", hidden: true, rows }, finalStage: stage(passes, passes) };
}
