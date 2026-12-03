export function planCellMerge({ index, start, end, merges, values, blocked }) {
  const rows = end.row - start.row + 1;
  const columns = end.column - start.column + 1;
  if (!(rows > 0 && columns > 0)) throw new Error("Select a cell range to merge.");
  if (merges.length) return merges.map((range) => ({ type: "unmergeCells", sheet: index, range }));
  if (rows * columns < 2) return [];
  if (blocked) throw new Error("Cells inside a table cannot be merged.");
  const populated = values.some((line, row) => line.some((cell, column) => (row || column) && (cell.formula || cell.value?.kind !== "empty")));
  if (populated) throw new Error("Merging keeps only the upper-left value. Clear the other cells first.");
  return [{
    type: "mergeCells",
    sheet: index,
    range: { start: { row: start.row, col: start.column }, end: { row: end.row, col: end.column } },
  }];
}

export function selectionMerged(merges, start, end) {
  return Boolean(merges?.some((range) => range.start.row <= end.row && range.end.row >= start.row
    && range.start.col <= end.column && range.end.col >= start.column));
}
