import { rectangle, rangeTarget, MAX_BATCH_CELLS } from "./workbookRange.js";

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

function splitContent(session, { index, sheetId, merges }, confirmed) {
  const after = [];
  let count = 0;
  let keepFormula = false;
  for (const range of merges) {
    const start = { row: range.start.row, column: range.start.col };
    const rows = range.end.row - range.start.row + 1;
    const columns = range.end.col - range.start.col + 1;
    const end = rectangle(start, rows, columns);
    count += rows * columns;
    if (count > MAX_BATCH_CELLS) throw new Error("The range exceeds the workbook editing limit.");
    const [[origin]] = session.readBlock(sheetId, start, start);
    if (origin.formula) {
      keepFormula = true;
      continue;
    }
    if (origin.value.kind === "empty") continue;
    after.push({ op: "setCellValues", target: rangeTarget(sheetId, start, end),
      values: Array.from({ length: rows }, () => Array(columns).fill(origin.value)) });
  }
  if (keepFormula && !confirmed) return { confirmation: "unmerge" };
  return { ops: merges.map((range) => ({ type: "unmergeCells", sheet: index, range })),
    after: keepFormula ? [] : after };
}

export function planMergeContent(session, input, confirmedRevision) {
  const { index, sheetId, start, end, merges, values, blocked, mode } = input;
  if (confirmedRevision !== undefined && confirmedRevision !== session.revision) {
    throw new Error("The worksheet has changed. Select the cells again.");
  }
  const confirmed = confirmedRevision !== undefined;
  if (blocked) throw new Error("Cells inside a table cannot be merged or filled.");
  if (mode === "fill") return splitContent(session, input, confirmed);
  if (merges.length) throw new Error("Unmerge the existing cells before merging this range.");
  if (start.row === end.row && start.column === end.column) return { ops: [] };
  const populated = values.flat().filter((cell) => cell.formula || cell.value.kind !== "empty");
  const hasFormula = populated.some((cell) => cell.formula);
  if (hasFormula && !confirmed) return { confirmation: "merge" };
  const before = [];
  if (hasFormula) {
    // Preserve the original formula object and its cached value in the upper-left cell.
    values.forEach((line, row) => line.forEach((cell, column) => {
      if ((row === 0 && column === 0) || (!cell.formula && cell.value.kind === "empty")) return;
      const point = { row: start.row + row, column: start.column + column };
      before.push({ op: "setCellInputs", target: rangeTarget(sheetId, point, point), inputs: [[""]] });
    }));
  } else if (populated.length) {
    const contents = populated.length === 1 ? populated[0].value
      : { kind: "text", value: populated.map((cell) => cell.displayText).join("\n") };
    if (contents.kind === "text" && contents.value.length > 32767) throw new Error("Merged text exceeds 32,767 characters.");
    const data = values.map((line) => line.map(() => ({ kind: "empty" })));
    data[0][0] = contents;
    before.push({ op: "setCellValues", target: rangeTarget(sheetId, start, end), values: data });
  }
  return { before, wrap: !hasFormula && populated.length > 1, ops: [{ type: "mergeCells", sheet: index,
    range: { start: { row: start.row, col: start.column }, end: { row: end.row, col: end.column } } }] };
}
