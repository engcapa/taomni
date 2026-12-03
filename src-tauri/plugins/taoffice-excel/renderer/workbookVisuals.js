import { cellKey } from "./workbook.js";
import { workbookRangeAddress } from "./workbookTables.js";

const imageTypes = { png: "image/png", jpeg: "image/jpeg", jpg: "image/jpeg", gif: "image/gif",
  bmp: "image/bmp", webp: "image/webp", svg: "image/svg+xml" };

function trackAt(offsets, indices, first, coordinate) {
  const last = offsets.length - 2;
  if (last < 0) return null;
  let i = offsets.findIndex((offset) => offset > coordinate) - 1;
  if (i < 0) i = coordinate < offsets[0] ? 0 : last;
  const extent = offsets[i + 1] - offsets[i];
  if (!(extent > 0)) return null;
  return { index: indices?.[i] ?? first + i, fraction: (coordinate - offsets[i]) / extent };
}

function tracks(grid, x, y) {
  const column = trackAt(grid.colOffsets, grid.colIndices, grid.startCol, x);
  const row = trackAt(grid.rowOffsets, grid.rowIndices, grid.startRow, y);
  return row && column ? { row, column } : null;
}

export function workbookVisuals(handle, index, start, end, cells, sheet, media, parts) {
  const merges = handle.mergedRanges(index, workbookRangeAddress(start, end));
  const pictures = [];
  if (!sheet?.tables?.length && !sheet?.objects?.some(({ kind }) => kind === "picture")) return { merges, pictures };
  const first = handle.cellRect(index, start.row, start.column);
  const last = handle.cellRect(index, end.row, end.column);
  const active = handle.sheetInfo().activeSheet;
  let frame;
  try {
    if (index !== active) handle.setActiveSheet(index);
    frame = handle.displayList({ x: first.x, y: first.y, width: Math.max(1, last.x + last.w - first.x),
      height: Math.max(1, last.y + last.h - first.y) });
  } finally {
    if (index !== active) handle.setActiveSheet(active);
  }
  const { grid, commands } = frame;
  if (!grid) return { merges, pictures };
  const lookup = new Map(cells.map((cell) => [cellKey(cell.row, cell.column), cell]));
  for (const command of commands) {
    if (command.op === "image") {
      const { assetId, x, y, w, h, crop, clip } = command;
      const type = imageTypes[assetId.split(".").pop().toLowerCase()];
      if (!type || w <= 0 || h <= 0) continue;
      const left = Math.max(x, clip?.x ?? x, 0);
      const top = Math.max(y, clip?.y ?? y, 0);
      const right = Math.min(x + w, clip ? clip.x + clip.w : Infinity, frame.width);
      const bottom = Math.min(y + h, clip ? clip.y + clip.h : Infinity, frame.height);
      if (right <= left || bottom <= top) continue;
      const from = tracks(grid, left, top);
      const to = tracks(grid, right - 0.001, bottom - 0.001);
      if (!from || !to) continue;
      if (!parts[assetId]) continue;
      if (!media.has(assetId)) media.set(assetId, new Blob([parts[assetId]], { type }));
      const object = sheet.objects.find((entry) => entry.part === assetId);
      const sourceWidth = 1 - (crop?.left ?? 0) - (crop?.right ?? 0);
      const sourceHeight = 1 - (crop?.top ?? 0) - (crop?.bottom ?? 0);
      if (sourceWidth <= 0 || sourceHeight <= 0) continue;
      pictures.push({ from, to, blob: media.get(assetId), alt: object?.altText || object?.name || "",
        crop: { x: (crop?.left ?? 0) + sourceWidth * (left - x) / w,
          y: (crop?.top ?? 0) + sourceHeight * (top - y) / h,
          w: sourceWidth * (right - left) / w, h: sourceHeight * (bottom - top) / h } });
      continue;
    }
    const paint = command.op === "fillRect" ? command : command.op === "text" ? command.clip : null;
    if (!paint) continue;
    const at = tracks(grid, paint.x + 0.01, paint.y + 0.01);
    if (!at) continue;
    const { row, column } = at;
    const cell = lookup.get(cellKey(row.index, column.index));
    if (!cell || row.fraction > 0.01 || column.fraction > 0.01) continue;
    const ending = tracks(grid, paint.x + paint.w - 0.01, paint.y + paint.h - 0.01);
    if (ending?.row.index !== row.index || ending.column.index !== column.index
      || ending.row.fraction < 0.99 || ending.column.fraction < 0.99) continue;
    if (command.op === "fillRect") cell.style = { ...cell.style, paper: command.color };
    else if (cell.style?.paper) cell.style.ink = command.color;
  }
  return { merges, pictures };
}
