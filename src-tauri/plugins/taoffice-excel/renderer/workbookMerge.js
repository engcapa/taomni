export function planCellMerge({ index, start, end, merges, values, blocked, mode = "toggle" }) {
  const rows = end.row - start.row + 1;
  const columns = end.column - start.column + 1;
  if (!(rows > 0 && columns > 0)) throw new Error("Select a cell range to merge.");
  if (mode === "unmerge" || (mode === "toggle" && merges.length)) {
    return merges.map((range) => ({ type: "unmergeCells", sheet: index, range }));
  }
  if (merges.length) throw new Error("Unmerge the existing cells before merging this range.");
  const across = mode === "across";
  if (rows * columns < 2 || (across && columns === 1)) return [];
  if (blocked) throw new Error("Cells inside a table cannot be merged.");
  const populated = values.some((line, row) => line.some((cell, column) =>
    (column > 0 || (!across && row > 0)) && (cell.formula || cell.value?.kind !== "empty")));
  if (populated) throw new Error(across
    ? "Merging across keeps the first value in each row. Clear the other cells first."
    : "Merging keeps only the upper-left value. Clear the other cells first.");
  return Array.from({ length: across ? rows : 1 }, (_, offset) => ({
    type: "mergeCells", sheet: index,
    range: { start: { row: start.row + offset, col: start.column },
      end: { row: across ? start.row + offset : end.row, col: end.column } },
  }));
}

export function applyCellMerges(handle, ops) {
  if (!handle.applyOps(ops).applied) throw new Error("The workbook could not change the merged range.");
}

export function selectionMerged(merges, start, end) {
  return Boolean(merges?.some((range) => range.start.row <= end.row && range.end.row >= start.row
    && range.start.col <= end.column && range.end.col >= start.column));
}
