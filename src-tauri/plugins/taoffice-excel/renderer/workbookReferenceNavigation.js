import { COLUMNS, ROWS, XLSX_COLUMNS, XLSX_ROWS, moveInSheet } from "./workbook.js";

export function containsProjectedCell({ start, window }, { row, column }) {
  return row >= start.row && row < Math.min(start.row + ROWS, window.rows)
    && column >= start.column && column < Math.min(start.column + COLUMNS, window.columns);
}

export function advanceReferenceSelection(navigation, range) {
  const dimensions = { rows: XLSX_ROWS, columns: XLSX_COLUMNS, hiddenRows: range.window.hiddenRows };
  let changed = false;
  while (navigation.keys.length) {
    const key = navigation.keys[0];
    const vertical = key.key === "ArrowDown" || key.key === "ArrowUp";
    let next = navigation.awaiting ?? moveInSheet(key, navigation.last, dimensions);
    if (vertical && dimensions.hiddenRows?.includes(next.row) && next.row !== navigation.last.row) {
      next = moveInSheet(key, next, dimensions);
    }
    if (!containsProjectedCell(range, next)) {
      navigation.awaiting = next;
      return { changed, request: next };
    }
    navigation.awaiting = null;
    navigation.keys.shift();
    if (vertical && dimensions.hiddenRows?.includes(next.row)) continue;
    navigation.first = key.shiftKey ? navigation.first ?? navigation.last : next;
    navigation.last = next;
    changed = true;
  }
  return { changed };
}
