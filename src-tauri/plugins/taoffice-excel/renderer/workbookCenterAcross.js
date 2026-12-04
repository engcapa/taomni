import { XLSX_COLUMNS } from "./workbook.js";
import { workbookRangeAddress } from "./workbookTables.js";
import { rangeTarget } from "./workbookRange.js";

// A centerContinuous run starts at a populated cell and stops at the next value or alignment change.
// Read beyond a page edge only when the visible row actually touches such a run.
export function projectCenterAcross(handle, sheet, sheetId, cells, pageWidth) {
  if (!cells.some((cell) => cell.style?.horizontalAlignment === "centerContinuous")) return;
  const widths = new Map();
  function width(column) {
    if (!widths.has(column)) {
      const px = handle.cellRect(sheet, 0, column).w;
      widths.set(column, px > 0 ? Math.max(24, Math.ceil(px)) : 0);
    }
    return widths.get(column);
  }
  for (let offset = 0; offset < cells.length; offset += pageWidth) {
    const row = cells.slice(offset, offset + pageWidth);
    const first = row[0].column;
    const last = row.at(-1).column;
    const blocks = new Map();
    function entry(column) {
      if (column >= first && column <= last) {
        const cell = row[column - first];
        return { centered: cell.style?.horizontalAlignment === "centerContinuous",
          occupied: !!cell.formula || cell.typedValue.kind !== "empty", text: cell.value };
      }
      const group = Math.floor(column / 64) * 64;
      if (!blocks.has(group)) {
        const start = { row: row[0].row, column: group };
        const end = { row: start.row, column: Math.min(group + 63, XLSX_COLUMNS - 1) };
        const { formats } = handle.captureFormat(sheet, workbookRangeAddress(start, end));
        const values = handle.readCells({ ranges: [rangeTarget(sheetId, start, end)] });
        if (!values.ok) throw new Error("Could not read the adjacent cell alignment.");
        blocks.set(group, values.ranges[0].cells[0].map((cell, i) => ({
          centered: formats[i].alignment.h === "CenterContinuous", occupied: !!cell.formula || cell.value.kind !== "empty", text: cell.displayText,
        })));
      }
      return blocks.get(group)[column - group];
    }
    for (let column = first; column <= last; column++) {
      if (!entry(column).centered || !width(column)) continue;
      let origin = column;
      if (!entry(origin).occupied) {
        // Only a continuation at the left edge can have an off-page source.
        if (row.some((cell) => cell.column < column && width(cell.column))) continue;
        while (origin > 0 && !entry(origin).occupied && entry(origin - 1).centered) origin--;
      }
      const source = entry(origin);
      if (!source.occupied || !width(origin)) continue;
      let limit = origin + 1;
      let total = width(origin);
      while (limit < XLSX_COLUMNS && entry(limit).centered && !entry(limit).occupied) total += width(limit++);
      let position = 0;
      for (let i = origin; i < limit; i++) {
        const cellWidth = width(i);
        if (i >= first && i <= last && cellWidth) {
          row[i - first].centerAcross = { text: source.text, origin, offset: position, width: total };
        }
        position += cellWidth;
      }
      column = limit - 1;
    }
  }
}
