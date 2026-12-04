import { XLSX_COLUMNS, XLSX_ROWS, columnName } from "./workbook.js";
import { a1Cell } from "./workbookSortReferences.js";

export function bandCells(session, { sheetId, kind, first, last }, limit) {
  const sheet = session.sheetIndex(sheetId);
  const isRow = kind === "row";
  if ((!isRow && kind !== "column") || !Number.isSafeInteger(first) || !Number.isSafeInteger(last)
    || first < 0 || last < first || last >= (isRow ? XLSX_ROWS : XLSX_COLUMNS)) {
    throw new Error("Invalid worksheet header selection.");
  }

  const range = isRow ? `A${first + 1}:XFD${last + 1}` : `${columnName(first)}1:${columnName(last)}${XLSX_ROWS}`;
  const result = session.handle.exportStructured({
    scope: [{ sheet, range }], includeHiddenRows: true, includeHiddenColumns: true,
    includeDefinedNames: false, maxCells: limit, maxBytes: 16 << 20,
  });
  if (!result.ok || result.content.truncated || !result.content.sheets.length) {
    throw new Error("The range exceeds the workbook editing limit.");
  }
  return result.content.sheets[0].cells;
}

export function workbookSelectionStats(cells) {
  let count = 0;
  let numbers = 0;
  let sum = 0;
  for (const cell of cells) {
    const value = cell.typedValue ?? cell.value;
    if (value.kind !== "empty" || cell.formula) count++;
    if (value.kind === "number") {
      numbers++;
      sum += value.value;
    }
  }
  return { count, numbers, sum };
}

export function workbookBandStats(session, input) {
  session.checkRevision(input.revision, false);
  return workbookSelectionStats(bandCells(session, input, 100000));
}

export function clearWorkbookBand(session, input, limit) {
  session.checkRevision(input.revision);
  const { sheetId } = input;
  const steps = [];
  for (const cell of bandCells(session, input, limit)) {
    if (!cell.formula && cell.value.kind === "empty") continue;
    const { a1 } = cell.anchor;
    const point = a1Cell(a1);
    if (session.restrictedTableCell(sheetId, point.row, point.column)) {
      throw new Error("The range contains a table heading, total or PivotTable.");
    }
    steps.push({ op: "setCellInputs", target: { sheetId, range: { kind: "a1", a1 } }, inputs: [[""]] });
  }
  return steps.length ? session.applyBatch(steps) : session.state();
}
