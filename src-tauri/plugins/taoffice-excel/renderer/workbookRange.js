import { XLSX_COLUMNS, XLSX_ROWS } from "./workbook.js";

export const MAX_BATCH_CELLS = 4096;

export function rangeTarget(sheetId, start, end) {
  return { sheetId, range: { kind: "rowCol", start: { row: start.row, col: start.column }, end: { row: end.row, col: end.column } } };
}

export function rectangle(topLeft, rows, columns) {
  const { row, column } = topLeft;
  if (!Number.isSafeInteger(row) || !Number.isSafeInteger(column) || row < 0 || column < 0
    || rows < 1 || columns < 1 || rows * columns > MAX_BATCH_CELLS
    || row + rows > XLSX_ROWS || column + columns > XLSX_COLUMNS) {
    throw new Error("The range exceeds the workbook editing limit.");
  }
  return { row: row + rows - 1, column: column + columns - 1 };
}
