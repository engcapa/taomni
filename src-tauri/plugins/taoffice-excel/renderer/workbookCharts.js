import { COLUMNS, columnName } from "./workbook.js";
import { isColumnChart, stageColumnChart } from "./workbookChartParts.js";

const LAST_ROW = 1048575;
const LAST_COLUMN = 16383;
const MAX_CATEGORIES = 128;
const MAX_SERIES = 7;

function rangeBounds(range) {
  const match = /^\$?([A-Z]{1,3})\$?([1-9]\d{0,6})(?::\$?([A-Z]{1,3})\$?([1-9]\d{0,6}))?$/u.exec(range ?? "");
  if (!match) return null;
  const column = (value) => Array.from(value).reduce((index, letter) => index * 26 + letter.charCodeAt(0) - 64, 0) - 1;
  const start = { row: Number(match[2]) - 1, column: column(match[1]) };
  const end = { row: Number(match[4] ?? match[2]) - 1, column: column(match[3] ?? match[1]) };
  return end.row <= LAST_ROW && end.column <= LAST_COLUMN && start.row <= end.row && start.column <= end.column
    ? { start, end } : null;
}

function sourceBounds(reference, sheet) {
  if (!reference) return null;
  const boundary = reference.lastIndexOf("!");
  const name = reference.slice(0, boundary);
  if (boundary < 0 || (name !== sheet && name !== quotedSheet(sheet))) return null;
  return rangeBounds(reference.slice(boundary + 1));
}

function quotedSheet(name) {
  return "'" + name.replaceAll("'", "''") + "'";
}

function readCells(handle, sheetId, start, end) {
  const range = { kind: "rowCol", start: { row: start.row, col: start.column }, end: { row: end.row, col: end.column } };
  const result = handle.readCells({ ranges: [{ sheetId, range }] });
  if (!result.ok) throw new Error("The chart could not read its source cells.");
  return result.ranges[0].cells;
}

const numberValue = ({ value }) => value.kind === "number" && Number.isFinite(value.value) ? value.value : null;
const address = ({ row, column }) => "$" + columnName(column) + "$" + (row + 1);

function configuration(sheet, range) {
  const { start, end } = range;
  const header = start.row;
  const first = header + 1;
  const ref = (row, column, last) => quotedSheet(sheet.name) + "!" + address({ row, column })
    + (last === undefined ? "" : ":" + address({ row: last, column }));
  return { sheetId: sheet.sheetId, categoryRef: ref(first, start.column, end.row),
    series: Array.from({ length: end.column - start.column }, (_, index) => {
      const column = start.column + 1 + index;
      return { titleRef: ref(header, column), valueRef: ref(first, column, end.row) };
    }) };
}

function projection(handle, record, sheet) {
  const range = sourceBounds(record.categoryRef, sheet.name);
  if (!range || range.start.column !== range.end.column || range.end.row - range.start.row >= MAX_CATEGORIES) return null;
  const categories = readCells(handle, sheet.sheetId, range.start, range.end).map(([cell]) => cell.displayText);
  const series = record.series.map(({ titleRef, valueRef, name }) => {
    const values = sourceBounds(valueRef, sheet.name);
    if (!values || values.start.column !== values.end.column || values.end.row - values.start.row + 1 !== categories.length) return null;
    const titleCell = sourceBounds(titleRef, sheet.name);
    const title = titleCell && titleCell.start.row === titleCell.end.row && titleCell.start.column === titleCell.end.column
      ? readCells(handle, sheet.sheetId, titleCell.start, titleCell.end)[0][0].displayText : name ?? "";
    return { titleRef, valueRef, title, values: readCells(handle, sheet.sheetId, values.start, values.end)
      .map(([cell]) => numberValue(cell)) };
  });
  return series.includes(null) ? null : { categories, categoryRef: record.categoryRef, series };
}

function chooseFrame({ start, end }) {
  const visibleEnd = Math.floor(end.column / COLUMNS) * COLUMNS + COLUMNS - 1;
  const placeRight = end.column + 7 <= visibleEnd && end.column + 7 <= LAST_COLUMN;
  const row = Math.min(placeRight ? start.row + 1 : end.row + 2, LAST_ROW - 11);
  const column = Math.min(placeRight ? end.column + 2 : start.column, LAST_COLUMN - 5);
  return { start: { row, column }, end: { row: row + 11, column: column + 5 } };
}

export class WorkbookCharts {
  constructor(handle, parts) {
    this.handle = handle;
    this.parts = parts;
    this.existing = new Map();
  }

  insert(sheet, start, end, sheetPart, id) {
    if (end.row <= start.row || end.row - start.row > MAX_CATEGORIES
      || end.column <= start.column || end.column - start.column > MAX_SERIES) {
      throw new Error("Select up to 128 data rows with headings, a category column and one to seven value columns.");
    }
    const record = { ...configuration(sheet, { start, end }), id, frame: chooseFrame({ start, end }), sheetPart };
    const data = projection(this.handle, record, sheet);
    if (!data || data.series.some(({ values }) => values.every((value) => value === null))) {
      throw new Error("Each series needs at least one number. Select categories and the corresponding numeric values.");
    }
    stageColumnChart({ ...this.parts }, { ...record, data });
    return record;
  }

  view(added, sheet, index, start, end) {
    if (!this.existing.has(sheet.sheetId)) {
      const existing = this.handle.charts(index).flatMap((record) => {
        const frame = rangeBounds(record.anchorRange);
        if (!frame || !record.editable || record.type !== "barChart" || !record.series.length
          || !isColumnChart(this.parts[record.part])
          || record.series.length > MAX_SERIES || !record.series[0].categoryRef
          || !record.series.every((item) => item.categoryRef === record.series[0].categoryRef)) return [];
        return [{ ...record, frame, categoryRef: record.series[0].categoryRef }];
      });
      this.existing.set(sheet.sheetId, existing);
    }
    const records = [...this.existing.get(sheet.sheetId), ...added.filter(({ sheetId }) => sheetId === sheet.sheetId)];
    return records.flatMap((record) => {
      const { row, column } = record.frame.start;
      if (row < start.row || row > end.row || column < start.column || column > end.column) return [];
      const data = projection(this.handle, record, sheet);
      return data ? [{ id: record.id, frame: record.frame, ...data }] : [];
    });
  }

  stage(parts, added, sheets) {
    for (const record of added) {
      const sheet = sheets.find(({ sheetId }) => sheetId === record.sheetId);
      const data = projection(this.handle, record, sheet);
      if (!data) throw new Error("The selected chart range is unavailable.");
      stageColumnChart(parts, { ...record, data });
    }
  }
}
