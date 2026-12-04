import { worksheetPresentation, applyColorScales } from "./workbookColorScales.js";
import { workbookVisuals } from "./workbookVisuals.js";
import { zipOfficeParts } from "../../../crates/taomni-plugin-api/frontend/officeArchive.js";
import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { openWorkbook, translateFormulasOn } from "@betteroffice/xlsx";
import { unzipSync } from "fflate";
import { COLUMNS, ROWS, XLSX_COLUMNS, XLSX_ROWS, columnName, decodeAddress } from "./workbook.js";
import { WorkbookAutoFilters } from "./workbookAutoFilters.js";
import { projectCenterAcross } from "./workbookCenterAcross.js";
import { WorkbookCharts } from "./workbookCharts.js";
import { workbookWithoutChangedFilterNames } from "./workbookFilterXml.js";
import { sortedWorkbookParts, workbookSortScope } from "./workbookSort.js";
import { rectanglesOverlap } from "./workbookSortXml.js";
import { stageWorkbookTable, workbookRangeAddress } from "./workbookTables.js";
import { readWorkbookPivots, stageWorkbookPivot } from "./workbookPivotParts.js";
import { includesWorkbookPoint, pivotDestination, pivotHeaders, pivotWriteValues, sourcePivotTable,
  workbookPivotBounds, workbookPivotModel } from "./workbookPivots.js";
import { projectWorkbookStyles, workbookAppearanceTargets, workbookStylePatch } from "./workbookStyles.js";
import { ensureWorkbookStyles, stageWorkbookAppearance, workbookStylePart } from "./workbookAppearanceParts.js";
import { samePackageMetadata, workbookCalculationRefresh, workbookWithoutStaleChain } from "./workbookPackageParts.js";
import { applyStagingStructure, buildSheetMutationOp } from "./workbookStructure.js";
import { clearWorkbookBand } from "./workbookBand.js";
import { applyCellMerges, planCellMerge, planMergeContent } from "./workbookMerge.js";

import { rangeTarget, rectangle, MAX_BATCH_CELLS } from "./workbookRange.js";

export const MAX_WORKBOOK_BYTES = MAX_OFFICE_BYTES;
export { MAX_BATCH_CELLS } from "./workbookRange.js";
const LAST_ROW = XLSX_ROWS - 1;
const LAST_COLUMN = XLSX_COLUMNS - 1;
const MAX_CONTEXT_BYTES = 192 << 20;

function packageParts(bytes) {
  if (!bytes.byteLength || bytes.byteLength > MAX_WORKBOOK_BYTES) {
    throw new Error("Workbook preview is limited to 512 MiB.");
  }
  const names = new Set();
  let expanded = 0;
  return unzipSync(bytes, { filter(part) {
    if (part.name.endsWith("/")) return false;
    if (names.has(part.name) || part.name.split("/").some((segment) => !segment || segment === "..")
      || /[:\\\x00]/.test(part.name)) throw new Error("Invalid workbook package part.");
    names.add(part.name);
    expanded += part.originalSize;
    if (names.size > 8192 || expanded > (128 << 20) + bytes.length) throw new Error("Expanded workbook exceeds preview limits.");
    return true;
  } });
}

function samePart(a, b) {
  if (a.length === b.length && a.every((value, index) => value === b[index])) return true;
  // The engine normalizes the line break following the XML declaration.
  // Compare that serialization change only after checking both byte streams.
  if (Math.abs(a.length - b.length) > 2 || a[0] !== 60 || b[0] !== 60) return false;
  const decoder = new TextDecoder("utf-8", { fatal: true });
  try {
    const normalize = (part) => decoder.decode(part).replace(/^(<\?xml\s[^?]*\?>)\r?\n/u, "$1");
    return normalize(a) === normalize(b);
  } catch {
    return false;
  }
}

function checkedResult(result) {
  if (!result.ok) throw new Error(result.failures?.map((failure) => failure.code).join(", ") || "The workbook rejected this operation.");
  return result;
}

function applyWorkbookEdits(handle, request) {
  checkedResult(handle.validateEdits(request));
  return checkedResult(handle.applyEdits(request));
}

function address(row, column) {
  return columnName(column) + (row + 1);
}

function workbookContext(bytes) {
  const base = packageParts(bytes);
  const handle = openWorkbook(bytes);
  try {
    const catalog = checkedResult(handle.readCells({ ranges: [] }));
    const sheets = catalog.sheets.filter(({ visibility, kind }) => (!visibility || visibility === "visible") && kind === "worksheet");
    const structure = handle.exportStructured({ maxCells: 4096, maxBytes: 4 << 20 });
    if (!structure.ok || !sheets.length) throw new Error("The workbook has no accessible worksheet model.");
    const tableHeaders = structure.content.sheets.flatMap((sheet) => sheet.tables.map((table) => {
      const [start, end = start] = table.anchor.a1.split(":").map(decodeAddress);
      return { sheetId: table.anchor.sheet.sheetId, start, end, headers: table.headerRows, totals: table.totalsRows };
    }));
    const autoFilters = new WorkbookAutoFilters(handle, base, structure.content.sheets);
    const normalIndex = Math.max(0, handle.sheetInfo().sheetIds.indexOf(sheets[0].sheetId));
    const corner = handle.captureFormat(normalIndex, "XFD1048576:XFD1048576").formats[0];
    const normalFont = corner?.font ? { name: corner.font.name ?? null, size_pt: corner.font.size_pt ?? null } : null;
    const defaultStyle = {
      fontFamily: normalFont?.name || "Calibri",
      fontSize: Number.isFinite(normalFont?.size_pt) ? normalFont.size_pt : 11,
    };
    return { base, handle, sheets, tableHeaders, autoFilters, normalFont, defaultStyle,
      sheetPresentation: new Map(), visualSheets: new Map(structure.content.sheets.map((sheet) => [sheet.anchor.sheet.sheetId, sheet])), media: new Map(),
      pivots: readWorkbookPivots(base, autoFilters.parts),
      size: Object.values(base).reduce((size, bytes) => size + bytes.byteLength, 0),
      readOnly: Object.keys(base).some((name) => name.toLowerCase().startsWith("_xmlsignatures/")),
      charts: new WorkbookCharts(handle, base), version: catalog.version };
  } catch (error) {
    handle.dispose();
    throw error;
  }
}

export class WorkbookSession {
  constructor(bytes) {
    const context = workbookContext(bytes);
    this.revision = 0;
    this.states = [{ context, identity: 0, styles: false, filters: new Map(), charts: [], engineDepth: 0 }];
    this.position = 0;
    this.version = context.version;
  }

  get context() { return this.states[this.position].context; }
  get base() { return this.context.base; }
  get handle() { return this.context.handle; }
  get sheets() { return this.context.sheets; }
  get readOnly() { return this.context.readOnly; }
  get autoFilters() { return this.context.autoFilters; }
  get charts() { return this.context.charts; }

  describe() {
    return { sheets: this.sheets, readOnly: this.readOnly, defaultStyle: this.context.defaultStyle, ...this.state() };
  }

  dispose() {
    for (const context of this.contexts()) context.handle.dispose();
  }

  contexts() {
    return new Set(this.states.map(({ context }) => context));
  }

  state() {
    return { revision: this.revision, identity: this.states[this.position].identity,
      sheets: this.sheets,
      canUndo: this.position > 0, canRedo: this.position + 1 < this.states.length };
  }

  view({ sheetId, row, column, pointing = false }) {
    const index = this.sheetIndex(sheetId);
    const { usedRange } = this.handle.selectionData(index, 0, 0, "usedRange");
    const rows = XLSX_ROWS;
    const columns = XLSX_COLUMNS;
    const usedEnd = pointing ? undefined : { row: usedRange?.bottom ?? 0, column: usedRange?.right ?? 0 };
    const end = rectangle({ row, column }, Math.min(ROWS, rows - row), Math.min(COLUMNS, columns - column));
    const { ranges, calculation } = checkedResult(this.handle.readCells({ ranges: [rangeTarget(sheetId, { row, column }, end)] }));
    const styles = projectWorkbookStyles(this.handle, index, { row, column }, end, this.context.normalFont);
    const { frozenRows, frozenCols } = this.handle.sheetInfoFor(index);
    const hiddenColumns = [];
    const columnWidths = [];
    for (let offset = 0; offset <= end.column - column; offset++) {
      const width = this.handle.cellRect(index, 0, column + offset).w;
      if (width === 0) hiddenColumns.push(column + offset);
      columnWidths.push(Math.max(24, Math.ceil(width)));
    }
    const hiddenRows = [];
    const rowHeights = [];
    for (let current = row; current <= end.row; current++) {
      const height = this.handle.cellRect(index, current, column).h;
      rowHeights.push(Math.ceil(height));
      if (height === 0) hiddenRows.push(current);
    }
    const cells = ranges[0].cells.flatMap((line, offset) => line.map((cell, horizontal) => {
      const rowIndex = row + offset;
      const columnIndex = column + horizontal;
      const tableMetadata = this.restrictedTableCell(sheetId, rowIndex, columnIndex);
      return { row: rowIndex, column: columnIndex, value: cell.displayText, input: this.handle.cell(index, rowIndex, columnIndex).input,
        style: styles[offset * columnWidths.length + horizontal],
        formula: cell.formula, typedValue: cell.value, tableMetadata, editType: !this.readOnly && !tableMetadata && this.sheets.some(
          (sheet) => sheet.sheetId === sheetId && sheet.editable) ? "input" : undefined };
    }));
    projectCenterAcross(this.handle, index, sheetId, cells, columnWidths.length);
    const sheet = this.sheets.find((entry) => entry.sheetId === sheetId);
    const charts = this.charts.view(this.states[this.position].charts, sheet, index, { row, column }, end);
    const pivots = this.context.pivots.filter((pivot) => pivot.sheetId === sheetId);
    const visuals = workbookVisuals(this.handle, index, { row, column }, end, cells, this.context.visualSheets.get(sheetId), this.context.media, this.base);
    const presentation = this.context.sheetPresentation;
    if (!presentation.has(sheetId)) {
      const part = this.autoFilters.parts.get(sheetId);
      presentation.set(sheetId, part && this.base[part] ? worksheetPresentation(this.base[part]) : { gridlines: true, scales: [] });
    }
    const { gridlines, scales } = presentation.get(sheetId);
    applyColorScales(scales, cells, { row, column }, end, this.revision, (rule) => {
      // Large source ranges retain the engine's paint without an unbounded worksheet scan.
      if ((rule.end.row - rule.start.row + 1) * (rule.end.column - rule.start.column + 1) > MAX_BATCH_CELLS) return null;
      return this.readBlock(sheetId, rule.start, rule.end).flatMap((line) =>
        line.flatMap(({ value }) => value.kind === "number" ? [value.value] : []));
    });
    return { ...visuals, gridlines, rows, columns, usedEnd, cells, frozenRows, frozenCols, columnWidths, hiddenColumns, hiddenRows, rowHeights, charts, pivots,
      autoFilter: this.autoFilters.project(this.states[this.position].filters, sheetId, index),
      tableFilters: this.autoFilters.projectTables(this.states[this.position].filters, sheetId, index),
      recalculated: !calculation.limitedCells.length && !calculation.unevaluatedCells?.length && !calculation.truncated,
      ...this.state() };
  }

  clearBand(input) {
    return clearWorkbookBand(this, input, MAX_BATCH_CELLS);
  }

  apply({ revision, sheetId, start, inputs }) {
    this.checkRevision(revision);
    this.sheetIndex(sheetId);
    if (!Array.isArray(inputs) || !Array.isArray(inputs[0])) throw new Error("Enter a rectangular cell range.");
    const rows = inputs.length;
    const columns = inputs[0].length;
    const end = rectangle(start, rows, columns);
    for (let row = 0; row < rows; row++) {
      if (inputs[row].length !== columns) throw new Error("Enter a rectangular cell range.");
      for (let column = 0; column < columns; column++) {
        if (typeof inputs[row][column] !== "string" || inputs[row][column].length > 32767
          || this.restrictedTableCell(sheetId, start.row + row, start.column + column)) {
          throw new Error("The range contains a table heading, total or invalid input.");
        }
      }
    }
    return this.applyBatch([{ op: "setCellInputs", target: rangeTarget(sheetId, start, end), inputs }]);
  }

  pasteSelection({ revision, sheetId, start, copy }) {
    this.checkRevision(revision);
    this.sheetIndex(sheetId);
    const { origin, inputs, cut } = copy;
    const width = inputs[0]?.length ?? 0;
    rectangle(origin, inputs.length, width);
    rectangle(start, inputs.length, width);
    if (cut && cut.sheetId === sheetId && cut.start.row === start.row && cut.start.column === start.column) {
      return this.state();
    }
    const formulas = [];
    const steps = [];
    const targets = [];
    if (cut) {
      this.sheetIndex(cut.sheetId);
      const destEnd = { row: start.row + inputs.length - 1, column: start.column + width - 1 };
      for (let row = cut.start.row; row <= cut.end.row; row++) {
        for (let column = cut.start.column; column <= cut.end.column; column++) {
          if (this.restrictedTableCell(cut.sheetId, row, column)) {
            throw new Error("The range contains a table heading or total.");
          }
          const overlaps = cut.sheetId === sheetId && row >= start.row && row <= destEnd.row
            && column >= start.column && column <= destEnd.column;
          if (!overlaps) {
            steps.push({ op: "setCellInputs", target: rangeTarget(cut.sheetId, { row, column }, { row, column }), inputs: [[""]] });
          }
        }
      }
    }
    inputs.forEach((line, row) => {
      if (line.length !== width) throw new Error("Enter a rectangular cell range.");
      line.forEach(({ value, formula }, column) => {
        const point = { row: start.row + row, column: start.column + column };
        if (this.restrictedTableCell(sheetId, point.row, point.column)) {
          throw new Error("The range contains a table heading or total.");
        }
        const target = rangeTarget(sheetId, point, point);
        if (formula) {
          if (cut) {
            steps.push({ op: "setFormulas", target, formulas: [[formula]] });
          } else {
            targets.push(target);
            formulas.push({ formula,
              from: { row: origin.row + row, col: origin.column + column },
              to: { row: point.row, col: point.column } });
          }
        } else {
          steps.push({ op: "setCellValues", target, values: [[value]] });
        }
      });
    });
    if (formulas.length) {
      translateFormulasOn(this.handle, formulas).forEach((result, index) => {
        if (!result.ok) throw new Error("Cannot translate a copied formula: " + result.error);
        steps.push({ op: "setFormulas", target: targets[index], formulas: [[result.formula]] });
      });
    }
    return this.applyBatch(steps);
  }

  findText({ revision, sheetId, query, range, limit = 500 }) {
    this.checkRevision(revision, false);
    this.sheetIndex(sheetId);
    if (typeof query !== "string" || !query.length || query.length > 512) {
      throw new Error("Enter a search term of up to 512 characters.");
    }
    return checkedResult(this.handle.findText({ text: query, sheetIds: [sheetId], range, limit }));
  }

  findNext({ revision, sheetId, query, cursor: { row, column } }) {
    const blocks = [
      [{ row, column: column + 1 }, { row, column: LAST_COLUMN }],
      [{ row: row + 1, column: 0 }, { row: LAST_ROW, column: LAST_COLUMN }],
      [{ row: 0, column: 0 }, { row: row - 1, column: LAST_COLUMN }],
      [{ row, column: 0 }, { row, column }],
    ];
    for (const [start, end] of blocks) {
      if (start.row > end.row || start.column > end.column) continue;
      const range = rangeTarget(sheetId, start, end);
      const { matches } = this.findText({ revision, sheetId, query, range, limit: 1 });
      if (matches.length) return matches[0].cell;
    }
    return null;
  }

  replaceText({ revision, sheetId, query, replacement }) {
    this.checkRevision(revision);
    const { matches, truncated } = this.findText({ revision, sheetId, query });
    if (truncated) throw new Error("Narrow the search before replacing more than 500 matches.");
    if (typeof replacement !== "string" || replacement.length > 32767) throw new Error("The replacement is too long.");
    const literal = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "giu");
    const steps = [];
    for (const { cell } of matches) {
      if (this.restrictedTableCell(sheetId, cell.row, cell.col)) continue;
      const point = { row: cell.row, column: cell.col };
      const target = rangeTarget(sheetId, point, point);
      const original = checkedResult(this.handle.readCells({ ranges: [target] })).ranges[0].cells[0][0];
      if (original.formula || original.value.kind !== "text") continue;
      const value = original.value.value.replace(literal, () => replacement);
      if (value === original.value.value) continue;
      if (value.length > 32767) throw new Error("A replaced cell would exceed 32,767 characters.");
      steps.push({ op: "setCellValues", target, values: [[{ kind: "text", value }]] });
    }
    return { state: steps.length ? this.applyBatch(steps) : this.state(), replaced: steps.length };
  }

  format({ revision, sheetId, start, end, format }) {
    this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    if (!["automatic", "currency", "percent", "increaseDecimal", "decreaseDecimal"].includes(format)) {
      throw new Error("Choose a supported number format.");
    }
    const style = format === "percent" ? { type: "custom", pattern: "0%" } : format;
    return this.applyBatch([{ op: "setNumberFormat", target: rangeTarget(sheetId, start, end), format: style }], true);
  }

  style({ revision, sheetId, start, end, field, value }) {
    const index = this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    const patch = workbookStylePatch(field, value);
    if (field === "underline" || field === "verticalAlignment" || (field === "horizontalAlignment" && value === "centerContinuous")) {
      const targets = workbookAppearanceTargets(this.handle, index, start, end, field, value);
      if (!targets.size) return this.state();
      const parts = packageParts(this.save({ revision }));
      stageWorkbookAppearance(parts, { sheetPath: this.autoFilters.parts.get(sheetId), targets, field, value });
      this.adoptPackage(parts, (context) => {
        if (workbookAppearanceTargets(context.handle, index, start, end, field, value).size) {
          throw new Error("The saved cell formatting could not be reopened.");
        }
      });
      return this.state();
    }
    const steps = [{ op: "patchStyle", target: rangeTarget(sheetId, start, end), patch }];
    if (field === "border" && !workbookStylePart(this.base)) {
      if (patch.border.preset === "none") return this.state();
      const parts = packageParts(this.save({ revision }));
      ensureWorkbookStyles(parts, this.autoFilters.parts.get(sheetId));
      this.adoptPackage(parts, ({ handle, version }) => {
        if (!applyWorkbookEdits(handle, { expectVersion: version, steps }).applied) {
          throw new Error("Could not apply the selected cell borders.");
        }
      }, { styles: true });
      return this.state();
    }
    return this.applyBatch(steps, true);
  }

  mergeCells({ revision, sheetId, start, end, mode = "toggle", confirmedRevision }) {
    const index = this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    const merges = this.handle.mergedRanges(index, workbookRangeAddress(start, end));
    const selection = { start, end };
    const blocked = this.context.tableHeaders.some((table) => table.sheetId === sheetId && rectanglesOverlap(table, selection))
      || this.context.pivots.some((pivot) => pivot.sheetId === sheetId && rectanglesOverlap(pivot.bounds, selection));
    const content = mode === "content" || mode === "fill";
    const values = mode === "unmerge" || merges.length || blocked ? [] : this.readBlock(sheetId, start, end);
    const input = { index, sheetId, start, end, merges, blocked, mode, values };
    const plan = content ? planMergeContent(this, input, confirmedRevision) : { ops: planCellMerge(input) };
    if (plan.confirmation) return { state: this.state(), confirmation: plan.confirmation };
    if (!plan.ops.length) return this.state();
    if (mode === "center" || content) {
      const parts = packageParts(this.save({ revision }));
      const centered = mode === "center";
      const styles = centered || plan.wrap;
      if (styles) ensureWorkbookStyles(parts, this.autoFilters.parts.get(sheetId));
      this.adoptPackage(parts, ({ handle }) => {
        const change = (steps) => {
          if (steps?.length) applyWorkbookEdits(handle, {
            expectVersion: checkedResult(handle.readCells({ ranges: [] })).version, steps,
          });
        };
        change(plan.before);
        if (styles) change([{ op: "patchStyle", target: rangeTarget(sheetId, start, start),
          patch: centered ? { horizontalAlignment: "center" } : { textWrapping: "wrap" } }]);
        applyCellMerges(handle, plan.ops);
        change(plan.after);
      }, { styles });
    } else {
      applyCellMerges(this.handle, plan.ops);
      this.advance();
    }
    return this.state();
  }

  freeze({ revision, sheetId, frozen }) {
    this.checkRevision(revision);
    const index = this.sheetIndex(sheetId);
    const pane = frozen ? { rows: 1, cols: 1, top_left: { row: 1, col: 1 } } : null;
    const result = this.handle.applyOps([{ type: "setFreezePane", sheet: index, pane }]);
    if (result.applied) this.advance();
    return this.state();
  }

  resize({ revision, sheetId, first, last, width }) {
    this.checkRevision(revision);
    const index = this.sheetIndex(sheetId);
    if (!Number.isFinite(width) || width < 3 || width > 60) throw new Error("Enter a column width between 3 and 60.");
    rectangle({ row: 0, column: first }, 1, last - first + 1);
    const operations = Array.from({ length: last - first + 1 }, (_, offset) => (
      { type: "setColWidth", sheet: index, col: first + offset, width }
    ));
    if (this.handle.applyOps(operations).applied) this.advance();
    return this.state();
  }

  setRowHeight({ revision, sheetId, first, last, height }) {
    const index = this.checkWritableSheet(revision, sheetId);
    if (!Number.isFinite(height) || height < 6 || height > 409) throw new Error("Enter a row height between 6 and 409.");
    rectangle({ row: first, column: 0 }, last - first + 1, 1);
    const operations = Array.from({ length: last - first + 1 }, (_, offset) => (
      { type: "setRowHeight", sheet: index, row: first + offset, height }
    ));
    if (this.handle.applyOps(operations).applied) this.advance();
    return this.state();
  }

  setRowsHidden({ revision, sheetId, rows, hidden }) {
    const index = this.checkWritableSheet(revision, sheetId);
    if (!Array.isArray(rows) || !rows.length) return this.state();
    const operations = rows.map((row) => ({ type: "setRowVisibility", sheet: index, row, hidden: Boolean(hidden) }));
    if (this.handle.applyOps(operations).applied) this.advance();
    return this.state();
  }

  setColumnsHidden({ revision, sheetId, columns, hidden }) {
    const index = this.checkWritableSheet(revision, sheetId);
    if (!Array.isArray(columns) || !columns.length) return this.state();
    const operations = columns.map((col) => ({ type: "setColVisibility", sheet: index, col, hidden: Boolean(hidden) }));
    if (this.handle.applyOps(operations).applied) this.advance();
    return this.state();
  }

  mutateRowsOrColumns({ revision, sheetId, op, at, count = 1 }) {
    const index = this.checkWritableSheet(revision, sheetId);
    if (!["insertRows", "deleteRows", "insertCols", "deleteCols"].includes(op)
      || !Number.isInteger(at) || at < 0 || !Number.isInteger(count) || count < 1 || count > 64) {
      throw new Error("Invalid row or column operation.");
    }
    return this.adoptStructure([{ type: op, sheet: index, at, count }], { allowSheetChange: false });
  }

  mutateSheet({ revision, action, index, to, name }) {
    this.checkRevision(revision);
    const ops = buildSheetMutationOp({
      action, index, to, name, sheets: this.sheets,
      allNames: this.handle.sheetInfo().sheetNames,
      resolveIndex: (visibleIndex) => {
        const target = this.sheets[visibleIndex];
        if (!target) throw new Error("The worksheet is unavailable.");
        return this.sheetIndex(target.sheetId);
      },
    });
    return ops ? this.adoptStructure(ops, { allowSheetChange: true }) : this.state();
  }

  adoptStructure(ops, { allowSheetChange = false } = {}) {
    const bytes = applyStagingStructure({
      currentBytes: this.save({ revision: this.revision }),
      ops, openWorkbook, packageParts, samePart, samePackageMetadata,
    });
    const context = workbookContext(bytes);
    try {
      if (!allowSheetChange) {
        const sameSheets = this.sheets.length === context.sheets.length && this.sheets.every(({ sheetId, name }, idx) =>
          sheetId === context.sheets[idx].sheetId && name === context.sheets[idx].name);
        if (!sameSheets) throw new Error("The workbook operation did not preserve the worksheet list.");
      }
      this.advance({ context, filters: new Map(), charts: [], engineChanged: false });
    } catch (error) {
      context.handle.dispose();
      throw error;
    }
    return this.state();
  }

  toggleFilter({ revision, sheetId, start, end }) {
    const index = this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    const filters = this.states[this.position].filters;
    const change = this.autoFilters.toggle(filters, sheetId, index, start, end);
    return this.applyFilter(filters, change);
  }

  filterValues({ revision, sheetId, column, tableKey }) {
    const index = this.checkWritableSheet(revision, sheetId);
    const { current, values } = this.autoFilters.values(this.states[this.position].filters, sheetId, index, column, tableKey);
    return { current, values };
  }

  applyColumnFilter({ revision, sheetId, column, selected, tableKey }) {
    const index = this.checkWritableSheet(revision, sheetId);
    const filters = this.states[this.position].filters;
    const change = this.autoFilters.set(filters, sheetId, index, column, selected, tableKey);
    return change ? this.applyFilter(filters, change) : this.state();
  }

  checkWritableSheet(revision, sheetId) {
    this.checkRevision(revision);
    const index = this.sheetIndex(sheetId);
    if (!this.sheets.find((sheet) => sheet.sheetId === sheetId).editable) throw new Error("This worksheet is read only.");
    return index;
  }

  applyFilter(filters, { filter, ops }) {
    const engineChanged = !!ops.length && this.handle.applyOps(ops).applied;
    if (ops.length && !engineChanged) throw new Error("The workbook rejected the AutoFilter change.");
    this.advance({ filters: new Map(filters).set(filter.key, filter), engineChanged });
    return this.state();
  }

  insertColumnChart({ revision, sheetId, start, end }) {
    this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    const sheet = this.sheets.find((entry) => entry.sheetId === sheetId);
    const chart = this.charts.insert(sheet, start, end, this.autoFilters.parts.get(sheetId), "new-" + (this.revision + 1));
    const charts = [...this.states[this.position].charts, chart];
    this.advance({ charts, engineChanged: false });
    return this.state();
  }

  createTable({ revision, sheetId, start, end, name }) {
    this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    if (start.row >= end.row) throw new Error("Select a header row and at least one data row.");
    if (this.context.tableHeaders.some((table) => table.sheetId === sheetId && rectanglesOverlap(table, { start, end }))) {
      throw new Error("The selected cells already overlap an Excel table.");
    }
    const headerEnd = { row: start.row, column: end.column };
    const { ranges } = checkedResult(this.handle.readCells({ ranges: [rangeTarget(sheetId, start, headerEnd)] }));
    const headers = ranges[0].cells[0].map(({ value, formula }) => value.kind === "text" && !formula ? value.value : "");
    const parts = packageParts(this.save({ revision }));
    const { name: tableName, path } = stageWorkbookTable(parts, {
      sheetPart: this.autoFilters.parts.get(sheetId), start, end, requested: name, headers,
    });
    this.adoptPackage(parts, (context) => {
      const expected = workbookRangeAddress(start, end);
      if (!context.autoFilters.tableFilters(new Map(), sheetId).some((table) => table.part === path && table.range === expected)) {
        throw new Error("The new Excel table could not be reopened.");
      }
    });
    return { state: this.state(), name: tableName };
  }

  pivotOptions({ revision, sheetId, start, end }) {
    this.checkWritableSheet(revision, sheetId);
    const range = this.pivotRange(sheetId, start, end);
    const headers = pivotHeaders(this.readBlock(sheetId, range.start, { ...range.end, row: range.start.row })[0]);
    return { headers, destination: pivotDestination(range), source: workbookRangeAddress(range.start, range.end) };
  }

  createPivot({ revision, sheetId, start, end, group, value, destination }) {
    this.checkWritableSheet(revision, sheetId);
    const range = this.pivotRange(sheetId, start, end);
    const names = new Set(this.context.pivots.map(({ name }) => name?.toUpperCase()));
    let index = 1;
    while (names.has(`PIVOTTABLE${index}`)) index++;
    return this.writePivot({ revision, sheetId, range, group, value, destination, name: `PivotTable${index}` });
  }

  refreshPivot({ revision, sheetId, path }) {
    this.checkWritableSheet(revision, sheetId);
    const existing = this.context.pivots.find((pivot) => pivot.sheetId === sheetId && pivot.path === path);
    const sheet = this.sheets.find((sheet) => sheet.sheetId === sheetId);
    if (!existing?.source || existing.source.name !== sheet.name
      || this.context.pivots.some((pivot) => pivot.cacheId === existing.cacheId && pivot !== existing)) {
      throw new Error("This pivot uses an unsupported source or a shared cache.");
    }
    const range = existing.source;
    this.checkPivotRange(range);
    const { group, value } = existing.source;
    return this.writePivot({ revision, sheetId, range, group, value, destination: address(existing.bounds.start.row, existing.bounds.start.column),
      name: existing.name, existing });
  }

  pivotRange(sheetId, start, end) {
    const range = sourcePivotTable(this.autoFilters.tableFilters(this.states[this.position].filters, sheetId), start, end);
    this.checkPivotRange(range);
    return range;
  }

  checkPivotRange({ start, end }) {
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    if (start.row >= end.row || start.column >= end.column) throw new Error("The pivot source needs column headings and data.");
  }

  readBlock(sheetId, start, end) {
    return checkedResult(this.handle.readCells({ ranges: [rangeTarget(sheetId, start, end)] })).ranges[0].cells;
  }

  writePivot({ revision, sheetId, range, group, value, destination, name, existing }) {
    const sheet = this.sheets.find((entry) => entry.sheetId === sheetId);
    const model = workbookPivotModel(this.readBlock(sheetId, range.start, range.end), { group, value, sheetName: sheet.name, range, name });
    const bounds = workbookPivotBounds(destination, model.output.length);
    this.checkPivotDestination(sheetId, bounds, existing);
    const { start, end, values } = pivotWriteValues(model, bounds, existing?.bounds);
    const staging = openWorkbook(this.save({ revision }));
    try {
      const { version } = checkedResult(staging.readCells({ ranges: [] }));
      const request = { expectVersion: version, steps: [{ op: "setCellValues", target: rangeTarget(sheetId, start, end), values }] };
      checkedResult(staging.validateEdits(request));
      checkedResult(staging.applyEdits(request));
      const snapshot = staging.saveWithWarnings();
      if (snapshot.warnings.length) throw new Error("The pivot table could not preserve the worksheet.");
      const parts = packageParts(snapshot.bytes);
      const path = stageWorkbookPivot(parts, model, this.autoFilters.parts.get(sheetId), bounds, existing);
      this.adoptPackage(parts, (context) => {
        if (!context.pivots.some((item) => item.path === path && item.sheetId === sheetId && item.source)) {
          throw new Error("The saved pivot table could not be reopened.");
        }
      });
    } finally {
      staging.dispose();
    }
    return { state: this.state(), name };
  }

  checkPivotDestination(sheetId, bounds, existing) {
    if (this.context.tableHeaders.some((table) => table.sheetId === sheetId && rectanglesOverlap(table, bounds))
      || this.context.pivots.some((item) => item.sheetId === sheetId && item !== existing && rectanglesOverlap(item.bounds, bounds))) {
      throw new Error("The pivot destination overlaps an existing table.");
    }
    const { start, end } = bounds;
    const output = this.readBlock(sheetId, start, end);
    const occupied = output.some((row, y) => row.some((cell, x) =>
      (cell.value.kind !== "empty" || cell.formula) && (!existing || !includesWorkbookPoint(existing.bounds, {
        row: start.row + y, column: start.column + x,
      }))));
    if (occupied) throw new Error("The pivot destination contains existing worksheet data.");
  }

  sortScope({ revision, sheetId, start, end, cursor }) {
    const index = this.checkWritableSheet(revision, sheetId);
    rectangle(start, end.row - start.row + 1, end.column - start.column + 1);
    return workbookSortScope({ handle: this.handle, autoFilters: this.autoFilters,
      filters: this.states[this.position].filters, index, sheetId, start, end, cursor });
  }

  sortOptions(request) {
    const { columns, defaultColumn } = this.sortScope(request);
    return { columns, defaultColumn };
  }

  sortRows(request) {
    const { revision, sheetId, keyColumn, direction } = request;
    const scope = this.sortScope(request);
    const parts = packageParts(this.save({ revision }));
    const sorted = sortedWorkbookParts({ parts, scope, handle: this.handle, index: this.sheetIndex(sheetId),
      sheetId, keyColumn, direction });
    this.adoptPackage(sorted.parts, (context) => {
      const calculation = context.handle.recalculate();
      if (calculation.truncated) throw new Error("Sorting exceeded the calculation budget. Try a smaller worksheet.");
    });
    return this.state();
  }

  adoptPackage(parts, verify, { styles = false } = {}) {
    const context = workbookContext(zipOfficeParts(parts));
    try {
      const sameSheets = this.sheets.length === context.sheets.length && this.sheets.every(({ sheetId, name }, index) =>
        sheetId === context.sheets[index].sheetId && name === context.sheets[index].name);
      if (!sameSheets) throw new Error("The workbook operation did not preserve the worksheet list.");
      verify(context);
      this.advance({ context, styles, filters: new Map(), charts: [], engineChanged: false });
    } catch (error) {
      context.handle.dispose();
      throw error;
    }
  }

  applyBatch(steps, styles = false) {
    const request = { expectVersion: this.version, steps };
    const result = applyWorkbookEdits(this.handle, request);
    if (result.receipts?.some((receipt) => receipt.changed)
      || this.handle.historyState().undoDepth > this.states[this.position].engineDepth) {
      this.advance({ styles });
    }
    return this.state();
  }

  advance({ styles = false, filters, charts, engineChanged = true, context = this.context } = {}) {
    const previous = this.states[this.position];
    const contextChanged = context !== previous.context;
    const abandoned = contextChanged || this.position + 1 < this.states.length ? this.contexts() : null;
    const version = checkedResult(context.handle.readCells({ ranges: [] })).version;
    this.position++;
    this.states.length = this.position;
    this.states.push({ context, identity: ++this.revision, styles: (!contextChanged && previous.styles) || styles,
      filters: filters ?? previous.filters, charts: charts ?? previous.charts,
      engineChanged, engineDepth: context.handle.historyState().undoDepth });
    if (abandoned) {
      const retained = this.contexts();
      let total = [...retained].reduce((sum, book) => sum + book.size, 0);
      for (const book of retained) {
        if ((total <= MAX_CONTEXT_BYTES && retained.size <= 8) || retained.size <= 2) break;
        const removed = this.states.findIndex((state) => state.context !== book);
        this.states.splice(0, removed);
        this.position -= removed;
        total -= book.size;
        retained.delete(book);
      }
      for (const book of abandoned) if (!retained.has(book)) book.handle.dispose();
    }
    this.version = version;
  }

  move({ revision, direction }) {
    this.checkRevision(revision);
    if (direction !== "undo" && direction !== "redo") throw new Error("Invalid history command.");
    const next = this.position + (direction === "undo" ? -1 : 1);
    if (!this.states[next]) return this.state();
    const step = this.states[direction === "undo" ? this.position : next];
    if (step.engineChanged && !step.context.handle[direction]().applied) throw new Error("Could not move through workbook history.");
    this.position = next;
    this.revision++;
    this.version = checkedResult(this.handle.readCells({ ranges: [] })).version;
    return this.state();
  }

  save({ revision }) {
    this.checkRevision(revision);
    const { bytes, warnings } = this.handle.saveWithWarnings();
    if (warnings.length) throw new Error("Excel package changes need review before saving.");
    const candidate = packageParts(bytes);
    const { styles, filters, charts } = this.states[this.position];
    const stylePart = styles && workbookStylePart(this.base);
    const scopes = new Set([...filters.values()].filter((filter) => filter.type === "worksheet")
      .map((filter) => this.sheetIndex(filter.key)));
    const preserved = workbookWithoutStaleChain(this.base, candidate);
    const changed = [...new Set([...Object.keys(preserved), ...Object.keys(candidate)])];
    let metadataRestored = false;
    for (const part of changed) {
      if (preserved[part] && candidate[part] && samePart(preserved[part], candidate[part])) continue;
      if (samePackageMetadata(part, preserved[part], candidate[part])) {
        candidate[part] = preserved[part];
        metadataRestored = true;
        continue;
      }
      if (/^xl\/worksheets\/sheet\d+\.xml$/.test(part) || part === "xl/sharedStrings.xml") continue;
      if (part === stylePart) continue;
      if (part === "xl/workbook.xml" && preserved[part] && candidate[part]) {
        const base = scopes.size ? workbookWithoutChangedFilterNames(preserved[part], scopes) : preserved[part];
        const next = scopes.size ? workbookWithoutChangedFilterNames(candidate[part], scopes) : candidate[part];
        if (samePart(base, next)) continue;
        const recalculating = workbookCalculationRefresh(next, true);
        if (recalculating && samePart(workbookCalculationRefresh(base), recalculating)) continue;
      }
      throw new Error("The workbook could not preserve package part " + part + ".");
    }
    if (!filters.size && !charts.length && !metadataRestored) return bytes;
    this.autoFilters.stage(candidate, filters);
    this.charts.stage(candidate, charts, this.sheets);
    return zipOfficeParts(candidate);
  }

  checkRevision(revision, writing = true) {
    if (writing && this.readOnly) throw new Error("This workbook bears a digital signature.");
    if (revision !== this.revision) throw new Error("Refresh the current worksheet revision before trying again.");
  }

  sheetIndex(sheetId) {
    const index = this.handle.sheetInfo().sheetIds.indexOf(sheetId);
    if (index < 0 || !this.sheets.some((sheet) => sheet.sheetId === sheetId)) throw new Error("The worksheet is unavailable.");
    return index;
  }

  restrictedTableCell(sheetId, row, column) {
    return this.context.pivots.some((pivot) => pivot.sheetId === sheetId && includesWorkbookPoint(pivot.bounds, { row, column }))
      || this.context.tableHeaders.some(({ sheetId: id, start, end, headers, totals }) => id === sheetId
      && start.column <= column && column <= end.column && start.row <= row && row <= end.row
      && (row < start.row + headers || row > end.row - totals));
  }
}
