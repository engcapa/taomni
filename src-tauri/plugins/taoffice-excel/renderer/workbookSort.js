import { columnName, COLUMNS } from "./workbook.js";
import { a1Rectangle } from "./workbookSortReferences.js";
import { rectanglesOverlap, removeCalculationChain, sortDefinedNames, sortTablePart, sortWorksheetPart, workbookWorksheets } from "./workbookSortXml.js";

const MAX_SORT_CELLS = 4096;
const collator = new Intl.Collator(undefined, { sensitivity: "accent" });
const ranks = new Map([["number", 0], ["text", 1], ["boolean", 2], ["error", 3]]);
const address = ({ row, column }) => columnName(column) + (row + 1);

function contains(range, { row, column }) {
  return row >= range.start.row && row <= range.end.row && column >= range.start.column && column <= range.end.column;
}

function read(handle, sheetId, start, end) {
  const range = { kind: "rowCol", start: { row: start.row, col: start.column }, end: { row: end.row, col: end.column } };
  const result = handle.readCells({ ranges: [{ sheetId, range }] });
  if (!result.ok) throw new Error("Could not read the selected Excel rows.");
  return result.ranges[0].cells;
}

function span(range) {
  return (range.end.row - range.start.row + 1) * (range.end.column - range.start.column + 1);
}

function overlappingTables(tableFilters, range) {
  return tableFilters.filter(({ full }) => full && rectanglesOverlap(full, range));
}

export function workbookSortScope({ handle, autoFilters, filters, sheetId, index, start, end, cursor }) {
  let range = { start, end };
  const tables = autoFilters.tableFilters(filters, sheetId);
  const sheetFilter = autoFilters.current(filters, sheetId, index);
  const filterRegion = a1Rectangle(sheetFilter.range);
  const table = tables.find(({ full }) => full && contains(full, start) && contains(full, end));
  if (table) {
    if (!table.range || !table.part) throw new Error("This table is missing supported headers or a filter range.");
    range = a1Rectangle(table.range);
  } else if (filterRegion && contains(filterRegion, start) && contains(filterRegion, end)) {
    range = filterRegion;
  } else if (start.row === end.row && start.column === end.column) {
    const { usedRange } = handle.selectionData(index, start.row, start.column, "usedRange");
    if (usedRange) range = { start: { row: usedRange.top, column: usedRange.left },
      end: { row: usedRange.bottom, column: usedRange.right } };
  }
  if (!range || range.start.row >= range.end.row || span(range) > MAX_SORT_CELLS || !contains(range, cursor)) {
    throw new Error("Select the headings and rows to sort, up to 4,096 cells.");
  }
  const peers = overlappingTables(tables, range).filter((item) => item !== table);
  const owner = table ?? (filterRegion && contains(filterRegion, range.start) && contains(filterRegion, range.end) ? sheetFilter : null);
  if (peers.length || (filterRegion && owner !== sheetFilter && rectanglesOverlap(filterRegion, range))
    || (owner && !owner.editable)) {
    throw new Error("Select a single sortable table or a range outside other tables and filters.");
  }
  const headers = read(handle, sheetId, range.start, { ...range.end, row: range.start.row })[0];
  const first = Math.max(range.start.column, Math.min(cursor.column, range.end.column - COLUMNS + 1));
  const columns = headers.slice(first - range.start.column, first - range.start.column + COLUMNS).map(({ displayText }, offset) => {
    const index = offset + first;
    return { index, name: displayText || columnName(index) };
  });
  return { range, tablePart: table?.part, filter: owner, columns, defaultColumn: cursor.column };
}

function compare(left, right, descending) {
  const typeLeft = ranks.get(left.kind);
  const typeRight = ranks.get(right.kind);
  if (typeLeft === undefined || typeRight === undefined) return Number(typeLeft === undefined) - Number(typeRight === undefined);
  const sign = descending ? -1 : 1;
  if (typeLeft !== typeRight) return sign * (typeLeft - typeRight);
  const difference = left.kind === "number" ? left.value - right.value
    : collator.compare(String(left.value), String(right.value));
  return sign * difference;
}

function visibilityFor(handle, index, records, ordered, start, filter) {
  if (!filter?.criteria.size) return undefined;
  const conditions = [...filter.criteria].map(([column, values]) => [column, new Set(
    values.map((value) => value === null ? null : value.toLowerCase()))]);
  const excluded = (line) => conditions.some(([column, allowed]) => {
    const value = line[column]?.displayText;
    return !allowed.has(value?.toLowerCase() || null);
  });
  return new Map(ordered.map((record, offset) => {
    const row = start.row + offset;
    const manuallyHidden = handle.cellRect(index, row, start.column).h === 0 && !excluded(records[offset].line);
    return [row, manuallyHidden || excluded(record.line)];
  }));
}

export function sortedWorkbookParts({ parts, scope, handle, index, sheetId, keyColumn, direction }) {
  if (!scope.columns.some(({ index }) => index === keyColumn) || !["ascending", "descending"].includes(direction)) {
    throw new Error("Select a sort column and direction.");
  }
  const { range, tablePart, filter } = scope;
  const start = { ...range.start, row: range.start.row + 1 };
  const end = range.end;
  const sheets = workbookWorksheets(parts, handle.sheetInfo().sheetIds);
  const source = sheets.find((sheet) => sheet.sheetId === sheetId);
  if (!source?.part || !parts[source.part]) throw new Error("The selected worksheet part is unavailable.");
  const rows = read(handle, sheetId, start, end).map((line, offset) => ({ index: offset + start.row, line }));
  const key = keyColumn - start.column;
  const descending = direction === "descending";
  const ordered = [...rows].sort((a, b) => compare(a.line[key].value, b.line[key].value, descending));
  const permutation = { start, end, keyColumn, descending, tablePart,
    rows: new Map(ordered.map(({ index }, offset) => [index, start.row + offset])),
    visibility: visibilityFor(handle, index, rows, ordered, start, filter) };
  const output = { ...parts };
  for (const sheet of sheets) {
    output[sheet.part] = sortWorksheetPart(parts[sheet.part], sheet, source.name, permutation);
  }
  output["xl/workbook.xml"] = sortDefinedNames(parts["xl/workbook.xml"], sheets, source.name, permutation);
  if (tablePart) output[tablePart] = sortTablePart(parts[tablePart], permutation);
  removeCalculationChain(output);
  return { parts: output, range: address(start) + ":" + address(end), tablePart };
}
