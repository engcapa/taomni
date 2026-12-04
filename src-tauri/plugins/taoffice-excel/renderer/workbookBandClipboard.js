import { translateFormulasOn } from "@betteroffice/xlsx";
import { cellKey, columnName, tsv, XLSX_COLUMNS, XLSX_ROWS } from "./workbook.js";
import { bandCells } from "./workbookBand.js";
import { a1Cell, referencedBandExtent } from "./workbookSortReferences.js";
import { workbookRangeAddress } from "./workbookTables.js";

const address = (point) => columnName(point.column) + (point.row + 1);
const target = (sheetId, point) => ({ sheetId, range: { kind: "a1", a1: address(point) } });
const axisPoint = (kind, index, offset) => kind === "row"
  ? { row: index, column: offset } : { row: offset, column: index };

export function captureWorkbookBand(session, band, limit) {
  session.checkRevision(band.revision, false);
  const cells = bandCells(session, band, limit).map((cell) => ({
    ...a1Cell(cell.anchor.a1), value: cell.value, formula: cell.formula, displayText: cell.displayText,
  }));
  const { kind, first, last } = band;
  const other = kind === "row" ? "column" : "row";
  const extent = cells.reduce((end, point) => Math.max(end, point[other]), 0);
  // TSV includes intervening blank cells. Bound that allocation independently of the sparse input.
  if ((last - first + 1) * (extent + 1) > 100000) throw new Error("The selection exceeds the clipboard text limit.");
  const start = axisPoint(kind, first, 0);
  const end = axisPoint(kind, last, extent);
  const display = new Map(cells.map((cell) => [cellKey(cell.row, cell.column), { value: cell.displayText }]));
  return { band, cells, text: tsv(display, start, end), origin: start,
    end: axisPoint(kind, last, (kind === "row" ? XLSX_COLUMNS : XLSX_ROWS) - 1) };
}

function checkWritableBand(session, band) {
  const { sheetId, kind, first, last } = band;
  const intersects = (start, end) => first <= end[kind] && last >= start[kind];
  const protectedTable = session.context.tableHeaders.some((table) => {
    if (table.sheetId !== sheetId || !intersects(table.start, table.end)) return false;
    if (kind === "column") return table.headers > 0 || table.totals > 0;
    return first < table.start.row + table.headers || last > table.end.row - table.totals;
  });
  if (protectedTable || session.context.pivots.some((pivot) => pivot.sheetId === sheetId && intersects(pivot.bounds.start, pivot.bounds.end))) {
    throw new Error("The range contains a table heading, total or PivotTable.");
  }
}

function movedBandExtent(session, band, minimum) {
  const result = session.handle.exportStructured({
    includeHiddenSheets: true, includeHiddenRows: true, includeHiddenColumns: true,
    includeDefinedNames: true, includeHiddenNames: true, maxCells: 100000, maxBytes: 16 << 20,
  });
  if (!result.ok || result.content.truncated) throw new Error("The workbook exceeds the formula reference scan limit.");
  const name = session.sheets.find((sheet) => sheet.sheetId === band.sheetId).name;
  let extent = minimum;
  for (const sheet of result.content.sheets) {
    for (const cell of sheet.cells) {
      if (cell.formula) extent = Math.max(extent, referencedBandExtent(cell.formula, sheet.anchor.sheet.name, name, band));
    }
  }
  for (const entry of result.content.definedNames) {
    extent = Math.max(extent, referencedBandExtent(entry.formula, entry.localSheet?.name, name, band));
  }
  return extent;
}

export function pasteWorkbookBand(session, { revision, sheetId, start, copy }, limit) {
  const index = session.checkWritableSheet(revision, sheetId);
  const { band, cells, cut } = copy;
  const { kind, first, last } = band;
  const offset = start[kind] - first;
  const destination = { sheetId, kind, first: first + offset, last: last + offset };
  const existing = bandCells(session, destination, limit);
  checkWritableBand(session, destination);
  if (cut) {
    session.checkWritableSheet(band.revision, band.sheetId);
    checkWritableBand(session, band);
    if (sheetId === band.sheetId) {
      if (!offset) return session.state();
      const other = kind === "row" ? "column" : "row";
      const occupied = Math.max(0, ...cells.map((point) => point[other]),
        ...existing.map((cell) => a1Cell(cell.anchor.a1)[other]));
      const source = workbookRangeAddress(copy.origin, axisPoint(kind, last, movedBandExtent(session, band, occupied)));
      const moved = session.handle.moveRange(index, source, address(axisPoint(kind, destination.first, 0)));
      if (moved.applied) session.advance({ styles: true });
      return session.state();
    }
  }

  const steps = [];
  if (cut) {
    for (const cell of cells) steps.push({ op: "setCellInputs", target: target(band.sheetId, cell), inputs: [[""]] });
  }
  const written = new Set();
  const formulas = [];
  const targets = [];
  for (const cell of cells) {
    const point = { row: cell.row, column: cell.column, [kind]: cell[kind] + offset };
    const dest = target(sheetId, point);
    written.add(dest.range.a1);
    if (cell.formula && !cut) {
      formulas.push({ formula: cell.formula, from: { row: cell.row, col: cell.column }, to: { row: point.row, col: point.column } });
      targets.push(dest);
    } else if (cell.formula) {
      steps.push({ op: "setFormulas", target: dest, formulas: [[cell.formula]] });
    } else {
      steps.push({ op: "setCellValues", target: dest, values: [[cell.value]] });
    }
  }
  // An empty source cell also replaces a populated destination beyond the source's last value.
  for (const cell of existing) {
    if (!written.has(cell.anchor.a1)) steps.push({ op: "setCellInputs",
      target: { sheetId, range: { kind: "a1", a1: cell.anchor.a1 } }, inputs: [[""]] });
  }
  if (formulas.length) {
    translateFormulasOn(session.handle, formulas).forEach((result, index) => {
      if (!result.ok) throw new Error("Cannot translate a copied formula: " + result.error);
      steps.push({ op: "setFormulas", target: targets[index], formulas: [[result.formula]] });
    });
  }
  return steps.length ? session.applyBatch(steps) : session.state();
}
