import { columnName } from "./workbook.js";
import { a1Cell, a1Rectangle } from "./workbookSortReferences.js";
import { workbookRangeAddress } from "./workbookTables.js";

const MAX_OUTPUT_ROWS = 2048;
const blank = { kind: "empty" };
const text = (value) => ({ kind: "text", value });
const number = (value) => ({ kind: "number", value });
const validText = (value) => typeof value === "string" && value.length <= 32767
  && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\uFFFE\uFFFF\p{Cs}]/u.test(value);

export function includesWorkbookPoint(range, { row, column }) {
  return row >= range.start.row && row <= range.end.row && column >= range.start.column && column <= range.end.column;
}

export function sourcePivotTable(tables, start, end) {
  const table = tables.find(({ full }) => full && includesWorkbookPoint(full, start) && includesWorkbookPoint(full, end));
  const range = a1Rectangle(table?.range);
  if (!range || range.start.row === range.end.row || range.start.column === range.end.column) {
    throw new Error("Select a cell in an Excel table with headings and data in at least two columns.");
  }
  return range;
}

export function pivotHeaders(cells) {
  const headers = cells.map(({ value, formula }) => value.kind === "text" && !formula ? value.value : "");
  if (headers.some((header) => !header.trim() || !validText(header)) || new Set(headers).size !== headers.length) {
    throw new Error("The pivot source needs distinct text headings.");
  }
  return headers;
}

export function pivotDestination(range) {
  if (range.end.column < 16381) return columnName(range.end.column + 2) + (range.start.row + 1);
  if (range.start.column >= 3) return columnName(range.start.column - 3) + (range.start.row + 1);
  return "";
}

export function workbookPivotBounds(destination, height) {
  const start = a1Cell(destination.trim());
  if (!start || height > MAX_OUTPUT_ROWS || start.column >= 16383 || start.row + height > 1048576) {
    throw new Error("Choose an empty destination with space for the pivot table.");
  }
  return { start, end: { row: start.row + height - 1, column: start.column + 1 } };
}

function cacheCell({ value }) {
  if (value.kind === "empty") return blank;
  if (value.kind === "number" && Number.isFinite(value.value)
    || value.kind === "text" && validText(value.value) || value.kind === "bool" && typeof value.value === "boolean") return value;
  throw new Error("The pivot source contains a value that cannot be summarized.");
}

export function workbookPivotModel(cells, { group, value, sheetName, range, name }) {
  const headers = pivotHeaders(cells[0]);
  if (!Number.isInteger(group) || !Number.isInteger(value) || group === value || !headers[group] || !headers[value]) {
    throw new Error("Choose different row and amount columns.");
  }
  const items = headers.map(() => []);
  const unique = headers.map(() => new Map());
  const groups = new Map();
  let total = 0;
  const records = cells.slice(1).map((row) => {
    const values = row.map(cacheCell);
    const positions = values.map((cell, column) => {
      const key = JSON.stringify([cell.kind, cell.value]);
      if (!unique[column].has(key)) {
        unique[column].set(key, items[column].length);
        items[column].push(cell);
      }
      return unique[column].get(key);
    });
    const key = positions[group];
    const amount = values[value];
    if (amount.kind !== "number" && amount.kind !== "empty") throw new Error("Choose an amount column containing numbers.");
    const sum = (groups.get(key)?.sum ?? 0) + (amount.value ?? 0);
    total += amount.value ?? 0;
    if (!Number.isFinite(sum) || !Number.isFinite(total)) throw new Error("The pivot total is too large.");
    groups.set(key, { index: key, cell: values[group].kind === "empty" ? text("(blank)") : values[group], sum });
    return positions;
  });
  const sorted = Array.from(groups.values()).sort((a, b) => String(a.cell.value).localeCompare(String(b.cell.value), "en", { numeric: true }));
  const caption = `Sum of ${headers[value]}`;
  const output = [[text(headers[group]), text(caption)], ...sorted.map(({ cell, sum }) => [cell, number(sum)]), [text("Grand Total"), number(total)]];
  return { name, headers, groups: sorted, group, value, items, records, sheetName, caption, output,
    sourceRef: workbookRangeAddress(range.start, range.end) };
}

export function pivotWriteValues(model, bounds, previous) {
  const oldLast = previous?.end.row ?? bounds.end.row;
  const end = { ...bounds.end, row: Math.max(bounds.end.row, oldLast) };
  const values = [...model.output];
  while (values.length <= end.row - bounds.start.row) values.push([blank, blank]);
  return { start: bounds.start, end, values };
}
