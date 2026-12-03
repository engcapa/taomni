import { moveInSheet } from "./workbook.js";

export function mergedRangeAt(merges, { row, column }) {
  return merges?.find(({ start, end }) => row >= start.row && row <= end.row && column >= start.col && column <= end.col);
}

export function mergedOrigin(merges, point) {
  const range = mergedRangeAt(merges, point);
  return range ? { row: range.start.row, column: range.start.col } : point;
}

export function moveInMergedSheet(event, cursor, sheet) {
  const merge = mergedRangeAt(sheet.merges, cursor);
  if (!merge) return moveInSheet(event, cursor, sheet);
  const forwardColumn = event.key === "ArrowRight" || (event.key === "Tab" && !event.shiftKey);
  const forwardRow = event.key === "ArrowDown" || (event.key === "Enter" && !event.shiftKey);
  return moveInSheet(event, { column: forwardColumn ? merge.end.col : cursor.column,
    row: forwardRow ? merge.end.row : cursor.row }, sheet);
}
